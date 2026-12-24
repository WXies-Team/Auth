use super::*;
use crate::{DAY, ISSUER, ROOT_UID, hash, login, mail, token};
use axum::{extract::Query, response::Html};

const GRACE: i64 = 7 * DAY;
#[derive(Deserialize)]
pub(super) struct Delete {
    email: String,
    code: String,
}
#[derive(Deserialize)]
pub(super) struct Cancel {
    token: String,
}
pub(super) async fn request(
    State(app): State<App>,
    u: User,
    Json(d): Json<Delete>,
) -> Result<Json<Value>> {
    u.strong()?;
    if u.uid == ROOT_UID || u.email != d.email.trim().to_lowercase() {
        return Err(Error::forbidden("此账号无法注销或邮箱不匹配"));
    }
    login::verify_otp(&app.pool, 0, "delete", &u.email, &d.code).await?;
    let t = now();
    let raw = token();
    let mut tx = app.pool.begin().await?;
    let res=sqlx::query("UPDATE users SET pending_delete_at=?,token_version=token_version+1 WHERE id=? AND email=? AND pending_delete_at=0")
        .bind(t).bind(u.uid).bind(&u.email).execute(&mut *tx).await?;
    if res.rows_affected() != 1 {
        return Err(Error::bad("账号状态已变化，请刷新"));
    }
    sqlx::query("UPDATE sessions SET revoked_at=? WHERE user_id=? AND revoked_at IS NULL")
        .bind(t)
        .bind(u.uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM trusted_devices WHERE uid=?")
        .bind(u.uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM login_states WHERE user_id=?")
        .bind(u.uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO otp_codes(uid,email,purpose,code_hash,created_at,last_sent_at,expires_at) VALUES(?,?,'delete_cancel',?,?,?,?)")
        .bind(u.uid).bind(&u.email).bind(hash(&raw)).bind(t).bind(t).bind(t+GRACE).execute(&mut *tx).await?;
    tx.commit().await?;
    record(
        &app.pool,
        u.uid,
        "account.delete_requested",
        None,
        json!({}),
    )
    .await;
    tokio::spawn(async move {
        let msg = mail::deletion(&format!("{ISSUER}/web/delete-cancel?token={raw}"));
        if mail::send(&app.pool, &u.email, msg).await.is_err() {
            eprintln!("注销确认邮件发送失败")
        }
    });
    Ok(ok())
}
pub(super) async fn page(State(app): State<App>) -> Result<Html<String>> {
    Ok(Html(
        tokio::fs::read_to_string(app.ui.join("dist/index.html"))
            .await
            .map_err(|_| Error::unavailable("页面加载失败"))?,
    ))
}
fn expired() -> Error {
    Error::bad("撤销链接已失效")
}
pub(super) async fn info(State(app): State<App>, Query(c): Query<Cancel>) -> Result<Json<Value>> {
    let email:String=sqlx::query_scalar("SELECT u.email FROM users u JOIN otp_codes o ON u.id=o.uid AND u.pending_delete_at=o.created_at WHERE o.purpose='delete_cancel' AND o.code_hash=? AND o.used=0 AND o.expires_at>?")
        .bind(hash(&c.token)).bind(now()).fetch_optional(&app.pool).await?.ok_or_else(expired)?;
    Ok(Json(json!({"email":email})))
}
pub(super) async fn cancel(State(app): State<App>, Json(c): Json<Cancel>) -> Result<Json<Value>> {
    let mut tx = app.pool.begin().await?;
    let (uid,email):(i64,String)=sqlx::query_as("SELECT u.id,u.email FROM users u JOIN otp_codes o ON u.id=o.uid AND u.pending_delete_at=o.created_at WHERE o.purpose='delete_cancel' AND o.code_hash=? AND o.used=0 AND o.expires_at>? FOR UPDATE")
        .bind(hash(&c.token)).bind(now()).fetch_optional(&mut *tx).await?.ok_or_else(expired)?;
    sqlx::query("UPDATE users SET pending_delete_at=0 WHERE id=? AND pending_delete_at>0")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE otp_codes SET used=1 WHERE uid=? AND purpose='delete_cancel' AND used=0")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    record(&app.pool, uid, "account.delete_cancelled", None, json!({})).await;
    crate::mail::best_effort(&app.pool, &email, crate::mail::deletion_cancelled()).await;
    Ok(ok())
}

pub(crate) async fn on_login(app: &App, uid: i64) -> Result<bool> {
    let row: Option<(String, i64)> =
        sqlx::query_as("SELECT email,pending_delete_at FROM users WHERE id=? AND id<>?")
            .bind(uid)
            .bind(ROOT_UID)
            .fetch_optional(&app.pool)
            .await?;
    let Some((email, pending)) = row else {
        return Ok(false);
    };
    if pending == 0 {
        return Ok(false);
    }
    if now() <= pending.saturating_add(GRACE) {
        let updated = sqlx::query(
            "UPDATE users SET pending_delete_at=0 WHERE id=? AND pending_delete_at=? AND pending_delete_at>0",
        )
        .bind(uid)
        .bind(pending)
        .execute(&app.pool)
        .await?
        .rows_affected();
        if updated == 0 {
            return Err(Error::bad("账号状态已变化，请刷新"));
        }
        sqlx::query(
            "UPDATE otp_codes SET used=1 WHERE uid=? AND purpose='delete_cancel' AND used=0",
        )
        .bind(uid)
        .execute(&app.pool)
        .await?;
        record(&app.pool, uid, "account.delete_cancelled", None, json!({})).await;
        crate::mail::best_effort(&app.pool, &email, crate::mail::deletion_cancelled()).await;
        return Ok(true);
    }
    finish_delete(app, uid, &email).await?;
    Err(Error::new(
        axum::http::StatusCode::UNAUTHORIZED,
        "account_deleted",
        "该账号已注销",
    ))
}

async fn hooks(app: &App, _uid: i64) -> Result<Vec<url::Url>> {
    let unavailable = || Error::unavailable("注销清理服务未确认删除，已中止注销");
    let mut urls = Vec::new();
    for (key, allow_public) in [
        ("hook_calorie_diary", false),
        ("hook_expense_diary", false),
        ("hook_shortener", true),
    ] {
        let raw: String = sqlx::query_scalar("SELECT value FROM app_config WHERE `key`=?")
            .bind(key)
            .fetch_optional(&app.pool)
            .await?
            .ok_or_else(unavailable)?;
        let uri = url::Url::parse(&raw).map_err(|_| unavailable())?;
        let loopback = uri.scheme() == "http"
            && uri.host_str() == Some("127.0.0.1")
            && uri.path() == "/internal/delete-user";
        let public = allow_public
            && uri.scheme() == "https"
            && uri.host_str() == Some("tio.fyi")
            && uri.path() == "/internal/delete-user";
        if (!loopback && !public) || urls.contains(&uri) {
            return Err(unavailable());
        }
        urls.push(uri);
    }
    Ok(urls)
}

async fn finish_delete(app: &App, uid: i64, _email: &str) -> Result<()> {
    let unavailable = || Error::unavailable("注销清理服务未确认删除，已中止注销");
    let urls = hooks(app, uid).await?;
    for url in urls {
        let res = app
            .http
            .post(url)
            .header("X-Internal-Token", &app.hook_token)
            .json(&json!({"uid":uid}))
            .send()
            .await
            .map_err(|_| unavailable())?;
        if !res.status().is_success() {
            return Err(unavailable());
        }
    }
    let mut tx = app.pool.begin().await?;
    let email: Option<String> = sqlx::query_scalar(
        "SELECT email FROM users WHERE id=? AND id<>? AND pending_delete_at>0 AND pending_delete_at<=? FOR UPDATE",
    )
    .bind(uid)
    .bind(ROOT_UID)
    .bind(now() - GRACE)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(email) = email else {
        return Ok(());
    };
    for query in [
        "DELETE FROM otp_codes WHERE uid=? OR email=?",
        "DELETE FROM user_invites WHERE email=?",
    ] {
        if query.contains("uid=?") {
            sqlx::query(query)
                .bind(uid)
                .bind(&email)
                .execute(&mut *tx)
                .await?;
        } else {
            sqlx::query(query).bind(&email).execute(&mut *tx).await?;
        }
    }
    for table in ["oauth_refresh", "oauth_grants", "session_proofs"] {
        sqlx::query(&format!(
            "DELETE FROM {table} WHERE sid IN (SELECT id FROM sessions WHERE user_id=? OR impersonator_uid=?)"
        ))
        .bind(uid)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM sessions WHERE user_id=? OR impersonator_uid=?")
        .bind(uid)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    for table in [
        "passkeys",
        "totp_factors",
        "recovery_codes",
        "webauthn_challenges",
        "login_states",
        "user_profile",
    ] {
        sqlx::query(&format!("DELETE FROM {table} WHERE user_id=?"))
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    for table in [
        "admin_scopes",
        "project_access",
        "user_bans",
        "login_ips",
        "trusted_devices",
        "oauth_consents",
        "oauth_requests",
    ] {
        sqlx::query(&format!("DELETE FROM {table} WHERE uid=?"))
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    for table in ["ai_usage", "search_usage"] {
        sqlx::query(&format!(
            "DELETE FROM {table} WHERE scope='user' AND subject=?"
        ))
        .bind(uid.to_string())
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE audit_logs SET actor_email='' WHERE actor_uid=?")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM users WHERE id=?")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    record(&app.pool, uid, "account.delete", None, json!({})).await;
    crate::mail::best_effort(&app.pool, &email, crate::mail::deletion_done()).await;
    Ok(())
}
pub(crate) async fn sweep(app: &App) -> Result<()> {
    let ids = sqlx::query_as::<_, (i64, String)>(
        "SELECT id,email FROM users WHERE pending_delete_at>0 AND pending_delete_at<=? AND id<>? ORDER BY pending_delete_at",
    )
    .bind(now() - GRACE)
    .bind(ROOT_UID)
    .fetch_all(&app.pool)
    .await?;
    for (uid, email) in ids {
        if let Err(e) = finish_delete(app, uid, &email).await {
            eprintln!("注销未完成 uid={uid} status={}", e.status)
        }
    }
    Ok(())
}
