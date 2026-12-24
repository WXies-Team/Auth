use super::*;

#[derive(sqlx::FromRow)]
struct Account {
    email: String,
    token_version: i32,
    days: i32,
    domains: String,
    mfa_required: bool,
    has_factor: bool,
    allowed: bool,
}
pub(super) async fn policy(
    db: &mut MySqlConnection,
    app: &str,
    uid: i64,
    verified: bool,
) -> Result<(String, i32, i64)> {
    let row=sqlx::query_as::<_,Account>(r#"SELECT u.email,u.token_version,COALESCE(p.session_days,0) days,
        COALESCE(p.allowed_domains,'') domains,COALESCE(p.mfa_required,0) mfa_required,
        (EXISTS(SELECT 1 FROM passkeys WHERE user_id=u.id) OR EXISTS(SELECT 1 FROM totp_factors WHERE user_id=u.id AND enabled=1)) has_factor,
        (COALESCE(p.restricted,0)=0 OR u.role='super' OR (u.role='admin' AND EXISTS(SELECT 1 FROM admin_scopes WHERE uid=u.id AND app=p.app))
         OR EXISTS(SELECT 1 FROM project_access WHERE uid=u.id AND app=p.app)) allowed
        FROM users u LEFT JOIN project_policy p ON p.app=? WHERE u.id=? AND u.pending_delete_at=0 AND u.password_must_change=0
        AND NOT EXISTS(SELECT 1 FROM user_bans WHERE uid=u.id AND app IN ('*',?) AND (until_ms=0 OR until_ms>?))"#)
        .bind(app).bind(uid).bind(app).bind(now()).fetch_optional(db).await?.ok_or_else(invalid)?;
    let domain = row
        .email
        .rsplit_once('@')
        .map(|(_, d)| d.to_ascii_lowercase())
        .unwrap_or_default();
    if !row.allowed
        || (!row.domains.trim().is_empty()
            && !row.domains.split([',', '\n']).any(|d| {
                let d = d.trim().to_ascii_lowercase();
                !d.is_empty() && (domain == d || domain.ends_with(&format!(".{d}")))
            }))
    {
        return Err(Error::forbidden("当前账号没有此项目的访问权限"));
    }
    if row.mfa_required && (!verified || !row.has_factor) {
        return Err(Error::forbidden("请使用两步验证或 Passkey 重新登录"));
    }
    let days = if row.days > 0 { row.days.min(90) } else { 90 };
    Ok((row.email, row.token_version, i64::from(days) * DAY))
}

fn grant_error(e: Error) -> Error {
    if e.status == StatusCode::FORBIDDEN {
        Error::new(StatusCode::BAD_REQUEST, "invalid_grant", &e.message)
    } else {
        e
    }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub(super) struct GrantForm {
    client_id: String,
    client_secret: String,
    grant_type: String,
    code: String,
    code_verifier: String,
    redirect_uri: String,
    refresh_token: String,
    token: String,
}
#[derive(sqlx::FromRow)]
struct Grant {
    sid: i64,
    uid: i64,
    app: String,
    client_id: String,
    scope: String,
    nonce: String,
    user_version: i32,
    auth_time: i64,
    verified_mfa: bool,
    created_at: i64,
    expires: i64,
}
impl Grant {
    async fn active(db: &mut MySqlConnection, sid: i64) -> Result<(Self, String)> {
        let mut g=sqlx::query_as::<_,Self>(r#"SELECT g.sid,s.user_id uid,s.app,CONVERT(g.client_id USING utf8mb4) client_id,g.scope,g.nonce,g.user_version,g.auth_time,g.verified_mfa,
            s.created_at,s.absolute_expires_at expires FROM oauth_grants g JOIN sessions s ON s.id=g.sid
            JOIN oauth_consents c ON c.uid=s.user_id AND c.app=s.app
            WHERE g.sid=? AND s.revoked_at IS NULL AND s.absolute_expires_at>? AND s.last_seen_at>?"#)
            .bind(sid).bind(now()).bind(now()-30*DAY).fetch_optional(&mut *db).await?.ok_or_else(invalid)?;
        let (email, version, life) = policy(db, &g.app, g.uid, g.verified_mfa).await?;
        g.expires = g.expires.min(g.created_at + life);
        if g.user_version != version || g.expires <= now() {
            return Err(invalid());
        }
        Ok((g, email))
    }
    async fn issue(&self, db: &mut MySqlConnection, keys: &Keys) -> Result<Json<Value>> {
        let at = now();
        let exp = (at + 600000).min(self.expires) / 1000;
        if exp <= at / 1000 {
            return Err(invalid());
        }
        let identity=keys.sign("JWT",json!({"iss":ISSUER,"aud":self.client_id,"sub":self.uid.to_string(),"nonce":self.nonce,"auth_time":self.auth_time/1000,"iat":at/1000,"exp":exp}))?;
        let access=keys.sign("at+jwt",json!({"iss":ISSUER,"aud":self.app,"client_id":self.client_id,"sub":self.uid.to_string(),"sid":self.sid,"scope":self.scope,"iat":at/1000,"exp":exp,"jti":token()}))?;
        let refresh = token();
        sqlx::query("INSERT INTO oauth_refresh(token_hash,sid,expires_at) VALUES(?,?,?)")
            .bind(hash(&refresh))
            .bind(self.sid)
            .bind(self.expires.min(at + 30 * DAY))
            .execute(db)
            .await?;
        Ok(Json(
            json!({"token_type":"Bearer","expires_in":exp-at/1000,"scope":self.scope,"access_token":access,"id_token":identity,"refresh_token":refresh}),
        ))
    }
}

#[derive(sqlx::FromRow)]
struct Code {
    uid: i64,
    scope: String,
    nonce: String,
    challenge: String,
    verified_mfa: bool,
    auth_time: i64,
    ip: String,
    ua: String,
}
async fn redeem(db: &mut MySqlConnection, c: &Client, f: &GrantForm) -> Result<Grant> {
    c.redirect(&f.redirect_uri)?;
    if !(43..=128).contains(&f.code_verifier.len())
        || !f
            .code_verifier
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
    {
        return Err(invalid());
    }
    let key = hash(&f.code);
    let at = now();
    let code=sqlx::query_as::<_,Code>(r#"SELECT r.uid,r.scope,r.nonce,r.challenge,p.verified_mfa,s.created_at auth_time,r.ip,r.user_agent ua FROM oauth_requests r
        JOIN sessions s ON s.id=r.web_sid AND s.user_id=r.uid JOIN session_proofs p ON p.sid=s.id
        WHERE r.code_hash=? AND r.client_id=? AND BINARY r.redirect_uri=? AND r.expires_at>? AND s.app='web'
        AND s.impersonator_uid=0 AND s.revoked_at IS NULL AND s.absolute_expires_at>? AND s.last_seen_at>? FOR UPDATE"#)
        .bind(&key).bind(&c.id).bind(&f.redirect_uri).bind(at).bind(at).bind(at-7*DAY).fetch_optional(&mut *db).await?.ok_or_else(invalid)?;
    if !same(
        &code.challenge,
        &B64.encode(Sha256::digest(f.code_verifier.as_bytes())),
    ) {
        return Err(invalid());
    }
    let (_, version, life) = policy(db, &c.app, code.uid, code.verified_mfa).await?;
    sqlx::query("DELETE FROM oauth_requests WHERE code_hash=?")
        .bind(key)
        .execute(&mut *db)
        .await?;
    let (ip, ua) = (code.ip, code.ua);
    let sid = id();
    sqlx::query("INSERT INTO sessions(id,user_id,app,device,ip,user_agent,created_at,last_seen_at,absolute_expires_at,family_id) VALUES(?,?,?,?,?,?,?,?,?,?)")
        .bind(sid).bind(code.uid).bind(&c.app).bind(&c.id).bind(&ip).bind(&ua).bind(at).bind(at).bind(at+life).bind(sid).execute(&mut *db).await?;
    sqlx::query("INSERT INTO oauth_grants(sid,client_id,scope,nonce,user_version,auth_time,verified_mfa) VALUES(?,?,?,?,?,?,?)")
        .bind(sid).bind(&c.id).bind(&code.scope).bind(&code.nonce).bind(version).bind(code.auth_time).bind(code.verified_mfa).execute(&mut *db).await?;
    sqlx::query("INSERT INTO oauth_consents(app,uid,scopes,created_at,last_used_at) VALUES(?,?,?,?,?) ON DUPLICATE KEY UPDATE scopes=?,last_used_at=?")
        .bind(&c.app).bind(code.uid).bind(&code.scope).bind(at).bind(at).bind(&code.scope).bind(at).execute(&mut *db).await?;
    Ok(Grant::active(db, sid).await?.0)
}
pub(super) async fn exchange(
    State(app): State<App>,
    Form(f): Form<GrantForm>,
) -> Result<Json<Value>> {
    let result = exchange_inner(&app, &f).await;
    if let Err(e) = &result {
        let uid: Option<i64> = if f.grant_type == "refresh_token" {
            sqlx::query_scalar("SELECT s.user_id FROM oauth_refresh r JOIN sessions s ON s.id=r.sid WHERE r.token_hash=?")
                .bind(hash(&f.refresh_token))
                .fetch_optional(&app.pool)
                .await
                .ok()
                .flatten()
        } else if f.grant_type == "authorization_code" {
            sqlx::query_scalar("SELECT uid FROM oauth_requests WHERE code_hash=?")
                .bind(hash(&f.code))
                .fetch_optional(&app.pool)
                .await
                .ok()
                .flatten()
        } else {
            None
        };
        if let Some(uid) = uid {
            let _ = crate::common::audit_failure(
                &app.pool,
                uid,
                None,
                "login.fail",
                Some(uid),
                json!({"method":"oidc","grant_type":f.grant_type,"error":e.reason}),
            )
            .await;
        }
    }
    result
}

async fn exchange_inner(app: &App, f: &GrantForm) -> Result<Json<Value>> {
    let c = Client::load(&app.pool, &f.client_id).await?;
    c.authenticate(&f.client_secret)?;
    let code_flow = f.grant_type == "authorization_code";
    let mut db = app.pool.begin().await?;
    let grant = match f.grant_type.as_str() {
        "authorization_code" => redeem(&mut db, &c, f).await.map_err(grant_error)?,
        "refresh_token" => {
            let key = hash(&f.refresh_token);
            let (sid,used,expires):(i64,Option<i64>,i64)=sqlx::query_as("SELECT r.sid,r.used_at,r.expires_at FROM oauth_refresh r JOIN oauth_grants g ON g.sid=r.sid WHERE r.token_hash=? AND g.client_id=? FOR UPDATE")
                .bind(&key).bind(&c.id).fetch_optional(&mut *db).await?.ok_or_else(invalid)?;
            if used.is_some() {
                // 重放必须提交整族撤销，再返回授权失败。
                sqlx::query("UPDATE sessions SET revoked_at=? WHERE id=? AND revoked_at IS NULL")
                    .bind(now())
                    .bind(sid)
                    .execute(&mut *db)
                    .await?;
                db.commit().await?;
                return Err(invalid());
            }
            if expires <= now() {
                return Err(invalid());
            }
            let g = Grant::active(&mut db, sid).await.map_err(grant_error)?.0;
            if g.app != c.app {
                return Err(invalid());
            }
            sqlx::query("UPDATE oauth_refresh SET used_at=? WHERE token_hash=?")
                .bind(now())
                .bind(key)
                .execute(&mut *db)
                .await?;
            sqlx::query("UPDATE sessions SET last_seen_at=? WHERE id=? AND revoked_at IS NULL")
                .bind(now())
                .bind(sid)
                .execute(&mut *db)
                .await?;
            g
        }
        _ => {
            return Err(Error::new(
                StatusCode::BAD_REQUEST,
                "unsupported_grant_type",
                "不支持此授权方式",
            ));
        }
    };
    let (grant_sid, grant_uid, grant_app) = (grant.sid, grant.uid, grant.app.clone());
    let response = grant.issue(&mut db, &app.keys).await?;
    db.commit().await?;
    if code_flow
        && crate::audit(
            &app.pool,
            grant_uid,
            "oauth.consent_grant",
            Some(grant_uid),
            json!({"app":grant_app}),
        )
        .await
        .is_err()
    {
        eprintln!("写入授权审计失败");
    }
    if code_flow {
        let (ip, ua): (String, String) =
            sqlx::query_as("SELECT ip,user_agent FROM sessions WHERE id=?")
                .bind(grant_sid)
                .fetch_optional(&app.pool)
                .await?
                .unwrap_or_default();
        let pool = app.pool.clone();
        let app_name = grant_app;
        tokio::spawn(async move {
            if crate::mail::notify_login(&pool, grant_uid, grant_sid, &app_name, &ua, &ip)
                .await
                .is_err()
            {
                eprintln!("登录提醒邮件发送失败");
            }
        });
    }
    Ok(response)
}
#[derive(Clone, Deserialize)]
struct Access {
    sid: i64,
    sub: String,
    aud: String,
    client_id: String,
}
fn decode(keys: &Keys, raw: &str) -> Result<Access> {
    let mut v = Validation::new(Algorithm::RS256);
    v.set_issuer(&[ISSUER]);
    v.set_audience(&APPS);
    v.leeway = 0;
    let decoded = jsonwebtoken::decode::<Access>(raw, &keys.verifying, &v)
        .map_err(|_| Error::unauthorized())?;
    if decoded.header.typ.as_deref() != Some("at+jwt")
        || decoded.header.kid.as_ref() != Some(&keys.kid)
    {
        return Err(Error::unauthorized());
    }
    Ok(decoded.claims)
}
async fn identity(app: &App, raw: &str) -> Result<User> {
    let a = decode(&app.keys, raw)?;
    let (g, email) = Grant::active(&mut *app.pool.acquire().await?, a.sid)
        .await
        .map_err(|e| {
            if e.status == StatusCode::BAD_REQUEST {
                Error::unauthorized()
            } else {
                e
            }
        })?;
    if g.uid.to_string() != a.sub || g.app != a.aud || g.client_id != a.client_id {
        return Err(Error::unauthorized());
    }
    Ok(session::bearer_identity(
        g.uid, g.sid, email, g.app, g.scope,
    ))
}
pub(crate) async fn profile_user(app: &App, h: &HeaderMap) -> Result<User> {
    let raw = h
        .get("authorization")
        .and_then(|s| s.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(Error::unauthorized)?;
    identity(app, raw).await
}
pub(super) async fn info(State(app): State<App>, h: HeaderMap) -> Result<Json<Value>> {
    let u = profile_user(&app, &h).await?;
    let scopes: Vec<&str> = u.scope.split_ascii_whitespace().collect();
    let mut claims = json!({"sub":u.uid.to_string()});
    if scopes.contains(&"nickname") {
        let name: Option<String> =
            sqlx::query_scalar("SELECT nickname FROM user_profile WHERE user_id=?")
                .bind(u.uid)
                .fetch_optional(&app.pool)
                .await?;
        claims["nickname"] = json!(name.unwrap_or_default());
    }
    if scopes.contains(&"avatar") {
        claims["picture"] = json!(format!("{ISSUER}/oauth/avatar"));
    }
    Ok(Json(claims))
}
pub(super) async fn avatar(State(app): State<App>, h: HeaderMap) -> Result<Response> {
    let u = profile_user(&app, &h).await?;
    if !u.scope.split_ascii_whitespace().any(|s| s == "avatar") {
        return Err(Error::forbidden("当前应用无权查看头像"));
    }
    crate::internal::render_avatar(&app.pool, u.uid, &h).await
}
#[derive(Deserialize)]
pub(super) struct Check {
    token: String,
    app: String,
}
pub(super) async fn verify(
    State(app): State<App>,
    h: HeaderMap,
    Json(check): Json<Check>,
) -> Result<Json<Value>> {
    let supplied = h
        .get("x-internal-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    if !same(supplied, &app.hook_token) || !APPS.contains(&check.app.as_str()) {
        return Err(Error::forbidden("内部请求被拒绝"));
    }
    let u = identity(&app, &check.token).await?;
    if u.app != check.app {
        return Err(Error::unauthorized());
    }
    Ok(Json(json!({"uid":u.uid,"app":u.app,"scope":u.scope})))
}
pub(super) async fn revoke(State(app): State<App>, Form(f): Form<GrantForm>) -> Result<StatusCode> {
    let c = Client::load(&app.pool, &f.client_id).await?;
    c.authenticate(&f.client_secret)?;
    if f.token.is_empty() {
        return Err(Error::bad("缺少令牌"));
    }
    let sid = decode(&app.keys, &f.token).ok().map(|a| a.sid);
    sqlx::query("UPDATE sessions s JOIN oauth_grants g ON g.sid=s.id SET s.revoked_at=? WHERE g.client_id=? AND s.revoked_at IS NULL AND (s.id=? OR s.id IN (SELECT sid FROM oauth_refresh WHERE token_hash=?))")
        .bind(now()).bind(c.id).bind(sid).bind(hash(&f.token)).execute(&app.pool).await?;
    Ok(StatusCode::OK)
}
