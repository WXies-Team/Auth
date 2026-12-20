mod ceremony;
pub(crate) fn configured() -> bool {
    ceremony::begin().is_ok()
}
use crate::{App, Error, Result, User, audit, audit_failure, id as js_id, login, now};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::HeaderMap,
    response::Response,
    routing::{get, patch, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ceremony::{Finish, invalid, verification_error};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::MySqlPool;
use webauthn_rs_core::proto::{
    AuthenticationState, COSEKey, Credential, CredentialV3, PublicKeyCredential,
    RegisterPublicKeyCredential, RegistrationState, UserVerificationPolicy,
};

const RP: &str = "horatio.cn";
type Reply = Result<Json<Value>>;
pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/api/passkeys", get(list))
        .route("/api/passkeys/{id}", patch(rename).delete(remove))
        .route("/webauthn/register/options", post(register_options))
        .route("/webauthn/register/finish", post(register))
        .route("/webauthn/login/options", post(login_options))
        .route("/webauthn/login/finish", post(finish))
        .route("/web/reauth/webauthn/options", post(reauth_options))
        .route("/web/reauth/webauthn/finish", post(reauth))
        .route_layer(axum::middleware::from_fn(login::guard))
}
async fn register_options(State(app): State<App>, u: User, h: HeaderMap) -> Reply {
    ceremony::check_origin(&h)?;
    u.strong()?;
    let ids = sqlx::query_scalar::<_, String>(
        "SELECT credential_id FROM passkeys WHERE user_id=? AND rp_id=?",
    )
    .bind(u.uid)
    .bind(RP)
    .fetch_all(&app.pool)
    .await?;
    let exclude = ids
        .into_iter()
        .map(|id| B64.decode(id).map(Into::into).map_err(|_| invalid()))
        .collect::<Result<Vec<_>>>()?;
    let core = ceremony::begin()?;
    let builder = core
        .new_challenge_register_builder(&u.uid.to_be_bytes(), &u.email, &u.email)
        .map_err(verification_error)?
        .require_resident_key(true)
        .user_verification_policy(UserVerificationPolicy::Required)
        .exclude_credentials(Some(exclude));
    let (options, state) = core
        .generate_challenge_register(builder)
        .map_err(verification_error)?;
    ceremony::save(
        &app.pool,
        "register",
        Some(u.uid),
        (u.sid, state),
        options.public_key,
    )
    .await
}
async fn register(State(app): State<App>, u: User, h: HeaderMap, Json(f): Json<Finish>) -> Reply {
    ceremony::check_origin(&h)?;
    u.strong()?;
    let (sid, state): (i64, RegistrationState) = f.take(&app.pool, "register", Some(u.uid)).await?;
    if sid != u.sid || !f.app.is_empty() {
        return Err(invalid());
    }
    let response: RegisterPublicKeyCredential = f.parse()?;
    let core = ceremony::verifier(&app.pool, &response.response.client_data_json).await?;
    let cred = core
        .register_credential(&response, &state, None)
        .map_err(verification_error)?;
    if !cred.user_verified || cred.cred_id.as_slice() != response.raw_id.as_slice() {
        return Err(invalid());
    }
    let key = serde_json::to_vec(&cred.cred).map_err(|_| invalid())?;
    sqlx::query("INSERT INTO passkeys(id,user_id,name,credential_id,rp_id,public_key,sign_count,backup_eligible,backup_state,created_at) VALUES(?,?,'Passkey',?,?,?,?,?,?,?)")
        .bind(js_id()).bind(u.uid).bind(B64.encode(&cred.cred_id)).bind(RP).bind(key).bind(cred.counter).bind(cred.backup_eligible).bind(cred.backup_state).bind(now()).execute(&app.pool).await?;
    audit(&app.pool, u.uid, "passkey.create", None, json!({})).await?;
    Ok(Json(json!({"ok":true})))
}
async fn options(app: App, h: HeaderMap, owner: Option<User>) -> Reply {
    ceremony::check_origin(&h)?;
    let core = ceremony::begin()?;
    let builder = core
        .new_challenge_authenticate_builder(vec![], Some(UserVerificationPolicy::Required))
        .map_err(verification_error)?;
    let (options, state) = core
        .generate_challenge_authenticate(builder)
        .map_err(verification_error)?;
    let kind = if owner.is_some() { "reauth" } else { "login" };
    ceremony::save(
        &app.pool,
        kind,
        owner.as_ref().map(|u| u.uid),
        (owner.map(|u| u.sid), state),
        options.public_key,
    )
    .await
}
async fn login_options(State(app): State<App>, h: HeaderMap) -> Reply {
    options(app, h, None).await
}
async fn reauth_options(State(app): State<App>, u: User, h: HeaderMap) -> Reply {
    options(app, h, Some(u)).await
}

fn public_key(raw: &[u8]) -> Result<COSEKey> {
    // Go 存原始 COSE CBOR，新注册凭证保存 webauthn-rs 的公钥结构。
    if raw.first() == Some(&b'{') {
        return serde_json::from_slice(raw).map_err(|_| invalid());
    }
    let value: serde_cbor_2::Value = serde_cbor_2::from_slice(raw).map_err(|_| invalid())?;
    COSEKey::try_from(&value).map_err(verification_error)
}
async fn verify(app: &App, h: &HeaderMap, f: Finish, owner: Option<&User>) -> Result<(i64, i64)> {
    ceremony::check_origin(h)?;
    let kind = if owner.is_some() { "reauth" } else { "login" };
    let (sid, mut state): (Option<i64>, AuthenticationState) =
        f.take(&app.pool, kind, owner.map(|u| u.uid)).await?;
    if sid != owner.map(|u| u.sid) || !f.app.is_empty() {
        return Err(invalid());
    }
    let response: PublicKeyCredential = f.parse()?;
    let core = ceremony::verifier(&app.pool, &response.response.client_data_json).await?;
    let handle = response.response.user_handle.as_ref().ok_or_else(invalid)?;
    let uid = i64::from_be_bytes(handle.as_slice().try_into().map_err(|_| invalid())?);
    if uid <= 0 || owner.is_some_and(|u| u.uid != uid) {
        return Err(invalid());
    }
    let raw = response.raw_id.to_vec();
    let mut tx = app.pool.begin().await?;
    let (id,key,count,eligible,backup):(i64,Vec<u8>,i64,bool,bool)=sqlx::query_as("SELECT id,public_key,sign_count,backup_eligible,backup_state FROM passkeys WHERE user_id=? AND rp_id=? AND BINARY credential_id=? FOR UPDATE")
        .bind(uid).bind(RP).bind(B64.encode(&raw)).fetch_optional(&mut *tx).await?.ok_or_else(invalid)?;
    let mut credential = Credential::from(CredentialV3 {
        cred_id: raw,
        cred: public_key(&key)?,
        counter: count.try_into().map_err(|_| invalid())?,
        verified: true,
        registration_policy: UserVerificationPolicy::Required,
    });
    credential.backup_eligible = eligible;
    credential.backup_state = backup;
    state.set_allowed_credentials(vec![credential]);
    let result = core
        .authenticate_credential(&response, &state)
        .map_err(verification_error)?;
    if !result.user_verified() {
        return Err(invalid());
    }
    let new_count = i64::from(result.counter());
    if new_count <= count && count != 0 {
        eprintln!("passkey 计数器未前进，可能是克隆或同步型实现");
    }
    sqlx::query("UPDATE passkeys SET sign_count=?,last_used_at=?,backup_state=? WHERE id=?")
        .bind(result.counter())
        .bind(now())
        .bind(result.backup_state())
        .bind(id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((uid, id))
}
async fn record_failure(app: &App, owner: Option<&User>) {
    let result = if let Some(u) = owner {
        audit_failure(
            &app.pool,
            u.uid,
            Some(&u.email),
            "reauth",
            Some(u.uid),
            json!({"method":"passkey"}),
        )
        .await
    } else {
        audit_failure(
            &app.pool,
            0,
            None,
            "login.fail",
            None,
            json!({"method":"passkey"}),
        )
        .await
    };
    if result.is_err() {
        eprintln!("写入 Passkey 认证失败审计失败");
    }
}
async fn finish(State(app): State<App>, h: HeaderMap, Json(f): Json<Finish>) -> Result<Response> {
    let result: Result<Response> = async {
        let (uid, key) = verify(&app, &h, f, None).await?;
        login::complete_with_key(&app, uid, &h, true, Some(key)).await
    }
    .await;
    if result.is_err() {
        record_failure(&app, None).await;
    }
    result
}
async fn reauth(State(app): State<App>, u: User, h: HeaderMap, Json(f): Json<Finish>) -> Reply {
    let result: Reply = async {
        verify(&app, &h, f, Some(&u)).await?;
        sqlx::query("UPDATE sessions s JOIN session_proofs p ON p.sid=s.id SET s.reauth_at=?,p.verified_mfa=1 WHERE s.id=? AND s.revoked_at IS NULL").bind(now()).bind(u.sid).execute(&app.pool).await?;
        audit(
            &app.pool,
            u.uid,
            "reauth",
            None,
            json!({"method":"passkey"}),
        )
        .await?;
        Ok(Json(json!({"ok":true})))
    }
    .await;
    if result.is_err() {
        record_failure(&app, Some(&u)).await;
    }
    result
}
async fn list(State(app): State<App>, u: User) -> Reply {
    let rows=sqlx::query_as::<_,(i64,String,i64,Option<i64>,bool,bool,bool)>("SELECT id,name,created_at,last_used_at,backup_eligible,backup_state,EXISTS(SELECT 1 FROM session_proofs WHERE sid=? AND passkey_id=passkeys.id) FROM passkeys WHERE user_id=? AND rp_id=? ORDER BY created_at DESC")
        .bind(u.sid).bind(u.uid).bind(RP).fetch_all(&app.pool).await?;
    Ok(Json(Value::Array(rows.into_iter().map(|(id,name,created,last,eligible,backup,current)|json!({"id":id,"name":name,"createdAt":created,"lastUsedAt":last.unwrap_or_default(),"backupEligible":eligible,"backupState":backup,"current":current})).collect())))
}
#[derive(Deserialize)]
struct Rename {
    name: String,
}
async fn rename(
    State(app): State<App>,
    u: User,
    Path(id): Path<i64>,
    Json(req): Json<Rename>,
) -> Reply {
    let name = req.name.trim();
    if name.is_empty() || name.chars().count() > 64 {
        return Err(Error::bad("名称需要 1 至 64 个字符"));
    }
    sqlx::query("UPDATE passkeys SET name=? WHERE id=? AND user_id=? AND rp_id=?")
        .bind(name)
        .bind(id)
        .bind(u.uid)
        .bind(RP)
        .execute(&app.pool)
        .await?;
    audit(&app.pool, u.uid, "passkey.rename", None, json!({})).await?;
    Ok(Json(json!({"ok":true})))
}
async fn remove(State(app): State<App>, u: User, Path(id): Path<i64>) -> Reply {
    u.strong()?;
    let mut tx = app.pool.begin().await?;
    let ids = sqlx::query_scalar::<_, i64>(
        "SELECT id FROM passkeys WHERE user_id=? AND rp_id=? FOR UPDATE",
    )
    .bind(u.uid)
    .bind(RP)
    .fetch_all(&mut *tx)
    .await?;
    if !ids.contains(&id) {
        return Err(Error::missing("该 Passkey 不存在"));
    }
    if ids.len() == 1 && !u.password && !u.totp {
        return Err(Error::bad("请先设置密码或开启两步验证"));
    }
    sqlx::query("DELETE FROM passkeys WHERE id=? AND user_id=?")
        .bind(id)
        .bind(u.uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(&app.pool, u.uid, "passkey.delete", None, json!({})).await?;
    Ok(Json(json!({"ok":true})))
}
