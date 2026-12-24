use super::*;
use axum::body::{Body, to_bytes};
use tower::ServiceExt;

async fn call(router: &Router, req: Request, status: u16) -> (HeaderMap, Value) {
    let route = req.uri().path().to_string();
    let response = router.clone().oneshot(req).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = to_bytes(body, 1 << 20).await.unwrap();
    assert_eq!(
        parts.status,
        status,
        "{route}: {}",
        String::from_utf8_lossy(&bytes)
    );
    (
        parts.headers,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}
fn post_form(path: &str, pairs: &[(&str, &str)]) -> Request {
    Request::post(path)
        .header("content-type", "application/x-www-form-urlencoded")
        .body(Body::from(
            url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(pairs)
                .finish(),
        ))
        .unwrap()
}
#[test]
fn scopes_are_normalized_and_described() {
    assert_eq!(
        normalize_scope("offline_access profile.write nickname avatar openid").unwrap(),
        "openid avatar nickname profile.write offline_access"
    );
    assert_eq!(
        normalize_scope("offline_access avatar openid").unwrap(),
        "openid avatar offline_access"
    );
    assert_eq!(
        normalize_scope("nickname avatar openid offline_access").unwrap(),
        "openid avatar nickname offline_access"
    );
    assert_eq!(
        scope_descriptions("openid avatar nickname profile.write offline_access"),
        [
            "账号标识（uid）",
            "查看头像",
            "查看昵称",
            "编辑昵称和头像",
            "未使用应用时保持登录并访问已授权资料"
        ]
    );
    for invalid in [
        "",
        "email offline_access",
        "openid email",
        "openid profile",
        "openid unknown",
        "openid openid",
    ] {
        assert!(
            normalize_scope(invalid).is_err(),
            "{invalid} must be rejected"
        );
    }
    assert!(app_allows_scope("EPassportForMikey", "avatar"));
    assert!(!app_allows_scope("EPassportForMikey", "nickname"));
    assert!(app_allows_scope("Shortener", "nickname"));
    assert!(!app_allows_scope("Shortener", "profile.write"));
    assert!(app_allows_scope("CalorieDiary", "profile.write"));
}

#[tokio::test]
#[ignore = "requires an isolated MySQL auth_test with both migrations applied"]
async fn oidc_mysql() {
    let dsn = std::env::var("AUTH_TEST_DSN").unwrap();
    let url = Url::parse(&dsn).unwrap();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert_eq!(url.path(), "/auth_test");
    let pool = MySqlPool::connect(&dsn).await.unwrap();
    let hook = token();
    let (public, private) = crate::routers(
        pool.clone(),
        &test_key(),
        hook.clone(),
        "internal/ui".into(),
        &token(),
        &hash(&token()),
    )
    .unwrap();
    let uid = id();
    let password = token();
    let email = format!("{uid}@example.org");
    sqlx::query(
        "INSERT INTO users(id,email,password_hash,created_at,login_notify) VALUES(?,?,?,?,0)",
    )
    .bind(uid)
    .bind(&email)
    .bind(bcrypt::hash(&password, 4).unwrap())
    .bind(now())
    .execute(&pool)
    .await
    .unwrap();
    let login = || {
        Request::post("/web/login/password")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"email":email,"password":password}).to_string(),
            ))
            .unwrap()
    };
    let (cookies, _) = call(&public, login(), 200).await;
    let cookie = cookies
        .get_all("set-cookie")
        .iter()
        .map(|v| v.to_str().unwrap().split(';').next().unwrap())
        .collect::<Vec<_>>()
        .join("; ");
    let csrf = cookie
        .split("; ")
        .find_map(|s| s.strip_prefix("__Host-auth_web_csrf="))
        .unwrap();
    let factor = |path: &str, body: Value| {
        Request::post(path)
            .header("content-type", "application/json")
            .header("cookie", &cookie)
            .header("x-csrf-token", csrf)
            .body(Body::from(body.to_string()))
            .unwrap()
    };
    let (_, setup) = call(&public, factor("/api/totp/setup", json!({})), 200).await;
    let code = crate::login::test_code(setup["secret"].as_str().unwrap());
    let (_, codes) = call(
        &public,
        factor("/api/totp/enable", json!({"code":code})),
        200,
    )
    .await;
    let (_, pending) = call(&public, login(), 200).await;
    assert_eq!(pending["status"], "2fa_required");
    let second = |recovery: &Value| {
        factor(
            "/web/login/totp",
            json!({"loginToken":pending["loginToken"],"recoveryCode":recovery,"code":code}),
        )
    };
    call(&public, second(&json!("")), 400).await;
    call(&public, second(&codes["recoveryCodes"][0]), 200).await;
    call(&public, second(&codes["recoveryCodes"][0]), 400).await;
    let failed_logins: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? AND action='login.fail' AND result='fail'",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        failed_logins >= 1,
        "failed second-factor attempts must be audited"
    );
    let failed_passkey = Request::post("/webauthn/login/finish")
        .header("content-type", "application/json")
        .header("x-real-ip", "198.51.100.31")
        .body(Body::from(
            json!({"ceremonyId":0,"response":{}}).to_string(),
        ))
        .unwrap();
    call(&public, failed_passkey, 404).await;
    let passkey_login_fail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=0 AND action='login.fail' AND result='fail' AND ip='198.51.100.31' AND detail LIKE '%\"method\":\"passkey\"%'",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        passkey_login_fail >= 1,
        "failed passkey login must be audited"
    );
    let read = |path: &str| {
        Request::get(path)
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap()
    };
    call(&public, read("/readyz"), 204).await;
    let legacy = id();
    sqlx::query("INSERT INTO sessions(id,user_id,app,device,ip,user_agent,created_at,last_seen_at,absolute_expires_at) VALUES(?,?,'ExpenseDiary','legacy','','',?,?,?)")
        .bind(legacy).bind(uid).bind(now()).bind(now()).bind(now()+crate::DAY).execute(&pool).await.unwrap();
    let (_, sessions) = call(&public, read("/api/sessions"), 200).await;
    let rows = sessions["sessions"].as_array().unwrap();
    let legacy_id = legacy.to_string();
    assert!(!rows.is_empty());
    assert!(rows.iter().all(|v| v["id"] != legacy_id));
    call(&public, read("/admin/users"), 403).await;
    sqlx::query("UPDATE users SET role='super' WHERE id=?")
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    for path in [
        "/web/session",
        "/api/profile",
        "/api/totp",
        "/api/sessions",
        "/api/passkeys",
        "/api/connected-apps",
        "/api/trusted-devices",
        "/api/security-log",
        "/admin/users",
        "/admin/users/invites",
        "/admin/projects",
        "/admin/sessions",
        "/admin/audit",
        "/admin/ai-usage",
        "/admin/status",
        "/admin/config",
        "/admin/projects/ExpenseDiary/candidates",
    ] {
        call(&public, read(path), 200).await;
    }
    call(&public, read(&format!("/admin/users/{uid}")), 200).await;
    call(&public, factor("/api/account/export", json!({})), 200).await;
    let verifier = token();
    let challenge = B64.encode(Sha256::digest(verifier.as_bytes()));
    // 授权页文档的 CSP 必须放行已登记的跨站回调源，否则 Chrome 会拦住 POST 后的 303。
    let external_client = format!("test-{}", &token()[..16]);
    sqlx::query("INSERT INTO oauth_clients(app,client_id,secret_hash,redirect_uris,created_by,created_at) VALUES('Shortener',?,?,?,?,?)")
        .bind(&external_client)
        .bind(hash(&token()))
        .bind(r#"["https://passport.example.test/oauth.php"]"#)
        .bind(uid)
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    let (html_headers, _) = call(
        &public,
        Request::get(format!(
            "/oauth/authorize?client_id={external_client}&redirect_uri=https%3A%2F%2Fpassport.example.test%2Foauth.php"
        ))
        .body(Body::empty())
        .unwrap(),
        200,
    )
    .await;
    let html_csp = html_headers
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        html_csp.contains("form-action 'self' https://passport.example.test;"),
        "authorize page CSP must allow the registered redirect origin: {html_csp}"
    );
    let (bad_headers, _) = call(
        &public,
        Request::get(format!(
            "/oauth/authorize?client_id={external_client}&redirect_uri=https%3A%2F%2Fevil.example%2Foauth.php"
        ))
        .body(Body::empty())
        .unwrap(),
        200,
    )
    .await;
    let bad_csp = bad_headers
        .get("content-security-policy")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(
        !bad_csp.contains("https://evil.example"),
        "unregistered redirect origin must never enter CSP: {bad_csp}"
    );
    let client = "ExpenseDiary-android";
    let uri = "https://auth.horatio.cn/native/ExpenseDiary/android/callback";
    let path = format!(
        "/oauth/authorize?format=json&client_id={client}&redirect_uri={uri}&state=xyz&nonce=abc&response_type=code&scope=openid+avatar+nickname+profile.write+offline_access&code_challenge_method=S256&code_challenge={challenge}"
    );
    let (_, info) = call(
        &public,
        Request::get(path)
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(
        info["native"], true,
        "native app redirects must be marked native"
    );
    assert_eq!(info["sessionDays"], 90);
    assert_eq!(
        info["scopes"],
        json!([
            "账号标识（uid）",
            "查看头像",
            "查看昵称",
            "编辑昵称和头像",
            "未使用应用时保持登录并访问已授权资料"
        ])
    );
    let decision = || {
        let mut req = post_form(
            "/oauth/authorize/confirm",
            &[("tx", info["tx"].as_str().unwrap()), ("decision", "allow")],
        );
        req.headers_mut().insert("cookie", cookie.parse().unwrap());
        req.headers_mut().insert("origin", ISSUER.parse().unwrap());
        req
    };
    let (headers, _) = call(&public, decision(), 303).await;
    call(&public, decision(), 400).await;
    let url = Url::parse(headers["location"].to_str().unwrap()).unwrap();
    let query = url
        .query_pairs()
        .collect::<std::collections::HashMap<_, _>>();
    assert_eq!(query["state"], "xyz");
    let exchange = |v: &str| {
        post_form(
            "/oauth/token",
            &[
                ("client_id", client),
                ("redirect_uri", uri),
                ("grant_type", "authorization_code"),
                ("code", &query["code"]),
                ("code_verifier", v),
            ],
        )
    };
    call(&public, exchange(&token()), 400).await;
    let (_, tokens) = call(&public, exchange(&verifier), 200).await;
    call(&public, exchange(&verifier), 400).await;
    let access = tokens["access_token"].as_str().unwrap();
    // Bearer 请求不走 cookie CSRF；资料保存与会话写接口必须可用。
    let bearer_put = Request::put("/api/profile")
        .header("authorization", format!("Bearer {access}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"nickname":"Bearer Name","avatarColor":2,"avatarImage":null}).to_string(),
        ))
        .unwrap();
    call(&public, bearer_put, 200).await;
    let saved: String = sqlx::query_scalar("SELECT nickname FROM user_profile WHERE user_id=?")
        .bind(uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(saved, "Bearer Name");
    let bearer_notify = Request::put("/api/profile")
        .header("authorization", format!("Bearer {access}"))
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"nickname":"Bearer Name","avatarColor":2,"avatarImage":null,"loginNotify":true})
                .to_string(),
        ))
        .unwrap();
    call(&public, bearer_notify, 403).await;
    let notify: bool = sqlx::query_scalar("SELECT login_notify FROM users WHERE id=?")
        .bind(uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(!notify, "OAuth clients must not change login notifications");
    let bearer_empty_revoke = Request::post("/api/sessions/revoke-many")
        .header("authorization", format!("Bearer {access}"))
        .header("content-type", "application/json")
        .body(Body::from("{}"))
        .unwrap();
    call(&public, bearer_empty_revoke, 400).await;
    let profile = |raw: &str| {
        Request::get("/oauth/userinfo")
            .header("authorization", format!("Bearer {raw}"))
            .body(Body::empty())
            .unwrap()
    };
    call(&public, profile(tokens["id_token"].as_str().unwrap()), 401).await;
    let (_, data) = call(&public, profile(access), 200).await;
    assert_eq!(data["sub"], uid.to_string());
    assert_eq!(data["nickname"], "Bearer Name");
    assert_eq!(data["picture"], "https://auth.horatio.cn/oauth/avatar");
    assert!(data.get("email").is_none());
    let (avatar_headers, _) = call(
        &public,
        Request::get("/oauth/avatar")
            .header("authorization", format!("Bearer {access}"))
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    assert!(
        avatar_headers
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.starts_with("image/"))
    );
    let check = |project: &str| {
        Request::post("/internal/verify")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"token":access,"app":project}).to_string(),
            ))
            .unwrap()
    };
    call(&public, check("ExpenseDiary"), 404).await;
    call(&private, check("CalorieDiary"), 401).await;
    let (_, verified) = call(&private, check("ExpenseDiary"), 200).await;
    assert_eq!(verified["uid"], uid);
    assert_eq!(verified["app"], "ExpenseDiary");
    assert!(verified.get("email").is_none());
    let refresh = || {
        post_form(
            "/oauth/token",
            &[
                ("client_id", client),
                ("grant_type", "refresh_token"),
                ("refresh_token", tokens["refresh_token"].as_str().unwrap()),
            ],
        )
    };
    let (_, next) = call(&public, refresh(), 200).await;
    assert_ne!(tokens["refresh_token"], next["refresh_token"]);
    call(&public, refresh(), 400).await;
    let oidc_fail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? AND action='login.fail' AND detail LIKE '%\"method\":\"oidc\"%'",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        oidc_fail >= 1,
        "failed OAuth token redemption must be audited"
    );
    call(
        &public,
        profile(next["access_token"].as_str().unwrap()),
        401,
    )
    .await;
    call(
        &public,
        post_form("/oauth/revoke", &[("client_id", client), ("token", access)]),
        200,
    )
    .await;
    for sql in [
        "DELETE FROM recovery_codes WHERE user_id=?",
        "DELETE FROM totp_factors WHERE user_id=?",
        "DELETE FROM user_profile WHERE user_id=?",
        "DELETE FROM audit_logs WHERE actor_uid=?",
    ] {
        sqlx::query(sql).bind(uid).execute(&pool).await.unwrap();
    }
    sqlx::query("DELETE FROM oauth_clients WHERE client_id=?")
        .bind(&external_client)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("DELETE u,s,p,g,r,c FROM users u JOIN sessions s ON s.user_id=u.id LEFT JOIN session_proofs p ON p.sid=s.id LEFT JOIN oauth_grants g ON g.sid=s.id LEFT JOIN oauth_refresh r ON r.sid=s.id LEFT JOIN oauth_consents c ON c.uid=u.id WHERE u.id=?")
        .bind(uid).execute(&pool).await.unwrap();
}

fn cookie_jar(headers: &HeaderMap) -> (String, String) {
    let pairs: Vec<String> = headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| v.split(';').next())
        .filter_map(|v| {
            let (k, val) = v.split_once('=')?;
            (!val.is_empty()).then(|| format!("{k}={val}"))
        })
        .collect();
    let jar = pairs.join("; ");
    let csrf = pairs
        .iter()
        .find_map(|p| p.strip_prefix("__Host-auth_web_csrf="))
        .unwrap_or_default()
        .to_owned();
    (jar, csrf)
}
fn web_post(path: &str, cookie: &str, csrf: &str, body: Value) -> Request {
    Request::post(path)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("x-csrf-token", csrf)
        .body(Body::from(body.to_string()))
        .unwrap()
}
fn web_method(method: &str, path: &str, cookie: &str, csrf: &str, body: Value) -> Request {
    Request::builder()
        .method(method)
        .uri(path)
        .header("content-type", "application/json")
        .header("cookie", cookie)
        .header("x-csrf-token", csrf)
        .body(Body::from(body.to_string()))
        .unwrap()
}
async fn password_login(public: &Router, email: &str, password: &str) -> (HeaderMap, Value) {
    let req = Request::post("/web/login/password")
        .header("content-type", "application/json")
        .header("x-real-ip", "203.0.113.5")
        .header("user-agent", "TestBrowser/1.0")
        .body(Body::from(
            json!({"email": email, "password": password}).to_string(),
        ))
        .unwrap();
    call(public, req, 200).await
}
#[derive(Clone)]
struct HookState {
    calls: std::sync::Arc<std::sync::Mutex<Vec<(String, i64)>>>,
    fail: std::sync::Arc<std::sync::atomic::AtomicBool>,
}
async fn hook_handler(
    axum::extract::State(s): axum::extract::State<HookState>,
    headers: HeaderMap,
    Json(v): Json<Value>,
) -> (axum::http::StatusCode, Json<Value>) {
    let token = headers
        .get("x-internal-token")
        .and_then(|x| x.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    s.calls
        .lock()
        .unwrap()
        .push((token, v["uid"].as_i64().unwrap_or_default()));
    if s.fail.load(std::sync::atomic::Ordering::SeqCst) {
        (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({"message":"fail"})),
        )
    } else {
        (axum::http::StatusCode::OK, Json(json!({"ok":true})))
    }
}
async fn start_hook() -> (String, HookState, tokio::task::JoinHandle<()>) {
    let state = HookState {
        calls: Default::default(),
        fail: Default::default(),
    };
    let app = Router::new()
        .route("/internal/delete-user", axum::routing::post(hook_handler))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let task = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (format!("http://{addr}/internal/delete-user"), state, task)
}

#[tokio::test]
#[ignore = "requires an isolated MySQL auth_test with both migrations applied"]
async fn account_security_admin_and_internal_mysql() {
    let dsn = std::env::var("AUTH_TEST_DSN").unwrap();
    let pool = MySqlPool::connect(&dsn).await.unwrap();
    assert_eq!(
        sqlx::query_scalar::<_, String>("SELECT DATABASE()")
            .fetch_one(&pool)
            .await
            .unwrap(),
        "auth_test"
    );
    let hook = token();
    let (public, private) = crate::routers(
        pool.clone(),
        &test_key(),
        hook.clone(),
        "internal/ui".into(),
        &token(),
        &hash(&token()),
    )
    .unwrap();

    let uid = id();
    let mut email = format!("{uid}@example.org");
    let mut password = format!("Pw-{}-pass", token());
    let password_hash = bcrypt::hash(&password, 4).unwrap();
    sqlx::query(
        "INSERT INTO users(id,email,password_hash,created_at,login_notify) VALUES(?,?,?,?,0)",
    )
    .bind(uid)
    .bind(&email)
    .bind(&password_hash)
    .bind(now())
    .execute(&pool)
    .await
    .unwrap();

    // --- web session, strong-auth guard and trusted-device revoke ---
    let (h, _) = password_login(&public, &email, &password).await;
    let (cookie, csrf) = cookie_jar(&h);
    sqlx::query("UPDATE sessions SET reauth_at=0 WHERE user_id=?")
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    call(
        &public,
        web_method(
            "DELETE",
            "/api/trusted-devices/1",
            &cookie,
            &csrf,
            json!({}),
        ),
        401,
    )
    .await;
    call(
        &public,
        web_post(
            "/auth/change-password",
            &cookie,
            &csrf,
            json!({"oldPassword":password,"newPassword":format!("New-{password}")}),
        ),
        401,
    )
    .await;
    call(
        &public,
        web_post(
            "/auth/change-email",
            &cookie,
            &csrf,
            json!({"password":password,"email":format!("{uid}-x@example.org"),"code":"000000"}),
        ),
        401,
    )
    .await;
    call(
        &public,
        web_post("/web/reauth", &cookie, &csrf, json!({"password": "wrong"})),
        401,
    )
    .await;
    let reauth_fail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? AND action='reauth' AND result='fail'",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(reauth_fail >= 1, "failed reauth must be audited");
    call(
        &public,
        web_post(
            "/web/reauth/webauthn/finish",
            &cookie,
            &csrf,
            json!({"ceremonyId":0,"response":{}}),
        ),
        404,
    )
    .await;
    let passkey_reauth_fail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? AND action='reauth' AND result='fail' AND detail LIKE '%\"method\":\"passkey\"%'",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(
        passkey_reauth_fail >= 1,
        "failed passkey reauth must be audited"
    );
    call(
        &public,
        web_post("/web/reauth", &cookie, &csrf, json!({"password":password})),
        200,
    )
    .await;
    let trusted = id();
    sqlx::query("INSERT INTO trusted_devices(id,uid,token_hash,ua_hash,label,created_at,expires_at,last_used_at) VALUES(?,?,?,?,'test',?,?,?)")
        .bind(trusted)
        .bind(uid)
        .bind(hash(&token()))
        .bind(hash("TestBrowser/1.0"))
        .bind(now())
        .bind(now() + crate::DAY)
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    call(
        &public,
        web_method(
            "DELETE",
            &format!("/api/trusted-devices/{trusted}"),
            &cookie,
            &csrf,
            json!({}),
        ),
        200,
    )
    .await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM trusted_devices WHERE id=?")
            .bind(trusted)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );

    // --- password change, must-change empty old password and email change ---
    call(
        &public,
        web_post(
            "/auth/change-password",
            &cookie,
            &csrf,
            json!({"oldPassword":"wrong","newPassword":"Whatever-Pass-1"}),
        ),
        401,
    )
    .await;
    let next_password = format!("New-{password}");
    call(
        &public,
        web_post(
            "/auth/change-password",
            &cookie,
            &csrf,
            json!({"oldPassword":password,"newPassword":next_password}),
        ),
        200,
    )
    .await;
    call(
        &public,
        web_post(
            "/web/login/password",
            "",
            "",
            json!({"email":email,"password":password}),
        ),
        401,
    )
    .await;
    let password_fail: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM audit_logs WHERE actor_uid=? AND action='login.fail' AND result='fail' AND detail LIKE '%\"method\":\"password\"%'",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert!(password_fail >= 1, "failed password login must be audited");
    password = next_password.clone();
    let (h, _) = password_login(&public, &email, &password).await;
    let (cookie, csrf) = cookie_jar(&h);
    sqlx::query("UPDATE users SET password_must_change=1 WHERE id=?")
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    let forced = format!("Forced-{password}");
    call(
        &public,
        web_post(
            "/auth/change-password",
            &cookie,
            &csrf,
            json!({"oldPassword":"","newPassword":forced}),
        ),
        200,
    )
    .await;
    password = forced;
    assert!(
        !sqlx::query_scalar::<_, bool>("SELECT password_must_change FROM users WHERE id=?")
            .bind(uid)
            .fetch_one(&pool)
            .await
            .unwrap()
    );
    let (h, _) = password_login(&public, &email, &password).await;
    let (cookie, csrf) = cookie_jar(&h);
    call(
        &public,
        web_post(
            "/auth/change-password",
            &cookie,
            &csrf,
            json!({"oldPassword":"","newPassword":format!("No-{password}")}),
        ),
        400,
    )
    .await;

    let old_email = email.clone();
    email = format!("{uid}-new@example.org");
    let code = "123456";
    sqlx::query("INSERT INTO otp_codes(email,purpose,code_hash,expires_at,created_at,last_sent_at,uid) VALUES(?,?,?,?,?,?,?)")
        .bind(&email)
        .bind("email_change")
        .bind(hash(code))
        .bind(now() + 300_000)
        .bind(now())
        .bind(now())
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    let version_before: i32 = sqlx::query_scalar("SELECT token_version FROM users WHERE id=?")
        .bind(uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    call(
        &public,
        web_post(
            "/auth/change-email",
            &cookie,
            &csrf,
            json!({"password":password,"email":email,"code":code}),
        ),
        200,
    )
    .await;
    let (_, session) = call(
        &public,
        Request::get("/web/session")
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(session["email"], email.as_str());
    let version_after: i32 = sqlx::query_scalar("SELECT token_version FROM users WHERE id=?")
        .bind(uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(version_before, version_after);
    let old_login = Request::post("/web/login/password")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"email":old_email,"password":password}).to_string(),
        ))
        .unwrap();
    call(&public, old_login, 401).await;
    let (h, _) = password_login(&public, &email, &password).await;
    let (cookie, csrf) = cookie_jar(&h);

    // --- audit captures network metadata ---
    let ip: String = sqlx::query_scalar(
        "SELECT ip FROM audit_logs WHERE actor_uid=? AND action='login.success' ORDER BY ts DESC LIMIT 1",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ip, "203.0.113.5");
    let ua: String = sqlx::query_scalar(
        "SELECT user_agent FROM audit_logs WHERE actor_uid=? AND action='login.success' ORDER BY ts DESC LIMIT 1",
    )
    .bind(uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(ua, "TestBrowser/1.0");

    // --- admin role, scoped access, password reset, email change and bans ---
    sqlx::query("UPDATE users SET role='super' WHERE id=?")
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    let passkey_id = id();
    sqlx::query("INSERT INTO passkeys(id,user_id,name,credential_id,rp_id,public_key,sign_count,created_at) VALUES(?,?,'k',?,?,?,0,?)")
        .bind(passkey_id)
        .bind(uid)
        .bind(token())
        .bind("horatio.cn")
        .bind(vec![1u8, 2, 3])
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET reauth_at=? WHERE user_id=?")
        .bind(now())
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE session_proofs SET verified_mfa=1 WHERE sid IN (SELECT id FROM sessions WHERE user_id=?)")
        .bind(uid)
        .execute(&pool)
        .await
        .unwrap();
    let admin_get = |path: &str| {
        Request::get(path)
            .header("cookie", &cookie)
            .body(Body::empty())
            .unwrap()
    };
    call(&public, admin_get("/admin/users?role=user"), 200).await;
    call(&public, admin_get("/admin/users?banned=maybe"), 400).await;
    let invite_email = format!("{}-invite@example.org", id());
    let (_, created) = call(
        &public,
        web_post(
            "/admin/users/invite",
            &cookie,
            &csrf,
            json!({"email":invite_email,"app":"ExpenseDiary"}),
        ),
        200,
    )
    .await;
    let invite_id = created["id"].as_str().unwrap().parse::<i64>().unwrap();
    call(
        &public,
        web_post(
            &format!("/admin/users/invite/{invite_id}/resend"),
            &cookie,
            &csrf,
            json!({}),
        ),
        200,
    )
    .await;
    call(
        &public,
        web_post(
            &format!("/admin/users/invite/{invite_id}/revoke"),
            &cookie,
            &csrf,
            json!({}),
        ),
        200,
    )
    .await;
    call(
        &public,
        web_post(
            &format!("/admin/users/invite/{invite_id}/revoke"),
            &cookie,
            &csrf,
            json!({}),
        ),
        200,
    )
    .await;

    // invite acceptance with a known raw token
    let invite_token = token();
    let accept_email = format!("{}-accept@example.org", id());
    sqlx::query("INSERT INTO user_invites(id,email,app,invited_by,token_hash,created_at,expires_at) VALUES(?,?,?,?,?,?,?)")
        .bind(id())
        .bind(&accept_email)
        .bind("CalorieDiary")
        .bind(uid)
        .bind(hash(&invite_token))
        .bind(now())
        .bind(now() + crate::DAY)
        .execute(&pool)
        .await
        .unwrap();
    let (_, info) = call(
        &public,
        Request::get(format!("/web/invite/info?token={invite_token}"))
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(info["email"], accept_email.as_str());
    let accept_password = format!("Accept-{}-pw", token());
    let (h, _) = call(
        &public,
        Request::post("/web/invite")
            .header("content-type", "application/json")
            .body(Body::from(
                json!({"token":invite_token,"password":accept_password,"nickname":"Accepted"})
                    .to_string(),
            ))
            .unwrap(),
        200,
    )
    .await;
    let (accept_cookie, _) = cookie_jar(&h);
    let accept_uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE email=?")
        .bind(&accept_email)
        .fetch_one(&pool)
        .await
        .unwrap();
    call(
        &public,
        Request::get("/web/session")
            .header("cookie", &accept_cookie)
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;

    let target = id();
    let target_email = format!("{target}@example.org");
    let target_password = format!("Target-{}-pw", token());
    sqlx::query(
        "INSERT INTO users(id,email,password_hash,created_at,login_notify) VALUES(?,?,?,?,0)",
    )
    .bind(target)
    .bind(&target_email)
    .bind(bcrypt::hash(&target_password, 4).unwrap())
    .bind(now())
    .execute(&pool)
    .await
    .unwrap();
    let (ht, _) = password_login(&public, &target_email, &target_password).await;
    let (_target_cookie, _) = cookie_jar(&ht);
    let target_sid: i64 = sqlx::query_scalar(
        "SELECT id FROM sessions WHERE user_id=? AND app='web' ORDER BY created_at DESC LIMIT 1",
    )
    .bind(target)
    .fetch_one(&pool)
    .await
    .unwrap();
    let target_new_email = format!("{target}-new@example.org");
    call(
        &public,
        web_post(
            &format!("/admin/users/{target}/email"),
            &cookie,
            &csrf,
            json!({"email":target_new_email,"reason":"verify"}),
        ),
        200,
    )
    .await;
    let target_now_email: String = sqlx::query_scalar("SELECT email FROM users WHERE id=?")
        .bind(target)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(target_now_email, target_new_email);
    let active: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE id=? AND revoked_at IS NULL")
            .bind(target_sid)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(active, 1);

    let (_, reset) = call(
        &public,
        web_post(
            &format!("/admin/users/{target}/password"),
            &cookie,
            &csrf,
            json!({"mode":"generate","forceChange":true,"notify":true,"reason":"verify"}),
        ),
        200,
    )
    .await;
    let temporary = reset["temporaryPassword"].as_str().unwrap().to_owned();
    assert!(temporary.len() >= 16);
    let setup_count: i64 = sqlx::query_scalar(
        "SELECT COUNT(*) FROM otp_codes WHERE uid=? AND purpose='setup' AND used=0",
    )
    .bind(target)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(setup_count, 1);
    let (ht, login_res) = password_login(&public, &target_now_email, &temporary).await;
    assert_eq!(login_res["mustChangePassword"], true);
    let (target_cookie, target_csrf) = cookie_jar(&ht);
    let final_password = format!("Final-{}-pw", token());
    call(
        &public,
        web_post(
            "/auth/change-password",
            &target_cookie,
            &target_csrf,
            json!({"oldPassword":"","newPassword":final_password}),
        ),
        200,
    )
    .await;
    let (ht, _) = password_login(&public, &target_now_email, &final_password).await;
    let (_target_cookie, _target_csrf) = cookie_jar(&ht);

    // ban (all apps) blocks web login, revokes sessions and can be undone
    call(
        &public,
        web_post(
            &format!("/admin/users/{target}/ban"),
            &cookie,
            &csrf,
            json!({"app":"*","until":0,"reason":"abuse"}),
        ),
        200,
    )
    .await;
    let banned_login = Request::post("/web/login/password")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"email":target_now_email,"password":final_password}).to_string(),
        ))
        .unwrap();
    call(&public, banned_login, 403).await;
    call(
        &public,
        web_method(
            "DELETE",
            &format!("/admin/users/{target}/ban"),
            &cookie,
            &csrf,
            json!({"app":"*"}),
        ),
        200,
    )
    .await;
    let _ = target_cookie;

    // project-scoped admin cannot access users directory and only sees scoped candidates
    call(
        &public,
        web_post(
            &format!("/admin/roles/{target}/scope"),
            &cookie,
            &csrf,
            json!({"app":"ExpenseDiary","op":"grant"}),
        ),
        200,
    )
    .await;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id=?")
        .bind(target)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(role, "admin");
    sqlx::query("INSERT INTO passkeys(id,user_id,name,credential_id,rp_id,public_key,sign_count,created_at) VALUES(?,?,'k2',?,?,?,0,?)")
        .bind(id())
        .bind(target)
        .bind(token())
        .bind("horatio.cn")
        .bind(vec![9u8])
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    let app_sid = id();
    sqlx::query("INSERT INTO sessions(id,user_id,app,device,ip,user_agent,created_at,last_seen_at,absolute_expires_at,family_id) VALUES(?,?,'ExpenseDiary','app','','',?,?,?,?)")
        .bind(app_sid)
        .bind(target)
        .bind(now())
        .bind(now())
        .bind(now() + crate::DAY)
        .bind(app_sid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO oauth_grants(sid,client_id,scope,nonce,user_version,auth_time,verified_mfa) VALUES(?,'ExpenseDiary-android','openid','n',1,?,0)")
        .bind(app_sid)
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    let (ht, _) = password_login(&public, &target_now_email, &final_password).await;
    let (target_cookie, _) = cookie_jar(&ht);
    sqlx::query("UPDATE sessions SET reauth_at=?,impersonator_uid=0 WHERE user_id=?")
        .bind(now())
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE session_proofs SET verified_mfa=1 WHERE sid IN (SELECT id FROM sessions WHERE user_id=?)")
        .bind(target)
        .execute(&pool)
        .await
        .unwrap();
    let target_get = |path: &str| {
        Request::get(path)
            .header("cookie", &target_cookie)
            .body(Body::empty())
            .unwrap()
    };
    call(&public, target_get("/admin/users"), 403).await;
    let (_, projects) = call(&public, target_get("/admin/projects"), 200).await;
    let list = projects["projects"].as_array().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["app"], "ExpenseDiary");
    let (_, candidates) = call(
        &public,
        target_get(&format!(
            "/admin/projects/ExpenseDiary/candidates?query={target}"
        )),
        200,
    )
    .await;
    assert_eq!(candidates["items"][0]["uid"], target);
    call(
        &public,
        web_post(
            &format!("/admin/roles/{target}/scope"),
            &cookie,
            &csrf,
            json!({"app":"ExpenseDiary","op":"revoke"}),
        ),
        200,
    )
    .await;
    let role: String = sqlx::query_scalar("SELECT role FROM users WHERE id=?")
        .bind(target)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(role, "user");

    // --- root-only role changes ---
    let root_email = format!("{}-root@example.org", id());
    let root_password = format!("Root-{}-pw", token());
    let root_hash = bcrypt::hash(&root_password, 4).unwrap();
    sqlx::query("DELETE FROM users WHERE id=?")
        .bind(crate::ROOT_UID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO users(id,email,password_hash,created_at,login_notify,role) VALUES(?,?,?,?,0,'super')")
        .bind(crate::ROOT_UID)
        .bind(&root_email)
        .bind(root_hash)
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    let (hr, _) = password_login(&public, &root_email, &root_password).await;
    let (root_cookie, root_csrf) = cookie_jar(&hr);
    sqlx::query("INSERT INTO passkeys(id,user_id,name,credential_id,rp_id,public_key,sign_count,created_at) VALUES(?,?,'r',?,?,?,0,?)")
        .bind(id())
        .bind(crate::ROOT_UID)
        .bind(token())
        .bind("horatio.cn")
        .bind(vec![3u8])
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE sessions SET reauth_at=?,impersonator_uid=0 WHERE user_id=?")
        .bind(now())
        .bind(crate::ROOT_UID)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("UPDATE session_proofs SET verified_mfa=1 WHERE sid IN (SELECT id FROM sessions WHERE user_id=?)")
        .bind(crate::ROOT_UID)
        .execute(&pool)
        .await
        .unwrap();
    call(
        &public,
        web_post(
            &format!("/admin/users/{}/role", crate::ROOT_UID),
            &root_cookie,
            &root_csrf,
            json!({"role":"user"}),
        ),
        403,
    )
    .await;
    call(
        &public,
        web_post(
            &format!("/admin/users/{target}/role"),
            &root_cookie,
            &root_csrf,
            json!({"role":"super"}),
        ),
        200,
    )
    .await;
    call(
        &public,
        web_post(
            &format!("/admin/users/{target}/role"),
            &root_cookie,
            &root_csrf,
            json!({"role":"user"}),
        ),
        200,
    )
    .await;

    // --- deletion grace, cancellation, expired hook failure and retry ---
    let (cal_url, cal, cal_task) = start_hook().await;
    let (exp_url, exp, exp_task) = start_hook().await;
    let (short_url, short, short_task) = start_hook().await;
    for (key, value) in [
        ("hook_calorie_diary", &cal_url),
        ("hook_expense_diary", &exp_url),
        ("hook_shortener", &short_url),
    ] {
        sqlx::query("INSERT INTO app_config(`key`,`value`) VALUES(?,?) ON DUPLICATE KEY UPDATE `value`=VALUES(`value`)")
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }
    let del_uid = id();
    let del_email = format!("{del_uid}@example.org");
    let del_password = format!("Del-{}-pw", token());
    let del_hash = bcrypt::hash(&del_password, 4).unwrap();
    sqlx::query(
        "INSERT INTO users(id,email,password_hash,created_at,login_notify) VALUES(?,?,?,?,0)",
    )
    .bind(del_uid)
    .bind(&del_email)
    .bind(del_hash)
    .bind(now())
    .execute(&pool)
    .await
    .unwrap();
    let (hd, _) = password_login(&public, &del_email, &del_password).await;
    let (del_cookie, del_csrf) = cookie_jar(&hd);
    sqlx::query("INSERT INTO otp_codes(email,purpose,code_hash,expires_at,created_at,last_sent_at,uid) VALUES(?,'delete',?,?,?,?,0)")
        .bind(&del_email)
        .bind(hash("654321"))
        .bind(now() + 300_000)
        .bind(now())
        .bind(now())
        .execute(&pool)
        .await
        .unwrap();
    call(
        &public,
        web_post(
            "/auth/delete",
            &del_cookie,
            &del_csrf,
            json!({"email":del_email,"code":"654321"}),
        ),
        200,
    )
    .await;
    let pending: i64 = sqlx::query_scalar("SELECT pending_delete_at FROM users WHERE id=?")
        .bind(del_uid)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert!(pending > 0);
    let active: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM sessions WHERE user_id=? AND revoked_at IS NULL")
            .bind(del_uid)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(active, 0);
    let (_, relogin) = password_login(&public, &del_email, &del_password).await;
    assert_eq!(relogin["deletePendingCancelled"], true);
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT pending_delete_at FROM users WHERE id=?")
            .bind(del_uid)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );

    // cancel link path
    let cancel_token = token();
    let t = now();
    sqlx::query("UPDATE users SET pending_delete_at=? WHERE id=?")
        .bind(t)
        .bind(del_uid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO otp_codes(email,purpose,code_hash,expires_at,created_at,last_sent_at,uid) VALUES(?,'delete_cancel',?,?,?,?,?)")
        .bind(&del_email)
        .bind(hash(&cancel_token))
        .bind(t + crate::DAY)
        .bind(t)
        .bind(t)
        .bind(del_uid)
        .execute(&pool)
        .await
        .unwrap();
    call(
        &public,
        Request::get(format!("/web/delete-cancel/info?token={cancel_token}"))
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    call(
        &public,
        Request::post("/web/delete-cancel")
            .header("content-type", "application/json")
            .body(Body::from(json!({"token":cancel_token}).to_string()))
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT pending_delete_at FROM users WHERE id=?")
            .bind(del_uid)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );

    // expired deletion: hook failure aborts and keeps the account; retry removes it
    sqlx::query("UPDATE users SET pending_delete_at=? WHERE id=?")
        .bind(now() - 8 * crate::DAY)
        .bind(del_uid)
        .execute(&pool)
        .await
        .unwrap();
    sqlx::query("INSERT INTO audit_logs(id,ts,actor_uid,actor_email,action,result,detail) VALUES(?,?,?,?,'test.delete','ok','{}')")
        .bind(id())
        .bind(now())
        .bind(del_uid)
        .bind(&del_email)
        .execute(&pool)
        .await
        .unwrap();
    cal.fail.store(true, std::sync::atomic::Ordering::SeqCst);
    let fail_login = Request::post("/web/login/password")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"email":del_email,"password":del_password}).to_string(),
        ))
        .unwrap();
    call(&public, fail_login, 503).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE id=?")
            .bind(del_uid)
            .fetch_one(&pool)
            .await
            .unwrap(),
        1
    );
    cal.fail.store(false, std::sync::atomic::Ordering::SeqCst);
    let ok_login = Request::post("/web/login/password")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({"email":del_email,"password":del_password}).to_string(),
        ))
        .unwrap();
    call(&public, ok_login, 401).await;
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users WHERE id=?")
            .bind(del_uid)
            .fetch_one(&pool)
            .await
            .unwrap(),
        0
    );
    assert_eq!(
        cal.calls.lock().unwrap().last().cloned(),
        Some((hook.clone(), del_uid))
    );
    assert_eq!(
        exp.calls.lock().unwrap().last().cloned(),
        Some((hook.clone(), del_uid))
    );
    assert_eq!(
        short.calls.lock().unwrap().last().cloned(),
        Some((hook.clone(), del_uid))
    );
    let anonymized: String = sqlx::query_scalar(
        "SELECT actor_email FROM audit_logs WHERE actor_uid=? AND action='test.delete' LIMIT 1",
    )
    .bind(del_uid)
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(anonymized, "");
    cal_task.abort();
    exp_task.abort();
    short_task.abort();

    // --- internal endpoints ---
    let (_, config_out) = call(
        &private,
        Request::post("/internal/config")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(json!({"app":"CalorieDiary"}).to_string()))
            .unwrap(),
        200,
    )
    .await;
    assert!(config_out.is_object());
    call(
        &private,
        Request::post("/internal/config")
            .header("content-type", "application/json")
            .header("x-internal-token", "wrong")
            .body(Body::from(json!({"app":"CalorieDiary"}).to_string()))
            .unwrap(),
        403,
    )
    .await;
    let ensure_email = format!("{}-ensure@example.org", id());
    let ensure_body = json!([{"email":ensure_email,"password_hash":null,"created_at":now()}]);
    let (_, ensured) = call(
        &private,
        Request::post("/internal/users/ensure")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(ensure_body.to_string()))
            .unwrap(),
        200,
    )
    .await;
    let ensured_uid = ensured[0]["uid"].as_i64().unwrap();
    let (_, ensured_again) = call(
        &private,
        Request::post("/internal/users/ensure")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(ensure_body.to_string()))
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(ensured_again[0]["uid"], ensured_uid);
    let ai_uid = 1_234_567 + (id() % 1_000_000);
    sqlx::query("DELETE FROM ai_usage WHERE scope='global' OR (scope='user' AND subject=?)")
        .bind(ai_uid.to_string())
        .execute(&pool)
        .await
        .unwrap();
    for (key, value) in [
        ("ai_rate_per_minute", "10"),
        ("ai_concurrency", "1"),
        ("ai_concurrency_global", "1"),
        ("ai_daily_per_user", "1"),
        ("ai_daily_global", "1"),
    ] {
        sqlx::query("INSERT INTO app_config(`key`,`value`) VALUES(?,?) ON DUPLICATE KEY UPDATE `value`=VALUES(`value`)")
            .bind(key)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }
    call(
        &private,
        Request::post("/internal/ai/check")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"app":"CalorieDiary","uid":ai_uid}).to_string(),
            ))
            .unwrap(),
        200,
    )
    .await;
    call(
        &private,
        Request::post("/internal/ai/check")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"app":"CalorieDiary","uid":ai_uid}).to_string(),
            ))
            .unwrap(),
        429,
    )
    .await;
    call(
        &private,
        Request::post("/internal/ai/release")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"app":"CalorieDiary","uid":ai_uid}).to_string(),
            ))
            .unwrap(),
        200,
    )
    .await;
    let (_, consumed) = call(
        &private,
        Request::post("/internal/ai/consume")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(json!({"app":"CalorieDiary","uid":ai_uid,"weight":1,"promptTokens":5,"completionTokens":3}).to_string()))
            .unwrap(),
        200,
    )
    .await;
    assert_eq!(consumed["dailyUser"], 1);
    assert_eq!(consumed["dailyGlobal"], 1);
    call(
        &private,
        Request::post("/internal/ai/check")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"app":"CalorieDiary","uid":ai_uid}).to_string(),
            ))
            .unwrap(),
        429,
    )
    .await;
    sqlx::query("INSERT INTO app_config(`key`,`value`) VALUES('search_enabled','0') ON DUPLICATE KEY UPDATE `value`='0'")
        .execute(&pool)
        .await
        .unwrap();
    call(
        &private,
        Request::post("/internal/search")
            .header("content-type", "application/json")
            .header("x-internal-token", &hook)
            .body(Body::from(
                json!({"app":"CalorieDiary","uid":ai_uid,"objective":"test","queries":["q"]})
                    .to_string(),
            ))
            .unwrap(),
        503,
    )
    .await;
    call(
        &private,
        Request::get(format!("/internal/avatar/{ensured_uid}"))
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    let (heads, _) = call(
        &private,
        Request::get(format!("/internal/avatar/{uid}"))
            .body(Body::empty())
            .unwrap(),
        200,
    )
    .await;
    let etag = heads
        .get("etag")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if !etag.is_empty() {
        let req = Request::get(format!("/internal/avatar/{uid}"))
            .header("if-none-match", etag)
            .body(Body::empty())
            .unwrap();
        call(&private, req, 304).await;
    }

    // --- cleanup ---
    for key in [
        "search_enabled",
        "ai_rate_per_minute",
        "ai_concurrency",
        "ai_concurrency_global",
        "ai_daily_per_user",
        "ai_daily_global",
        "hook_calorie_diary",
        "hook_expense_diary",
        "hook_shortener",
    ] {
        let _ = sqlx::query("DELETE FROM app_config WHERE `key`=?")
            .bind(key)
            .execute(&pool)
            .await;
    }
    let ids = vec![
        uid,
        target,
        del_uid,
        ensured_uid,
        accept_uid,
        crate::ROOT_UID,
    ];
    for id in ids {
        let _ = sqlx::query(
            "DELETE FROM oauth_refresh WHERE sid IN (SELECT id FROM sessions WHERE user_id=?)",
        )
        .bind(id)
        .execute(&pool)
        .await;
        let _ = sqlx::query(
            "DELETE FROM oauth_grants WHERE sid IN (SELECT id FROM sessions WHERE user_id=?)",
        )
        .bind(id)
        .execute(&pool)
        .await;
        let _ = sqlx::query("DELETE FROM session_proofs WHERE sid IN (SELECT id FROM sessions WHERE user_id=? OR impersonator_uid=?)").bind(id).bind(id).execute(&pool).await;
        let _ = sqlx::query("DELETE FROM sessions WHERE user_id=? OR impersonator_uid=?")
            .bind(id)
            .bind(id)
            .execute(&pool)
            .await;
        for sql in [
            "DELETE FROM recovery_codes WHERE user_id=?",
            "DELETE FROM totp_factors WHERE user_id=?",
            "DELETE FROM passkeys WHERE user_id=?",
            "DELETE FROM user_profile WHERE user_id=?",
            "DELETE FROM user_invites WHERE invited_by=?",
            "DELETE FROM admin_scopes WHERE uid=?",
            "DELETE FROM project_access WHERE uid=?",
            "DELETE FROM oauth_consents WHERE uid=?",
            "DELETE FROM trusted_devices WHERE uid=?",
            "DELETE FROM login_ips WHERE uid=?",
            "DELETE FROM otp_codes WHERE uid=?",
            "DELETE FROM ai_usage WHERE scope='user' AND subject=?",
        ] {
            let _ = sqlx::query(sql).bind(id).execute(&pool).await;
        }
        let _ = sqlx::query("DELETE FROM audit_logs WHERE actor_uid=? OR target_uid=?")
            .bind(id)
            .bind(id)
            .execute(&pool)
            .await;
        let _ = sqlx::query("DELETE FROM users WHERE id=?")
            .bind(id)
            .execute(&pool)
            .await;
    }
    let _ = sqlx::query("DELETE FROM user_invites WHERE email=? OR email=? OR invited_by=?")
        .bind(&accept_email)
        .bind(&invite_email)
        .bind(uid)
        .execute(&pool)
        .await;
    let _ = sqlx::query("DELETE FROM oauth_consents WHERE uid NOT IN (SELECT id FROM users)")
        .execute(&pool)
        .await;
}
