use super::*;
async fn members(pool: &MySqlPool, table: &str, app: &str) -> Result<Vec<Value>> {
    let filter = if table == "admin_scopes" {
        " AND u.role='admin'"
    } else {
        ""
    };
    let rows=sqlx::query_as::<_,(i64,String)>(&format!("SELECT u.id,u.email FROM {table} t JOIN users u ON t.uid=u.id WHERE t.app=?{filter} ORDER BY u.email")).bind(app).fetch_all(pool).await?;
    Ok(rows
        .into_iter()
        .map(|(uid, email)| json!({"uid":uid,"email":email}))
        .collect())
}
pub(super) async fn list(a: Admin) -> Output {
    let legacy_list: String =
        sqlx::query_scalar("SELECT `value` FROM app_config WHERE `key`='totp_enforce_apps'")
            .fetch_optional(a.pool())
            .await?
            .unwrap_or_default();
    let mut rows = vec![];
    for (app, name) in PROJECTS {
        if !a.can(app) {
            continue;
        }
        let (restricted,mfa,domains,days,legacy)=sqlx::query_as::<_,(bool,bool,String,i32,bool)>("SELECT restricted,mfa_required,allowed_domains,session_days,enforce_legacy_upgrade FROM project_policy WHERE app=?").bind(app).fetch_optional(a.pool()).await?.unwrap_or_default();
        let (client, uris) = sqlx::query_as::<_, (String, String)>(
            "SELECT client_id,redirect_uris FROM oauth_clients WHERE app=?",
        )
        .bind(app)
        .fetch_optional(a.pool())
        .await?
        .unwrap_or_default();
        let users = members(a.pool(), "project_access", app).await?;
        let admins = members(a.pool(), "admin_scopes", app).await?;
        rows.push(json!({"app":app,"name":name,"restricted":restricted,"mfaRequired":mfa,"allowedDomains":domains.split(',').filter(|s|!s.is_empty()).collect::<Vec<_>>(),
            "sessionDays":days,"legacyUpgrade":legacy || legacy_list.split(',').any(|v| v.trim()==app),"members":users,"admins":admins,"clientId":client,"redirectUris":serde_json::from_str::<Vec<String>>(&uris).ok()}));
    }
    a.finish(json!({"projects":rows})).await
}
pub(super) async fn candidates(
    a: Admin,
    Path(app): Path<String>,
    Query(p): Query<Params>,
) -> Output {
    a.project(&app)?;
    let (limit, offset) = p.page(100, 200);
    let term = p.get("query").trim();
    let mut count = sqlx::QueryBuilder::new("SELECT COUNT(*) FROM users WHERE role <> 'super'");
    let filter = |q: &mut sqlx::QueryBuilder<'_, MySql>| {
        if !a.platform() {
            q.push(" AND (id IN (SELECT user_id FROM sessions WHERE app=")
                .push_bind(app.clone())
                .push(") OR id IN (SELECT uid FROM project_access WHERE app=")
                .push_bind(app.clone())
                .push("))");
        }
        if !term.is_empty() {
            q.push(" AND (LOWER(email) LIKE LOWER(")
                .push_bind(format!("%{term}%"))
                .push(") OR id=")
                .push_bind(term.parse::<i64>().unwrap_or(0))
                .push(")");
        }
    };
    // LIMIT 在排序之后，筛选条件需要插在 ORDER BY 之前，因此单独组装列表 SQL。
    let mut list = sqlx::QueryBuilder::new("SELECT id,email,role FROM users WHERE role <> 'super'");
    filter(&mut count);
    filter(&mut list);
    let total: i64 = count.build_query_scalar().fetch_one(a.pool()).await?;
    list.push(" ORDER BY id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let rows = list
        .build_query_as::<(i64, String, String)>()
        .fetch_all(a.pool())
        .await?;
    let items = rows
        .into_iter()
        .map(|(uid, email, role)| json!({"uid":uid,"email":email,"role":role}))
        .collect::<Vec<_>>();
    a.finish(json!({"items":items,"total":total})).await
}
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Change {
    restricted: bool,
    email: String,
    mfa_required: bool,
    allowed_domains: Vec<String>,
    legacy_upgrade: bool,
    session_days: i32,
    redirect_uris: Vec<String>,
    rotate_secret: bool,
}
pub(super) async fn access(
    a: Admin,
    Path(app): Path<String>,
    method: Method,
    Json(req): Json<Change>,
) -> Output {
    a.project(&app)?;
    let addr = email(&req.email)?;
    let uid: Option<i64> = sqlx::query_scalar("SELECT id FROM users WHERE email=?")
        .bind(&addr)
        .fetch_optional(a.pool())
        .await?;
    let Some(uid) = uid else {
        if method == Method::POST {
            return Err(Error::missing("该用户不存在，请刷新用户列表后重试"));
        }
        return a.ok().await;
    };
    let mut tx = a.pool().begin().await?;
    let action = if method == Method::POST {
        sqlx::query("INSERT INTO project_access(app,uid,granted_by,created_at) VALUES(?,?,?,?) ON DUPLICATE KEY UPDATE uid=uid").bind(&app).bind(uid).bind(a.user.uid).bind(now()).execute(&mut *tx).await?;
        "project.access_grant"
    } else {
        sqlx::query("DELETE FROM project_access WHERE app=? AND uid=?")
            .bind(&app)
            .bind(uid)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE sessions SET revoked_at=? WHERE app=? AND user_id=? AND revoked_at IS NULL",
        )
        .bind(now())
        .bind(&app)
        .bind(uid)
        .execute(&mut *tx)
        .await?;
        "project.access_revoke"
    };
    tx.commit().await?;
    audit(a.pool(), a.user.uid, action, Some(uid), json!({"app":app})).await?;
    a.ok().await
}
pub(super) async fn restrict(a: Admin, Path(app): Path<String>, Json(req): Json<Change>) -> Output {
    a.project(&app)?;
    sqlx::query("INSERT INTO project_policy(app,restricted,updated_by,updated_at) VALUES(?,?,?,?) ON DUPLICATE KEY UPDATE restricted=VALUES(restricted),updated_by=VALUES(updated_by),updated_at=VALUES(updated_at)")
        .bind(&app).bind(req.restricted).bind(a.user.uid).bind(now()).execute(a.pool()).await?;
    if req.restricted {
        sqlx::query(
            "UPDATE sessions SET revoked_at=? WHERE app=? AND revoked_at IS NULL AND user_id NOT IN ( \
             SELECT id FROM users WHERE role='super' \
             UNION SELECT uid FROM project_access WHERE app=? \
             UNION SELECT a.uid FROM admin_scopes a JOIN users u ON u.id=a.uid WHERE a.app=? AND u.role='admin')",
        )
        .bind(now())
        .bind(&app)
        .bind(&app)
        .bind(&app)
        .execute(a.pool())
        .await?;
    }
    audit(
        a.pool(),
        a.user.uid,
        if req.restricted {
            "project.restrict_on"
        } else {
            "project.restrict_off"
        },
        None,
        json!({"app":app}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn policy(a: Admin, Path(app): Path<String>, Json(req): Json<Change>) -> Output {
    a.project(&app)?;
    let mut domains: Vec<String> = req
        .allowed_domains
        .iter()
        .map(|s| {
            s.trim()
                .to_ascii_lowercase()
                .trim_start_matches('@')
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .collect();
    domains.sort();
    domains.dedup();
    let raw = domains.join(",");
    if domains.len() > 20
        || !(0..=90).contains(&req.session_days)
        || raw.len() > 1024
        || domains.iter().any(|d| {
            !d.contains('.')
                || d.split('.').any(|part| {
                    part.is_empty()
                        || part.len() > 63
                        || part.starts_with('-')
                        || part.ends_with('-')
                        || !part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                })
        })
    {
        return Err(Error::bad("域名或会话期限无效"));
    }
    sqlx::query("INSERT INTO project_policy(app,mfa_required,allowed_domains,session_days,enforce_legacy_upgrade,updated_by,updated_at) VALUES(?,?,?,?,?,?,?) ON DUPLICATE KEY UPDATE mfa_required=VALUES(mfa_required),allowed_domains=VALUES(allowed_domains),session_days=VALUES(session_days),enforce_legacy_upgrade=VALUES(enforce_legacy_upgrade),updated_by=VALUES(updated_by),updated_at=VALUES(updated_at)")
        .bind(&app).bind(req.mfa_required).bind(raw).bind(req.session_days).bind(req.legacy_upgrade).bind(a.user.uid).bind(now()).execute(a.pool()).await?;
    let legacy: Option<String> =
        sqlx::query_scalar("SELECT `value` FROM app_config WHERE `key`='totp_enforce_apps'")
            .fetch_optional(a.pool())
            .await?;
    if let Some(raw) = legacy {
        let kept: Vec<&str> = raw
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty() && *v != app)
            .collect();
        if kept.len()
            != raw
                .split(',')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .count()
        {
            if kept.is_empty() {
                sqlx::query("DELETE FROM app_config WHERE `key`='totp_enforce_apps'")
                    .execute(a.pool())
                    .await?;
            } else {
                sqlx::query("INSERT INTO app_config(`key`,`value`) VALUES('totp_enforce_apps',?) ON DUPLICATE KEY UPDATE `value`=VALUES(`value`)")
                    .bind(kept.join(","))
                    .execute(a.pool())
                    .await?;
            }
        }
    }
    audit(
        a.pool(),
        a.user.uid,
        "project.policy_update",
        None,
        json!({"app":app}),
    )
    .await?;
    a.ok().await
}
pub(super) async fn oauth(a: Admin, Path(app): Path<String>, Json(req): Json<Change>) -> Output {
    a.project(&app)?;
    if !crate::APPS[2..].contains(&app.as_str()) {
        return Err(Error::bad("日记应用使用固定的原生客户端回调"));
    }
    if req.redirect_uris.is_empty()
        || req.redirect_uris.len() > 16
        || req.redirect_uris.iter().any(|uri| {
            uri.len() > 2048
                || !url::Url::parse(uri).is_ok_and(|u| {
                    u.scheme() == "https"
                        && u.fragment().is_none()
                        && u.username().is_empty()
                        && u.password().is_none()
                        && !u
                            .query_pairs()
                            .any(|(k, _)| matches!(k.as_ref(), "code" | "state" | "error"))
                })
        })
    {
        return Err(Error::bad("请输入有效的 HTTPS 回调地址"));
    }
    let mut tx = a.pool().begin().await?;
    let existing = sqlx::query_as::<_, (String, String)>(
        "SELECT client_id,secret_hash FROM oauth_clients WHERE app=? FOR UPDATE",
    )
    .bind(&app)
    .fetch_optional(&mut *tx)
    .await?;
    let (client, mut digest) = existing.unwrap_or_else(|| (token(), String::new()));
    let secret = if digest.is_empty() || req.rotate_secret {
        let s = token();
        digest = hash(&s);
        Some(s)
    } else {
        None
    };
    sqlx::query("INSERT INTO oauth_clients(app,client_id,secret_hash,redirect_uris,created_by,created_at) VALUES(?,?,?,?,?,?) ON DUPLICATE KEY UPDATE secret_hash=VALUES(secret_hash),redirect_uris=VALUES(redirect_uris)")
        .bind(&app).bind(&client).bind(digest).bind(json!(req.redirect_uris).to_string()).bind(a.user.uid).bind(now()).execute(&mut *tx).await?;
    tx.commit().await?;
    audit(
        a.pool(),
        a.user.uid,
        "admin.oauth_client.write",
        None,
        json!({"app":app,"rotated":secret.is_some()}),
    )
    .await?;
    a.finish(json!({"app":app,"clientId":client,"redirectUris":req.redirect_uris,"secret":secret}))
        .await
}
