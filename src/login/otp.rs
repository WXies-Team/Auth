use super::*;
use mail::Purpose;

pub(super) async fn register_code(State(app): State<App>, Json(req): Json<Input>) -> Reply {
    account::registration_allowed(&app.pool).await?;
    public(&app.pool, &req.email, "register", "").await
}

pub(super) async fn send_code(State(app): State<App>, Json(req): Json<Input>) -> Reply {
    public(&app.pool, &req.email, &req.purpose, &req.app).await
}

async fn public(pool: &MySqlPool, raw: &str, purpose: &str, brand: &str) -> Reply {
    if !matches!(
        brand,
        "" | "CalorieDiary" | "ExpenseDiary" | "Shortener" | "EPassportForMikey"
    ) {
        return Err(Error::bad("参数不正确"));
    }
    let addr = email(raw)?;
    let uid = lookup(pool, &addr).await?;
    let kind = match (purpose, uid) {
        ("register", Some(_)) => return Err(Error::bad("该邮箱已注册，请直接登录")),
        ("register", None) => Purpose::Register,
        ("reset" | "delete", None) => return Err(Error::bad("该邮箱尚未注册")),
        ("login" | "login_2fa", None) => return Err(Error::bad("邮箱未注册，请先注册")),
        ("login", Some(_)) => Purpose::Login,
        ("reset", Some(_)) => Purpose::ResetPassword,
        ("delete", Some(_)) => Purpose::DeleteAccount,
        ("login_2fa", Some(uid)) => {
            if !factor::enabled(pool, uid).await? {
                return Err(Error::bad("该账号未开启两步验证"));
            }
            Purpose::SecondFactor
        }
        _ => return Err(Error::bad("参数不正确")),
    };
    send(pool, 0, &addr, purpose, kind, brand).await
}

pub(super) async fn change_code(State(app): State<App>, user: User) -> Reply {
    let addr: String = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
        .bind(user.uid)
        .fetch_one(&app.pool)
        .await?;
    send(
        &app.pool,
        user.uid,
        &addr,
        "change",
        Purpose::ChangePassword,
        &user.app,
    )
    .await
}

pub(super) async fn email_code(
    State(app): State<App>,
    user: User,
    Json(req): Json<Input>,
) -> Reply {
    let addr = account::available(&app.pool, &user, &req.email).await?;
    send(
        &app.pool,
        user.uid,
        &addr,
        "email_change",
        Purpose::ChangeEmail,
        &user.app,
    )
    .await
}

async fn send(
    pool: &MySqlPool,
    uid: i64,
    addr: &str,
    purpose: &str,
    kind: Purpose,
    brand: &str,
) -> Reply {
    let code = format!("{:06}", OsRng.gen_range(0..1_000_000));
    let message = mail::verification(brand, kind, &code).ok_or_else(busy)?;
    let row = issue(pool, uid, addr, purpose, &code).await?;
    if let Err(e) = mail::send(pool, addr, message).await {
        sqlx::query("UPDATE otp_codes SET used=1 WHERE email=? AND purpose=? AND uid=? AND used=0 AND id<=?")
            .bind(addr).bind(purpose).bind(uid).bind(row).execute(pool).await?;
        return Err(e);
    }
    Ok(ok())
}

async fn issue(pool: &MySqlPool, uid: i64, addr: &str, purpose: &str, code: &str) -> Result<u64> {
    let mut conn = pool.acquire().await?;
    // 命名锁属于物理连接；取消或异常退出时不能把持锁连接交回池。
    conn.close_on_drop();
    let key = format!("auth_otp_{}", &hash(addr)[..32]);
    let got: Option<i64> = sqlx::query_scalar("SELECT CAST(GET_LOCK(?,5) AS SIGNED)")
        .bind(&key)
        .fetch_one(&mut *conn)
        .await?;
    if got != Some(1) {
        return Err(busy());
    }
    let t = now();
    let start = chrono::Local::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .and_then(|v| v.and_local_timezone(chrono::Local).earliest())
        .ok_or_else(busy)?
        .timestamp_millis();
    let (last,day,total)=sqlx::query_as::<_,(Option<i64>,i64,i64)>(
        "SELECT MAX(IF(used=0,last_sent_at,NULL)), COUNT(IF(used=0 AND purpose=? AND created_at>=?,1,NULL)), COUNT(IF(created_at>=?,1,NULL)) FROM otp_codes WHERE email=?")
        .bind(purpose).bind(start).bind(start).bind(addr).fetch_one(&mut *conn).await?;
    if total >= 15 || day >= 10 {
        return Err(Error::limited("今日验证码发送次数已达上限，请明天再试"));
    }
    if let Some(last) = last
        && t - last < 60_000
    {
        return Err(Error::limited(&format!(
            "发送过于频繁，请 {} 秒后再试",
            (60_000 + last - t + 999) / 1000
        )));
    }
    let row=sqlx::query("INSERT INTO otp_codes(email,purpose,code_hash,expires_at,created_at,last_sent_at,uid) VALUES(?,?,?,?,?,?,?)")
        .bind(addr).bind(purpose).bind(hash(code)).bind(t+300_000).bind(t).bind(t).bind(uid)
        .execute(&mut *conn).await?.last_insert_id();
    sqlx::query("SELECT RELEASE_LOCK(?)")
        .bind(key)
        .execute(&mut *conn)
        .await?;
    Ok(row)
}

pub(crate) async fn verify_otp(
    pool: &MySqlPool,
    uid: i64,
    purpose: &str,
    email: &str,
    code: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    let result = consume(&mut tx, uid, purpose, email, code).await;
    // 输错也要提交计数；数据库异常则回滚。
    if result.as_ref().is_err_and(|e| e.status.is_server_error()) {
        return result;
    }
    tx.commit().await?;
    result
}

pub(super) async fn consume(
    conn: &mut MySqlConnection,
    uid: i64,
    purpose: &str,
    addr: &str,
    code: &str,
) -> Result<()> {
    if code.is_empty() {
        return Err(Error::bad("请先获取验证码"));
    }
    let expired = || Error::bad("验证码已过期，请重新获取");
    let (id,stored,expires,attempts)=sqlx::query_as::<_,(i32,String,i64,i32)>(
        "SELECT id,code_hash,expires_at,attempts FROM otp_codes WHERE email=? AND purpose=? AND uid=? AND used=0 ORDER BY id DESC LIMIT 1 FOR UPDATE")
        .bind(addr).bind(purpose).bind(uid).fetch_optional(&mut *conn).await?.ok_or_else(expired)?;
    let result = if expires < now() || attempts >= 5 {
        Err(expired())
    } else if !bool::from(stored.as_bytes().ct_eq(hash(code).as_bytes())) {
        sqlx::query("UPDATE otp_codes SET attempts=attempts+1 WHERE id=?")
            .bind(id)
            .execute(&mut *conn)
            .await?;
        if attempts < 4 {
            return Err(Error::bad("验证码错误，请重新输入"));
        }
        Err(Error::bad("验证码错误次数过多，请重新获取"))
    } else {
        Ok(())
    };
    sqlx::query(
        "UPDATE otp_codes SET used=1 WHERE email=? AND purpose=? AND uid=? AND used=0 AND id<=?",
    )
    .bind(addr)
    .bind(purpose)
    .bind(uid)
    .bind(id)
    .execute(conn)
    .await?;
    result
}
