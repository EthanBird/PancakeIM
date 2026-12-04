pub mod auth;
pub mod bots;
pub mod conversations;
pub mod files;
pub mod friends;
pub mod users;

use laravel::http::{IntoResponse as _, Json, Response, StatusCode};
use serde_json::{Value, json};
use sqlx::PgPool;

pub type ApiResult = Result<Response, Response>;

pub fn finish(res: ApiResult) -> Response {
    match res {
        Ok(r) | Err(r) => r,
    }
}

pub fn api_ok(v: Value) -> ApiResult {
    Ok(Json(v).into_response())
}

pub fn api_created(v: Value) -> ApiResult {
    Ok(Json(v).with_status(StatusCode::CREATED))
}

pub fn api_err(status: StatusCode, msg: impl Into<String>) -> Response {
    Json(json!({ "message": msg.into() })).with_status(status)
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct UserRow {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub avatar_color: String,
    pub bio: Option<String>,
    pub user_type: String,
    pub bot_owner_id: Option<i64>,
    pub bot_description: Option<String>,
    pub bot_token_prefix: Option<String>,
    pub bot_commands: Option<Value>,
    pub bot_capabilities: Option<Value>,
    pub bot_is_public: bool,
}

impl UserRow {
    pub fn to_public_json(&self) -> Value {
        if self.user_type == "bot" {
            json!({
                "id": self.id,
                "username": self.username,
                "display_name": self.display_name,
                "avatar_color": self.avatar_color,
                "bio": self.bio,
                "user_type": self.user_type,
                "bot_owner_id": self.bot_owner_id,
                "bot_description": self.bot_description,
                "bot_commands": self.bot_commands.clone().unwrap_or_else(|| json!([])),
                "bot_capabilities": self.bot_capabilities.clone().unwrap_or_else(|| json!(["streaming", "thinking", "tools", "cards"])),
                "bot_is_public": self.bot_is_public,
                "bot_token_prefix": self.bot_token_prefix,
            })
        } else {
            json!({
                "id": self.id,
                "username": self.username,
                "display_name": self.display_name,
                "avatar_color": self.avatar_color,
                "bio": self.bio,
                "user_type": self.user_type,
            })
        }
    }
}

pub async fn find_user_by_id(db: &PgPool, id: i64) -> Result<Option<UserRow>, sqlx::Error> {
    sqlx::query_as::<_, UserRow>(
        r#"
        SELECT id, username, display_name, avatar_color, bio, user_type,
               bot_owner_id, bot_description, bot_token_prefix,
               bot_commands, bot_capabilities, bot_is_public
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(id)
    .fetch_optional(db)
    .await
}
