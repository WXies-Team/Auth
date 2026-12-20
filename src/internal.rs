//! Mounted only on the loopback listener. The outer router checks X-Internal-Token
//! before body extraction for all routes except the read-only avatar endpoint.
mod ai;
mod search;
mod users;

pub(crate) use users::render as render_avatar;

pub(crate) async fn guard(
    State(app): State<App>,
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<Response> {
    let avatar = req.method() == "GET" && req.uri().path().starts_with("/internal/avatar/");
    let supplied = req
        .headers()
        .get("x-internal-token")
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    if !avatar && !crate::same(supplied, &app.hook_token) {
        return Err(Error::forbidden("内部请求被拒绝"));
    }
    Ok(next.run(req).await)
}

use crate::{App, Error, Result, now};
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sqlx::MySqlPool;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::time::timeout;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route("/internal/config", post(config))
        .route("/internal/ai/check", post(ai::check))
        .route("/internal/ai/consume", post(ai::consume))
        .route("/internal/ai/release", post(ai::release))
        .route("/internal/search", post(search::search))
        .route("/internal/avatar/{uid}", get(users::avatar))
        .route("/internal/users/ensure", post(users::ensure))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(Extension(Arc::new(Services::default())))
}

#[derive(Default)]
struct Services {
    config: ConfigCache,
    ai_config: ConfigCache,
    search_config: ConfigCache,
    rates: Mutex<Rates>,
    ai_slots: Slots,
    search: search::Search,
}

const BUSY: &str = "服务暂时不可用，请稍后重试";
const BAD_CALLER: &str = "参数不正确，请检查 app 与 uid 字段后重试";
const FREQUENT: &str = "操作过于频繁，请稍后再试";
const QUERY: Duration = Duration::from_secs(5);
const TRANSACTION: Duration = Duration::from_secs(30);

fn decode<T: DeserializeOwned>(body: &[u8]) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| Error::bad("请求格式不正确，请检查后重试"))
}

fn diary(app: &str) -> bool {
    matches!(app, "CalorieDiary" | "ExpenseDiary")
}

fn valid(app: &str, uid: i64) -> bool {
    diary(app) && (1_000_000..=9_999_999).contains(&uid)
}

fn deny(seconds: &'static str, message: &str) -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        [
            (header::RETRY_AFTER, seconds),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        Json(json!({"message": message})),
    )
        .into_response()
}

type Config = HashMap<String, String>;

#[derive(Default)]
struct ConfigCache(tokio::sync::Mutex<Option<(Instant, Arc<Config>)>>);

impl ConfigCache {
    async fn load(&self, pool: &MySqlPool, sql: &'static str) -> Result<Arc<Config>> {
        timeout(QUERY, async {
            let mut cache = self.0.lock().await;
            if let Some((at, values)) = cache.as_ref()
                && at.elapsed() < Duration::from_secs(10)
            {
                return Ok(values.clone());
            }
            let rows = sqlx::query_as::<_, (String, String)>(sql)
                .fetch_all(pool)
                .await
                .map_err(|_| Error::unavailable(BUSY))?;
            let values = Arc::new(
                rows.into_iter()
                    .filter(|(_, v)| !v.trim().is_empty())
                    .map(|(k, v)| (k, v.trim().to_owned()))
                    .collect::<Config>(),
            );
            *cache = Some((Instant::now(), values.clone()));
            Ok(values)
        })
        .await
        .map_err(|_| Error::unavailable(BUSY))?
    }
}

fn number(cfg: &Config, key: &str, default: i64) -> i64 {
    cfg.get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

fn public_config(cfg: &Config) -> Value {
    let mut out = json!({});
    for (key, field) in [
        ("llm_api_key", "llmApiKey"),
        ("llm_base_url", "llmBaseUrl"),
        ("llm_model", "llmModel"),
        ("push_admin_token", "pushAdminToken"),
    ] {
        if let Some(value) = cfg.get(key) {
            out[field] = json!(value);
        }
    }
    out
}

async fn config(
    State(app): State<App>,
    Extension(s): Extension<Arc<Services>>,
    body: Bytes,
) -> Result<Response> {
    #[derive(Deserialize)]
    struct Request {
        app: String,
    }
    let req: Request = decode(&body)?;
    if !diary(&req.app) {
        return Err(Error::bad("参数不正确，请检查 app 字段后重试"));
    }
    let cfg = s.config.load(&app.pool,
        "SELECT `key`,`value` FROM app_config WHERE `key` IN ('llm_api_key','llm_base_url','llm_model','push_admin_token')").await?;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(public_config(&cfg)),
    )
        .into_response())
}

#[derive(Hash, PartialEq, Eq)]
enum Bucket {
    Avatar,
    App(String),
    Ai(i64),
    Search(i64),
}

#[derive(Default)]
struct Rates {
    hits: HashMap<Bucket, Vec<Instant>>,
    swept: Option<Instant>,
}

impl Services {
    fn allow(&self, key: Bucket, limit: i64) -> bool {
        self.rates.lock().unwrap().allow(key, limit, Instant::now())
    }
}

impl Rates {
    fn allow(&mut self, key: Bucket, limit: i64, at: Instant) -> bool {
        let live = |t: &Instant| at.duration_since(*t) < Duration::from_secs(60);
        if self.swept.as_ref().is_none_or(|t| !live(t)) {
            self.hits.retain(|_, hits| hits.last().is_some_and(live));
            self.swept = Some(at);
        }
        let hits = self.hits.entry(key).or_default();
        hits.retain(live);
        if hits.len() as i64 >= limit {
            return false;
        }
        hits.push(at);
        true
    }
}

#[derive(Default)]
struct Slots(Mutex<HashMap<i64, Vec<Instant>>>);

impl Slots {
    fn acquire(&self, uid: i64, per_user: i64, global: i64) -> Option<Slot<'_>> {
        let mut slots = self.0.lock().unwrap();
        let at = Instant::now();
        slots.retain(|_, held| {
            held.retain(|t| at.duration_since(*t) < Duration::from_secs(600));
            !held.is_empty()
        });
        if slots.get(&uid).map_or(0, Vec::len) as i64 >= per_user
            || (global > 0 && slots.values().map(|v| v.len() as i64).sum::<i64>() >= global)
        {
            return None;
        }
        slots.entry(uid).or_default().push(at);
        Some(Slot {
            slots: self,
            uid,
            at,
            retained: false,
        })
    }

    fn release(&self, uid: i64, acquired: Option<Instant>) {
        let mut slots = self.0.lock().unwrap();
        if let Some(held) = slots.get_mut(&uid) {
            if let Some(i) = held.iter().rposition(|t| acquired.is_none_or(|a| *t == a)) {
                held.remove(i);
            }
            if held.is_empty() {
                slots.remove(&uid);
            }
        }
    }
}

// A cancelled check must also return its slot. Only a successful AI check
// transfers ownership to the caller until /release or the ten-minute expiry.
struct Slot<'a> {
    slots: &'a Slots,
    uid: i64,
    at: Instant,
    retained: bool,
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if !self.retained {
            self.slots.release(self.uid, Some(self.at));
        }
    }
}

fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_is_an_explicit_projection() {
        let cfg = Config::from([
            ("llm_model".into(), "m".into()),
            ("unrelated".into(), "other".into()),
        ]);
        assert_eq!(public_config(&cfg), json!({"llmModel":"m"}));
        assert!(!diary("Shortener"));
        assert!(!valid("CalorieDiary", 999_999));
        assert!(valid("ExpenseDiary", 9_999_999));
    }

    #[test]
    fn independent_windows_and_slot_ownership() {
        let mut rate = Rates::default();
        let at = Instant::now();
        assert!(rate.allow(Bucket::Ai(1), 1, at));
        assert!(!rate.allow(Bucket::Ai(1), 1, at));
        assert!(rate.allow(Bucket::Search(1), 1, at));
        assert!(rate.allow(Bucket::Ai(1), 1, at + Duration::from_secs(60)));
        let slots = Slots::default();
        let guard = slots.acquire(1, 1, 1).unwrap();
        assert!(slots.acquire(1, 1, 0).is_none());
        assert!(slots.acquire(2, 1, 1).is_none());
        drop(guard);
        slots.acquire(2, 1, 1).unwrap().retained = true;
        assert!(slots.acquire(1, 1, 1).is_none());
        slots.release(2, None);
        slots.release(2, None);
        assert!(slots.acquire(1, 1, 1).is_some());
    }
}
