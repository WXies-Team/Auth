use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use rand::{Rng, rngs::OsRng};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::MySqlPool;
use subtle::ConstantTimeEq;

pub(crate) const ROOT_UID: i64 = 5939716;
pub(crate) const DAY: i64 = 86_400_000;
pub(crate) const ISSUER: &str = "https://auth.horatio.cn";
pub(crate) const APPS: [&str; 4] = [
    "ExpenseDiary",
    "CalorieDiary",
    "Shortener",
    "EPassportForMikey",
];

pub(crate) type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub(crate) struct Error {
    pub status: StatusCode,
    pub reason: &'static str,
    pub message: String,
}

impl Error {
    pub fn new(status: StatusCode, reason: &'static str, message: &str) -> Self {
        Self {
            status,
            reason,
            message: message.to_owned(),
        }
    }
    pub fn bad(msg: &str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "invalid_request", msg)
    }
    pub fn forbidden(msg: &str) -> Self {
        Self::new(StatusCode::FORBIDDEN, "permission", msg)
    }
    pub fn unauthorized() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            "session_expired",
            "登录已失效，请重新登录",
        )
    }
    pub fn missing(msg: &str) -> Self {
        Self::new(StatusCode::NOT_FOUND, "not_found", msg)
    }
    pub fn limited(msg: &str) -> Self {
        Self::new(StatusCode::TOO_MANY_REQUESTS, "rate_limited", msg)
    }
    pub fn unavailable(msg: &str) -> Self {
        Self::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "temporarily_unavailable",
            msg,
        )
    }
}
impl From<sqlx::Error> for Error {
    fn from(err: sqlx::Error) -> Self {
        if matches!(err, sqlx::Error::RowNotFound) {
            return Self::missing("记录不存在");
        }
        if let sqlx::Error::Database(db) = &err {
            if db.is_unique_violation() {
                return Self::new(StatusCode::CONFLICT, "conflict", "记录已存在");
            }
            eprintln!("database operation failed: code={:?}", db.code());
        } else {
            eprintln!(
                "database operation failed: {:?}",
                std::mem::discriminant(&err)
            );
        }
        Self::unavailable("数据库暂时不可用")
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (self.status,Json(json!({"message":self.message,"reason":self.reason,"error":self.reason,"error_description":self.message}))).into_response()
    }
}
pub(crate) fn now() -> i64 {
    chrono::Utc::now().timestamp_millis()
}
pub(crate) fn id() -> i64 {
    OsRng.gen_range(1..=9_007_199_254_740_991_i64)
}
pub(crate) fn token() -> String {
    URL_SAFE_NO_PAD.encode(OsRng.r#gen::<[u8; 32]>())
}
pub(crate) fn hash(raw: &str) -> String {
    hex::encode(Sha256::digest(raw.as_bytes()))
}
pub(crate) fn same(a: &str, b: &str) -> bool {
    bool::from(a.as_bytes().ct_eq(b.as_bytes()))
}

tokio::task_local! {
    static META: (String, String);
}
pub(crate) async fn with_meta<T>(
    meta: (String, String),
    fut: impl std::future::Future<Output = T>,
) -> T {
    META.scope(meta, fut).await
}
fn meta() -> (String, String) {
    META.try_with(Clone::clone).unwrap_or_default()
}
async fn insert_audit(
    pool: &MySqlPool,
    actor: i64,
    email: Option<&str>,
    action: &str,
    result: &str,
    target: Option<i64>,
    detail: Value,
) -> Result<()> {
    let (ip, ua) = meta();
    let email = match email {
        Some(v) => v.to_owned(),
        None => sqlx::query_scalar("SELECT email FROM users WHERE id=?")
            .bind(actor)
            .fetch_optional(pool)
            .await?
            .unwrap_or_default(),
    };
    sqlx::query("INSERT INTO audit_logs(id,ts,actor_uid,actor_email,action,result,target_uid,ip,user_agent,detail) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(id())
        .bind(now())
        .bind(actor)
        .bind(&email)
        .bind(action)
        .bind(result)
        .bind(target)
        .bind(ip)
        .bind(ua)
        .bind(detail.to_string())
        .execute(pool)
        .await?;
    Ok(())
}
pub(crate) async fn audit(
    pool: &MySqlPool,
    actor: i64,
    action: &str,
    target: Option<i64>,
    detail: Value,
) -> Result<()> {
    insert_audit(pool, actor, None, action, "ok", target, detail).await
}
pub(crate) async fn audit_failure(
    pool: &MySqlPool,
    actor: i64,
    email: Option<&str>,
    action: &str,
    target: Option<i64>,
    detail: Value,
) -> Result<()> {
    insert_audit(pool, actor, email, action, "fail", target, detail).await
}
pub(crate) fn masked(addr: &str) -> String {
    addr.split_once('@')
        .map_or(String::new(), |(name, domain)| {
            format!("{}***@{domain}", name.chars().next().unwrap_or('*'))
        })
}
pub(crate) async fn maintain(pool: &MySqlPool) {
    let at = now();
    let day = (chrono::Local::now().date_naive() - chrono::Duration::days(90)).to_string();
    let days = sqlx::query_scalar::<_, String>(
        "SELECT `value` FROM app_config WHERE `key`='audit_retention_days'",
    )
    .fetch_optional(pool)
    .await
    .ok()
    .flatten()
    .and_then(|v| v.trim().parse::<i64>().ok())
    .filter(|d| (7..=365).contains(d))
    .unwrap_or(90);
    let queries: Vec<(&str, Vec<i64>)> = vec![
        (
            "DELETE FROM otp_codes WHERE created_at < ?",
            vec![at - 7 * DAY],
        ),
        ("DELETE FROM audit_logs WHERE ts < ?", vec![at - days * DAY]),
        (
            "DELETE FROM login_states WHERE expires_at < ?",
            vec![at - 300_000],
        ),
        (
            "DELETE FROM webauthn_challenges WHERE expires_at < ?",
            vec![at],
        ),
        ("DELETE FROM oauth_requests WHERE expires_at < ?", vec![at]),
        ("DELETE FROM search_cache WHERE expires_at < ?", vec![at]),
    ];
    for (sql, args) in queries {
        let mut q = sqlx::query(sql);
        for arg in args {
            q = q.bind(arg);
        }
        if q.execute(pool).await.is_err() {
            eprintln!("定期清理失败");
        }
    }
    for table in ["ai_usage", "search_usage"] {
        if sqlx::query(&format!("DELETE FROM {table} WHERE day < ?"))
            .bind(&day)
            .execute(pool)
            .await
            .is_err()
        {
            eprintln!("用量清理失败");
        }
    }
    let dead = "SELECT id FROM sessions WHERE (revoked_at IS NOT NULL AND revoked_at < ?) OR (revoked_at IS NULL AND ((absolute_expires_at > 0 AND absolute_expires_at < ?) OR (absolute_expires_at = 0 AND created_at < ?)))";
    for table in ["oauth_refresh", "oauth_grants", "session_proofs"] {
        if sqlx::query(&format!("DELETE FROM {table} WHERE sid IN ({dead})"))
            .bind(at - 30 * DAY)
            .bind(at - 30 * DAY)
            .bind(at - 120 * DAY)
            .execute(pool)
            .await
            .is_err()
        {
            eprintln!("会话关联数据清理失败");
        }
    }
    if sqlx::query(
        "DELETE FROM sessions WHERE (revoked_at IS NOT NULL AND revoked_at < ?) OR (revoked_at IS NULL AND ((absolute_expires_at > 0 AND absolute_expires_at < ?) OR (absolute_expires_at = 0 AND created_at < ?)))",
    )
    .bind(at - 30 * DAY)
    .bind(at - 30 * DAY)
    .bind(at - 120 * DAY)
    .execute(pool)
    .await
    .is_err()
    {
        eprintln!("过期会话清理失败");
    }
}
pub(crate) fn csp(form_action: &str) -> String {
    format!(
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self' https://static.horatio.cn; connect-src 'self'; form-action 'self' {form_action}; frame-ancestors 'none'; object-src 'none'; base-uri 'self'"
    )
}
