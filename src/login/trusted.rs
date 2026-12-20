use super::*;
const COOKIE: &str = "__Host-auth_trusted";
pub(super) fn ip(h: &HeaderMap) -> String {
    session::client_info(h).0
}
pub(super) async fn observe(pool: &MySqlPool, uid: i64, h: &HeaderMap) -> Result<()> {
    let ip = ip(h);
    if !ip.is_empty() {
        sqlx::query("INSERT INTO login_ips(uid,ip,first_seen_at,last_seen_at) VALUES(?,?,?,?) ON DUPLICATE KEY UPDATE last_seen_at=?")
            .bind(uid).bind(ip).bind(now()).bind(now()).bind(now()).execute(pool).await?;
    }
    Ok(())
}
pub(super) async fn valid(pool: &MySqlPool, uid: i64, h: &HeaderMap) -> Result<bool> {
    let Some(raw) = session::cookie(h, COOKIE) else {
        return Ok(false);
    };
    let (ip, ua) = session::client_info(h);
    if ua.is_empty() {
        return Ok(false);
    }
    let res=sqlx::query("UPDATE trusted_devices SET last_used_at=? WHERE uid=? AND token_hash=? AND ua_hash=? AND expires_at>? AND (EXISTS(SELECT 1 FROM login_ips WHERE uid=? AND ip=? AND last_seen_at>?) OR EXISTS(SELECT 1 FROM app_config WHERE `key`='risk_new_ip_mfa' AND value='0'))")
        .bind(now()).bind(uid).bind(hash(raw)).bind(hash(&ua)).bind(now()).bind(uid).bind(ip).bind(now()-30*crate::DAY).execute(pool).await?;
    Ok(res.rows_affected() == 1)
}
pub(super) async fn issue(
    pool: &MySqlPool,
    uid: i64,
    h: &HeaderMap,
    res: &mut Response,
) -> Result<()> {
    let ua = session::client_info(h).1;
    if ua.is_empty() {
        return Ok(());
    }
    let raw = token();
    sqlx::query("INSERT INTO trusted_devices(id,uid,token_hash,ua_hash,label,created_at,expires_at,last_used_at) VALUES(?,?,?,?,?,?,?,?)")
        .bind(crate::id()).bind(uid).bind(hash(&raw)).bind(hash(&ua)).bind(ua.chars().take(128).collect::<String>()).bind(now()).bind(now()+30*crate::DAY).bind(now()).execute(pool).await?;
    res.headers_mut().append(
        header::SET_COOKIE,
        format!("{COOKIE}={raw}; Path=/; Secure; HttpOnly; SameSite=Lax; Max-Age=2592000")
            .parse()
            .unwrap(),
    );
    Ok(())
}
pub(super) async fn list(State(app): State<App>, u: User, h: HeaderMap) -> Reply {
    let current = hash(session::cookie(&h, COOKIE).unwrap_or_default());
    let rows=sqlx::query_as::<_,(i64,String,i64,i64,i64,String)>("SELECT id,label,created_at,last_used_at,expires_at,token_hash FROM trusted_devices WHERE uid=? AND expires_at>? ORDER BY last_used_at DESC")
        .bind(u.uid).bind(now()).fetch_all(&app.pool).await?;
    Ok(Json(Value::Array(rows.into_iter().map(|(id,label,created,last,expires,key)|json!({"id":id,"label":label,"createdAt":created,"lastUsedAt":last,"expiresAt":expires,"current":current==key})).collect())))
}
pub(super) async fn revoke(
    State(app): State<App>,
    u: User,
    axum::extract::Path(id): axum::extract::Path<i64>,
) -> Reply {
    u.strong()?;
    sqlx::query("DELETE FROM trusted_devices WHERE id=? AND uid=?")
        .bind(id)
        .bind(u.uid)
        .execute(&app.pool)
        .await?;
    Ok(ok())
}
