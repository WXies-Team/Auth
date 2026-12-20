mod grants;
#[cfg(test)]
mod tests;
use crate::{App, User, common::*, mail, session};
use axum::{
    Form, Json, Router,
    extract::{FromRequestParts, Query, Request, State},
    http::{HeaderMap, StatusCode},
    response::{Html, IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation};
use rsa::{RsaPrivateKey, pkcs8::DecodePrivateKey, traits::PublicKeyParts};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sqlx::{MySqlConnection, MySqlPool};
use url::Url;

pub(super) struct Keys {
    signing: EncodingKey,
    verifying: DecodingKey,
    kid: String,
    public: Value,
}
impl Keys {
    pub fn load(pem: &str) -> std::io::Result<Self> {
        let invalid = || std::io::Error::other("OIDC 需要至少 2048 位的 RSA PKCS#8 PEM 私钥");
        let key = RsaPrivateKey::from_pkcs8_pem(pem).map_err(|_| invalid())?;
        if key.n().bits() < 2048 {
            return Err(invalid());
        }
        let n = B64.encode(key.n().to_bytes_be());
        let e = B64.encode(key.e().to_bytes_be());
        let kid = hash(&format!("{n}.{e}"));
        let public =
            json!({"keys":[{"kty":"RSA","use":"sig","alg":"RS256","kid":kid,"n":n,"e":e}]});
        Ok(Self {
            signing: EncodingKey::from_rsa_pem(pem.as_bytes()).map_err(|_| invalid())?,
            verifying: DecodingKey::from_rsa_components(&n, &e).map_err(|_| invalid())?,
            kid,
            public,
        })
    }
    fn sign(&self, typ: &str, data: Value) -> Result<String> {
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some(self.kid.clone());
        h.typ = Some(typ.into());
        jsonwebtoken::encode(&h, &data, &self.signing).map_err(|_| Error::unavailable("签发失败"))
    }
}
#[cfg(test)]
pub(super) fn test_key() -> String {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    static PEM: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    PEM.get_or_init(|| {
        RsaPrivateKey::new(&mut rand::rngs::OsRng, 2048)
            .unwrap()
            .to_pkcs8_pem(LineEnding::LF)
            .unwrap()
            .to_string()
    })
    .clone()
}
pub(super) const ALLOWED_SCOPES: [&str; 5] = [
    "openid",
    "avatar",
    "nickname",
    "profile.write",
    "offline_access",
];
fn app_allows_scope(app: &str, scope: &str) -> bool {
    match app {
        "EPassportForMikey" => matches!(scope, "openid" | "avatar" | "offline_access"),
        "Shortener" => matches!(scope, "openid" | "avatar" | "nickname" | "offline_access"),
        "CalorieDiary" | "ExpenseDiary" => ALLOWED_SCOPES.contains(&scope),
        _ => false,
    }
}
pub(super) fn normalize_scope(raw: &str) -> Result<String> {
    let requested: Vec<_> = raw.split_ascii_whitespace().collect();
    if requested.is_empty()
        || !requested.contains(&"openid")
        || requested
            .iter()
            .any(|value| !ALLOWED_SCOPES.contains(value))
        || requested
            .iter()
            .enumerate()
            .any(|(i, value)| requested[..i].contains(value))
    {
        return Err(Error::bad("授权参数不完整或不受支持"));
    }
    Ok(ALLOWED_SCOPES
        .iter()
        .filter(|scope| requested.contains(scope))
        .copied()
        .collect::<Vec<_>>()
        .join(" "))
}
fn scope_descriptions(scope: &str) -> Vec<&'static str> {
    scope
        .split_ascii_whitespace()
        .map(|value| match value {
            "openid" => "你的账号标识（uid）",
            "avatar" => "查看你的头像",
            "nickname" => "查看你的昵称",
            "profile.write" => "编辑你的昵称和头像",
            "offline_access" => "在你未使用应用时继续访问已授权资料并保持登录",
            _ => "其他授权",
        })
        .collect()
}
fn invalid() -> Error {
    Error::new(
        StatusCode::BAD_REQUEST,
        "invalid_grant",
        "授权凭据无效或已过期",
    )
}
fn unauthorized() -> Error {
    Error::new(StatusCode::UNAUTHORIZED, "invalid_client", "应用验证失败")
}

struct Client {
    id: String,
    app: String,
    secret: Option<String>,
    redirects: Vec<String>,
}
impl Client {
    async fn load(pool: &MySqlPool, id: &str) -> Result<Self> {
        if let Some((app, platform)) = id.split_once('-')
            && matches!(app, "ExpenseDiary" | "CalorieDiary")
            && matches!(platform, "android" | "ios" | "desktop")
        {
            return Ok(Self {
                id: id.into(),
                app: app.into(),
                secret: None,
                redirects: vec![format!("{ISSUER}/native/{app}/{platform}/callback")],
            });
        }
        let (app, secret, raw): (String, String, String) = sqlx::query_as(
            "SELECT app,secret_hash,redirect_uris FROM oauth_clients WHERE BINARY client_id=?",
        )
        .bind(id)
        .fetch_optional(pool)
        .await?
        .ok_or_else(unauthorized)?;
        if !APPS[2..].contains(&app.as_str()) || secret.is_empty() {
            return Err(unauthorized());
        }
        Ok(Self {
            id: id.into(),
            app,
            secret: Some(secret),
            redirects: serde_json::from_str(&raw).map_err(|_| unauthorized())?,
        })
    }
    fn redirect(&self, uri: &str) -> Result<Url> {
        Url::parse(uri)
            .ok()
            .filter(|url| {
                self.redirects.iter().any(|s| s == uri)
                    && url.scheme() == "https"
                    && url.fragment().is_none()
                    && url.username().is_empty()
                    && url.password().is_none()
                    && !url
                        .query_pairs()
                        .any(|(k, _)| matches!(k.as_ref(), "code" | "state" | "error"))
            })
            .ok_or_else(|| Error::bad("回调地址未登记"))
    }
    fn authenticate(&self, secret: &str) -> Result<()> {
        match &self.secret {
            Some(s) if !secret.is_empty() && same(s, &hash(secret)) => Ok(()),
            None if secret.is_empty() => Ok(()),
            _ => Err(unauthorized()),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Authorize {
    format: String,
    client_id: String,
    redirect_uri: String,
    response_type: String,
    state: String,
    nonce: String,
    scope: String,
    code_challenge: String,
    code_challenge_method: String,
}
async fn authorize(
    State(app): State<App>,
    Query(q): Query<Authorize>,
    req: Request,
) -> Result<Response> {
    if q.format != "json" {
        let page = tokio::fs::read_to_string(app.ui.join("dist/index.html"))
            .await
            .map_err(|_| Error::unavailable("授权页面加载失败"))?;
        let mut response = Html(page).into_response();
        // 确认授权是表单 POST 后 303 回跳；Chrome/Safari 会按提交页面的 CSP 校验 form-action，
        // 因此仅在校验出已登记的回调源后，把该源放进本页 form-action。
        if let Ok(client) = Client::load(&app.pool, &q.client_id).await
            && let Ok(uri) = client.redirect(&q.redirect_uri)
        {
            let origin = uri.origin().ascii_serialization();
            response.headers_mut().insert(
                axum::http::header::CONTENT_SECURITY_POLICY,
                axum::http::HeaderValue::from_str(&csp(&origin)).expect("valid CSP origin"),
            );
        }
        return Ok(response);
    }
    let client = Client::load(&app.pool, &q.client_id).await?;
    let uri = client.redirect(&q.redirect_uri)?;
    let scope = normalize_scope(&q.scope)?;
    if !scope
        .split_ascii_whitespace()
        .all(|value| app_allows_scope(&client.app, value))
    {
        return Err(Error::bad("该应用无权申请所请求的授权权限"));
    }
    if q.response_type != "code"
        || q.state.is_empty()
        || q.state.len() > 1024
        || q.nonce.is_empty()
        || q.nonce.len() > 512
        || q.code_challenge_method != "S256"
        || !matches!(B64.decode(&q.code_challenge),Ok(v) if v.len()==32)
    {
        return Err(Error::bad("授权参数不完整或不受支持"));
    }
    let (ip, ua) = session::client_info(req.headers());
    let user = User::from_request_parts(&mut req.into_parts().0, &app).await?;
    let session_days = match grants::policy(
        &mut *app.pool.acquire().await?,
        &client.app,
        user.uid,
        user.verified_mfa,
    )
    .await
    {
        Ok((_, _, life)) => (life / DAY).clamp(1, 90),
        Err(err) => {
            if err.status.is_server_error() {
                return Err(err);
            }
            return Ok((StatusCode::FORBIDDEN,Json(json!({"reason":"policy","message":if err.status==StatusCode::FORBIDDEN{err.message.as_str()}else{"该账号已被限制访问此项目"},"app":client.app,"appName":mail::name(&client.app),"redirectHost":uri.host_str(),"native":client.secret.is_none()}))).into_response());
        }
    };
    let tx = token();
    sqlx::query("INSERT INTO oauth_requests(tx_hash,client_id,redirect_uri,state,nonce,challenge,scope,expires_at,uid,web_sid,ip,user_agent) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)")
        .bind(hash(&tx)).bind(&client.id).bind(q.redirect_uri).bind(q.state).bind(q.nonce).bind(q.code_challenge).bind(&scope).bind(now()+600000).bind(user.uid).bind(user.sid).bind(&ip).bind(&ua).execute(&app.pool).await?;
    Ok(Json(json!({"tx":tx,"app":client.app,"appName":mail::name(&client.app),"icon":format!("/brand/{}-icon.svg",client.app),"redirectHost":uri.host_str(),"native":client.secret.is_none(),"email":user.email,"sessionDays":session_days,"scopes":scope_descriptions(&scope)})).into_response())
}
#[derive(Deserialize)]
struct Decision {
    tx: String,
    decision: String,
}
async fn confirm(
    State(app): State<App>,
    h: HeaderMap,
    user: User,
    Form(d): Form<Decision>,
) -> Result<Response> {
    if h.get("origin").and_then(|s| s.to_str().ok()) != Some(ISSUER) {
        return Err(Error::forbidden("请求来源无效"));
    }
    let key = hash(&d.tx);
    let (id,uri,state):(String,String,String)=sqlx::query_as("SELECT CONVERT(client_id USING utf8mb4),redirect_uri,state FROM oauth_requests WHERE tx_hash=? AND uid=? AND web_sid=? AND code_hash IS NULL AND expires_at>?")
        .bind(&key).bind(user.uid).bind(user.sid).bind(now()).fetch_optional(&app.pool).await?.ok_or_else(invalid)?;
    let client = Client::load(&app.pool, &id).await?;
    let mut dest = client.redirect(&uri)?;
    dest.query_pairs_mut().append_pair("state", &state);
    let mut db = app.pool.begin().await?;
    let result = match d.decision.as_str() {
        "allow" => {
            grants::policy(&mut db, &client.app, user.uid, user.verified_mfa).await?;
            let code = token();
            dest.query_pairs_mut().append_pair("code", &code);
            sqlx::query("UPDATE oauth_requests SET code_hash=?,expires_at=? WHERE tx_hash=? AND code_hash IS NULL AND expires_at>?")
                .bind(hash(&code)).bind(now()+60000).bind(key).bind(now()).execute(&mut *db).await?
        }
        "deny" => {
            dest.query_pairs_mut().append_pair("error", "access_denied");
            sqlx::query("DELETE FROM oauth_requests WHERE tx_hash=? AND code_hash IS NULL")
                .bind(key)
                .execute(&mut *db)
                .await?
        }
        _ => return Err(Error::bad("授权决定无效")),
    };
    if result.rows_affected() != 1 {
        return Err(invalid());
    }
    db.commit().await?;
    let origin = dest.origin().ascii_serialization();
    let mut response = Redirect::to(dest.as_str()).into_response();
    response.headers_mut().insert(
        axum::http::header::CONTENT_SECURITY_POLICY,
        axum::http::HeaderValue::from_str(&crate::common::csp(&origin)).expect("valid CSP origin"),
    );
    Ok(response)
}
async fn discovery() -> Json<Value> {
    Json(
        json!({"issuer":ISSUER,"authorization_endpoint":format!("{ISSUER}/oauth/authorize"),"token_endpoint":format!("{ISSUER}/oauth/token"),
        "userinfo_endpoint":format!("{ISSUER}/oauth/userinfo"),"avatar_endpoint":format!("{ISSUER}/oauth/avatar"),"revocation_endpoint":format!("{ISSUER}/oauth/revoke"),"jwks_uri":format!("{ISSUER}/oauth/jwks"),
        "response_types_supported":["code"],"subject_types_supported":["public"],"id_token_signing_alg_values_supported":["RS256"],
        "grant_types_supported":["authorization_code","refresh_token"],"code_challenge_methods_supported":["S256"],
        "token_endpoint_auth_methods_supported":["none","client_secret_post"],"scopes_supported":ALLOWED_SCOPES}),
    )
}
pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route(
            "/oauth/jwks",
            get(|State(app): State<App>| async move { Json(app.keys.public.clone()) }),
        )
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/authorize/confirm", post(confirm))
        .route("/oauth/token", post(grants::exchange))
        .route("/oauth/revoke", post(grants::revoke))
        .route("/oauth/userinfo", get(grants::info))
        .route("/oauth/avatar", get(grants::avatar))
}
pub(super) fn internal() -> Router<App> {
    Router::new().route("/internal/verify", post(grants::verify))
}
pub(crate) use grants::profile_user;
