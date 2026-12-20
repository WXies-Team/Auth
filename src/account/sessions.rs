use super::*;
use axum::http::{HeaderMap, header::AUTHORIZATION};

const DAY: i64 = 86_400_000;

// Bearer 仅可管理其所属项目的会话，控制台 cookie 可以跨项目。
fn scope<'a>(user: &'a User, headers: &HeaderMap) -> Option<&'a str> {
    headers.contains_key(AUTHORIZATION).then_some(&user.app)
}

pub(crate) async fn rows(
    pool: &MySqlPool,
    uid: i64,
    sid: i64,
    project: Option<&str>,
) -> Result<Vec<Value>> {
    let mut query = sqlx::QueryBuilder::new(
        "SELECT id,app,user_agent,ip,created_at,last_seen_at,absolute_expires_at,
         web_token_hash IS NOT NULL FROM sessions s WHERE ",
    );
    crate::session::active(&mut query);
    query.push(" AND user_id=").push_bind(uid);
    if let Some(app) = project {
        query.push(" AND app=").push_bind(app);
    }
    query.push(" ORDER BY last_seen_at DESC,id DESC");
    let rows = query
        .build_query_as::<(i64, String, String, String, i64, i64, i64, bool)>()
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|(id,app,ua,ip,created,last,absolute,web)| {
        let max = created.saturating_add(90 * DAY);
        let expires = if absolute > 0 { absolute.min(max) } else { max };
        let mut item = json!({"id":id.to_string(),"app":app,"device":device(&ua),"ip":ip,
            "ipRegion":crate::geoip::region(&ip),"createdAt":created,"lastSeenAt":last,"expiresAt":expires,"current":sid==id});
        if last > 0 {
            item["idleExpiresAt"] = json!(last.saturating_add(if web{7 * DAY}else{30*DAY}).min(expires));
        }
        item
    }).collect())
}

pub(super) async fn list(
    State(app): State<App>,
    user: User,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    let data = rows(&app.pool, user.uid, user.sid, scope(&user, &headers)).await?;
    Ok(Json(json!({"sessions":data})))
}

fn parse_id(text: &str) -> Result<i64> {
    text.parse::<i64>()
        .ok()
        .filter(|i| *i > 0)
        .ok_or_else(|| Error::bad("参数不正确，请检查会话 id 后重试"))
}

async fn revoke_selected(
    pool: &MySqlPool,
    uid: i64,
    project: Option<&str>,
    ids: &[i64],
) -> Result<u64> {
    if ids.is_empty() {
        return Err(Error::bad("未选择要退出的会话，请先勾选设备"));
    }
    if ids.len() > 100 {
        return Err(Error::bad("一次最多退出 100 个会话，请分批操作"));
    }
    let marks = vec!["?"; ids.len()].join(",");
    let mut tx = pool.begin().await?;
    // 已吊销的行仍计入归属检查。重复 ID、越权和不存在的 ID 均使整批失败。
    let select = format!(
        "SELECT id FROM sessions WHERE user_id=? AND (? IS NULL OR app=?)
                         AND id IN ({marks}) FOR UPDATE"
    );
    let mut query = sqlx::query(&select).bind(uid).bind(project).bind(project);
    for id in ids {
        query = query.bind(*id);
    }
    if query.fetch_all(&mut *tx).await?.len() != ids.len() {
        return Err(Error::missing("该会话不存在或已退出，请刷新设备列表后重试"));
    }
    let update = format!(
        "UPDATE sessions SET revoked_at=? WHERE user_id=?
                         AND revoked_at IS NULL AND id IN ({marks})"
    );
    let mut query = sqlx::query(&update).bind(now()).bind(uid);
    for id in ids {
        query = query.bind(*id);
    }
    let count = query.execute(&mut *tx).await?.rows_affected();
    tx.commit().await?;
    Ok(count)
}

pub(super) async fn kick(
    State(app): State<App>,
    user: User,
    headers: HeaderMap,
    Path(raw): Path<String>,
) -> Result<Json<Value>> {
    let id = parse_id(&raw)?;
    revoke_selected(&app.pool, user.uid, scope(&user, &headers), &[id]).await?;
    record(
        &app.pool,
        user.uid,
        "session.kick",
        None,
        json!({"scope":"one","session":id.to_string()}),
    )
    .await;
    Ok(ok())
}

#[derive(Deserialize)]
pub(super) struct Selection {
    #[serde(default)]
    ids: Vec<String>,
}

pub(super) async fn many(
    State(app): State<App>,
    user: User,
    headers: HeaderMap,
    Json(input): Json<Selection>,
) -> Result<Json<Value>> {
    let project = scope(&user, &headers);
    if project.is_none() {
        user.strong()?;
    }
    let ids = input
        .ids
        .iter()
        .map(|s| parse_id(s))
        .collect::<Result<Vec<_>>>()?;
    let count = revoke_selected(&app.pool, user.uid, project, &ids).await?;
    record(
        &app.pool,
        user.uid,
        "session.kick",
        None,
        json!({"scope":"many","count":count.to_string()}),
    )
    .await;
    Ok(ok())
}

pub(super) async fn others(
    State(app): State<App>,
    user: User,
    headers: HeaderMap,
) -> Result<Json<Value>> {
    let project = scope(&user, &headers);
    if project.is_none() {
        user.strong()?;
    }
    let count = sqlx::query(
        "UPDATE sessions SET revoked_at=? WHERE user_id=? AND revoked_at IS NULL
                            AND id<>? AND (? IS NULL OR app=?)",
    )
    .bind(now())
    .bind(user.uid)
    .bind(user.sid)
    .bind(project)
    .bind(project)
    .execute(&app.pool)
    .await?
    .rows_affected();
    record(
        &app.pool,
        user.uid,
        "session.kick",
        None,
        json!({"scope":"others","count":count.to_string()}),
    )
    .await;
    Ok(ok())
}

pub(crate) fn device(ua: &str) -> String {
    let mut base = ua;
    if let Some((prefix, suffix)) = ua.rsplit_once(" | CH:") {
        base = prefix;
        if let Some((platform, model)) = suffix.split_once(';')
            && !model.trim().is_empty()
        {
            return label(platform.trim(), model.trim());
        }
    }
    let parts: Vec<_> = base
        .split_once('(')
        .and_then(|(_, s)| s.split_once(')'))
        .map(|(s, _)| s.split(';').map(str::trim).collect())
        .unwrap_or_default();
    if !base.contains("Mozilla")
        && let Some((product, version)) = base.split_once(' ').and_then(|(s, _)| s.split_once('/'))
        && !product.is_empty()
        && !version.is_empty()
        && product
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && version.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && let Some(value) = parts.iter().take(2).rev().find(|s| !s.is_empty())
    {
        return value.to_string();
    }
    let has = |keys: &[&str]| keys.iter().any(|k| base.contains(k));
    let os = if has(&["Android"]) {
        if let Some(pair) = parts
            .windows(2)
            .find(|p| p[0].starts_with("Android") && !p[1].is_empty())
        {
            return label("Android", pair[1]);
        }
        "Android"
    } else if has(&["iPhone", "iPad"]) {
        if let Some(model) = parts.first().filter(|s| !s.is_empty()) {
            return label("iOS", model);
        }
        "iOS"
    } else if has(&["CrOS"]) {
        "ChromeOS"
    } else if has(&["Mac OS X", "Macintosh"]) {
        "macOS"
    } else if has(&["Windows"]) {
        "Windows"
    } else if has(&["Linux", "X11"]) {
        "Linux"
    } else {
        ""
    };
    let browser = if has(&["Edg/", "EdgA/", "EdgiOS/"]) {
        "Edge"
    } else if has(&["OPR/", "Opera", "OPiOS/"]) {
        "Opera"
    } else if has(&["SamsungBrowser/"]) {
        "Samsung Internet"
    } else if has(&["Firefox/", "FxiOS/"]) {
        "Firefox"
    } else if has(&["Chrome/", "CriOS/"]) {
        "Chrome"
    } else if has(&["Safari/"]) && has(&["Version/"]) {
        "Safari"
    } else {
        ""
    };
    label(browser, os)
}

fn label(first: &str, second: &str) -> String {
    match (first, second) {
        ("", "") => "未知设备".into(),
        ("", s) | (s, "") => s.into(),
        _ => format!("{first} · {second}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_ids_keep_full_precision() {
        assert_eq!(parse_id("9223372036854775807").ok(), Some(i64::MAX));
        for bad in ["-1", "0", "1.2", "9223372036854775808"] {
            assert!(parse_id(bad).is_err());
        }
    }
    #[test]
    fn devices() {
        assert_eq!(device("CalorieDiary/1.0 (Android; Pixel)"), "Pixel");
        assert_eq!(
            device("Mozilla (Windows) Chrome/120 Edg/120"),
            "Edge · Windows"
        );
        assert_eq!(
            device("Mozilla (Linux; Android 11; K) | CH:Android;Pixel"),
            "Android · Pixel"
        );
        assert_eq!(device(""), "未知设备");
    }
}
