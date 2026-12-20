use super::*;
use axum::extract::Query;
pub(super) async fn registration_allowed(pool: &MySqlPool) -> Result<()> {
    let raw: Option<String> =
        sqlx::query_scalar("SELECT value FROM app_config WHERE `key`='allow_self_register'")
            .fetch_optional(pool)
            .await?;
    if !crate::enabled(raw.as_deref()) {
        return Err(Error::forbidden("暂未开放自助注册"));
    }
    Ok(())
}
pub(crate) async fn create(
    db: &mut MySqlConnection,
    addr: &str,
    password: Option<&str>,
    created: i64,
) -> Result<i64> {
    for _ in 0..10 {
        let uid = OsRng.gen_range(1_000_000..=9_999_999_i64);
        if uid == ROOT_UID {
            continue;
        }
        match sqlx::query("INSERT INTO users(id,email,password_hash,created_at) VALUES(?,?,?,?)")
            .bind(uid)
            .bind(addr)
            .bind(password)
            .bind(created)
            .execute(&mut *db)
            .await
        {
            Ok(_) => return Ok(uid),
            Err(sqlx::Error::Database(e))
                if e.is_unique_violation() && e.message().contains("PRIMARY") =>
            {
                continue;
            }
            Err(e) => return Err(e.into()),
        }
    }
    Err(busy())
}
pub(super) async fn register(
    State(app): State<App>,
    h: HeaderMap,
    Json(req): Json<Input>,
) -> Result<Response> {
    registration_allowed(&app.pool).await?;
    let addr = email(&req.email)?;
    validate(&req.password)?;
    verify_otp(&app.pool, 0, "register", &addr, &req.code).await?;
    let pw = hash_password(&req.password).await?;
    let mut db = app.pool.begin().await?;
    let uid = create(&mut db, &addr, Some(&pw), now()).await?;
    db.commit().await?;
    record(&app.pool, uid, "register", json!({})).await;
    complete(&app, uid, &h, false).await
}
fn expired() -> Error {
    Error::bad("链接已失效，请联系管理员重新发送")
}
pub(super) async fn invite_info(State(app): State<App>, Query(q): Query<Input>) -> Reply {
    let (addr,project,expires):(String,String,i64)=sqlx::query_as("SELECT email,app,expires_at FROM user_invites WHERE token_hash=? AND revoked_at=0 AND accepted_at=0 AND expires_at>?")
        .bind(hash(&q.token)).bind(now()).fetch_optional(&app.pool).await?.ok_or_else(expired)?;
    Ok(Json(
        json!({"email":addr,"app":project,"appName":if project.is_empty(){""}else{mail::name(&project)},"expiresAt":expires}),
    ))
}
pub(super) async fn invite(
    State(app): State<App>,
    h: HeaderMap,
    Json(req): Json<Input>,
) -> Result<Response> {
    if req.nickname.chars().count() > 64 {
        return Err(Error::bad("昵称过长"));
    }
    let pw = hash_password(&req.password).await?;
    let mut db = app.pool.begin().await?;
    let (id,addr,project,actor):(i64,String,String,i64)=sqlx::query_as("SELECT id,email,app,invited_by FROM user_invites WHERE token_hash=? AND revoked_at=0 AND accepted_at=0 AND expires_at>? FOR UPDATE")
        .bind(hash(&req.token)).bind(now()).fetch_optional(&mut *db).await?.ok_or_else(expired)?;
    let uid = create(&mut db, &addr, Some(&pw), now()).await?;
    sqlx::query("UPDATE user_invites SET accepted_at=? WHERE id=?")
        .bind(now())
        .bind(id)
        .execute(&mut *db)
        .await?;
    if !project.is_empty() {
        sqlx::query("INSERT INTO project_access(app,uid,granted_by,created_at) VALUES(?,?,?,?)")
            .bind(project)
            .bind(uid)
            .bind(actor)
            .bind(now())
            .execute(&mut *db)
            .await?;
    }
    sqlx::query("INSERT INTO user_profile(user_id,nickname,updated_at) VALUES(?,?,?)")
        .bind(uid)
        .bind(req.nickname.trim())
        .bind(now())
        .execute(&mut *db)
        .await?;
    db.commit().await?;
    record(&app.pool, uid, "user.invite_accept", json!({})).await;
    complete(&app, uid, &h, false).await
}
pub(super) async fn setup_info(State(app): State<App>, Query(q): Query<Input>) -> Reply {
    let addr:String=sqlx::query_scalar("SELECT email FROM otp_codes WHERE code_hash=? AND purpose='setup' AND expires_at>? AND used=0")
        .bind(hash(&q.token)).bind(now()).fetch_optional(&app.pool).await?.ok_or_else(expired)?;
    Ok(Json(json!({"email":addr})))
}
pub(crate) async fn invalidate(
    db: &mut MySqlConnection,
    uid: i64,
    keep: i64,
    addr: &str,
) -> Result<()> {
    sqlx::query(
        "UPDATE sessions SET revoked_at=? WHERE user_id=? AND id<>? AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(uid)
    .bind(keep)
    .execute(&mut *db)
    .await?;
    sqlx::query("DELETE FROM trusted_devices WHERE uid=?")
        .bind(uid)
        .execute(&mut *db)
        .await?;
    sqlx::query("DELETE FROM login_states WHERE user_id=?")
        .bind(uid)
        .execute(&mut *db)
        .await?;
    sqlx::query("UPDATE otp_codes SET used=1 WHERE (uid=? OR email=?) AND used=0")
        .bind(uid)
        .bind(addr)
        .execute(db)
        .await?;
    Ok(())
}
async fn save(db: &mut MySqlConnection, uid: i64, addr: &str, pw: &str, keep: i64) -> Result<()> {
    let updated=sqlx::query("UPDATE users SET password_hash=?,password_must_change=0,token_version=token_version+1 WHERE id=? AND email=?")
        .bind(pw).bind(uid).bind(addr).execute(&mut *db).await?;
    if updated.rows_affected() != 1 {
        return Err(expired());
    }
    invalidate(db, uid, keep, addr).await
}
pub(super) async fn setup(State(app): State<App>, Json(req): Json<Input>) -> Reply {
    let pw = hash_password(&req.password).await?;
    let mut db = app.pool.begin().await?;
    let (uid,addr):(i64,String)=sqlx::query_as("SELECT uid,email FROM otp_codes WHERE code_hash=? AND purpose='setup' AND expires_at>? AND used=0 FOR UPDATE")
        .bind(hash(&req.token)).bind(now()).fetch_optional(&mut *db).await?.ok_or_else(expired)?;
    save(&mut db, uid, &addr, &pw, 0).await?;
    db.commit().await?;
    record(&app.pool, uid, "password.reset", json!({"method":"setup"})).await;
    Ok(ok())
}
pub(super) async fn reset(State(app): State<App>, Json(req): Json<Input>) -> Reply {
    let addr = email(&req.email)?;
    validate(&req.password)?;
    let uid = lookup(&app.pool, &addr).await?.ok_or_else(expired)?;
    verify_otp(&app.pool, 0, "reset", &addr, &req.code).await?;
    let pw = hash_password(&req.password).await?;
    let mut db = app.pool.begin().await?;
    save(&mut db, uid, &addr, &pw, 0).await?;
    db.commit().await?;
    record(&app.pool, uid, "password.reset", json!({})).await;
    crate::mail::password_changed_best_effort(&app.pool, &addr).await;
    Ok(ok())
}
async fn update(app: &App, u: &User, new: &str) -> Reply {
    validate(new)?;
    let pw = hash_password(new).await?;
    let mut db = app.pool.begin().await?;
    save(&mut db, u.uid, &u.email, &pw, u.sid).await?;
    db.commit().await?;
    record(&app.pool, u.uid, "password.change", json!({})).await;
    crate::mail::password_changed_best_effort(&app.pool, &u.email).await;
    Ok(ok())
}
pub(super) async fn change_password(
    State(app): State<App>,
    u: User,
    Json(req): Json<Input>,
) -> Reply {
    u.strong()?;
    validate(&req.new_password)?;
    if req.old_password.trim().is_empty() {
        let must =
            sqlx::query_scalar::<_, bool>("SELECT password_must_change FROM users WHERE id=?")
                .bind(u.uid)
                .fetch_optional(&app.pool)
                .await?
                .unwrap_or(false);
        if !must {
            return Err(Error::bad("原密码不正确"));
        }
    } else if check_password(&app.pool, &u.email, &req.old_password).await? != u.uid {
        return Err(Error::unauthorized());
    }
    update(&app, &u, &req.new_password).await
}
pub(super) async fn change_by_code(
    State(app): State<App>,
    u: User,
    Json(req): Json<Input>,
) -> Reply {
    u.strong()?;
    validate(&req.password)?;
    verify_otp(&app.pool, u.uid, "change", &u.email, &req.code).await?;
    update(&app, &u, &req.password).await
}
pub(super) async fn available(pool: &MySqlPool, u: &User, raw: &str) -> Result<String> {
    let addr = email(raw)?;
    if addr == u.email {
        return Err(Error::bad("新邮箱与当前邮箱相同"));
    }
    if lookup(pool, &addr).await?.is_some() {
        return Err(Error::bad("该邮箱已被其他账号使用"));
    }
    Ok(addr)
}
pub(super) async fn change_email(State(app): State<App>, u: User, Json(req): Json<Input>) -> Reply {
    u.strong()?;
    let addr = available(&app.pool, &u, &req.email).await?;
    if check_password(&app.pool, &u.email, &req.password).await? != u.uid {
        return Err(Error::unauthorized());
    }
    verify_otp(&app.pool, u.uid, "email_change", &addr, &req.code).await?;
    let mut db = app.pool.begin().await?;
    let changed = sqlx::query("UPDATE users SET email=? WHERE id=? AND email=?")
        .bind(&addr)
        .bind(u.uid)
        .bind(&u.email)
        .execute(&mut *db)
        .await;
    match changed {
        Ok(v) if v.rows_affected() == 1 => {}
        Ok(_) => return Err(expired()),
        Err(sqlx::Error::Database(e)) if e.is_unique_violation() => {
            return Err(Error::bad("该邮箱已被其他账号使用"));
        }
        Err(e) => return Err(e.into()),
    }
    sqlx::query("UPDATE otp_codes SET used=1 WHERE uid=? AND purpose='email_change' AND used=0")
        .bind(u.uid)
        .execute(&mut *db)
        .await?;
    db.commit().await?;
    record(
        &app.pool,
        u.uid,
        "email.change",
        json!({"newEmail": crate::masked(&addr)}),
    )
    .await;
    crate::mail::email_changed_best_effort(&app.pool, "", &u.email, &addr).await;
    Ok(Json(json!({"email":addr})))
}
