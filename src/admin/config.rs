use super::*;
const KEYS: &[&str] = &[
    "allow_self_register",
    "risk_new_ip_mfa",
    "webauthn_opaque_origins",
    "audit_retention_days",
    "mail_smtp_host",
    "mail_smtp_port",
    "mail_smtp_user",
    "mail_smtp_pass",
    "llm_api_key",
    "llm_base_url",
    "llm_model",
    "push_admin_token",
    "hook_calorie_diary",
    "hook_expense_diary",
    "hook_shortener",
    "ai_rate_per_minute",
    "ai_concurrency",
    "ai_concurrency_global",
    "ai_daily_per_user",
    "ai_daily_global",
    "search_enabled",
    "search_provider",
    "search_mcp_url",
    "search_timeout_ms",
    "search_cache_ttl_hours",
    "search_max_results",
    "search_rate_per_minute",
    "search_concurrency",
    "search_daily_per_user",
    "search_daily_global",
];
fn secret(key: &str) -> bool {
    matches!(key, "llm_api_key" | "mail_smtp_pass" | "push_admin_token")
}
fn validate(key: &str, value: &str) -> Result<()> {
    let invalid = || Error::bad("配置值无效");
    if !KEYS.contains(&key) || value.len() > 16384 {
        return Err(invalid());
    }
    if value.is_empty() {
        return Ok(());
    }
    let range = match key {
        "mail_smtp_port" => 1..=65535,
        "ai_rate_per_minute" => 1..=1000000,
        "ai_concurrency" | "ai_concurrency_global" | "search_concurrency" => 1..=1000,
        "ai_daily_per_user"
        | "ai_daily_global"
        | "search_daily_per_user"
        | "search_daily_global" => 1..=100000000,
        "search_rate_per_minute" => 1..=100000,
        "search_timeout_ms" => 200..=10000,
        "search_cache_ttl_hours" => 1..=8760,
        "search_max_results" => 1..=5,
        "audit_retention_days" => 7..=365,
        "allow_self_register" | "risk_new_ip_mfa" | "search_enabled" => 0..=1,
        "search_provider" if value != "parallel_free" => return Err(invalid()),
        "llm_base_url" | "search_mcp_url"
            if !url::Url::parse(value)
                .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.has_host()) =>
        {
            return Err(invalid());
        }
        "hook_calorie_diary" | "hook_expense_diary"
            if !url::Url::parse(value).is_ok_and(|url| {
                url.scheme() == "http"
                    && url.host_str() == Some("127.0.0.1")
                    && url.path() == "/internal/delete-user"
            }) =>
        {
            return Err(invalid());
        }
        "hook_shortener"
            if !url::Url::parse(value).is_ok_and(|url| {
                let loopback = url.scheme() == "http"
                    && url.host_str() == Some("127.0.0.1")
                    && url.path() == "/internal/delete-user";
                let public = url.scheme() == "https"
                    && url.host_str() == Some("tio.fyi")
                    && url.path() == "/internal/delete-user";
                loopback || public
            }) =>
        {
            return Err(invalid());
        }
        "webauthn_opaque_origins" => {
            let items = value.split(',').collect::<Vec<_>>();
            if items.len() > 8
                || items.iter().any(|v| {
                    !v.trim()
                        .strip_prefix("android:apk-key-hash:")
                        .is_some_and(|fp| {
                            (32..=128).contains(&fp.len())
                                && fp
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
                        })
                })
            {
                return Err(invalid());
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    if !range.contains(&value.parse::<i32>().map_err(|_| invalid())?) {
        return Err(invalid());
    }
    Ok(())
}
pub(super) async fn list(a: Admin) -> Output {
    a.require_super()?;
    let rows = sqlx::query_as::<_, (String, String)>("SELECT `key`,value FROM app_config")
        .fetch_all(a.pool())
        .await?
        .into_iter()
        .collect::<HashMap<_, _>>();
    let items = KEYS
        .iter()
        .map(|&key| {
            let raw = rows.get(key).map_or("", String::as_str);
            let mut data = json!({"key":key,"secret":secret(key),"configured":!raw.is_empty()});
            if !secret(key) {
                data["value"] = json!(raw)
            } else if raw.chars().count() >= 4 {
                data["hint"] = json!(
                    raw.chars()
                        .skip(raw.chars().count() - 4)
                        .collect::<String>()
                )
            }
            data
        })
        .collect();
    a.finish(Value::Array(items)).await
}
#[derive(Deserialize)]
pub(super) struct Setting {
    value: String,
}
pub(super) async fn set(a: Admin, Path(key): Path<String>, Json(r): Json<Setting>) -> Output {
    a.require_super()?;
    let mut value = r.value.trim().to_owned();
    if matches!(
        key.as_str(),
        "allow_self_register" | "risk_new_ip_mfa" | "search_enabled"
    ) && !value.is_empty()
    {
        value = match value.to_ascii_lowercase().as_str() {
            "1" | "on" | "true" | "yes" => "1".into(),
            "0" | "off" | "false" | "no" => "0".into(),
            _ => return Err(Error::bad("这是开关配置，只能填 1（开启）或 0（关闭）")),
        };
    }
    validate(&key, &value)?;
    let before: bool =
        sqlx::query_scalar::<_, String>("SELECT `value` FROM app_config WHERE `key`=?")
            .bind(&key)
            .fetch_optional(a.pool())
            .await?
            .is_some_and(|v| !v.trim().is_empty());
    if value.is_empty() {
        sqlx::query("DELETE FROM app_config WHERE `key`=?")
            .bind(&key)
            .execute(a.pool())
            .await?;
    } else {
        sqlx::query("INSERT INTO app_config(`key`,`value`) VALUES(?,?) ON DUPLICATE KEY UPDATE `value`=VALUES(`value`)")
            .bind(&key)
            .bind(&value)
            .execute(a.pool())
            .await?;
    }
    audit(
        a.pool(),
        a.user.uid,
        "admin.config.set",
        None,
        json!({"key":key,"configuredBefore":before,"cleared":value.is_empty()}),
    )
    .await?;
    a.finish(json!({"ok":true,"hotWithinSeconds":10})).await
}
#[derive(Deserialize)]
pub(super) struct Recipient {
    email: String,
}
pub(super) async fn test_mail(a: Admin, Json(r): Json<Recipient>) -> Output {
    a.require_super()?;
    let addr = email(&r.email)?;
    let result = mail::send(
        a.pool(),
        &addr,
        message("测试邮件", "这是一封 Auth 管理后台发送的测试邮件。"),
    )
    .await;
    a.record(
        "admin.mail_test",
        None,
        json!({"email":masked(&addr)}),
        result,
    )
    .await?;
    a.ok().await
}
pub(super) async fn status(a: Admin) -> Output {
    a.require_super()?;
    let started = *START.get_or_init(now);
    let t = std::time::Instant::now();
    sqlx::query("SELECT 1").execute(a.pool()).await?;
    let latency = t.elapsed().as_millis();
    let mut counts = QueryBuilder::new(
        "SELECT (SELECT COUNT(*) FROM users),(SELECT COUNT(*) FROM sessions s WHERE ",
    );
    crate::session::active(&mut counts);
    counts.push("),(SELECT COUNT(*) FROM passkeys),(SELECT COUNT(*) FROM totp_factors WHERE enabled=1),(SELECT COUNT(*) FROM information_schema.tables WHERE table_schema=DATABASE()),(SELECT COUNT(DISTINCT table_name,index_name) FROM information_schema.statistics WHERE table_schema=DATABASE()),(SELECT COUNT(*) FROM app_config WHERE `key` IN ('mail_smtp_host','mail_smtp_port','mail_smtp_user','mail_smtp_pass') AND value<>'')");
    let (users, sessions, keys, totp, tables, indexes, smtp) = counts
        .build_query_as::<(i64, i64, i64, i64, i64, i64, i64)>()
        .fetch_one(a.pool())
        .await?;
    a.finish(json!({"version":env!("CARGO_PKG_VERSION"),"startedAt":started,"uptimeSeconds":(now()-started)/1000,"dbOK":true,"dbLatencyMs":latency,
        "mailConfigured":smtp==4,"jwtConfigured":true,"passkeysConfigured":crate::passkey::configured(),"buildCommit":option_env!("AUTH_BUILD_COMMIT").unwrap_or_default(),
        "runtime":"Rust 1.100.1","mailLastError":mail::last_mail_error(),"schemaVersion":"001_oauth",
        "counts":{"users":users,"sessions":sessions,"passkeys":keys,"totp":totp,"tables":tables,"indexes":indexes}})).await
}
