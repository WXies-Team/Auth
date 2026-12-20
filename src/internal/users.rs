use super::*;
use crate::login;
use axum::{extract::Path, http::HeaderMap};
use base64::{Engine, engine::general_purpose::STANDARD};
#[derive(Deserialize)]
struct Entry {
    email: String,
    password_hash: Option<String>,
    created_at: i64,
}
pub(super) async fn ensure(State(app): State<App>, body: Bytes) -> Result<Json<Vec<Value>>> {
    let entries: Vec<Entry> = decode(&body)?;
    if entries.len() > 100 {
        return Err(Error::bad("单批最多 100 条"));
    }
    let mut db = app.pool.begin().await?;
    let mut users = vec![];
    for entry in entries {
        let email = login::email(&entry.email)?;
        let uid = match sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE email=?")
            .bind(&email)
            .fetch_optional(&mut *db)
            .await?
        {
            Some(id) => id,
            None => {
                login::create(
                    &mut db,
                    &email,
                    entry.password_hash.as_deref(),
                    entry.created_at,
                )
                .await?
            }
        };
        users.push(json!({"uid":uid,"email":email}));
    }
    db.commit().await?;
    crate::audit(
        &app.pool,
        0,
        "internal.ensure",
        None,
        json!({"count":users.len()}),
    )
    .await?;
    Ok(Json(users))
}
pub(super) async fn avatar(
    State(app): State<App>,
    Extension(s): Extension<Arc<Services>>,
    Path(uid): Path<i64>,
    h: HeaderMap,
) -> Result<Response> {
    if !s.allow(Bucket::Avatar, 600) {
        return Ok(deny("60", FREQUENT));
    }
    render(&app.pool, uid, &h).await
}
pub(crate) async fn render(pool: &MySqlPool, uid: i64, h: &HeaderMap) -> Result<Response> {
    let (name,color,image,updated):(String,i32,Option<String>,i64)=sqlx::query_as("SELECT COALESCE(NULLIF(p.nickname,''),CONCAT('U',u.id)),COALESCE(p.avatar_color,0),p.avatar_image,COALESCE(p.updated_at,0) FROM users u LEFT JOIN user_profile p ON p.user_id=u.id WHERE u.id=?")
        .bind(uid).fetch_one(pool).await?;
    let etag = format!("\"a{uid}-{updated}\"");
    if h.get(header::IF_NONE_MATCH)
        .is_some_and(|v| v == etag.as_str())
    {
        return Ok(StatusCode::NOT_MODIFIED.into_response());
    }
    let (content, data) = if let Some(raw) = image.filter(|s| !s.is_empty()) {
        let bytes = STANDARD
            .decode(raw.replace(['\r', '\n'], ""))
            .map_err(|_| Error::unavailable(BUSY))?;
        let kind = match bytes.as_slice() {
            [137, 80, 78, 71, ..] => "image/png",
            [71, 73, 70, ..] => "image/gif",
            [82, 73, 70, 70, ..] => "image/webp",
            _ => "image/jpeg",
        };
        (kind, bytes)
    } else {
        let colors = [
            "#5B8DEF", "#7C6AF2", "#E2556B", "#FF8A3D", "#2BB673", "#14A8A0", "#E6B422", "#8B7355",
        ];
        let fill = colors.get(color as usize).unwrap_or(&colors[0]);
        let letter = name
            .trim()
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .to_string()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        ("image/svg+xml",format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96"><circle cx="48" cy="48" r="48" fill="{fill}"/><text x="48" y="48" text-anchor="middle" dominant-baseline="central" font-size="40" fill="white">{letter}</text></svg>"#).into_bytes())
    };
    Ok((
        [
            (header::ETAG, etag.as_str()),
            (header::CONTENT_TYPE, content),
            (header::CACHE_CONTROL, "public, max-age=300"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        data,
    )
        .into_response())
}
