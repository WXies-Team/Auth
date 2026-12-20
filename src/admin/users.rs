use super::*;
use sqlx::Row;
fn item(row: &sqlx::mysql::MySqlRow) -> Result<Value> {
    let uid: i64 = row.try_get("id")?;
    let ban: Option<String> = row.try_get("ban")?;
    Ok(
        json!({"uid":uid,"email":row.try_get::<String,_>("email")?,"role":row.try_get::<String,_>("role")?,
        "createdAt":row.try_get::<i64,_>("created_at")?,"totpEnabled":row.try_get::<bool,_>("totp")?,
        "passkeyCount":row.try_get::<i64,_>("keys_count")?,"scopeCount":row.try_get::<i64,_>("scopes")?,
        "nickname":row.try_get::<String,_>("nickname")?,"avatarColor":row.try_get::<i32,_>("color")?,
        "hasAvatar":row.try_get::<bool,_>("avatar")?,"isRoot":uid==ROOT_UID,
        "ban":ban.and_then(|raw|serde_json::from_str::<Value>(&raw).ok())}),
    )
}
const SELECT: &str = r#"SELECT u.id,u.email,u.role,u.created_at,
 EXISTS(SELECT 1 FROM totp_factors WHERE user_id=u.id AND enabled=1) totp,
 (SELECT COUNT(*) FROM passkeys WHERE user_id=u.id) keys_count,
 (SELECT COUNT(*) FROM admin_scopes WHERE uid=u.id) scopes,
 COALESCE(p.nickname,'') nickname,COALESCE(p.avatar_color,0) color,COALESCE(p.avatar_image,'')<>'' avatar,
 (SELECT CAST(JSON_OBJECT('app',app,'untilMs',until_ms,'reason',reason) AS CHAR) FROM user_bans WHERE uid=u.id AND (until_ms=0 OR until_ms>?) ORDER BY app LIMIT 1) ban
 FROM users u LEFT JOIN user_profile p ON p.user_id=u.id "#;
pub(super) async fn list(a: Admin, Query(p): Query<Params>) -> Output {
    a.require_super()?;
    let (limit, offset) = p.page(20, 100);
    let (term, role) = (p.get("query").trim(), p.get("role"));
    let banned = match p.get("banned") {
        "" => None,
        "true" | "1" => Some(true),
        "false" | "0" => Some(false),
        _ => return Err(Error::bad("banned 只能是 true 或 false，请重新选择后重试")),
    };
    let at = now();
    let build = |count: bool| {
        let mut q = QueryBuilder::<MySql>::new(if count {
            "SELECT COUNT(*) FROM users u LEFT JOIN user_profile p ON p.user_id=u.id "
        } else {
            SELECT
        });
        if !count {
            q = QueryBuilder::new("");
            let (left, right) = SELECT.split_once('?').unwrap();
            q.push(left).push_bind(at).push(right);
        }
        q.push(" WHERE 1=1");
        if !term.is_empty() {
            let like = format!("%{term}%");
            q.push(" AND (u.email LIKE ")
                .push_bind(like.clone())
                .push(" OR p.nickname LIKE ")
                .push_bind(like)
                .push(" OR u.id=")
                .push_bind(p.num("query"))
                .push(")");
        }
        if !role.is_empty() {
            q.push(" AND u.role=").push_bind(role.to_owned());
        }
        if let Some(flag) = banned {
            q.push(
                " AND EXISTS(SELECT 1 FROM user_bans WHERE uid=u.id AND (until_ms=0 OR until_ms>",
            )
            .push_bind(at)
            .push("))=")
            .push_bind(flag);
        }
        q
    };
    let total = build(true)
        .build_query_scalar::<i64>()
        .fetch_one(a.pool())
        .await?;
    let mut q = build(false);
    q.push(" ORDER BY u.created_at DESC,u.id DESC LIMIT ")
        .push_bind(limit)
        .push(" OFFSET ")
        .push_bind(offset);
    let items = q
        .build()
        .fetch_all(a.pool())
        .await?
        .iter()
        .map(item)
        .collect::<Result<Vec<_>>>()?;
    a.finish(json!({"items":items,"total":total})).await
}
pub(super) async fn detail(a: Admin, Path(uid): Path<i64>) -> Output {
    a.require_super()?;
    let row = sqlx::query(&format!("{SELECT} WHERE u.id=?"))
        .bind(now())
        .bind(uid)
        .fetch_one(a.pool())
        .await?;
    let mut data = item(&row)?;
    let (pw,image):(bool,String)=sqlx::query_as("SELECT COALESCE(u.password_hash,'')<>'',COALESCE(p.avatar_image,'') FROM users u LEFT JOIN user_profile p ON p.user_id=u.id WHERE u.id=?").bind(uid).fetch_one(a.pool()).await?;
    data["hasPassword"] = json!(pw);
    data["avatarImage"] = json!(image);
    data["scopes"] = json!(scopes(a.pool(), uid).await?);
    data["sessions"] =
        json!(crate::account::sessions::rows(a.pool(), uid, a.user.sid, None).await?);
    let bans = sqlx::query_as::<_, (String, i64, String)>(
        "SELECT app,until_ms,reason FROM user_bans WHERE uid=? AND (until_ms=0 OR until_ms>?)",
    )
    .bind(uid)
    .bind(now())
    .fetch_all(a.pool())
    .await?;
    data["bans"] = Value::Array(
        bans.into_iter()
            .map(|(app, until, reason)| json!({"app":app,"until":until,"reason":reason}))
            .collect(),
    );
    let keys=sqlx::query_as::<_,(i64,String,i64,Option<i64>,bool,bool)>("SELECT id,name,created_at,last_used_at,backup_eligible,backup_state FROM passkeys WHERE user_id=?").bind(uid).fetch_all(a.pool()).await?;
    data["passkeys"]=Value::Array(keys.into_iter().map(|(id,name,t,last,eligible,backup)|json!({"id":id,"name":name,"createdAt":t,"lastUsedAt":last.unwrap_or_default(),"backupEligible":eligible,"backupState":backup})).collect());
    a.finish(data).await
}
pub(super) async fn avatar(a: Admin, Path(uid): Path<i64>) -> Result<Response> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    if !a.visible(uid, false).await? {
        return Err(Error::missing("没有头像"));
    }
    let raw: Option<String> =
        sqlx::query_scalar("SELECT avatar_image FROM user_profile WHERE user_id=?")
            .bind(uid)
            .fetch_optional(a.pool())
            .await?
            .flatten();
    let bytes = STANDARD
        .decode(raw.unwrap_or_default())
        .map_err(|_| Error::missing("没有头像"))?;
    let kind = match bytes.as_slice() {
        [137, 80, 78, 71, ..] => "image/png",
        [71, 73, 70, ..] => "image/gif",
        [82, 73, 70, 70, ..] => "image/webp",
        [255, 216, 255, ..] => "image/jpeg",
        _ => return Err(Error::missing("没有头像")),
    };
    Ok(([(header::CONTENT_TYPE, kind)], bytes).into_response())
}
