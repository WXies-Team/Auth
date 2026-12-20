use super::*;
use serde::{Serialize, de::DeserializeOwned};
use std::{collections::HashSet, time::Duration};
use url::Url;
use webauthn_rs::prelude::WebauthnError;
use webauthn_rs_core::WebauthnCore;

const WEB: &str = "https://auth.horatio.cn";
const TTL: i64 = 300_000;

pub(super) fn origin_error() -> Error {
    Error::bad("Passkey 来源校验失败，请从 auth.horatio.cn 或已登记的 App 重试")
}

pub(super) fn invalid() -> Error {
    Error::bad("Passkey 验证失败，请重试")
}

pub(super) fn verification_error(err: WebauthnError) -> Error {
    match err {
        WebauthnError::InvalidRPOrigin
        | WebauthnError::InvalidRPIDHash
        | WebauthnError::CredentialCrossOrigin => origin_error(),
        WebauthnError::MismatchedChallenge => Error::bad("Passkey 验证已过期，请重新发起"),
        _ => invalid(),
    }
}

pub(super) fn check_origin(headers: &HeaderMap) -> Result<()> {
    if headers.get_all("origin").iter().any(|v| v != WEB) {
        return Err(Error::forbidden("请求来源校验失败，请从本站页面重试"));
    }
    Ok(())
}

fn allowed_android(raw: &str, origin: &str) -> bool {
    let mut seen = HashSet::new();
    for item in raw.split(',').map(str::trim).filter(|v| !v.is_empty()) {
        let Some(fp) = item.strip_prefix("android:apk-key-hash:") else {
            return false;
        };
        if !(32..=128).contains(&fp.len())
            || !fp
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return false;
        }
        seen.insert(item);
        if seen.len() > 8 {
            return false;
        }
    }
    seen.contains(origin)
}

// 高层 API 要求 UUID；旧客户端的 userHandle 固定为 uid 的 8 字节大端。
// 在 URL 解析前精确匹配原始 origin，防止 URL 归一化放宽白名单。
fn core(origin: &str) -> Result<WebauthnCore> {
    let url = Url::parse(origin).map_err(|_| origin_error())?;
    Ok(WebauthnCore::new_unsafe_experts_only(
        "Auth",
        RP,
        vec![url],
        Duration::from_secs(180),
        Some(false),
        Some(false),
    ))
}

pub(super) fn begin() -> Result<WebauthnCore> {
    core(WEB)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Client {
    origin: String,
    #[serde(default)]
    cross_origin: bool,
    top_origin: Option<String>,
}

pub(super) async fn verifier(pool: &MySqlPool, raw: &[u8]) -> Result<WebauthnCore> {
    let client: Client = serde_json::from_slice(raw).map_err(|_| origin_error())?;
    if client.cross_origin
        || client
            .top_origin
            .as_ref()
            .is_some_and(|s| s != &client.origin)
    {
        return Err(origin_error());
    }
    if client.origin != WEB {
        let config: Option<String> = sqlx::query_scalar(
            "SELECT `value` FROM app_config WHERE `key`='webauthn_opaque_origins'",
        )
        .fetch_optional(pool)
        .await?;
        if !allowed_android(config.as_deref().unwrap_or_default(), &client.origin) {
            return Err(origin_error());
        }
    }
    core(&client.origin)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Finish {
    #[serde(default)]
    pub app: String,
    ceremony_id: i64,
    #[serde(default)]
    response: Value,
}

impl Finish {
    pub fn parse<T: DeserializeOwned>(self) -> Result<T> {
        match self.response {
            Value::String(raw) => serde_json::from_str(&raw),
            value => serde_json::from_value(value),
        }
        .map_err(|_| invalid())
    }

    pub async fn take<T: DeserializeOwned>(
        &self,
        pool: &MySqlPool,
        kind: &str,
        owner: Option<i64>,
    ) -> Result<T> {
        let expired = || Error::missing("验证请求已过期，请重新发起");
        let mut tx = pool.begin().await?;
        let (raw, expires): (String, i64) = sqlx::query_as(
            "SELECT session_data,expires_at FROM webauthn_challenges
             WHERE id=? AND kind=? AND user_id <=> ? FOR UPDATE",
        )
        .bind(self.ceremony_id)
        .bind(kind)
        .bind(owner)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(expired)?;
        sqlx::query("DELETE FROM webauthn_challenges WHERE id=?")
            .bind(self.ceremony_id)
            .execute(&mut *tx)
            .await?;
        // 先提交再解析，验签失败也不能重试同一 challenge。
        tx.commit().await?;
        if expires <= now() {
            return Err(expired());
        }
        serde_json::from_str(&raw).map_err(|_| expired())
    }
}

pub(super) async fn save(
    pool: &MySqlPool,
    kind: &str,
    owner: Option<i64>,
    state: impl Serialize,
    public_key: impl Serialize,
) -> Result<Json<Value>> {
    let at = now();
    let raw =
        serde_json::to_string(&state).map_err(|_| Error::unavailable("Passkey 服务暂不可用"))?;
    sqlx::query("DELETE FROM webauthn_challenges WHERE expires_at <= ? LIMIT 100")
        .bind(at)
        .execute(pool)
        .await?;
    for _ in 0..6 {
        let key = js_id();
        let result = sqlx::query(
            "INSERT INTO webauthn_challenges (id,kind,user_id,session_data,expires_at,created_at)
             VALUES (?,?,?,?,?,?)",
        )
        .bind(key)
        .bind(kind)
        .bind(owner)
        .bind(&raw)
        .bind(at + TTL)
        .bind(at)
        .execute(pool)
        .await;
        match result {
            Ok(_) => return Ok(Json(json!({"publicKey": public_key, "ceremonyId":key}))),
            Err(sqlx::Error::Database(e)) if e.is_unique_violation() => continue,
            Err(err) => return Err(err.into()),
        }
    }
    Err(Error::unavailable("Passkey 服务暂不可用"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opaque_origin_is_exact_and_bad_configuration_fails_closed() {
        let origin = format!("android:apk-key-hash:{}", "a".repeat(43));
        assert!(allowed_android(&format!(" {origin}, {origin}"), &origin));
        assert!(!allowed_android(&origin, &format!("{origin}a")));
        assert!(!allowed_android(
            &format!("{origin},https://example.org"),
            &origin
        ));
        assert!(!allowed_android("", &origin));
    }

    #[test]
    fn application_and_browser_responses() {
        for value in [json!({"id":"abc"}), json!(r#"{"id":"abc"}"#)] {
            let finish: Finish =
                serde_json::from_value(json!({"ceremonyId":1,"response":value})).unwrap();
            assert_eq!(finish.parse::<Value>().ok(), Some(json!({"id":"abc"})));
        }
    }
}
