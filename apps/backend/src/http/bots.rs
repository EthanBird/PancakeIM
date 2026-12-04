use axum::Json as AxumJson;
use laravel::container::Inject;
use laravel::http::{HeaderMap, Response, StatusCode};
use laravel::routing::Params;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{random_hex, require_jwt, sha256_hex};
use crate::http::conversations::serialize_single_conversation;
use crate::http::{ApiResult, UserRow, api_created, api_err, api_ok, finish};
use crate::hub::ImHub;

pub async fn index(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(index_inner(&headers, &hub).await)
}

async fn index_inner(headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;

    let my_bots = sqlx::query_as::<_, UserRow>(
        r#"
        SELECT id, username, display_name, avatar_color, bio, user_type,
               bot_owner_id, bot_description, bot_token_prefix,
               bot_commands, bot_capabilities, bot_is_public
        FROM users
        WHERE user_type = 'bot' AND bot_owner_id = $1
        ORDER BY id DESC
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let public_bots = sqlx::query_as::<_, UserRow>(
        r#"
        SELECT id, username, display_name, avatar_color, bio, user_type,
               bot_owner_id, bot_description, bot_token_prefix,
               bot_commands, bot_capabilities, bot_is_public
        FROM users
        WHERE user_type = 'bot' AND bot_is_public = TRUE AND COALESCE(bot_owner_id, 0) != $1
        ORDER BY id DESC
        LIMIT 30
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    api_ok(json!({
        "my_bots": my_bots.iter().map(UserRow::to_public_json).collect::<Vec<_>>(),
        "public_bots": public_bots.iter().map(UserRow::to_public_json).collect::<Vec<_>>(),
    }))
}

#[derive(Deserialize)]
pub struct CreateBotReq {
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub bot_description: Option<String>,
    #[serde(default)]
    pub avatar_color: Option<String>,
    #[serde(default)]
    pub bot_is_public: bool,
    #[serde(default)]
    pub bot_commands: Option<Value>,
}

pub async fn store(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<CreateBotReq>,
) -> Response {
    finish(store_inner(&headers, &hub, req).await)
}

async fn store_inner(headers: &HeaderMap, hub: &ImHub, req: CreateBotReq) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let username = req.username.trim().to_lowercase();
    if username.len() < 3
        || username.len() > 32
        || !username.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "Bot 用户名需为 3-32 位字母、数字或下划线",
        ));
    }

    let display_name = req.display_name.trim().to_string();
    if display_name.is_empty() || display_name.len() > 60 {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "请输入 Bot 名称"));
    }

    let avatar_color = req
        .avatar_color
        .filter(|c| c.starts_with('#') && c.len() == 7)
        .unwrap_or_else(|| "#5856D6".to_string());
    let description = req
        .bot_description
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "本地 AI Agent（通过 PancakeIM SDK 接入）".to_string());
    let commands = req.bot_commands.unwrap_or_else(|| {
        json!([
            { "command": "help", "description": "查看 Agent 能力与指令列表" },
            { "command": "status", "description": "检查本地 Agent 运行状态" }
        ])
    });
    let capabilities = json!(["streaming", "thinking", "tools", "cards"]);

    let plain_token = format!("pk_bot_{}", random_hex(24));
    let token_hash = sha256_hex(&plain_token);
    let token_prefix = format!("{}…", &plain_token[..14]);

    let mut tx = hub
        .db
        .begin()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let bot = sqlx::query_as::<_, UserRow>(
        r#"
        INSERT INTO users (
            name, username, display_name, avatar_color, user_type,
            bot_owner_id, bot_description, bot_token_hash, bot_token_prefix,
            bot_commands, bot_capabilities, bot_is_public
        )
        VALUES ($1, $2, $3, $4, 'bot', $5, $6, $7, $8, $9, $10, $11)
        RETURNING id, username, display_name, avatar_color, bio, user_type,
                  bot_owner_id, bot_description, bot_token_prefix,
                  bot_commands, bot_capabilities, bot_is_public
        "#,
    )
    .bind(&display_name)
    .bind(&username)
    .bind(&display_name)
    .bind(&avatar_color)
    .bind(claims.sub)
    .bind(&description)
    .bind(&token_hash)
    .bind(&token_prefix)
    .bind(&commands)
    .bind(&capabilities)
    .bind(req.bot_is_public)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| {
        if e.to_string().contains("username") {
            api_err(StatusCode::UNPROCESSABLE_ENTITY, "该 Bot 用户名已被占用")
        } else {
            api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string())
        }
    })?;

    let (a, b) = if claims.sub < bot.id {
        (claims.sub, bot.id)
    } else {
        (bot.id, claims.sub)
    };
    let direct_key = format!("{a}:{b}");

    let (conv_id,): (i64,) = sqlx::query_as(
        "INSERT INTO conversations (type, title, avatar_color, direct_key, created_by) VALUES ('direct', NULL, $1, $2, $3) RETURNING id",
    )
    .bind(&bot.avatar_color)
    .bind(&direct_key)
    .bind(claims.sub)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, 'member'), ($1, $3, 'bot')",
    )
    .bind(conv_id)
    .bind(claims.sub)
    .bind(bot.id)
    .execute(&mut *tx)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    tx.commit()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    hub.notify_conv_changed("conv.created", conv_id, &[claims.sub]);
    let conv_json = serialize_single_conversation(&hub.db, conv_id, claims.sub).await?;

    api_created(json!({
        "bot": bot.to_public_json(),
        "bot_token": plain_token,
        "conversation": conv_json,
    }))
}

#[derive(Deserialize)]
pub struct UpdateBotReq {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub bot_description: Option<String>,
    #[serde(default)]
    pub avatar_color: Option<String>,
    #[serde(default)]
    pub bot_is_public: Option<bool>,
    #[serde(default)]
    pub bot_commands: Option<Value>,
}

pub async fn update(
    Params(bot_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<UpdateBotReq>,
) -> Response {
    finish(update_inner(bot_id, &headers, &hub, req).await)
}

async fn update_inner(
    bot_id: i64,
    headers: &HeaderMap,
    hub: &ImHub,
    req: UpdateBotReq,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let existing = sqlx::query_as::<_, UserRow>(
        r#"
        SELECT id, username, display_name, avatar_color, bio, user_type,
               bot_owner_id, bot_description, bot_token_prefix,
               bot_commands, bot_capabilities, bot_is_public
        FROM users
        WHERE id = $1 AND user_type = 'bot' AND bot_owner_id = $2
        "#,
    )
    .bind(bot_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "Bot 不存在或无权限"))?;

    let display_name = req
        .display_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(existing.display_name);
    let desc = req.bot_description.or(existing.bot_description);
    let color = req
        .avatar_color
        .filter(|c| c.starts_with('#') && c.len() == 7)
        .unwrap_or(existing.avatar_color);
    let is_public = req.bot_is_public.unwrap_or(existing.bot_is_public);
    let commands = req.bot_commands.or(existing.bot_commands);

    let updated = sqlx::query_as::<_, UserRow>(
        r#"
        UPDATE users
        SET name = $1, display_name = $1, bot_description = $2, avatar_color = $3,
            bot_is_public = $4, bot_commands = $5, updated_at = NOW()
        WHERE id = $6
        RETURNING id, username, display_name, avatar_color, bio, user_type,
                  bot_owner_id, bot_description, bot_token_prefix,
                  bot_commands, bot_capabilities, bot_is_public
        "#,
    )
    .bind(&display_name)
    .bind(&desc)
    .bind(&color)
    .bind(is_public)
    .bind(&commands)
    .bind(bot_id)
    .fetch_one(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    api_ok(json!({ "bot": updated.to_public_json() }))
}

pub async fn rotate_token(
    Params(bot_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(rotate_token_inner(bot_id, &headers, &hub).await)
}

async fn rotate_token_inner(bot_id: i64, headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let plain_token = format!("pk_bot_{}", random_hex(24));
    let token_hash = sha256_hex(&plain_token);
    let token_prefix = format!("{}…", &plain_token[..14]);

    let updated = sqlx::query_as::<_, UserRow>(
        r#"
        UPDATE users
        SET bot_token_hash = $1, bot_token_prefix = $2, updated_at = NOW()
        WHERE id = $3 AND user_type = 'bot' AND bot_owner_id = $4
        RETURNING id, username, display_name, avatar_color, bio, user_type,
                  bot_owner_id, bot_description, bot_token_prefix,
                  bot_commands, bot_capabilities, bot_is_public
        "#,
    )
    .bind(&token_hash)
    .bind(&token_prefix)
    .bind(bot_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "Bot 不存在或无权限"))?;

    hub.revoke_bot(bot_id, None);

    api_ok(json!({
        "bot": updated.to_public_json(),
        "bot_token": plain_token,
    }))
}

pub async fn destroy(
    Params(bot_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(destroy_inner(bot_id, &headers, &hub).await)
}

async fn destroy_inner(bot_id: i64, headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let res = sqlx::query("DELETE FROM users WHERE id = $1 AND user_type = 'bot' AND bot_owner_id = $2")
        .bind(bot_id)
        .bind(claims.sub)
        .execute(&hub.db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if res.rows_affected() == 0 {
        return Err(api_err(StatusCode::NOT_FOUND, "Bot 不存在或无权限"));
    }

    hub.revoke_bot(bot_id, Some(claims.sub));
    api_ok(json!({ "ok": true }))
}
