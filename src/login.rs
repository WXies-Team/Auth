//! 登录与凭据管理。登录中间态、邮箱码和恢复码均为一次性凭据。
mod account;
pub(crate) use account::{create, invalidate};
mod factor;
mod otp;
mod trusted;
pub(super) use factor::Factors;
#[cfg(test)]
pub(crate) fn test_code(secret: &str) -> String {
    factor::at(secret, now() / 30000).unwrap()
}

use crate::{
    App, Error, ROOT_UID, Result, User, audit, audit_failure, hash, mail, now, session, token,
};
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use rand::{Rng, RngCore, rngs::OsRng};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{MySqlConnection, MySqlPool};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use subtle::ConstantTimeEq;

pub(crate) use otp::verify_otp;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/web/login/password", post(password_login))
        .route("/web/login/email-code", post(email_login))
        .route("/web/login/totp", post(second_factor))
        .route("/web/reauth", post(reauth))
        .route("/web/register", post(account::register))
        .route("/web/register/send-code", post(otp::register_code))
        .route("/web/invite/info", get(account::invite_info))
        .route("/web/invite", post(account::invite))
        .route("/web/setup-password/info", get(account::setup_info))
        .route("/web/setup-password", post(account::setup))
        .route("/auth/send-code", post(otp::send_code))
        .route("/auth/send-change-code", post(otp::change_code))
        .route("/auth/send-change-email-code", post(otp::email_code))
        .route("/auth/reset-password", post(account::reset))
        .route("/auth/change-password", post(account::change_password))
        .route("/auth/change-password-code", post(account::change_by_code))
        .route("/auth/change-email", post(account::change_email))
        .route("/api/totp", get(factor::status))
        .route("/api/totp/setup", post(factor::setup))
        .route("/api/totp/enable", post(factor::enable))
        .route("/api/totp/disable", post(factor::disable))
        .route(
            "/api/totp/regenerate-recovery-codes",
            post(factor::regenerate),
        )
        .route("/api/trusted-devices", get(trusted::list))
        .route("/api/trusted-devices/{id}", delete(trusted::revoke))
        .layer(DefaultBodyLimit::max(8192))
        .route_layer(middleware::from_fn(guard))
}

type Reply = Result<Json<Value>>;
fn ok() -> Json<Value> {
    Json(json!({"ok":true}))
}
fn busy() -> Error {
    Error::unavailable("服务暂时不可用，请稍后重试")
}
fn limited() -> Error {
    Error::limited("尝试过于频繁，请稍后再试")
}

pub(crate) async fn guard(req: Request, next: Next) -> Result<Response> {
    let h = req.headers();
    if req.method() == "POST"
        && req.uri().path().starts_with("/web/")
        && let Some(origin) = h.get(header::ORIGIN)
    {
        let host = h
            .get(header::HOST)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default();
        let raw = origin.to_str().unwrap_or_default();
        if host.is_empty()
            || !["https", "http"]
                .iter()
                .any(|scheme| raw.eq_ignore_ascii_case(&format!("{scheme}://{host}")))
        {
            return Err(Error::forbidden("请求来源校验失败，请从本站页面重试"));
        }
    }
    let path = req.uri().path();
    let cap = match path {
        "/auth/send-code" | "/auth/reset-password" | "/web/register/send-code" => 5,
        "/web/invite" | "/web/setup-password" => 15,
        _ if path.starts_with("/web/login/") => 15,
        _ if req.method() == "GET" => 30,
        _ => 10,
    };
    let ip = trusted::ip(h);
    let key = match ip.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(v)) => format!("{:x}", u128::from(v) >> 64),
        _ => ip.to_owned(),
    };
    let scope = if path.starts_with("/api/trusted-devices/") {
        "/api/trusted-devices/revoke"
    } else {
        path
    };
    throttle(format!("{scope}:{key}"), cap)?;
    let mut res = next.run(req).await;
    res.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("no-store"),
    );
    Ok(res)
}

fn throttle(key: String, cap: usize) -> Result<()> {
    static HITS: LazyLock<Mutex<HashMap<String, Vec<i64>>>> = LazyLock::new(Default::default);
    let mut map = HITS.lock().map_err(|_| busy())?;
    let cutoff = now() - 60_000;
    if map.len() > 4096 {
        map.retain(|_, v| v.last().is_some_and(|t| *t > cutoff));
    }
    let hits = map.entry(key).or_default();
    hits.retain(|t| *t > cutoff);
    if hits.len() >= cap {
        return Err(limited());
    }
    hits.push(now());
    Ok(())
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Input {
    email: String,
    password: String,
    code: String,
    purpose: String,
    app: String,
    login_token: String,
    recovery_code: String,
    email_code: String,
    totp_code: String,
    trust_device: bool,
    old_password: String,
    new_password: String,
    token: String,
    nickname: String,
}

pub(crate) fn email(raw: &str) -> Result<String> {
    let addr = raw.trim().to_lowercase();
    if addr.len() > 254
        || addr.chars().any(|c| c.is_whitespace() || c.is_control())
        || !addr.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain
                    .rsplit_once('.')
                    .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        })
    {
        return Err(Error::bad("邮箱格式不正确，例如 123@example.com"));
    }
    Ok(addr)
}

async fn lookup(pool: &MySqlPool, email: &str) -> Result<Option<i64>> {
    Ok(sqlx::query_scalar("SELECT id FROM users WHERE email=?")
        .bind(email)
        .fetch_optional(pool)
        .await?)
}

fn validate(password: &str) -> Result<()> {
    if password.chars().count() < 8 {
        return Err(Error::bad("密码至少 8 位"));
    }
    if password.len() > 72 {
        return Err(Error::bad("密码过长，请换用更短的密码"));
    }
    Ok(())
}

// Argon2 的内存成本按并发叠加；在提交阻塞任务前限流，取消请求也不会提前释放配额。
async fn password_job<T: Send + 'static>(
    job: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let permit = SLOTS.acquire().await.map_err(|_| busy())?;
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    })
    .await
    .map_err(|_| busy())?
}

pub(crate) async fn hash_password(password: &str) -> Result<String> {
    validate(password)?;
    let password = password.to_owned();
    password_job(move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|v| v.to_string())
            .map_err(|_| busy())
    })
    .await
}

async fn matches_password(password: &str, stored: Option<String>) -> Result<bool> {
    if password.len() > 72 {
        return Ok(false);
    }
    let password = password.to_owned();
    password_job(move || {
        let Some(stored) = stored else {
            Argon2::default()
                .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
                .map_err(|_| busy())?;
            return Ok(false);
        };
        if stored.starts_with("$2") {
            return bcrypt::verify(password, &stored).map_err(|_| busy());
        }
        let parsed = PasswordHash::new(&stored).map_err(|_| busy())?;
        Ok(Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok())
    })
    .await
}

async fn check_password(pool: &MySqlPool, addr: &str, password: &str) -> Result<i64> {
    static FAILS: LazyLock<Mutex<HashMap<String, (u32, i64)>>> = LazyLock::new(Default::default);
    let addr = email(addr).map_err(|_| Error::unauthorized())?;
    {
        let mut map = FAILS.lock().map_err(|_| busy())?;
        let t = now();
        map.retain(|_, (_, last)| t - *last < 600_000);
        if let Some(&(n, last)) = map.get(&addr)
            && n >= 3
            && t - last < (2000_i64 << (n - 3).min(5)).min(60_000)
        {
            return Err(limited());
        }
    }
    let (uid, stored) = sqlx::query_as::<_, (i64, Option<String>)>(
        "SELECT id,password_hash FROM users WHERE email=?",
    )
    .bind(&addr)
    .fetch_optional(pool)
    .await?
    .unwrap_or_default();
    if !matches_password(password, stored).await? || uid == 0 {
        let mut map = FAILS.lock().map_err(|_| busy())?;
        let entry = map.entry(addr).or_default();
        entry.0 += 1;
        entry.1 = now();
        return Err(Error::unauthorized());
    }
    FAILS.lock().map_err(|_| busy())?.remove(&addr);
    Ok(uid)
}

async fn password_login(
    State(app): State<App>,
    h: HeaderMap,
    Json(req): Json<Input>,
) -> Result<Response> {
    if !req.app.is_empty() {
        login_failure(&app, 0, &req.email, "password", &req.app).await;
        return Err(Error::bad("参数不正确"));
    }
    let uid = match check_password(&app.pool, &req.email, &req.password).await {
        Ok(uid) => uid,
        Err(e) => {
            let addr = email(&req.email).unwrap_or_else(|_| req.email.trim().to_lowercase());
            let known = lookup(&app.pool, &addr).await.ok().flatten().unwrap_or(0);
            login_failure(&app, known, &addr, "password", "").await;
            return Err(e);
        }
    };
    let enabled = factor::enabled(&app.pool, uid).await?;
    let trusted = enabled && trusted::valid(&app.pool, uid, &h).await?;
    if !enabled || trusted {
        return match complete(&app, uid, &h, trusted).await {
            Ok(r) => Ok(r),
            Err(e) => {
                login_failure(&app, uid, &req.email, "password", "").await;
                Err(e)
            }
        };
    }
    let login_token = token();
    let t = now();
    sqlx::query("DELETE FROM login_states WHERE expires_at<?")
        .bind(t - 300_000)
        .execute(&app.pool)
        .await?;
    sqlx::query("INSERT INTO login_states(token_hash,user_id,method,attempts,expires_at,created_at,app) VALUES(?,?,'totp',0,?,?,'web')")
        .bind(hash(&login_token)).bind(uid).bind(t+300_000).bind(t).execute(&app.pool).await?;
    Ok(Json(
        json!({"status":"2fa_required","loginToken":login_token,"methods":["totp","recovery"]}),
    )
    .into_response())
}

pub(crate) async fn complete(app: &App, uid: i64, h: &HeaderMap, mfa: bool) -> Result<Response> {
    complete_with_key(app, uid, h, mfa, None).await
}
pub(crate) async fn complete_with_key(
    app: &App,
    uid: i64,
    h: &HeaderMap,
    mfa: bool,
    key: Option<i64>,
) -> Result<Response> {
    let res = session::login(app, uid, h, mfa, key).await?;
    if trusted::observe(&app.pool, uid, h).await.is_err() {
        eprintln!("记录登录 IP 失败")
    }
    Ok(res)
}

async fn email_login(
    State(app): State<App>,
    h: HeaderMap,
    Json(req): Json<Input>,
) -> Result<Response> {
    let addr = match email(&req.email) {
        Ok(addr) => addr,
        Err(e) => {
            login_failure(&app, 0, &req.email, "email_code", "").await;
            return Err(e);
        }
    };
    let Some(uid) = lookup(&app.pool, &addr).await? else {
        login_failure(&app, 0, &addr, "email_code", "").await;
        return Err(Error::bad("邮箱未注册，请先注册"));
    };
    if let Err(e) = verify_otp(&app.pool, 0, "login", &addr, &req.code).await {
        login_failure(&app, uid, &addr, "email_code", "").await;
        return Err(e);
    }
    match complete(&app, uid, &h, false).await {
        Ok(r) => Ok(r),
        Err(e) => {
            login_failure(&app, uid, &addr, "email_code", "").await;
            Err(e)
        }
    }
}

async fn second_factor(
    State(app): State<App>,
    h: HeaderMap,
    Json(req): Json<Input>,
) -> Result<Response> {
    let key = hash(&req.login_token);
    let mut tx = app.pool.begin().await?;
    let state = sqlx::query_scalar::<_, i64>("SELECT user_id FROM login_states WHERE token_hash=? AND app='web' AND expires_at>=? AND attempts<5 FOR UPDATE")
        .bind(&key).bind(now()).fetch_optional(&mut *tx).await?;
    let Some(uid) = state else {
        drop(tx);
        login_failure(&app, 0, "", "totp", "").await;
        return Err(Error::bad("登录请求已过期，请重新登录"));
    };
    let (method, result) = if !req.recovery_code.trim().is_empty() {
        (
            "recovery",
            factor::consume(&app, &mut tx, uid, &req.recovery_code, true).await,
        )
    } else if !req.email_code.trim().is_empty() {
        let addr: Option<String> = sqlx::query_scalar(
            "SELECT email FROM users JOIN totp_factors ON user_id=id WHERE id=? AND enabled=1",
        )
        .bind(uid)
        .fetch_optional(&mut *tx)
        .await?;
        let Some(addr) = addr else {
            drop(tx);
            let email_addr: String = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
                .bind(uid)
                .fetch_optional(&app.pool)
                .await?
                .unwrap_or_default();
            login_failure(&app, uid, &email_addr, "email_code", "").await;
            return Err(Error::bad("该账号未开启两步验证，改用 Passkey 或密码登录"));
        };
        (
            "email_code",
            otp::consume(&mut tx, 0, "login_2fa", &addr, req.email_code.trim()).await,
        )
    } else {
        (
            "totp",
            factor::consume(&app, &mut tx, uid, &req.code, false).await,
        )
    };
    if result.is_err() {
        sqlx::query("UPDATE login_states SET method=?,attempts=attempts+1 WHERE token_hash=?")
            .bind(method)
            .bind(&key)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM login_states WHERE token_hash=? AND (attempts>=5 OR ?)")
        .bind(key)
        .bind(result.is_ok())
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    if let Err(e) = result {
        let addr: String = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
            .bind(uid)
            .fetch_optional(&app.pool)
            .await?
            .unwrap_or_default();
        login_failure(&app, uid, &addr, method, "").await;
        return Err(e);
    }
    if method == "recovery" {
        factor::used(&app.pool, uid).await
    }
    let mut response = match complete(&app, uid, &h, true).await {
        Ok(r) => r,
        Err(e) => {
            let addr: String = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
                .bind(uid)
                .fetch_optional(&app.pool)
                .await?
                .unwrap_or_default();
            login_failure(&app, uid, &addr, method, "").await;
            return Err(e);
        }
    };
    if req.trust_device
        && trusted::issue(&app.pool, uid, &h, &mut response)
            .await
            .is_err()
    {
        eprintln!("签发可信设备失败")
    }
    Ok(response)
}

async fn reauth(State(app): State<App>, user: User, Json(req): Json<Input>) -> Reply {
    let method_hint = if !req.password.trim().is_empty() {
        "password"
    } else if !req.recovery_code.trim().is_empty()
        || factor::normalized(req.totp_code.trim()).is_some()
    {
        "recovery"
    } else {
        "totp"
    };
    match reauth_inner(&app, &user, &req).await {
        Ok(method) => {
            record(&app.pool, user.uid, "reauth", json!({"method":method})).await;
            Ok(ok())
        }
        Err(e) => {
            if audit_failure(
                &app.pool,
                user.uid,
                Some(&user.email),
                "reauth",
                Some(user.uid),
                json!({"method":method_hint}),
            )
            .await
            .is_err()
            {
                eprintln!("写入重新验证失败审计失败");
            }
            Err(e)
        }
    }
}

async fn reauth_inner(app: &App, user: &User, req: &Input) -> Result<&'static str> {
    let method = if !req.password.trim().is_empty() {
        if check_password(&app.pool, &user.email, &req.password).await? != user.uid {
            return Err(Error::unauthorized());
        }
        "password"
    } else {
        let explicit = !req.recovery_code.trim().is_empty();
        let code = if explicit {
            &req.recovery_code
        } else {
            &req.totp_code
        };
        if code.trim().is_empty() {
            return Err(Error::bad("请输入密码、两步验证码或恢复码"));
        }
        let recovery = explicit || factor::normalized(code).is_some();
        if !factor::enabled(&app.pool, user.uid).await? {
            return Err(Error::bad("两步验证尚未开启，改用 Passkey 或密码验证"));
        }
        let mut tx = app.pool.begin().await?;
        factor::consume(app, &mut tx, user.uid, code, recovery).await?;
        tx.commit().await?;
        if recovery {
            factor::used(&app.pool, user.uid).await;
            "recovery"
        } else {
            "totp"
        }
    };
    refresh(&app.pool, user).await?;
    if method != "password" {
        sqlx::query("UPDATE session_proofs SET verified_mfa=1 WHERE sid=?")
            .bind(user.sid)
            .execute(&app.pool)
            .await?;
    }
    Ok(method)
}

async fn refresh(pool: &MySqlPool, user: &User) -> Result<()> {
    sqlx::query("UPDATE sessions SET reauth_at=? WHERE id=? AND user_id=? AND revoked_at IS NULL")
        .bind(now())
        .bind(user.sid)
        .bind(user.uid)
        .execute(pool)
        .await?;
    Ok(())
}

async fn login_failure(app: &App, uid: i64, raw_email: &str, method: &str, login_app: &str) {
    let addr = raw_email.trim().to_lowercase();
    let email = if uid > 0 {
        addr
    } else if addr.is_empty() {
        String::new()
    } else {
        crate::common::masked(&addr)
    };
    let mut detail = json!({"method": method});
    if !login_app.is_empty() {
        detail["app"] = json!(login_app);
    }
    if audit_failure(
        &app.pool,
        uid,
        (!email.is_empty()).then_some(email.as_str()),
        "login.fail",
        (uid > 0).then_some(uid),
        detail,
    )
    .await
    .is_err()
    {
        eprintln!("写入登录失败审计失败");
    }
}

async fn record(pool: &MySqlPool, uid: i64, action: &str, detail: Value) {
    if audit(pool, uid, action, None, detail).await.is_err() {
        eprintln!("写入审计失败: {action}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn password_formats() {
        let p = "中文密码测试123";
        let new = hash_password(p).await.ok().unwrap();
        assert!(new.starts_with("$argon2id$"));
        for stored in [new, bcrypt::hash(p, 4).unwrap()] {
            assert_eq!(
                matches_password(p, Some(stored.clone())).await.ok(),
                Some(true)
            );
            assert_eq!(
                matches_password("wrong", Some(stored)).await.ok(),
                Some(false)
            );
        }
        assert!(validate("1234567").is_err());
        assert!(validate(&"字".repeat(25)).is_err());
    }
}
