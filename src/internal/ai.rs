use super::*;

#[derive(Deserialize)]
struct Caller {
    app: String,
    uid: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Usage {
    #[serde(flatten)]
    caller: Caller,
    weight: i64,
    #[serde(default)]
    prompt_tokens: i64,
    #[serde(default)]
    completion_tokens: i64,
}

fn caller(body: &[u8]) -> Result<Caller> {
    let req: Caller = decode(body)?;
    if !valid(&req.app, req.uid) {
        return Err(Error::bad(BAD_CALLER));
    }
    Ok(req)
}

fn ok() -> Response {
    Json(json!({"ok":true})).into_response()
}

pub(super) async fn check(
    State(app): State<App>,
    Extension(s): Extension<Arc<Services>>,
    body: Bytes,
) -> Result<Response> {
    let Caller { app: name, uid } = caller(&body)?;
    if !s.allow(Bucket::App(name), 600) {
        return Ok(deny("60", FREQUENT));
    }
    let cfg = s.ai_config.load(&app.pool,
        "SELECT `key`,`value` FROM app_config WHERE `key` IN
        ('ai_rate_per_minute','ai_concurrency','ai_concurrency_global','ai_daily_per_user','ai_daily_global')")
        .await?;
    let busy = || deny("30", "操作过于频繁，30 秒后再试");
    if !s.allow(Bucket::Ai(uid), number(&cfg, "ai_rate_per_minute", 20)) {
        return Ok(busy());
    }
    let Some(mut slot) = s.ai_slots.acquire(
        uid,
        number(&cfg, "ai_concurrency", 8),
        number(&cfg, "ai_concurrency_global", 64),
    ) else {
        return Ok(busy());
    };
    let rows = timeout(
        QUERY,
        sqlx::query_as::<_, (String, i32)>(
            "SELECT scope, `count` FROM ai_usage WHERE day=? AND
         ((scope='user' AND subject=?) OR (scope='global' AND subject=''))",
        )
        .bind(today())
        .bind(uid.to_string())
        .fetch_all(&app.pool),
    )
    .await
    .map_err(|_| Error::unavailable(BUSY))?
    .map_err(|_| Error::unavailable(BUSY))?;
    let count = |scope: &str| {
        rows.iter()
            .find(|(k, _)| k == scope)
            .map_or(0, |(_, n)| i64::from(*n))
    };
    if count("user") >= number(&cfg, "ai_daily_per_user", 500) {
        return Ok(deny("3600", "今日识别次数已用完，明天再来"));
    }
    if count("global") >= number(&cfg, "ai_daily_global", 5000) {
        return Ok(deny("3600", "今日识别服务已达上限，请明天再试"));
    }
    slot.retained = true;
    Ok(ok())
}

pub(super) async fn release(
    Extension(s): Extension<Arc<Services>>,
    body: Bytes,
) -> Result<Response> {
    let Caller { app, uid } = caller(&body)?;
    if !s.allow(Bucket::App(app), 600) {
        return Ok(deny("60", FREQUENT));
    }
    s.ai_slots.release(uid, None);
    Ok(ok())
}

pub(super) async fn consume(
    State(app): State<App>,
    Extension(s): Extension<Arc<Services>>,
    body: Bytes,
) -> Result<Response> {
    let req: Usage = decode(&body)?;
    if !valid(&req.caller.app, req.caller.uid)
        || req.weight < 1
        || req.prompt_tokens < 0
        || req.completion_tokens < 0
    {
        return Err(Error::bad(
            "参数不正确，请检查 app、uid、weight 与 token 字段后重试",
        ));
    }
    if !s.allow(Bucket::App(req.caller.app.clone()), 600) {
        return Ok(deny("60", FREQUENT));
    }
    let [user, global] = timeout(TRANSACTION, charge(&app.pool, req))
        .await
        .map_err(|_| Error::unavailable(BUSY))?
        .map_err(|_| Error::unavailable(BUSY))?;
    Ok(Json(json!({"dailyUser":user,"dailyGlobal":global})).into_response())
}

async fn charge(pool: &MySqlPool, req: Usage) -> sqlx::Result<[i32; 2]> {
    let day = today();
    let user = req.caller.uid.to_string();
    let mut tx = pool.begin().await?;
    let mut counts = [0; 2];
    // Always lock user before global. A charge may cross the daily limit;
    // only the next check rejects it.
    for (i, (scope, subject)) in [("user", user.as_str()), ("global", "")]
        .into_iter()
        .enumerate()
    {
        sqlx::query(
            "INSERT INTO ai_usage (scope,subject,day,`count`,prompt_tokens,completion_tokens)
            VALUES (?,?,?,?,?,?) ON DUPLICATE KEY UPDATE `count`=`count`+VALUES(`count`),
            prompt_tokens=prompt_tokens+VALUES(prompt_tokens),
            completion_tokens=completion_tokens+VALUES(completion_tokens)",
        )
        .bind(scope)
        .bind(subject)
        .bind(&day)
        .bind(req.weight)
        .bind(req.prompt_tokens)
        .bind(req.completion_tokens)
        .execute(&mut *tx)
        .await?;
        counts[i] = sqlx::query_scalar(
            "SELECT `count` FROM ai_usage WHERE scope=? AND subject=? AND day=?",
        )
        .bind(scope)
        .bind(subject)
        .bind(&day)
        .fetch_one(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_fields_are_optional() {
        let old =
            serde_json::from_value::<Usage>(json!({"app":"ExpenseDiary","uid":1234567,"weight":1}))
                .unwrap();
        assert_eq!((old.prompt_tokens, old.completion_tokens), (0, 0));
        let new =
            serde_json::from_value::<Usage>(json!({"app":"CalorieDiary","uid":1234567,"weight":2,
            "promptTokens":12,"completionTokens":8}))
            .unwrap();
        assert_eq!((new.prompt_tokens, new.completion_tokens), (12, 8));
    }
}
