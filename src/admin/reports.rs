use super::*;
use sqlx::Row;
pub(super) async fn sessions(a: Admin, Query(p): Query<Params>) -> Output {
    let apps = a.effective(p.get("app"))?;
    let (limit, offset) = p.page(20, 100);
    let filter = |q: &mut QueryBuilder<MySql>| {
        q.push(" FROM sessions s JOIN users u ON u.id=s.user_id LEFT JOIN user_profile p ON p.user_id=s.user_id WHERE ");
        crate::session::active(q);
        filter_apps(q, "s.app", &apps);
        if !p.get("query").is_empty() {
            q.push(" AND (LOCATE(")
                .push_bind(p.get("query").to_string())
                .push(",u.email)>0 OR u.id=")
                .push_bind(p.num("query"))
                .push(")");
        }
        if !p.get("ip").is_empty() {
            q.push(" AND LOCATE(")
                .push_bind(p.get("ip").to_string())
                .push(",s.ip)=1");
        }
    };
    let mut q = QueryBuilder::new("SELECT COUNT(*),COUNT(DISTINCT u.id)");
    filter(&mut q);
    let (total, users) = q.build_query_as::<(i64, i64)>().fetch_one(a.pool()).await?;
    let mut q = QueryBuilder::new("SELECT s.app,COUNT(*)");
    filter(&mut q);
    q.push(" GROUP BY s.app ORDER BY COUNT(*) DESC");
    let groups = q
        .build_query_as::<(String, i64)>()
        .fetch_all(a.pool())
        .await?
        .into_iter()
        .map(|(name, count)| json!({"name":name,"count":count}))
        .collect::<Vec<_>>();
    let mut q = QueryBuilder::new("SELECT s.ip,COUNT(*)");
    filter(&mut q);
    q.push(" GROUP BY s.ip");
    let mut by_region = HashMap::<String, i64>::new();
    for (ip, n) in q
        .build_query_as::<(String, i64)>()
        .fetch_all(a.pool())
        .await?
    {
        let region = crate::geoip::region(&ip);
        if !region.is_empty() {
            *by_region.entry(region).or_default() += n
        }
    }
    let mut regions = by_region.into_iter().collect::<Vec<_>>();
    regions.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let regions = regions
        .into_iter()
        .map(|(name, count)| json!({"name":name,"count":count}))
        .collect::<Vec<_>>();
    let mut q = QueryBuilder::new(
        "SELECT s.id,s.user_id,u.email,s.app,s.device,s.ip,s.created_at,s.last_seen_at,s.absolute_expires_at,COALESCE(p.nickname,''),COALESCE(p.avatar_color,0)",
    );
    filter(&mut q);
    q.push(" ORDER BY s.last_seen_at DESC,s.id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows = q
        .build_query_as::<(
            i64,
            i64,
            String,
            String,
            String,
            String,
            i64,
            i64,
            i64,
            String,
            i32,
        )>()
        .fetch_all(a.pool())
        .await?;
    let items=rows.into_iter().map(|(id,uid,email,app,device,ip,created,last,expires,name,color)|json!({"id":id.to_string(),"uid":uid,"email":email,"app":app,"device":device,"ip":ip,
        "createdAt":created,"lastSeenAt":last,"expiresAt":expires,"nickname":name,"avatarColor":color,"ipRegion":crate::geoip::region(&ip)})).collect::<Vec<_>>();
    a.finish(
        json!({"total":total,"totalUsers":users,"apps":groups,"regions":regions,"items":items}),
    )
    .await
}
pub(super) async fn kick(a: Admin, Path(sid): Path<i64>) -> Output {
    let row: Option<(i64, String)> = sqlx::query_as("SELECT user_id,app FROM sessions WHERE id=?")
        .bind(sid)
        .fetch_optional(a.pool())
        .await?;
    let Some((uid, app)) = row else {
        return a.ok().await;
    };
    if !a.can(&app) || uid == ROOT_UID && a.user.uid != ROOT_UID {
        return Err(Error::forbidden(DENIED));
    }
    sqlx::query("UPDATE sessions SET revoked_at=? WHERE id=? AND revoked_at IS NULL")
        .bind(now())
        .bind(sid)
        .execute(a.pool())
        .await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.session.revoke",
        Some(uid),
        json!({"app":app,"session":sid.to_string()}),
    )
    .await?;
    a.ok().await
}
fn csv(value: &str) -> String {
    let prefix = if value.trim_start().starts_with(['=', '-', '+', '@']) {
        "'"
    } else {
        ""
    };
    format!("\"{prefix}{}\"", value.replace('"', "\"\""))
}
pub(super) async fn logs(a: Admin, Query(p): Query<Params>) -> Result<Response> {
    let apps = a.effective(p.get("app"))?;
    let export = p.get("format") == "csv";
    let (limit, offset) = if export { (5000, 0) } else { p.page(50, 100) };
    let mut q = QueryBuilder::new("SELECT *,COUNT(*) OVER() AS total FROM audit_logs WHERE 1=1");
    filter_apps(
        &mut q,
        "JSON_UNQUOTE(JSON_EXTRACT(IF(JSON_VALID(detail),detail,'{}'),'$.app'))",
        &apps,
    );
    if !p.get("action").is_empty() {
        q.push(" AND action=").push_bind(p.get("action"));
    }
    if matches!(p.get("result"), "ok" | "fail") {
        q.push(" AND result=").push_bind(p.get("result"));
    }
    if !p.get("ip").is_empty() {
        let ip: String = p.get("ip").replace(['%', '_'], "");
        q.push(" AND ip LIKE ").push_bind(format!("{ip}%"));
    }
    for (key, test) in [("from", "ts>="), ("to", "ts<=")] {
        if p.num(key) > 0 {
            q.push(" AND ").push(test).push_bind(p.num(key));
        }
    }
    if !p.get("actor").is_empty() {
        q.push(" AND (actor_uid=")
            .push_bind(p.num("actor"))
            .push(" OR LOCATE(")
            .push_bind(p.get("actor"))
            .push(",actor_email)>0)");
    }
    if !p.get("target").is_empty() {
        q.push(" AND target_uid=").push_bind(p.num("target"));
    }
    q.push(" ORDER BY ts DESC,id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows = q.build().fetch_all(a.pool()).await?;
    let mut items = vec![];
    let mut total = 0_i64;
    for r in rows {
        total = r.try_get("total")?;
        let raw: Option<String> = r.try_get("detail")?;
        let detail = raw.and_then(|s| serde_json::from_str::<Value>(&s).ok());
        items.push(json!({"id":r.try_get::<i64,_>("id")?,"ts":r.try_get::<i64,_>("ts")?,"action":r.try_get::<String,_>("action")?,
            "actorUid":r.try_get::<Option<i64>,_>("actor_uid")?,"actorEmail":r.try_get::<String,_>("actor_email")?,
            "targetUid":r.try_get::<Option<i64>,_>("target_uid")?,"result":r.try_get::<String,_>("result")?,
            "ip":r.try_get::<String,_>("ip")?,"userAgent":r.try_get::<String,_>("user_agent")?,"detail":detail}));
    }
    audit(
        a.pool(),
        a.user.uid,
        "admin.audit.view",
        None,
        json!({"export":export}),
    )
    .await?;
    if export {
        let keys = [
            "id",
            "ts",
            "actorUid",
            "actorEmail",
            "action",
            "result",
            "targetUid",
            "ip",
            "userAgent",
            "detail",
        ];
        let mut data = format!("\u{feff}{}\r\n", keys.join(","));
        for item in items {
            data.push_str(
                &keys
                    .iter()
                    .map(|k| match &item[k] {
                        Value::String(s) => csv(s),
                        v => csv(&v.to_string()),
                    })
                    .collect::<Vec<_>>()
                    .join(","),
            );
            data.push_str("\r\n");
        }
        return Ok((
            [
                (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
                (
                    header::CONTENT_DISPOSITION,
                    "attachment; filename=audit.csv",
                ),
            ],
            data,
        )
            .into_response());
    }
    Ok(a.finish(json!({"items":items,"total":total}))
        .await?
        .into_response())
}
pub(super) async fn usage(a: Admin, Query(p): Query<Params>) -> Output {
    let apps = a.effective(p.get("app"))?;
    let n = match p.num("days") {
        0 => 30,
        d => d.clamp(1, 90),
    };
    let today = chrono::Local::now().date_naive();
    let dates = (0..n.max(2))
        .rev()
        .map(|i| (today - chrono::Duration::days(i)).to_string())
        .collect::<Vec<_>>();
    let mut q = QueryBuilder::new(
        "SELECT u.id,u.email,t.day,t.`count` FROM ai_usage t LEFT JOIN users u ON CAST(u.id AS BINARY)=t.subject WHERE t.scope='user' AND t.day>=",
    );
    q.push_bind(&dates[0]);
    if !apps.is_empty() {
        q.push(" AND EXISTS(SELECT 1 FROM sessions WHERE user_id=u.id");
        filter_apps(&mut q, "app", &apps);
        q.push(")");
    }
    let rows = q
        .build_query_as::<(Option<i64>, Option<String>, String, i32)>()
        .fetch_all(a.pool())
        .await?
        .into_iter()
        .filter_map(|(uid, email, date, count)| {
            let uid = uid?;
            Some((uid, email.unwrap_or_default(), date, count))
        })
        .collect::<Vec<_>>();
    let cfg=sqlx::query_as::<_,(String,String)>("SELECT `key`,value FROM app_config WHERE `key` IN ('ai_daily_per_user','ai_daily_global','ai_rate_per_minute','ai_concurrency') AND value<>''").fetch_all(a.pool()).await?.into_iter().collect::<HashMap<_,_>>();
    let limit = |k: &str, default: i64| cfg.get(k).and_then(|v| v.parse().ok()).unwrap_or(default);
    let mut counts = HashMap::<String, i64>::new();
    let mut people = HashMap::<i64, (String, i64, i64)>::new();
    for (uid, email, date, count) in rows {
        *counts.entry(date.clone()).or_default() += i64::from(count);
        if date < dates[dates.len() - n as usize] {
            continue;
        }
        let person = people.entry(uid).or_insert((email, 0, 0));
        person.1 += i64::from(count);
        if date == *dates.last().unwrap() {
            person.2 += i64::from(count)
        }
    }
    let days = dates
        .iter()
        .skip(dates.len() - n as usize)
        .map(|d| json!({"date":d,"count":counts.get(d).copied().unwrap_or_default()}))
        .collect::<Vec<_>>();
    let total = people.values().map(|r| r.1).sum::<i64>().max(1);
    let active = people.values().filter(|r| r.2 > 0).count();
    let mut users = people.into_iter().collect::<Vec<_>>();
    users.sort_by_key(|(_, r)| std::cmp::Reverse(r.1));
    let users=users.into_iter().take(100).map(|(uid,(email,range,used))|json!({"uid":uid,"email":email,"range":range,"today":used,"share":range as f64/total as f64,"limitToday":limit("ai_daily_per_user",500)})).collect::<Vec<_>>();
    let global = if a.platform() {
        let used = sqlx::query_scalar::<_, i32>(
            "SELECT `count` FROM ai_usage WHERE scope='global' AND subject='' AND day=?",
        )
        .bind(today.to_string())
        .fetch_optional(a.pool())
        .await?
        .unwrap_or_default();
        Some(json!({"used":used,"limit":limit("ai_daily_global",5000)}))
    } else {
        None
    };
    a.finish(json!({"today":counts.get(&today.to_string()).copied().unwrap_or_default(),"yesterday":counts.get(&dates[dates.len()-2]).copied().unwrap_or_default(),
        "activeToday":active,"days":days,"global":global,"defaultsUsed":4-cfg.len(),"users":users})).await
}
