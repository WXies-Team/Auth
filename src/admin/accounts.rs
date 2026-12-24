use super::*;
use crate::login;
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Input {
    role: String,
    app: String,
    op: String,
    mode: String,
    password: String,
    force_change: bool,
    notify: bool,
    reason: String,
    email: String,
    avatar: bool,
    nickname: bool,
    until: i64,
    kind: String,
    uids: Vec<i64>,
}
async fn editable(a: &Admin, uid: i64) -> Result<String> {
    let addr = a.target(uid, true).await?;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id=?")
        .bind(uid)
        .fetch_one(a.pool())
        .await?;
    if uid == a.user.uid
        || role == "super" && a.user.uid != ROOT_UID
        || role == "admin" && !a.platform()
    {
        return Err(Error::forbidden("不能修改该管理员账号"));
    }
    Ok(addr)
}
pub(super) async fn role(a: Admin, Path(uid): Path<i64>, Json(r): Json<Input>) -> Output {
    a.require_super()?;
    if a.user.uid != ROOT_UID || uid == ROOT_UID {
        return Err(Error::forbidden("仅根管理员可调整其他账号的平台角色"));
    }
    if !matches!(r.role.as_str(), "user" | "super") {
        return Err(Error::bad("角色无效"));
    }
    let mut tx = a.pool().begin().await?;
    let old: String = sqlx::query_scalar("SELECT role FROM users WHERE id=? FOR UPDATE")
        .bind(uid)
        .fetch_one(&mut *tx)
        .await?;
    if old == "admin" && r.role == "user" {
        let scopes: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM admin_scopes WHERE uid=?")
            .bind(uid)
            .fetch_one(&mut *tx)
            .await?;
        if scopes > 0 {
            return Err(Error::bad("请在项目访问页回收项目权限"));
        }
    }
    sqlx::query("UPDATE users SET role=? WHERE id=?")
        .bind(&r.role)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM admin_scopes WHERE uid=?")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.role.change",
        Some(uid),
        json!({"role":r.role}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn scope(a: Admin, Path(uid): Path<i64>, Json(r): Json<Input>) -> Output {
    a.require_super()?;
    a.project(&r.app)?;
    let mut tx = a.pool().begin().await?;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id=? FOR UPDATE")
        .bind(uid)
        .fetch_one(&mut *tx)
        .await?;
    if role == "super" || uid == ROOT_UID {
        return Err(Error::forbidden("平台管理员不需要单独授权"));
    }
    match r.op.as_str(){
        "grant"=>sqlx::query("INSERT INTO admin_scopes(uid,app,granted_by,granted_at) VALUES(?,?,?,?) ON DUPLICATE KEY UPDATE granted_by=VALUES(granted_by)").bind(uid).bind(&r.app).bind(a.user.uid).bind(now()).execute(&mut *tx).await?,
        "revoke"=>sqlx::query("DELETE FROM admin_scopes WHERE uid=? AND app=?").bind(uid).bind(&r.app).execute(&mut *tx).await?,
        _=>return Err(Error::bad("授权操作无效"))
    };
    sqlx::query("UPDATE users SET role=IF(EXISTS(SELECT 1 FROM admin_scopes WHERE uid=?),'admin','user') WHERE id=?").bind(uid).bind(uid).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        &format!("admin.role.{}", r.op),
        Some(uid),
        json!({"app":r.app}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn impersonate(
    a: Admin,
    Path(uid): Path<i64>,
    Json(r): Json<Input>,
) -> Result<Response> {
    a.require_super()?;
    let reason = r.reason.trim();
    if reason.chars().count() < 4 || reason.chars().count() > 200 {
        return Err(Error::bad("请填写模拟原因（4 至 200 个字），会写入审计"));
    }
    editable(&a, uid).await?;
    let headers = crate::session::impersonate(&a.state, &a.user, uid).await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.impersonate",
        Some(uid),
        json!({"reason":reason}),
    )
    .await?;
    Ok((headers, Json(json!({"ok":true}))).into_response())
}
async fn kick(a: &Admin, uid: i64) -> Result<()> {
    if !a.platform() && !a.visible(uid, true).await? {
        return Err(Error::forbidden("当前账号没有该用户的管理权限"));
    }
    a.target(uid, false).await?;
    sqlx::query("UPDATE sessions SET revoked_at=? WHERE user_id=? AND revoked_at IS NULL")
        .bind(now())
        .bind(uid)
        .execute(a.pool())
        .await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.user.session_revoke",
        Some(uid),
        json!({}),
    )
    .await
}
pub(super) async fn revoke(a: Admin, Path(uid): Path<i64>) -> Output {
    kick(&a, uid).await?;
    a.ok().await
}
async fn reset(a: &Admin, uid: i64, r: &Input) -> Result<String> {
    let addr = editable(a, uid).await?;
    let temporary = match r.mode.as_str() {
        "generate" => token(),
        "manual" => {
            if r.password.trim().is_empty() {
                return Err(Error::bad("请输入要设置的密码，或改用自动生成"));
            }
            let classes = [
                r.password.chars().any(char::is_uppercase),
                r.password.chars().any(char::is_lowercase),
                r.password.chars().any(char::is_numeric),
                r.password.chars().any(|c| !c.is_alphanumeric()),
            ]
            .into_iter()
            .filter(|v| *v)
            .count();
            if classes < 2 {
                return Err(Error::bad("密码不能是单一类型字符，请混合字母与数字后重试"));
            }
            r.password.clone()
        }
        _ => return Err(Error::bad("请选择密码重置方式")),
    };
    let digest = login::hash_password(&temporary).await?;
    let mut raw = None;
    let mut tx = a.pool().begin().await?;
    sqlx::query("UPDATE users SET password_hash=?,password_must_change=?,token_version=token_version+1 WHERE id=?").bind(digest).bind(r.force_change).bind(uid).execute(&mut *tx).await?;
    login::invalidate(&mut tx, uid, 0, &addr).await?;
    if r.notify {
        let value = token();
        sqlx::query("INSERT INTO otp_codes(uid,email,purpose,code_hash,created_at,last_sent_at,expires_at) VALUES(?,?,'setup',?,?,?,?)")
            .bind(uid).bind(&addr).bind(hash(&value)).bind(now()).bind(now()).bind(now()+3600000).execute(&mut *tx).await?;
        raw = Some(value);
    }
    tx.commit().await?;
    if let Some(raw) = raw {
        mail::best_effort(
            a.pool(),
            &addr,
            message(
                "重新设置密码",
                &format!("管理员已重置密码。请在 1 小时内打开链接设置新密码：\n{}/web/setup-password?token={raw}", crate::ISSUER),
            ),
        )
        .await;
    }
    audit(
        a.pool(),
        a.user.uid,
        "password.reset",
        Some(uid),
        json!({"reason":r.reason,"mode":r.mode}),
    )
    .await?;
    Ok(if r.mode == "generate" {
        temporary
    } else {
        String::new()
    })
}
pub(super) async fn password(a: Admin, Path(uid): Path<i64>, Json(r): Json<Input>) -> Output {
    let pw = reset(&a, uid, &r).await?;
    a.finish(json!({"temporaryPassword":pw})).await
}
pub(super) async fn change_email(a: Admin, Path(uid): Path<i64>, Json(r): Json<Input>) -> Output {
    let old = editable(&a, uid).await?;
    let new = email(&r.email)?;
    if new == old {
        return Err(Error::bad("邮箱未变化"));
    }
    if sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email=?")
        .bind(&new)
        .fetch_optional(a.pool())
        .await?
        .is_some()
    {
        return Err(Error::bad("该邮箱已被其他账号使用"));
    }
    let mut tx = a.pool().begin().await?;
    let updated = sqlx::query("UPDATE users SET email=? WHERE id=? AND email=?")
        .bind(&new)
        .bind(uid)
        .bind(&old)
        .execute(&mut *tx)
        .await;
    match updated {
        Ok(v) if v.rows_affected() == 1 => {}
        Ok(_) => return Err(Error::bad("邮箱已发生变化")),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error::bad("该邮箱已被其他账号使用"));
        }
        Err(e) => return Err(e.into()),
    }
    sqlx::query("UPDATE otp_codes SET used=1 WHERE uid=? AND purpose='email_change' AND used=0")
        .bind(uid)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        "user.email_change",
        Some(uid),
        json!({"reason":r.reason,"oldEmail":masked(&old),"newEmail":masked(&new)}),
    )
    .await?;
    mail::admin_email_changed_best_effort(a.pool(), &old, &new).await;
    a.ok().await
}
pub(super) async fn profile(a: Admin, Path(uid): Path<i64>, Json(r): Json<Input>) -> Output {
    editable(&a, uid).await?;
    if !r.avatar && !r.nickname {
        return Err(Error::bad("请先选择重置项目"));
    }
    sqlx::query("UPDATE user_profile SET nickname=IF(?,'',nickname),avatar_color=IF(?,0,avatar_color),avatar_image=IF(?,NULL,avatar_image),updated_at=? WHERE user_id=?")
        .bind(r.nickname).bind(r.avatar).bind(r.avatar).bind(now()).bind(uid).execute(a.pool()).await?;
    audit(
        a.pool(),
        a.user.uid,
        "user.profile_reset",
        Some(uid),
        json!({"avatar":r.avatar,"nickname":r.nickname}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn mfa(a: Admin, Path(uid): Path<i64>) -> Output {
    a.require_super()?;
    let addr = editable(&a, uid).await?;
    let mut tx = a.pool().begin().await?;
    for table in [
        "totp_factors",
        "recovery_codes",
        "webauthn_challenges",
        "passkeys",
    ] {
        sqlx::query(&format!("DELETE FROM {table} WHERE user_id=?"))
            .bind(uid)
            .execute(&mut *tx)
            .await?;
    }
    login::invalidate(&mut tx, uid, 0, &addr).await?;
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.mfa.reset",
        Some(uid),
        json!({}),
    )
    .await?;
    notify(
        a.pool(),
        &addr,
        "两步验证已重置",
        "管理员已重置账号的验证方式，请登录后重新绑定。",
    )
    .await;
    a.ok().await
}
async fn restrict(a: &Admin, uid: i64, r: &Input, on: bool) -> Result<()> {
    if r.app == "*" {
        a.require_super()?
    } else {
        a.project(&r.app)?
    }
    a.target(uid, false).await?;
    if uid == a.user.uid || uid == ROOT_UID {
        return Err(Error::forbidden("不能封禁当前账号或根管理员"));
    }
    let mut tx = a.pool().begin().await?;
    if on {
        if r.until != 0 && r.until <= now() || r.reason.chars().count() > 255 {
            return Err(Error::bad("封禁时间或原因无效"));
        }
        sqlx::query("INSERT INTO user_bans(uid,app,until_ms,reason,banned_by,created_at) VALUES(?,?,?,?,?,?) ON DUPLICATE KEY UPDATE until_ms=VALUES(until_ms),reason=VALUES(reason),banned_by=VALUES(banned_by),created_at=VALUES(created_at)")
            .bind(uid).bind(&r.app).bind(r.until).bind(&r.reason).bind(a.user.uid).bind(now()).execute(&mut *tx).await?;
        sqlx::query("UPDATE sessions SET revoked_at=? WHERE user_id=? AND (?='*' OR app=?) AND revoked_at IS NULL").bind(now()).bind(uid).bind(&r.app).bind(&r.app).execute(&mut *tx).await?;
        if r.app == "*" {
            sqlx::query("DELETE FROM trusted_devices WHERE uid=?")
                .bind(uid)
                .execute(&mut *tx)
                .await?;
        }
    } else {
        sqlx::query("DELETE FROM user_bans WHERE uid=? AND app=?")
            .bind(uid)
            .bind(&r.app)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        if on { "user.ban" } else { "user.unban" },
        Some(uid),
        json!({"app":r.app,"reason":r.reason}),
    )
    .await
}
pub(super) async fn ban(
    a: Admin,
    Path(uid): Path<i64>,
    method: Method,
    Json(r): Json<Input>,
) -> Output {
    restrict(&a, uid, &r, method == Method::POST).await?;
    a.ok().await
}
pub(super) async fn bulk(a: Admin, Json(mut r): Json<Input>) -> Output {
    if !matches!(
        r.kind.as_str(),
        "ban" | "unban" | "password_reset" | "session_revoke"
    ) {
        return Err(Error::bad("批量操作无效"));
    }
    let mut seen = std::collections::HashSet::new();
    let uids: Vec<i64> = r
        .uids
        .iter()
        .copied()
        .filter(|uid| *uid > 0 && seen.insert(*uid))
        .collect();
    if uids.is_empty() || uids.len() > 100 {
        return Err(Error::bad("请一次选择 1 至 100 个账号"));
    }
    r.mode = "generate".into();
    r.force_change = true;
    r.notify = true;
    let mut failed = 0;
    let mut items = vec![];
    for &uid in &uids {
        let result = match r.kind.as_str() {
            "ban" | "unban" => restrict(&a, uid, &r, r.kind == "ban").await,
            "password_reset" => reset(&a, uid, &r).await.map(|_| ()),
            "session_revoke" => kick(&a, uid).await,
            _ => unreachable!(),
        };
        let ok = result.is_ok();
        if !ok {
            failed += 1;
        }
        items.push(json!({"uid":uid,"ok":ok}));
    }
    let succeeded = uids.len() - failed;
    audit(
        a.pool(),
        a.user.uid,
        "admin.bulk_action",
        None,
        json!({"kind":r.kind,"total":uids.len(),"succeeded":succeeded,"failed":failed}),
    )
    .await?;
    a.finish(json!({"succeeded":succeeded,"failed":failed,"total":uids.len(),"items":items}))
        .await
}
