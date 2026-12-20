use super::*;
#[derive(Deserialize)]
pub(super) struct Invite {
    email: String,
    #[serde(default)]
    app: String,
}
fn authorize(a: &Admin, app: &str) -> Result<()> {
    if app.is_empty() {
        a.require_super()
    } else {
        a.project(app)
    }
}
pub(super) async fn list(a: Admin, Query(p): Query<Params>) -> Output {
    if !a.platform() && a.apps.is_empty() {
        return a.finish(json!({"invites":[]})).await;
    }
    let apps = a.effective("")?;
    let mut q = QueryBuilder::new(
        "SELECT id,email,app,created_at,expires_at,accepted_at,revoked_at FROM user_invites WHERE LOCATE(",
    );
    q.push_bind(p.get("query")).push(",email)>0");
    filter_apps(&mut q, "app", &apps);
    q.push(" ORDER BY created_at DESC LIMIT 100");
    let rows = q
        .build_query_as::<(i64, String, String, i64, i64, i64, i64)>()
        .fetch_all(a.pool())
        .await?;
    let invites=rows.into_iter().map(|(id,email,app,created,expires,accepted,revoked)|{
        let state=if accepted>0{"accepted"}else if revoked>0{"revoked"}else if expires<=now(){"expired"}else{"pending"};
        json!({"id":id.to_string(),"email":email,"app":app,"createdAt":created,"expiresAt":expires,"state":state})
    }).collect::<Vec<_>>();
    a.finish(json!({"invites":invites})).await
}
async fn deliver(a: &Admin, addr: &str, raw: &str) -> Result<()> {
    mail::send(
        a.pool(),
        addr,
        message(
            "账号邀请",
            &format!(
                "请在 24 小时内打开以下链接设置密码：\n{}/web/invite?token={raw}",
                crate::ISSUER
            ),
        ),
    )
    .await
}
pub(super) async fn create(a: Admin, Json(req): Json<Invite>) -> Output {
    authorize(&a, &req.app)?;
    let addr = email(&req.email)?;
    let raw = token();
    let mut tx = a.pool().begin().await?;
    if sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email=?")
        .bind(&addr)
        .fetch_optional(&mut *tx)
        .await?
        .is_some()
    {
        return Err(Error::bad("邮箱已注册，请直接授予项目权限"));
    }
    sqlx::query("UPDATE user_invites SET revoked_at=? WHERE email=? AND app=? AND accepted_at=0 AND revoked_at=0").bind(now()).bind(&addr).bind(&req.app).execute(&mut *tx).await?;
    let key = id();
    let expires = now() + DAY;
    sqlx::query("INSERT INTO user_invites(id,email,app,invited_by,token_hash,created_at,expires_at) VALUES(?,?,?,?,?,?,?)")
        .bind(key).bind(&addr).bind(&req.app).bind(a.user.uid).bind(hash(&raw)).bind(now()).bind(expires).execute(&mut *tx).await?;
    tx.commit().await?;
    if let Err(e) = deliver(&a, &addr, &raw).await {
        eprintln!("邀请邮件发送失败 status={}", e.status);
    }
    audit(
        a.pool(),
        a.user.uid,
        "user.invite",
        None,
        json!({"app":req.app,"email":masked(&addr)}),
    )
    .await?;
    a.finish(json!({"ok":true,"id":key.to_string(),"expiresAt":expires}))
        .await
}
async fn change(a: Admin, key: i64, resend: bool) -> Output {
    let mut tx = a.pool().begin().await?;
    let (addr, app, accepted, revoked): (String, String, i64, i64) = sqlx::query_as(
        "SELECT email,app,accepted_at,revoked_at FROM user_invites WHERE id=? FOR UPDATE",
    )
    .bind(key)
    .fetch_one(&mut *tx)
    .await?;
    authorize(&a, &app)?;
    if accepted > 0 {
        return Err(Error::bad("邀请已被接受，无法更改"));
    }
    if resend {
        if revoked > 0 {
            return Err(Error::bad("邀请已撤销，无法重发"));
        }
        let raw = token();
        sqlx::query("UPDATE user_invites SET token_hash=?,created_at=?,expires_at=? WHERE id=? AND revoked_at=0 AND accepted_at=0")
            .bind(hash(&raw))
            .bind(now())
            .bind(now() + DAY)
            .bind(key)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        if let Err(e) = deliver(&a, &addr, &raw).await {
            eprintln!("邀请邮件重发失败 status={}", e.status);
        }
        audit(
            a.pool(),
            a.user.uid,
            "user.invite_resend",
            None,
            json!({"app":app,"email":masked(&addr)}),
        )
        .await?;
        return a.ok().await;
    }
    if revoked == 0 {
        sqlx::query("UPDATE user_invites SET revoked_at=? WHERE id=? AND revoked_at=0")
            .bind(now())
            .bind(key)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        "user.invite_revoke",
        None,
        json!({"app":app,"email":masked(&addr)}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn revoke(a: Admin, Path(key): Path<i64>) -> Output {
    change(a, key, false).await
}
pub(super) async fn resend(a: Admin, Path(key): Path<i64>) -> Output {
    change(a, key, true).await
}
