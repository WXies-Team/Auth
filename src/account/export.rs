use super::*;
use axum::extract::Query;

#[derive(Deserialize)]
pub(super) struct Page {
    limit: Option<u32>,
    offset: Option<u32>,
}
async fn log(pool: &MySqlPool, uid: i64, limit: u32, offset: u32) -> Result<Vec<Value>> {
    let rows=sqlx::query_as::<_,(i64,i64,String,String,String,String)>("SELECT id,ts,action,result,IF(actor_uid=?,ip,''),IF(actor_uid=?,user_agent,'') FROM audit_logs WHERE actor_uid=? OR target_uid=? ORDER BY ts DESC,id DESC LIMIT ? OFFSET ?")
        .bind(uid).bind(uid).bind(uid).bind(uid).bind(limit).bind(offset).fetch_all(pool).await?;
    Ok(rows.into_iter().map(|(id,ts,action,result,ip,ua)|json!({"id":id.to_string(),"ts":ts,"action":action,"result":result,"ip":ip,"userAgent":ua})).collect())
}
pub(super) async fn activity(
    State(app): State<App>,
    u: User,
    Query(q): Query<Page>,
) -> Result<Json<Value>> {
    let total: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? OR target_uid=?")
            .bind(u.uid)
            .bind(u.uid)
            .fetch_one(&app.pool)
            .await?;
    let items = log(
        &app.pool,
        u.uid,
        q.limit.unwrap_or(20).clamp(1, 100),
        q.offset.unwrap_or_default(),
    )
    .await?;
    Ok(Json(json!({"total":total,"items":items})))
}
pub(super) async fn download(State(app): State<App>, u: User) -> Result<Json<Value>> {
    u.strong()?;
    let created: i64 = sqlx::query_scalar("SELECT created_at FROM users WHERE id=?")
        .bind(u.uid)
        .fetch_one(&app.pool)
        .await?;
    let passkeys = sqlx::query_as::<_, (String, i64, Option<i64>)>(
        "SELECT name,created_at,last_used_at FROM passkeys WHERE user_id=?",
    )
    .bind(u.uid)
    .fetch_all(&app.pool)
    .await?
    .into_iter()
    .map(|(name, created, last)| json!({"name":name,"createdAt":created,"lastUsedAt":last}))
    .collect::<Vec<_>>();
    let profile = profile(&app.pool, u.uid).await?;
    let sessions = sessions::rows(&app.pool, u.uid, u.sid, None).await?;
    let connected = apps(&app.pool, u.uid).await?;
    let events = log(&app.pool, u.uid, 1000, 0).await?;
    record(&app.pool, u.uid, "account.export", None, json!({})).await;
    Ok(Json(
        json!({"uid":u.uid,"email":u.email,"createdAt":created,"exportedAt":now(),"profile":profile,"sessions":sessions,"passkeys":passkeys,"totpEnabled":u.totp,"connectedApps":connected,"securityLog":events}),
    ))
}
