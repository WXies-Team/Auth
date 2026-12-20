mod account;
mod admin;
mod common;
mod geoip;
mod internal;
mod login;
pub mod mail;
mod native;
mod oauth;
mod passkey;
mod session;
use common::*;
use session::User;

use std::{sync::Arc, time::Duration};

use axum::{
    Json, Router,
    extract::{Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Redirect, Response},
    routing::get,
};
use serde::Serialize;
use sqlx::MySqlPool;
use tokio::{
    sync::Mutex,
    time::{Instant, timeout},
};

#[derive(Clone)]
struct App {
    pool: MySqlPool,
    keys: Arc<oauth::Keys>,
    hook_token: String,
    factors: login::Factors,
    http: reqwest::Client,
    ui: std::path::PathBuf,
    registration: Arc<Mutex<Option<(Instant, bool)>>>,
}

pub fn routers(
    pool: MySqlPool,
    pem: &str,
    hook_token: String,
    ui: std::path::PathBuf,
    jwt: &str,
    totp: &str,
) -> std::io::Result<(Router, Router)> {
    use tower_http::services::{ServeDir, ServeFile};
    if hook_token.len() < 32 {
        return Err(std::io::Error::other("INTERNAL_HOOK_TOKEN 至少 32 字节"));
    }
    let http = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(std::io::Error::other)?;
    let state = App {
        pool,
        http,
        keys: Arc::new(oauth::Keys::load(pem)?),
        hook_token,
        factors: login::Factors::new(jwt, totp)?,
        ui: ui.clone(),
        registration: Arc::default(),
    };
    let internal = internal::routes()
        .merge(oauth::internal())
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            internal::guard,
        ))
        .layer(middleware::from_fn(request_context))
        .with_state(state.clone());
    let worker = state.clone();
    tokio::spawn(async move {
        loop {
            if let Err(e) = account::sweep(&worker).await {
                eprintln!("注销清理失败 status={}", e.status)
            }
            common::maintain(&worker.pool).await;
            if worker.pool.is_closed() {
                break;
            }
            tokio::select! {
                _=worker.pool.close_event()=>break,
                _=tokio::time::sleep(Duration::from_secs(3600))=>{}
            }
        }
    });
    let dist = ui.join("dist");
    let public = Router::new()
        .merge(native::routes()?)
        .route("/", get(|| async { Redirect::to("/web/login") }))
        .route("/livez", get(|| async { StatusCode::NO_CONTENT }))
        .route("/readyz", get(ready))
        .route(
            "/internal/{*path}",
            axum::routing::any(|| async { StatusCode::NOT_FOUND }),
        )
        .route("/web/register/config", get(registration))
        .route("/web/register", get(spa))
        .route("/web/setup-password", get(spa))
        .route("/web/invite", get(spa))
        .merge(session::routes())
        .merge(oauth::routes())
        .merge(mail::routes())
        .merge(login::routes())
        .merge(account::routes())
        .merge(admin::routes())
        .merge(passkey::routes())
        .nest_service("/brand", ServeDir::new(ui.join("static/brand")))
        .nest_service(
            "/web",
            ServeDir::new(&dist).fallback(ServeFile::new(dist.join("index.html"))),
        )
        .fallback_service(ServeDir::new(dist))
        .layer(middleware::from_fn(request_context))
        .with_state(state);
    Ok((public, internal))
}

async fn request_context(req: Request, next: Next) -> Response {
    let meta = session::client_info(req.headers());
    let https = req
        .headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("https"));
    let path = req.uri().path().to_owned();
    let mut response = common::with_meta(meta, next.run(req)).await;
    let h = response.headers_mut();
    h.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    h.insert("x-frame-options", HeaderValue::from_static("DENY"));
    h.insert(
        "referrer-policy",
        HeaderValue::from_static("strict-origin-when-cross-origin"),
    );
    h.insert(
        "permissions-policy",
        HeaderValue::from_static("camera=(), microphone=(), geolocation=()"),
    );
    if https {
        h.insert(
            "strict-transport-security",
            HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
    if !h.contains_key(header::CONTENT_SECURITY_POLICY) {
        h.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_str(&common::csp("")).expect("static CSP"),
        );
    }
    let cache = if path.starts_with("/assets/")
        || path.starts_with("/icons/")
        || path.starts_with("/brand/")
    {
        "public, max-age=31536000, immutable"
    } else if path == "/sw.js" {
        "no-cache"
    } else if matches!(
        path.as_str(),
        "/theme.js"
            | "/favicon.ico"
            | "/apple-touch-icon.png"
            | "/manifest.webmanifest"
            | "/offline.html"
    ) {
        "public, max-age=604800"
    } else {
        "no-store"
    };
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(cache));
    response
}
async fn spa(State(app): State<App>) -> Result<axum::response::Html<String>> {
    Ok(axum::response::Html(
        tokio::fs::read_to_string(app.ui.join("dist/index.html"))
            .await
            .map_err(|_| Error::unavailable("页面加载失败"))?,
    ))
}
async fn ready(State(app): State<App>) -> StatusCode {
    match timeout(
        Duration::from_secs(2),
        sqlx::query("SELECT u.id,s.id,p.passkey_id,r.tx_hash,g.sid,t.token_hash
            FROM users u,sessions s,session_proofs p,oauth_requests r,oauth_grants g,oauth_refresh t LIMIT 0").execute(&app.pool),
    )
    .await
    {
        Ok(Ok(_)) => StatusCode::NO_CONTENT,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    }
}

#[derive(Serialize)]
struct Registration {
    enabled: bool,
}

fn enabled(raw: Option<&str>) -> bool {
    matches!(
        raw.unwrap_or_default().trim().to_ascii_lowercase().as_str(),
        "1" | "true" | "on" | "yes"
    )
}

async fn registration(
    State(app): State<App>,
) -> std::result::Result<impl axum::response::IntoResponse, StatusCode> {
    // 同一轮缓存失效只读一次数据库；超时包含等锁时间。
    let value = timeout(Duration::from_secs(2), async {
        let mut cache = app.registration.lock().await;
        if let Some((at, value)) = *cache
            && at.elapsed() < Duration::from_secs(10)
        {
            return Ok(value);
        }
        let raw = sqlx::query_scalar::<_, String>(
            "SELECT `value` FROM app_config WHERE `key` = 'allow_self_register'",
        )
        .fetch_optional(&app.pool)
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        let value = enabled(raw.as_deref());
        *cache = Some((Instant::now(), value));
        Ok::<_, StatusCode>(value)
    })
    .await
    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)??;
    Ok((
        [(header::CACHE_CONTROL, "no-store")],
        Json(Registration { enabled: value }),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::Body, http::Request};
    use tower::ServiceExt;

    #[test]
    fn registration_is_opt_in() {
        assert!(!enabled(None));
        for value in ["", "0", "false", "maybe"] {
            assert!(!enabled(Some(value)));
        }
        for value in ["1", " ON ", "True", "yes"] {
            assert!(enabled(Some(value)));
        }
    }

    #[tokio::test]
    async fn database_failure_is_not_a_successful_config_read() {
        let pool = MySqlPool::connect_lazy("mysql://localhost/auth").unwrap();
        pool.close().await;
        let (app, _) = routers(
            pool,
            &oauth::test_key(),
            token(),
            "internal/ui".into(),
            &token(),
            &hash(&token()),
        )
        .unwrap();
        for (url, status) in [
            ("/livez", 204),
            ("/readyz", 503),
            ("/web/register/config", 503),
        ] {
            let response = app
                .clone()
                .oneshot(Request::get(url).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(response.status(), status);
        }
    }
}
