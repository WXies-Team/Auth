mod deletion;
mod export;
pub(crate) mod sessions;

pub(crate) use deletion::{on_login, sweep};

use crate::{App, Error, Result, User, audit, now};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::MySqlPool;

pub(crate) fn routes() -> Router<App> {
    Router::new()
        .route(
            "/api/profile",
            get(get_profile)
                .put(update_profile)
                .layer(DefaultBodyLimit::max(1536 * 1024)),
        )
        .route("/api/sessions", get(sessions::list))
        .route("/api/sessions/{id}", delete(sessions::kick))
        .route("/api/sessions/revoke-many", post(sessions::many))
        .route("/api/sessions/revoke-others", post(sessions::others))
        .route("/api/security-log", get(export::activity))
        .route("/api/account/export", post(export::download))
        .route("/api/connected-apps", get(connected))
        .route("/api/connected-apps/{app}", delete(revoke))
        .route("/auth/delete", post(deletion::request))
        .route(
            "/web/delete-cancel",
            get(deletion::page).post(deletion::cancel),
        )
        .route("/web/delete-cancel/info", get(deletion::info))
}

fn ok() -> Json<Value> {
    Json(json!({"ok": true}))
}

async fn record(pool: &MySqlPool, uid: i64, action: &str, target: Option<i64>, detail: Value) {
    // 业务事务已提交，审计写入失败不能诱发客户端重复提交。
    if audit(pool, uid, action, target, detail).await.is_err() {
        eprintln!("写入账号审计失败 uid={uid} action={action}");
    }
}

async fn profile(pool: &MySqlPool, uid: i64) -> Result<Value> {
    let (notify, name, color, image, updated) = sqlx::query_as::<
        _,
        (
            bool,
            Option<String>,
            Option<i32>,
            Option<String>,
            Option<i64>,
        ),
    >(
        "SELECT u.login_notify,p.nickname,p.avatar_color,p.avatar_image,p.updated_at
             FROM users u LEFT JOIN user_profile p ON p.user_id=u.id WHERE u.id=?",
    )
    .bind(uid)
    .fetch_optional(pool)
    .await?
    .ok_or_else(Error::unauthorized)?;
    Ok(
        json!({"nickname":name.unwrap_or_default(),"avatarColor":color.unwrap_or_default(),
        "avatarImage":image.filter(|s| !s.is_empty()),"updatedAt":updated.unwrap_or_default(),
        "loginNotify":notify}),
    )
}

fn has_scope(user: &User, scope: &str) -> bool {
    user.scope
        .split_ascii_whitespace()
        .any(|value| value == scope)
}

fn diary_client(user: &User) -> bool {
    matches!(user.app.as_str(), "CalorieDiary" | "ExpenseDiary")
}

fn require_profile_read(user: &User) -> Result<()> {
    if user.app == "web" {
        return Ok(());
    }
    if !diary_client(user) || !has_scope(user, "avatar") || !has_scope(user, "nickname") {
        return Err(Error::forbidden("当前应用无权查看账号资料"));
    }
    Ok(())
}

fn require_profile_write(user: &User) -> Result<()> {
    if user.app == "web" {
        return Ok(());
    }
    if !diary_client(user) || !has_scope(user, "profile.write") {
        return Err(Error::forbidden("当前应用无权修改账号资料"));
    }
    Ok(())
}

async fn get_profile(State(app): State<App>, user: User) -> Result<Json<Value>> {
    require_profile_read(&user)?;
    let mut value = profile(&app.pool, user.uid).await?;
    if user.app != "web" {
        value
            .as_object_mut()
            .expect("profile object")
            .remove("loginNotify");
    }
    Ok(Json(value))
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct ProfileUpdate {
    nickname: String,
    avatar_color: i64,
    avatar_image: Option<String>,
    login_notify: Option<bool>,
}

async fn update_profile(
    State(app): State<App>,
    user: User,
    Json(input): Json<ProfileUpdate>,
) -> Result<Response> {
    require_profile_write(&user)?;
    if input.login_notify.is_some() && user.app != "web" {
        return Err(Error::forbidden("应用不能修改登录提醒设置"));
    }
    let name = input.nickname.trim();
    if name.chars().count() > 64 {
        return Err(Error::bad("昵称最多 64 个字符，请精简后重试"));
    }
    let color = i32::try_from(input.avatar_color)
        .map_err(|_| Error::bad("头像颜色取值超出范围，请重新选择颜色"))?;
    let image = input.avatar_image.filter(|s| !s.is_empty());
    if let Some(raw) = &image {
        let data = STANDARD
            .decode(raw.replace(['\r', '\n'], ""))
            .map_err(|_| Error::bad("头像图片必须是 Base64 编码，请重新上传图片"))?;
        if data.len() > 700 * 1024 {
            return Ok((
                StatusCode::PAYLOAD_TOO_LARGE,
                Json(json!({"message":"头像图片过大（上限 700 KB），请压缩后重新上传"})),
            )
                .into_response());
        }
    }
    let mut tx = app.pool.begin().await?;
    let previous =
        sqlx::query_scalar::<_, bool>("SELECT login_notify FROM users WHERE id=? FOR UPDATE")
            .bind(user.uid)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(Error::unauthorized)?;
    let mut detail = json!({"nickname_len":input.nickname.chars().count().to_string(),
        "avatar_image_set":if image.is_some() {"1"} else {"0"}});
    if let Some(raw) = &image {
        detail["avatar_image_len"] = json!(raw.len().to_string());
    }
    if let Some(notify) = input.login_notify {
        sqlx::query("UPDATE users SET login_notify=? WHERE id=?")
            .bind(notify)
            .bind(user.uid)
            .execute(&mut *tx)
            .await?;
        detail["login_notify"] = json!(notify.to_string());
    }
    let updated = now();
    sqlx::query("INSERT INTO user_profile(user_id,nickname,avatar_color,avatar_image,updated_at)
        VALUES(?,?,?,?,?) ON DUPLICATE KEY UPDATE nickname=VALUES(nickname),
        avatar_color=VALUES(avatar_color),avatar_image=VALUES(avatar_image),updated_at=VALUES(updated_at)")
        .bind(user.uid).bind(name).bind(color).bind(&image).bind(updated).execute(&mut *tx).await?;
    tx.commit().await?;
    record(&app.pool, user.uid, "profile.update", None, detail).await;
    let mut value = json!({"nickname":name,"avatarColor":color,"avatarImage":image,
        "updatedAt":updated,"loginNotify":input.login_notify.unwrap_or(previous)});
    if user.app != "web" {
        value
            .as_object_mut()
            .expect("profile object")
            .remove("loginNotify");
    }
    Ok(Json(value).into_response())
}

async fn apps(pool: &MySqlPool, uid: i64) -> Result<Vec<Value>> {
    let rows = sqlx::query_as::<_, (String, String, i64, i64)>(
        "SELECT app,scopes,created_at,last_used_at FROM oauth_consents
         WHERE uid=? ORDER BY last_used_at DESC,app",
    )
    .bind(uid)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|(app,scopes,created,last)| json!({
        "app":app,"name":crate::mail::name(&app),"scopes":scopes.split_whitespace().collect::<Vec<_>>(),
        "createdAt":created,"lastUsedAt":last})).collect())
}

async fn connected(State(app): State<App>, user: User) -> Result<Json<Vec<Value>>> {
    Ok(Json(apps(&app.pool, user.uid).await?))
}

async fn revoke(
    State(app): State<App>,
    user: User,
    Path(project): Path<String>,
) -> Result<Json<Value>> {
    user.strong()?;
    if !matches!(
        project.as_str(),
        "CalorieDiary" | "ExpenseDiary" | "Shortener" | "EPassportForMikey"
    ) {
        return Err(Error::bad("未知项目，请刷新后重试"));
    }
    let mut tx = app.pool.begin().await?;
    sqlx::query("DELETE FROM oauth_consents WHERE uid=? AND app=?")
        .bind(user.uid)
        .bind(&project)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE sessions SET revoked_at=? WHERE user_id=? AND app=? AND revoked_at IS NULL",
    )
    .bind(now())
    .bind(user.uid)
    .bind(&project)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    record(
        &app.pool,
        user.uid,
        "oauth.consent_revoke",
        Some(user.uid),
        json!({"app":project}),
    )
    .await;
    Ok(ok())
}
