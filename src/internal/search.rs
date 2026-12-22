use super::*;
#[derive(Default)]
pub(super) struct Search {
    slots: Slots,
    session: tokio::sync::Mutex<Option<(String, String)>>,
    keys: Mutex<HashMap<String, std::sync::Weak<tokio::sync::Mutex<()>>>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request {
    uid: i64,
    app: String,
    objective: String,
    queries: Vec<String>,
    #[serde(default)]
    max_results: i64,
}
fn unavailable() -> Error {
    Error::unavailable("联网搜索暂不可用，请稍后重试")
}

fn normalize_text(raw: &str) -> String {
    raw.split_whitespace()
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

async fn post_rpc(
    client: &reqwest::Client,
    url: &str,
    sid: Option<&str>,
    body: Value,
) -> Result<reqwest::Response> {
    let mut req = client
        .post(url)
        .header("Accept", "application/json, text/event-stream")
        .json(&body);
    if let Some(sid) = sid {
        req = req.header("Mcp-Session-Id", sid)
    }
    req.send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|_| unavailable())
}
async fn rpc_result(mut response: reqwest::Response) -> Result<Value> {
    let mut bytes = vec![];
    while let Some(chunk) = response.chunk().await.map_err(|_| unavailable())? {
        if bytes.len() + chunk.len() > 256 * 1024 {
            return Err(unavailable());
        }
        bytes.extend(chunk.as_ref());
        if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
            return Ok(v);
        }
        for line in bytes.split_inclusive(|&c| c == b'\n') {
            if line.ends_with(b"\n")
                && let Some(data) = line.strip_prefix(b"data:")
                && let Ok(v) = serde_json::from_slice::<Value>(data)
                && v["id"] == 2
            {
                return Ok(v);
            }
        }
    }
    Err(unavailable())
}
async fn fetch(
    service: &Search,
    client: &reqwest::Client,
    url: &str,
    args: &Value,
    max: usize,
) -> Result<Value> {
    let sid = {
        let mut session = service.session.lock().await;
        if let Some((endpoint, id)) = session.as_ref()
            && endpoint == url
        {
            id.clone()
        } else {
            let init=post_rpc(client,url,None,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"horatio-auth-search","version":"1.0"}}})).await?;
            let id = init
                .headers()
                .get("mcp-session-id")
                .and_then(|h| h.to_str().ok())
                .filter(|id| !id.is_empty())
                .ok_or_else(unavailable)?
                .to_owned();
            post_rpc(
                client,
                url,
                Some(&id),
                json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            )
            .await?;
            *session = Some((url.into(), id.clone()));
            id
        }
    };
    let reply=post_rpc(client,url,Some(&sid),json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"web_search","arguments":args}})).await;
    let Ok(response) = reply else {
        let mut session = service.session.lock().await;
        if session.as_ref().is_some_and(|(_, s)| s == &sid) {
            *session = None
        }
        return Err(unavailable());
    };
    let rpc = rpc_result(response).await?;
    let doc: Value = serde_json::from_str(
        rpc["result"]["content"][0]["text"]
            .as_str()
            .ok_or_else(unavailable)?,
    )
    .map_err(|_| unavailable())?;
    let rows = doc["results"]
        .as_array()
        .ok_or_else(unavailable)?
        .iter()
        .take(max)
        .map(|r| {
            let combined = r["excerpts"]
                .as_array()
                .map(|list| {
                    list.iter()
                        .filter_map(Value::as_str)
                        .take(2)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .filter(|s| !s.is_empty())
                .or_else(|| r["excerpt"].as_str().map(str::to_owned))
                .unwrap_or_default();
            let excerpt = combined.chars().take(900).collect::<String>();
            json!({"title":r["title"],"url":r["url"],"excerpt":excerpt})
        })
        .collect::<Vec<_>>();
    Ok(json!({"ok":true,"cached":false,"provider":"parallel_free","results":rows}))
}
pub(super) async fn search(
    State(app): State<App>,
    Extension(s): Extension<Arc<Services>>,
    body: Bytes,
) -> Result<Response> {
    let r: Request = decode(&body)?;
    if !valid(&r.app, r.uid) {
        return Err(Error::bad(BAD_CALLER));
    }
    let objective = normalize_text(&r.objective)
        .chars()
        .take(500)
        .collect::<String>();
    let mut queries = vec![];
    for raw in &r.queries {
        let q = normalize_text(raw);
        if !q.is_empty() && q.chars().count() <= 80 && !queries.contains(&q) {
            queries.push(q)
        }
        if queries.len() == 3 {
            break;
        }
    }
    if objective.is_empty() || queries.is_empty() {
        return Err(Error::bad("objective 与 queries 不能为空"));
    }
    let cfg = s
        .search_config
        .load(
            &app.pool,
            "SELECT `key`,value FROM app_config WHERE LEFT(`key`,7)='search_'",
        )
        .await?;
    if cfg
        .get("search_enabled")
        .is_some_and(|v| !crate::enabled(Some(v)))
        || cfg
            .get("search_provider")
            .is_some_and(|p| p != "parallel_free")
    {
        return Err(Error::unavailable("联网搜索暂未开启"));
    }
    if !s.allow(
        Bucket::Search(r.uid),
        number(&cfg, "search_rate_per_minute", 10),
    ) {
        return Ok(deny("60", FREQUENT));
    }
    let cap = number(&cfg, "search_max_results", 3).clamp(1, 5);
    let max = if (1..=cap).contains(&r.max_results) {
        r.max_results
    } else {
        cap
    };
    let args = json!({"objective":objective,"search_queries":queries});
    let key = crate::hash(&format!("parallel_free:{max}:{args}"));
    let lock = {
        let mut keys = s.search.keys.lock().unwrap();
        keys.retain(|_, l| l.strong_count() > 0);
        let mutex = keys.get(&key).and_then(|l| l.upgrade()).unwrap_or_default();
        keys.insert(key.clone(), Arc::downgrade(&mutex));
        mutex
    };
    let _single = lock.lock().await;
    if let Some(raw) = sqlx::query_scalar::<_, String>(
        "SELECT response_json FROM search_cache WHERE query_hash=? AND expires_at>?",
    )
    .bind(&key)
    .bind(now())
    .fetch_optional(&app.pool)
    .await?
    {
        let mut response: Value = serde_json::from_str(&raw).map_err(|_| unavailable())?;
        response["cached"] = json!(true);
        sqlx::query("UPDATE search_cache SET hit_count=hit_count+1 WHERE query_hash=?")
            .bind(&key)
            .execute(&app.pool)
            .await?;
        return Ok(Json(response).into_response());
    }
    let Some(_slot) = s
        .search
        .slots
        .acquire(r.uid, number(&cfg, "search_concurrency", 4), 0)
    else {
        return Ok(deny("60", FREQUENT));
    };
    let day = today();
    let mut tx = app.pool.begin().await?;
    for (scope, subject, limit) in [
        (
            "user",
            r.uid.to_string(),
            number(&cfg, "search_daily_per_user", 50),
        ),
        (
            "global",
            String::new(),
            number(&cfg, "search_daily_global", 500),
        ),
    ] {
        sqlx::query("INSERT INTO search_usage(scope,subject,day,`count`) VALUES(?,?,?,1) ON DUPLICATE KEY UPDATE `count`=`count`+1").bind(scope).bind(&subject).bind(&day).execute(&mut *tx).await?;
        let count: i32 = sqlx::query_scalar(
            "SELECT `count` FROM search_usage WHERE scope=? AND subject=? AND day=?",
        )
        .bind(scope)
        .bind(subject)
        .bind(&day)
        .fetch_one(&mut *tx)
        .await?;
        if i64::from(count) > limit {
            return Ok(deny("60", FREQUENT));
        }
    }
    tx.commit().await?;
    let url = cfg
        .get("search_mcp_url")
        .map_or("https://mcp.parallel.ai/mcp", String::as_str);
    let duration =
        Duration::from_millis(number(&cfg, "search_timeout_ms", 3000).clamp(200, 10000) as u64);
    let data = timeout(
        duration,
        fetch(&s.search, &app.http, url, &args, max as usize),
    )
    .await
    .map_err(|_| unavailable())??;
    let ttl = number(&cfg, "search_cache_ttl_hours", 168).clamp(1, 8760) * 3600000;
    sqlx::query("REPLACE INTO search_cache(query_hash,query_norm,provider,response_json,created_at,expires_at) VALUES(?,?,'parallel_free',?,?,?)")
        .bind(key).bind(args.to_string()).bind(data.to_string()).bind(now()).bind(now()+ttl).execute(&app.pool).await?;
    Ok(Json(data).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_queries_for_cache_hits() {
        assert_eq!(
            normalize_text("  Foo\u{3000}Bar   Baz "),
            "foo bar baz"
        );
        assert_eq!(normalize_text("COCA  Cola"), "coca cola");
    }
}
