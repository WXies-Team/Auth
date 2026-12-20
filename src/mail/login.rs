use super::*;

pub(crate) async fn notify_login(
    pool: &sqlx::MySqlPool,
    uid: i64,
    sid: i64,
    app: &str,
    ua: &str,
    ip: &str,
) -> Result<()> {
    let account: Option<(String, bool)> =
        sqlx::query_as("SELECT email,login_notify FROM users WHERE id=?")
            .bind(uid)
            .fetch_optional(pool)
            .await?;
    let Some((email, true)) = account else {
        return Ok(());
    };
    let known = sqlx::query_as::<_, (String, String)>(
        "SELECT user_agent,ip FROM sessions WHERE user_id=? AND revoked_at IS NULL AND id<>?",
    )
    .bind(uid)
    .bind(sid)
    .fetch_all(pool)
    .await?;
    let fingerprint = crate::account::sessions::device(ua);
    let device_new = !known
        .iter()
        .any(|(other, _)| crate::account::sessions::device(other) == fingerprint);
    let ip_new = !ip.is_empty() && !known.iter().any(|(_, other)| other == ip);
    if !device_new && !ip_new {
        return Ok(());
    }
    let project = if app.is_empty() {
        "Auth 控制台"
    } else {
        name(app)
    };
    let (title, preheader) = if device_new {
        ("新设备登录", "你的账号刚刚在新设备上登录。")
    } else {
        ("新地点登录", "你的账号刚刚在新地点登录。")
    };
    let msg = Body::new(app, title, preheader)
        .details(&[("设备", &fingerprint), ("项目", project), ("IP", ip)])
        .paragraph("如果不是你本人登录，请立即检查会话并修改密码。")
        .action("检查会话", "https://auth.horatio.cn/web/console/sessions")
        .finish();
    send(pool, &email, msg).await
}
