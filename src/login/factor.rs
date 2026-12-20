use super::*;
use aes_gcm::{
    Aes256Gcm, Nonce,
    aead::{Aead, KeyInit},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

#[derive(Clone)]
pub(crate) struct Factors {
    key: [u8; 32],
    pepper: [u8; 32],
}
impl Factors {
    pub fn new(jwt: &str, totp: &str) -> std::io::Result<Self> {
        if jwt.len() < 32 {
            return Err(std::io::Error::other("JWT_SECRET 至少 32 字节"));
        }
        let key = if totp.len() == 64 {
            hex::decode(totp).unwrap_or_default()
        } else {
            totp.as_bytes().to_vec()
        };
        Ok(Self {
            key: key
                .try_into()
                .map_err(|_| std::io::Error::other("TOTP_ENC_KEY 需要 32 字节或 64 位 hex"))?,
            pepper: Sha256::digest(format!("recovery-code-pepper|{jwt}")).into(),
        })
    }
    fn seal(&self, plain: &str) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut nonce);
        let mut blob = nonce.to_vec();
        blob.extend(
            Aes256Gcm::new((&self.key).into())
                .encrypt(Nonce::from_slice(&nonce), plain.as_bytes())
                .map_err(|_| busy())?,
        );
        Ok(blob)
    }
    fn open(&self, blob: &[u8]) -> Result<String> {
        let (nonce, cipher) = blob.split_at_checked(12).ok_or_else(busy)?;
        let plain = Aes256Gcm::new((&self.key).into())
            .decrypt(Nonce::from_slice(nonce), cipher)
            .map_err(|_| busy())?;
        String::from_utf8(plain).map_err(|_| busy())
    }
    fn recovery(&self, code: &str) -> String {
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(&self.pepper).unwrap();
        mac.update(code.as_bytes());
        hex::encode(mac.finalize().into_bytes())
    }
}
const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub(super) fn normalized(raw: &str) -> Option<String> {
    let s = raw.trim().replace([' ', '-'], "").to_ascii_uppercase();
    (s.len() == 16 && s.bytes().all(|b| ALPHABET.contains(&b))).then_some(s)
}
fn wrong() -> Error {
    Error::bad("验证码无效或已使用")
}
pub(super) fn at(secret: &str, step: i64) -> Result<String> {
    let key = BASE32_NOPAD.decode(secret.as_bytes()).map_err(|_| busy())?;
    let mut mac = <Hmac<sha1::Sha1> as Mac>::new_from_slice(&key).map_err(|_| busy())?;
    mac.update(&step.to_be_bytes());
    let bytes = mac.finalize().into_bytes();
    let i = usize::from(bytes[19] & 15);
    let number = u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) & 0x7fff_ffff;
    Ok(format!("{:06}", number % 1_000_000))
}
fn check(secret: &str, code: &str, last: i64) -> Result<i64> {
    let step = now() / 30000;
    for t in [step, step - 1, step + 1] {
        if t > last && crate::same(&at(secret, t)?, code.trim()) {
            return Ok(t);
        }
    }
    Err(wrong())
}
pub(super) async fn enabled(pool: &MySqlPool, uid: i64) -> Result<bool> {
    Ok(
        sqlx::query_scalar("SELECT enabled FROM totp_factors WHERE user_id=?")
            .bind(uid)
            .fetch_optional(pool)
            .await?
            .unwrap_or(false),
    )
}
pub(super) async fn consume(
    app: &App,
    db: &mut MySqlConnection,
    uid: i64,
    code: &str,
    recovery: bool,
) -> Result<()> {
    let (blob,last):(Vec<u8>,i64)=sqlx::query_as("SELECT secret_cipher,last_used_timestep FROM totp_factors WHERE user_id=? AND enabled=1 FOR UPDATE").bind(uid).fetch_optional(&mut *db).await?.ok_or_else(wrong)?;
    if recovery {
        let digest = app.factors.recovery(&normalized(code).ok_or_else(wrong)?);
        let res = sqlx::query(
            "UPDATE recovery_codes SET used=1,used_at=? WHERE user_id=? AND code_hash=? AND used=0",
        )
        .bind(now())
        .bind(uid)
        .bind(digest)
        .execute(db)
        .await?;
        if res.rows_affected() != 1 {
            return Err(wrong());
        }
    } else {
        let secret = app.factors.open(&blob)?;
        let step = check(secret.split('\0').next().unwrap(), code, last)?;
        sqlx::query("UPDATE totp_factors SET last_used_timestep=? WHERE user_id=?")
            .bind(step)
            .bind(uid)
            .execute(db)
            .await?;
    }
    Ok(())
}
pub(super) async fn used(pool: &MySqlPool, uid: i64) {
    record(pool, uid, "recovery.consume", json!({})).await
}
pub(super) async fn status(State(app): State<App>, u: User) -> Reply {
    let (enabled, created): (bool, i64) = sqlx::query_as(
        "SELECT enabled,COALESCE(confirmed_at,created_at) FROM totp_factors WHERE user_id=?",
    )
    .bind(u.uid)
    .fetch_optional(&app.pool)
    .await?
    .unwrap_or_default();
    let (total, left): (i64, i64) = sqlx::query_as(
        "SELECT COUNT(*),COUNT(IF(used=0,1,NULL)) FROM recovery_codes WHERE user_id=?",
    )
    .bind(u.uid)
    .fetch_one(&app.pool)
    .await?;
    Ok(Json(
        json!({"enabled":enabled,"createdAt":created,"recoveryTotal":total,"recoveryLeft":left}),
    ))
}
pub(super) async fn setup(State(app): State<App>, u: User) -> Reply {
    u.strong()?;
    let mut bytes = [0u8; 20];
    OsRng.fill_bytes(&mut bytes);
    let secret = BASE32_NOPAD.encode(&bytes);
    let label: String = url::form_urlencoded::byte_serialize(u.email.as_bytes()).collect();
    let uri = format!("otpauth://totp/Auth:{label}?secret={secret}&issuer=Auth&period=30&digits=6");
    let qr = qrcode::QrCode::new(&uri)
        .map_err(|_| busy())?
        .render::<qrcode::render::svg::Color>()
        .build();
    let mut db = app.pool.begin().await?;
    let current: Option<Vec<u8>> = sqlx::query_scalar(
        "SELECT secret_cipher FROM totp_factors WHERE user_id=? AND enabled=1 FOR UPDATE",
    )
    .bind(u.uid)
    .fetch_optional(&mut *db)
    .await?;
    let combined = match current {
        Some(old) => format!(
            "{}\0{secret}",
            app.factors.open(&old)?.split('\0').next().unwrap()
        ),
        None => secret.clone(),
    };
    let sealed = app.factors.seal(&combined)?;
    sqlx::query("INSERT INTO totp_factors(user_id,secret_cipher,created_at) VALUES(?,?,?) ON DUPLICATE KEY UPDATE secret_cipher=?,created_at=IF(enabled,created_at,?)")
        .bind(u.uid).bind(&sealed).bind(now()).bind(&sealed).bind(now()).execute(&mut *db).await?;
    db.commit().await?;
    record(&app.pool, u.uid, "totp.setup", json!({})).await;
    Ok(Json(
        json!({"secret":secret,"otpauthUri":uri,"qrPng":format!("data:image/svg+xml;base64,{}",STANDARD.encode(qr))}),
    ))
}
async fn replace(app: &App, db: &mut MySqlConnection, uid: i64) -> Reply {
    sqlx::query("DELETE FROM recovery_codes WHERE user_id=?")
        .bind(uid)
        .execute(&mut *db)
        .await?;
    let mut codes = vec![];
    for _ in 0..10 {
        let raw: String = (0..16)
            .map(|_| ALPHABET[OsRng.gen_range(0..32)] as char)
            .collect();
        sqlx::query("INSERT INTO recovery_codes(user_id,code_hash,created_at) VALUES(?,?,?)")
            .bind(uid)
            .bind(app.factors.recovery(&raw))
            .bind(now())
            .execute(&mut *db)
            .await?;
        codes.push(format!(
            "{}-{}-{}-{}",
            &raw[..4],
            &raw[4..8],
            &raw[8..12],
            &raw[12..]
        ));
    }
    Ok(Json(json!({"recoveryCodes":codes})))
}
pub(super) async fn enable(State(app): State<App>, u: User, Json(req): Json<Input>) -> Reply {
    u.strong()?;
    let mut db = app.pool.begin().await?;
    let (blob, enabled): (Vec<u8>, bool) =
        sqlx::query_as("SELECT secret_cipher,enabled FROM totp_factors WHERE user_id=? FOR UPDATE")
            .bind(u.uid)
            .fetch_optional(&mut *db)
            .await?
            .ok_or_else(wrong)?;
    let plain = app.factors.open(&blob)?;
    let secret = if enabled {
        plain.split_once('\0').ok_or_else(wrong)?.1
    } else {
        &plain
    };
    let step = check(secret, &req.code, 0)?;
    sqlx::query("UPDATE totp_factors SET secret_cipher=?,enabled=1,confirmed_at=?,last_used_timestep=? WHERE user_id=?")
        .bind(app.factors.seal(secret)?).bind(now()).bind(step).bind(u.uid).execute(&mut *db).await?;
    sqlx::query("UPDATE session_proofs SET verified_mfa=1 WHERE sid=?")
        .bind(u.sid)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM trusted_devices WHERE uid=?")
        .bind(u.uid)
        .execute(&mut *db)
        .await?;
    let result = replace(&app, &mut db, u.uid).await?;
    db.commit().await?;
    record(&app.pool, u.uid, "totp.enable", json!({})).await;
    Ok(result)
}
pub(super) async fn disable(State(app): State<App>, u: User, Json(req): Json<Input>) -> Reply {
    u.strong()?;
    let mut db = app.pool.begin().await?;
    consume(
        &app,
        &mut db,
        u.uid,
        &req.code,
        normalized(&req.code).is_some(),
    )
    .await?;
    for query in [
        "DELETE FROM totp_factors WHERE user_id=?",
        "DELETE FROM recovery_codes WHERE user_id=?",
        "DELETE FROM trusted_devices WHERE uid=?",
        "DELETE FROM login_states WHERE user_id=?",
    ] {
        sqlx::query(query).bind(u.uid).execute(&mut *db).await?;
    }
    db.commit().await?;
    record(&app.pool, u.uid, "totp.disable", json!({})).await;
    Ok(ok())
}
pub(super) async fn regenerate(State(app): State<App>, u: User, Json(req): Json<Input>) -> Reply {
    u.strong()?;
    let mut db = app.pool.begin().await?;
    consume(
        &app,
        &mut db,
        u.uid,
        &req.code,
        normalized(&req.code).is_some(),
    )
    .await?;
    let result = replace(&app, &mut db, u.uid).await?;
    db.commit().await?;
    record(&app.pool, u.uid, "recovery.generate", json!({})).await;
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn factor_formats() {
        assert_eq!(at("GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ", 1).unwrap(), "287082");
        let secret = token();
        let keys = Factors::new(&secret, &hash(&secret)).unwrap();
        let blob = keys.seal("old\0pending").unwrap();
        assert_eq!(keys.open(&blob).unwrap(), "old\0pending");
        assert!(Factors::new("short", &hash(&secret)).is_err());
        assert!(Factors::new(&secret, "short").is_err());
        assert!(
            Factors::new(&secret, &hash(&token()))
                .unwrap()
                .open(&blob)
                .is_err()
        );
    }
}
