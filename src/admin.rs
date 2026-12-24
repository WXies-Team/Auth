use crate::{App, Error, ROOT_UID, Result, User, audit, hash, id, mail, now, token};
use axum::{
    Json, Router,
    extract::{FromRequestParts, MatchedPath, Path, Query},
    http::{Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{delete, get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::{MySql, MySqlPool, QueryBuilder};
use std::{
    collections::{HashMap, VecDeque},
    sync::{LazyLock, Mutex, OnceLock},
};

mod accounts;
mod config;
mod invites;
mod projects;
mod reports;
mod users;

const PROJECTS: [(&str, &str); 4] = [
    ("CalorieDiary", "热量日记"),
    ("ExpenseDiary", "开支日记"),
    ("EPassportForMikey", "奇奇岛护照"),
    ("Shortener", "屑涵短链"),
];
const DAY: i64 = 86_400_000;
const UNKNOWN: &str = "该用户不存在，请刷新用户列表后重试";
const DENIED: &str = "没有该项目的管理权限，请联系平台管理员开通";
static START: OnceLock<i64> = OnceLock::new();
type Output = Result<Json<Value>>;

pub(crate) fn routes() -> Router<App> {
    START.get_or_init(now);
    Router::new()
        .route("/admin/users", get(users::list))
        .route("/admin/users/{uid}", get(users::detail))
        .route("/admin/users/{uid}/avatar", get(users::avatar))
        .route("/admin/users/{uid}/role", post(accounts::role))
        .route(
            "/admin/users/{uid}/impersonate",
            post(accounts::impersonate),
        )
        .route("/admin/users/{uid}/revoke-sessions", post(accounts::revoke))
        .route("/admin/users/invite", post(invites::create))
        .route("/admin/users/invites", get(invites::list))
        .route("/admin/users/invite/{id}/resend", post(invites::resend))
        .route("/admin/users/invite/{id}/revoke", post(invites::revoke))
        .route("/admin/roles/{uid}/scope", post(accounts::scope))
        .route("/admin/users/{uid}/password", post(accounts::password))
        .route("/admin/users/{uid}/email", post(accounts::change_email))
        .route("/admin/users/{uid}/profile-reset", post(accounts::profile))
        .route(
            "/admin/users/{uid}/ban",
            post(accounts::ban).delete(accounts::ban),
        )
        .route("/admin/users/bulk", post(accounts::bulk))
        .route("/admin/projects", get(projects::list))
        .route(
            "/admin/projects/{app}/candidates",
            get(projects::candidates),
        )
        .route(
            "/admin/projects/{app}/access",
            post(projects::access).delete(projects::access),
        )
        .route("/admin/projects/{app}/restrict", post(projects::restrict))
        .route("/admin/projects/{app}/policy", post(projects::policy))
        .route("/admin/projects/{app}/oauth", post(projects::oauth))
        .route("/admin/sessions", get(reports::sessions))
        .route("/admin/sessions/{id}", delete(reports::kick))
        .route("/admin/audit", get(reports::logs))
        .route("/admin/users/{uid}/mfa-reset", post(accounts::mfa))
        .route("/admin/status", get(config::status))
        .route("/admin/config/test-mail", post(config::test_mail))
        .route("/admin/config", get(config::list))
        .route("/admin/config/{key}", put(config::set))
        .route("/admin/ai-usage", get(reports::usage))
}

struct Admin {
    state: App,
    user: User,
    apps: Vec<String>,
    method: Method,
}

type Windows = HashMap<(i64, String), VecDeque<i64>>;
fn allowed(uid: i64, path: &str) -> bool {
    static WINDOWS: LazyLock<Mutex<Windows>> = LazyLock::new(Default::default);
    let group = match path {
        "/admin/users/{uid}" => "/admin/users",
        "/admin/users/{uid}/role" | "/admin/roles/{uid}/scope" => "roles",
        p if p.starts_with("/admin/users/invite") => "invite",
        "/admin/projects/{app}/candidates" => "/admin/projects",
        p if p.starts_with("/admin/projects/") => "project-write",
        _ => path,
    };
    let t = now();
    let mut windows = WINDOWS.lock().unwrap_or_else(|e| e.into_inner());
    windows.retain(|_, q| q.back().is_some_and(|last| *last > t - 60000));
    let q = windows.entry((uid, group.into())).or_default();
    while q.front().is_some_and(|v| *v <= t - 60000) {
        q.pop_front();
    }
    if q.len() >= if path.ends_with("/avatar") { 300 } else { 60 } {
        return false;
    }
    q.push_back(t);
    true
}

impl FromRequestParts<App> for Admin {
    type Rejection = Response;
    async fn from_request_parts(
        parts: &mut Parts,
        state: &App,
    ) -> std::result::Result<Self, Response> {
        let user = User::from_request_parts(parts, state)
            .await
            .map_err(IntoResponse::into_response)?;
        if user.app != "web"
            || user.impersonator_uid != 0
            || !parts.headers.contains_key(header::COOKIE)
            || parts.headers.contains_key(header::AUTHORIZATION)
        {
            return Err(Error::unauthorized().into_response());
        }
        if !matches!(user.role.as_str(), "admin" | "super") {
            return Err(
                Error::forbidden("当前账号没有管理后台权限，请联系平台管理员开通").into_response()
            );
        }
        if !user.mfa {
            return Err((StatusCode::FORBIDDEN,Json(json!({"message":"管理后台要求先绑定两步验证或 Passkey，请到「两步验证」页绑定后再试","reason":"mfa_required"}))).into_response());
        }
        if !user.verified_mfa {
            return Err(Error::new(
                StatusCode::UNAUTHORIZED,
                "reauth_required",
                "请使用两步验证或 Passkey 重新验证身份",
            )
            .into_response());
        }
        user.strong().map_err(IntoResponse::into_response)?;
        let path = parts
            .extensions
            .get::<MatchedPath>()
            .map_or("", MatchedPath::as_str);
        if !allowed(user.uid, path) {
            return Err((
                StatusCode::TOO_MANY_REQUESTS,
                [(header::RETRY_AFTER, "60")],
                Json(json!({"message":"操作过于频繁，请稍后再试"})),
            )
                .into_response());
        }
        let apps = if user.role == "super" {
            vec![]
        } else {
            scopes(&state.pool, user.uid)
                .await
                .map_err(IntoResponse::into_response)?
        };
        Ok(Self {
            state: state.clone(),
            user,
            apps,
            method: parts.method.clone(),
        })
    }
}

async fn scopes(pool: &MySqlPool, uid: i64) -> Result<Vec<String>> {
    Ok(
        sqlx::query_scalar("SELECT app FROM admin_scopes WHERE uid=? ORDER BY app")
            .bind(uid)
            .fetch_all(pool)
            .await?,
    )
}

impl Admin {
    fn pool(&self) -> &MySqlPool {
        &self.state.pool
    }
    fn platform(&self) -> bool {
        self.user.role == "super"
    }
    fn require_super(&self) -> Result<()> {
        if self.platform() {
            Ok(())
        } else {
            Err(Error::forbidden(
                "此功能仅平台管理员可用，请联系平台管理员操作",
            ))
        }
    }
    fn can(&self, app: &str) -> bool {
        self.platform() || self.apps.iter().any(|a| a == app)
    }
    fn project(&self, app: &str) -> Result<()> {
        if !PROJECTS.iter().any(|p| p.0 == app) {
            return Err(Error::bad("未知项目，请重新选择后重试"));
        }
        if !self.can(app) {
            return Err(Error::forbidden(DENIED));
        }
        Ok(())
    }
    // 空清单只表示平台管理员的全量视图，零授权管理员必须在拼 SQL 前拒绝。
    fn effective(&self, want: &str) -> Result<Vec<String>> {
        if !self.platform() && self.apps.is_empty() {
            return Err(Error::forbidden(
                "尚未授予任何项目的管理权限，请联系平台管理员开通",
            ));
        }
        if want.is_empty() {
            return Ok(self.apps.clone());
        }
        if !self.can(want) || !PROJECTS.iter().any(|p| p.0 == want) {
            return Err(Error::forbidden(DENIED));
        }
        Ok(vec![want.into()])
    }
    async fn visible(&self, uid: i64, active: bool) -> Result<bool> {
        if self.platform() {
            return Ok(true);
        }
        if self.apps.is_empty() {
            return Ok(false);
        }
        let mut q = QueryBuilder::new("SELECT COUNT(*) FROM sessions s WHERE user_id=");
        q.push_bind(uid);
        if active {
            q.push(" AND ");
            crate::session::active(&mut q);
        }
        filter_apps(&mut q, "app", &self.apps);
        Ok(q.build_query_scalar::<i64>().fetch_one(self.pool()).await? > 0)
    }
    async fn target(&self, uid: i64, scoped: bool) -> Result<String> {
        if uid == ROOT_UID && self.user.uid != ROOT_UID {
            return Err(Error::forbidden("只有根管理员可以操作该账号"));
        }
        if scoped && !self.visible(uid, true).await? {
            return Err(Error::forbidden("当前账号没有该用户的管理权限"));
        }
        sqlx::query_scalar("SELECT email FROM users WHERE id=?")
            .bind(uid)
            .fetch_optional(self.pool())
            .await?
            .ok_or_else(|| Error::missing(UNKNOWN))
    }
    async fn record<T>(
        &self,
        action: &str,
        target: Option<i64>,
        detail: Value,
        out: Result<T>,
    ) -> Result<T> {
        if out.is_ok() {
            audit(self.pool(), self.user.uid, action, target, detail).await?;
        } else {
            self.failure(action, target, detail).await?;
        }
        out
    }
    async fn failure(&self, action: &str, target: Option<i64>, detail: Value) -> Result<()> {
        crate::audit_failure(
            self.pool(),
            self.user.uid,
            Some(&self.user.email),
            action,
            target,
            detail,
        )
        .await
    }
    async fn finish(&self, body: Value) -> Output {
        if !self.method.is_safe() {
            sqlx::query("UPDATE sessions SET reauth_at=? WHERE id=? AND user_id=? AND revoked_at IS NULL AND reauth_at IS NOT NULL")
                .bind(now())
                .bind(self.user.sid)
                .bind(self.user.uid)
                .execute(self.pool())
                .await?;
        }
        Ok(Json(body))
    }
    async fn ok(&self) -> Output {
        self.finish(json!({"ok":true})).await
    }
}

fn filter_apps(q: &mut QueryBuilder<MySql>, column: &'static str, apps: &[String]) {
    if apps.is_empty() {
        return;
    }
    q.push(" AND ").push(column).push(" IN (");
    let mut args = q.separated(",");
    for app in apps {
        args.push_bind(app.clone());
    }
    q.push(")");
}

#[derive(Deserialize, Default)]
#[serde(transparent)]
struct Params(HashMap<String, String>);
impl Params {
    fn get(&self, k: &str) -> &str {
        self.0.get(k).map_or("", String::as_str)
    }
    fn num(&self, k: &str) -> i64 {
        self.get(k).parse::<i64>().unwrap_or_default().max(0)
    }
    fn page(&self, default: i64, max: i64) -> (i64, i64) {
        let limit = self.num("limit");
        let offset = self.num("offset");
        (
            if limit == 0 { default } else { limit.min(max) },
            if offset > 100000 { 0 } else { offset },
        )
    }
}
fn email(raw: &str) -> Result<String> {
    let addr = raw.trim().to_lowercase();
    if addr.len() > 254
        || addr.chars().any(|c| c.is_whitespace() || c.is_control())
        || !addr.split_once('@').is_some_and(|(name, host)| {
            !name.is_empty()
                && !host.contains('@')
                && host
                    .rsplit_once('.')
                    .is_some_and(|(a, b)| !a.is_empty() && !b.is_empty())
        })
    {
        return Err(Error::bad("邮箱格式不正确，例如 123@example.com"));
    }
    Ok(addr)
}
fn masked(addr: &str) -> String {
    addr.split_once('@')
        .map_or(String::new(), |(name, domain)| {
            format!("{}***@{domain}", name.chars().next().unwrap_or('*'))
        })
}
fn message(subject: &str, text: &str) -> mail::Message {
    let escaped = text
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    mail::Message {
        subject: format!("【Auth】{subject}"),
        text: text.into(),
        html: format!("<p>{escaped}</p>"),
    }
}
async fn notify(pool: &MySqlPool, to: &str, subject: &str, text: &str) {
    if mail::send(pool, to, message(subject, text)).await.is_err() {
        eprintln!("后台通知邮件投递失败：{subject}");
    }
}
