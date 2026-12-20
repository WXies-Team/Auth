use crate::{App, common::*};
use axum::{
    Json, Router,
    extract::{FromRequestParts, State},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use sqlx::MySqlPool;

const WEB: &str = "__Host-auth_web_v2";
const CSRF: &str = "__Host-auth_web_csrf";
const IMP: &str = "__Host-auth_imp_v2";

// Dashboard queries must not count old Go sessions as active after cutover.
// The caller aliases sessions as s and binds the current time in milliseconds.
pub(crate) fn active(q: &mut sqlx::QueryBuilder<sqlx::MySql>) {
    let at = now();
    q.push("s.revoked_at IS NULL AND s.absolute_expires_at>").push_bind(at)
        .push(" AND ((s.app='web' AND s.last_seen_at>").push_bind(at-7*DAY)
        .push(" AND EXISTS(SELECT 1 FROM session_proofs proof WHERE proof.sid=s.id)) OR (s.app<>'web' AND s.last_seen_at>")
        .push_bind(at-30*DAY).push(" AND EXISTS(SELECT 1 FROM oauth_grants grant_row WHERE grant_row.sid=s.id)))");
}

#[derive(Clone, sqlx::FromRow)]
pub(crate) struct User {
    pub uid: i64,
    pub sid: i64,
    pub email: String,
    pub role: String,
    pub reauth_at: i64,
    pub impersonator_uid: i64,
    pub app: String,
    pub mfa: bool,
    pub verified_mfa: bool,
    pub must_change: bool,
    pub passkeys: i64,
    pub totp: bool,
    pub password: bool,
    #[sqlx(default)]
    pub scope: String,
    csrf: Option<String>,
    previous: bool,
    prev_valid_until: i64,
}

impl User {
    pub fn strong(&self) -> Result<()> {
        if self.impersonator_uid != 0 || self.app != "web" {
            return Err(Error::forbidden("需要本人操作"));
        }
        if self.reauth_at < now() - 7_200_000 {
            return Err(Error::new(
                StatusCode::UNAUTHORIZED,
                "reauth_required",
                "需要重新验证身份",
            ));
        }
        Ok(())
    }
}

pub(crate) fn cookie<'a>(headers: &'a HeaderMap, key: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|raw| raw.split(';'))
        .filter_map(|c| c.trim().split_once('='))
        .find_map(|(k, v)| (k == key && !v.is_empty()).then_some(v))
}
fn set_cookie(h: &mut HeaderMap, k: &str, v: &str, ttl: i64) {
    let flags = if k == CSRF { "" } else { "; HttpOnly" };
    let text = format!("{k}={v}; Path=/; Max-Age={ttl}; Secure; SameSite=Lax{flags}");
    h.append(
        header::SET_COOKIE,
        text.parse().expect("server-generated cookie"),
    );
}
fn web_cookies(raw: &str, csrf: &str) -> HeaderMap {
    let mut out = HeaderMap::new();
    set_cookie(&mut out, WEB, raw, 90 * 86400);
    set_cookie(&mut out, CSRF, csrf, 90 * 86400);
    out
}

pub(crate) fn client_info(h: &HeaderMap) -> (String, String) {
    let ip = h
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<std::net::IpAddr>().ok())
        .map(|ip| ip.to_string())
        .unwrap_or_default();
    let ua = h
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .chars()
        .take(512)
        .collect();
    (ip, ua)
}
pub(crate) async fn banned(pool: &MySqlPool, uid: i64, app: &str) -> Result<()> {
    let count:i64=sqlx::query_scalar("SELECT COUNT(*) FROM user_bans WHERE uid=? AND app IN ('*',?) AND (until_ms=0 OR until_ms>?)")
        .bind(uid).bind(app).bind(now()).fetch_one(pool).await?;
    if count > 0 {
        return Err(Error::forbidden("账号已被限制访问"));
    }
    Ok(())
}

pub(crate) async fn lookup(pool: &MySqlPool, raw: &str, imp: bool) -> Result<User> {
    let key = hash(raw);
    let mut user=sqlx::query_as::<_,User>(r#"SELECT s.user_id uid,s.id sid,u.email,
      CASE WHEN u.role='super' THEN 'super' WHEN u.role='admin' AND EXISTS(SELECT 1 FROM admin_scopes WHERE uid=u.id) THEN 'admin' ELSE 'user' END role,
      COALESCE(s.reauth_at,0) reauth_at,s.impersonator_uid,s.app,0 mfa,p.verified_mfa,
      u.password_must_change must_change, (SELECT COUNT(*) FROM passkeys WHERE user_id=u.id) passkeys,
      EXISTS(SELECT 1 FROM totp_factors WHERE user_id=u.id AND enabled=1) totp,
      u.password_hash IS NOT NULL AND u.password_hash<>'' AS password,
      IF(s.web_token_hash=?,s.web_csrf_hash,s.prev_csrf_hash) csrf,s.web_token_hash<>? previous,s.prev_valid_until
      FROM sessions s JOIN users u ON u.id=s.user_id JOIN session_proofs p ON p.sid=s.id
      WHERE s.app='web' AND (s.web_token_hash=? OR s.prev_token_hash=?) AND s.revoked_at IS NULL
      AND s.absolute_expires_at>? AND s.last_seen_at>? AND (s.impersonator_uid>0)=?
      AND (p.parent_sid IS NULL OR EXISTS(SELECT 1 FROM sessions parent JOIN users a ON a.id=parent.user_id
        WHERE parent.id=p.parent_sid AND parent.user_id=s.impersonator_uid AND parent.revoked_at IS NULL
        AND parent.absolute_expires_at>? AND a.role='super'))"#)
      .bind(&key).bind(&key).bind(&key).bind(&key).bind(now()).bind(now()-7*DAY).bind(imp).bind(now())
      .fetch_optional(pool).await?.ok_or_else(Error::unauthorized)?;
    if user.previous && user.prev_valid_until < now() {
        revoke(pool, user.sid).await?;
        return Err(Error::unauthorized());
    }
    banned(pool, user.uid, "web").await?;
    user.mfa = user.totp || user.passkeys > 0;
    sqlx::query("UPDATE sessions SET last_seen_at=? WHERE id=? AND last_seen_at<?")
        .bind(now())
        .bind(user.sid)
        .bind(now() - 60000)
        .execute(pool)
        .await?;
    Ok(user)
}

impl FromRequestParts<App> for User {
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self> {
        let h = &parts.headers;
        let path = parts.uri.path();
        // Bearer 必须由客户端显式带 Authorization 头，跨站表单/脚本无法借 cookie 携带，
        // 因此这些接口的 Bearer 调用直接鉴权、不走下方 cookie CSRF；cookie 会话仍强制校验。
        if (path == "/api/profile" || path == "/api/sessions" || path.starts_with("/api/sessions/"))
            && h.contains_key(header::AUTHORIZATION)
        {
            return crate::oauth::profile_user(app, h).await;
        }
        let imp = cookie(h, IMP);
        let raw = imp
            .or_else(|| cookie(h, WEB))
            .ok_or_else(Error::unauthorized)?;
        let user = lookup(&app.pool, raw, imp.is_some()).await?;
        if user.must_change
            && !matches!(
                path,
                "/web/session" | "/web/logout" | "/auth/change-password" | "/web/reauth"
            )
        {
            return Err(Error::forbidden("请先修改密码"));
        }
        if imp.is_some()
            && (path.starts_with("/admin/")
                || path.starts_with("/oauth/")
                || path == "/api/account/export")
        {
            return Err(Error::forbidden("模拟会话只允许查看个人设置"));
        }
        if !parts.method.is_safe() {
            if imp.is_some()
                && !matches!(
                    path,
                    "/api/impersonation/stop" | "/web/logout" | "/web/session"
                )
            {
                return Err(Error::forbidden("模拟会话只读"));
            }
            if path != "/oauth/authorize/confirm" {
                let provided = h
                    .get("x-csrf-token")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                if provided.is_empty()
                    || !same(&hash(provided), user.csrf.as_deref().unwrap_or_default())
                {
                    return Err(Error::forbidden("请求验证失败，请刷新页面"));
                }
            }
        }
        Ok(user)
    }
}

pub(crate) fn bearer_identity(
    uid: i64,
    sid: i64,
    email: String,
    app: String,
    scope: String,
) -> User {
    User {
        uid,
        sid,
        email,
        app,
        role: "user".into(),
        reauth_at: 0,
        impersonator_uid: 0,
        mfa: false,
        verified_mfa: false,
        must_change: false,
        passkeys: 0,
        totp: false,
        password: false,
        scope,
        csrf: None,
        previous: false,
        prev_valid_until: 0,
    }
}

async fn create(
    app: &App,
    uid: i64,
    headers: &HeaderMap,
    verified: bool,
    parent: Option<&User>,
    passkey: Option<i64>,
) -> Result<HeaderMap> {
    banned(&app.pool, uid, "web").await?;
    let (ip, ua) = client_info(headers);
    let (sid, raw, csrf, at) = (id(), token(), token(), now());
    let mut tx = app.pool.begin().await?;
    let life = if parent.is_some() { 900000 } else { 90 * DAY };
    sqlx::query("INSERT INTO sessions(id,user_id,app,device,ip,user_agent,created_at,last_seen_at,absolute_expires_at,family_id,web_token_hash,web_csrf_hash,reauth_at,impersonator_uid) VALUES(?,?,'web',?,?,?,?,?,?,?,?,?,?,?)")
        .bind(sid).bind(uid).bind(ua.chars().take(128).collect::<String>()).bind(&ip).bind(&ua)
        .bind(at).bind(at).bind(at+life).bind(sid).bind(hash(&raw))
        .bind(parent.and_then(|u|u.csrf.clone()).unwrap_or_else(||hash(&csrf)))
        .bind(if parent.is_some(){0}else{at}).bind(parent.map_or(0,|u|u.uid)).execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO session_proofs(sid,verified_mfa,parent_sid,passkey_id) VALUES(?,?,?,?)",
    )
    .bind(sid)
    .bind(verified)
    .bind(parent.map(|u| u.sid))
    .bind(passkey)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    if parent.is_some() {
        let mut h = HeaderMap::new();
        set_cookie(&mut h, IMP, &raw, 900);
        Ok(h)
    } else {
        let pool = app.pool.clone();
        let ua_copy = ua.clone();
        let ip_copy = ip.clone();
        tokio::spawn(async move {
            if crate::mail::notify_login(&pool, uid, sid, "", &ua_copy, &ip_copy)
                .await
                .is_err()
            {
                eprintln!("login notification failed")
            }
        });
        let mut h = web_cookies(&raw, &csrf);
        set_cookie(&mut h, IMP, "", 0);
        Ok(h)
    }
}

pub(crate) async fn login(
    app: &App,
    uid: i64,
    h: &HeaderMap,
    verified: bool,
    passkey: Option<i64>,
) -> Result<Response> {
    let (email, must): (String, bool) =
        sqlx::query_as("SELECT email,password_must_change FROM users WHERE id=?")
            .bind(uid)
            .fetch_one(&app.pool)
            .await?;
    banned(&app.pool, uid, "web").await?;
    let cancelled = crate::account::on_login(app, uid).await?;
    let headers = create(app, uid, h, verified, None, passkey).await?;
    audit(
        &app.pool,
        uid,
        "login.success",
        Some(uid),
        json!({"mfa":verified}),
    )
    .await?;
    Ok((
        headers,
        Json(json!({"email":email,"mustChangePassword":must,"deletePendingCancelled":cancelled})),
    )
        .into_response())
}

pub(crate) async fn impersonate(app: &App, actor: &User, target: i64) -> Result<HeaderMap> {
    actor.strong()?;
    let (role, pending): (String, i64) =
        sqlx::query_as("SELECT role,pending_delete_at FROM users WHERE id=?")
            .bind(target)
            .fetch_optional(&app.pool)
            .await?
            .ok_or_else(|| Error::missing("该用户不存在，请刷新后重试"))?;
    if actor.role != "super"
        || !actor.mfa
        || role == "super"
        || target == ROOT_UID
        || target == actor.uid
    {
        return Err(Error::forbidden("不能模拟此账号"));
    }
    if pending != 0 {
        return Err(Error::bad("该账号正在注销宽限期，不能模拟"));
    }
    create(app, target, &HeaderMap::new(), false, Some(actor), None).await
}
async fn revoke(pool: &MySqlPool, sid: i64) -> Result<()> {
    sqlx::query("UPDATE sessions SET revoked_at=? WHERE id=? AND revoked_at IS NULL")
        .bind(now())
        .bind(sid)
        .execute(pool)
        .await?;
    Ok(())
}
async fn session(State(app): State<App>, user: User, h: HeaderMap) -> Result<Json<Value>> {
    let actor: Option<String> = if user.impersonator_uid > 0 {
        sqlx::query_scalar("SELECT email FROM users WHERE id=?")
            .bind(user.impersonator_uid)
            .fetch_optional(&app.pool)
            .await?
    } else {
        None
    };
    Ok(Json(
        json!({"uid":user.uid,"email":user.email,"role":user.role,"csrfToken":cookie(&h,CSRF),
        "isRoot":user.uid==ROOT_UID,"totpEnabled":user.totp,"passwordSet":user.password,"passkeyCount":user.passkeys,
        "mustChangePassword":user.must_change,"impersonatorUid":user.impersonator_uid,"impersonatorEmail":actor}),
    ))
}
async fn logout(State(app): State<App>, user: User) -> Result<HeaderMap> {
    revoke(&app.pool, user.sid).await?;
    let mut h = HeaderMap::new();
    if user.impersonator_uid > 0 {
        set_cookie(&mut h, IMP, "", 0);
        audit(
            &app.pool,
            user.impersonator_uid,
            "impersonation_stop",
            Some(user.uid),
            json!({}),
        )
        .await?;
    } else {
        h = web_cookies("", "");
        h.remove(header::SET_COOKIE);
        for name in [WEB, CSRF, IMP] {
            set_cookie(&mut h, name, "", 0)
        }
        h.insert("clear-site-data", "\"cache\", \"storage\"".parse().unwrap());
        audit(&app.pool, user.uid, "logout", Some(user.uid), json!({})).await?;
    }
    Ok(h)
}
async fn stop(state: State<App>, user: User) -> Result<HeaderMap> {
    if user.impersonator_uid == 0 {
        return Err(Error::bad("当前没有模拟会话"));
    }
    logout(state, user).await
}
async fn rotate(State(app): State<App>, user: User, h: HeaderMap) -> Result<HeaderMap> {
    if user.previous {
        return Ok(HeaderMap::new());
    }
    let (raw, csrf) = (token(), token());
    let result=sqlx::query("UPDATE sessions SET prev_token_hash=web_token_hash,prev_csrf_hash=web_csrf_hash,prev_valid_until=?,rotated_at=?,web_token_hash=?,web_csrf_hash=?,last_seen_at=? WHERE id=? AND web_token_hash=? AND revoked_at IS NULL AND rotated_at<?")
        .bind(now()+30000).bind(now()).bind(hash(&raw)).bind(hash(&csrf)).bind(now()).bind(user.sid)
        .bind(hash(cookie(&h,WEB).unwrap_or_default())).bind(now()-30000).execute(&app.pool).await?;
    if result.rows_affected() == 0 {
        return Ok(HeaderMap::new());
    }
    Ok(web_cookies(&raw, &csrf))
}
pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/web/session", get(session).post(session))
        .route("/web/session/refresh", post(rotate))
        .route("/web/logout", post(logout))
        .route("/api/impersonation/stop", post(stop))
}
