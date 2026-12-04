use axum::Json as AxumJson;
use chrono::{Duration, Utc};
use laravel::container::Inject;
use laravel::http::{HeaderMap, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::auth::{issue_ed25519_jwt, random_hex, require_jwt, sha256_hex};
use crate::http::{ApiResult, UserRow, api_created, api_err, api_ok, find_user_by_id, finish};
use crate::hub::ImHub;

const APPLE_COLORS: &[&str] = &[
    "#007AFF", "#5856D6", "#AF52DE", "#FF2D55", "#FF9500", "#34C759", "#00C7BE", "#32ADE6",
];

#[derive(Deserialize)]
pub struct RegisterReq {
    pub username: String,
    pub display_name: String,
    #[serde(default)]
    pub email: Option<String>,
    pub password: String,
    #[serde(default)]
    pub device_id: Option<String>,
}

pub async fn register(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<RegisterReq>,
) -> Response {
    finish(register_inner(&headers, &hub, req).await)
}

fn client_ip(headers: &HeaderMap) -> String {
    headers
        .get("x-real-ip")
        .or_else(|| headers.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string())
}

async fn register_inner(headers: &HeaderMap, hub: &ImHub, req: RegisterReq) -> ApiResult {
    let ip = client_ip(headers);
    if !hub.check_rate_limit(&format!("register:{ip}"), 10, 60).await {
        return Err(api_err(
            StatusCode::TOO_MANY_REQUESTS,
            "注册请求过于频繁，请 1 分钟后再试",
        ));
    }
    let username = req.username.trim().to_lowercase();
    if username.len() < 3
        || username.len() > 32
        || !username.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err(api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "用户名需为 3-32 位字母、数字或下划线",
        ));
    }

    let display_name = req.display_name.trim().to_string();
    if display_name.is_empty() || display_name.len() > 60 {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "请输入有效昵称"));
    }

    if req.password.len() < 6 || req.password.len() > 72 {
        return Err(api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "密码长度需为 6-72 位",
        ));
    }

    let email = req
        .email
        .map(|e| e.trim().to_lowercase())
        .filter(|e| !e.is_empty());

    let pw_hash = laravel::hash::make(&req.password)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let color_idx = (Utc::now().timestamp_subsec_nanos() as usize) % APPLE_COLORS.len();
    let avatar_color = APPLE_COLORS[color_idx];
    let qr_token = random_hex(16);

    let user = sqlx::query_as::<_, UserRow>(
        r#"
        INSERT INTO users (name, username, display_name, email, password, avatar_color, qr_token, user_type)
        VALUES ($1, $2, $3, $4, $5, $6, $7, 'human')
        RETURNING id, username, display_name, avatar_color, bio, user_type,
                  bot_owner_id, bot_description, bot_token_prefix,
                  bot_commands, bot_capabilities, bot_is_public
        "#,
    )
    .bind(&display_name)
    .bind(&username)
    .bind(&display_name)
    .bind(&email)
    .bind(pw_hash.as_str())
    .bind(avatar_color)
    .bind(&qr_token)
    .fetch_one(&hub.db)
    .await
    .map_err(|e| {
        let msg = e.to_string();
        if msg.contains("username") {
            api_err(StatusCode::UNPROCESSABLE_ENTITY, "该用户名已被注册")
        } else if msg.contains("email") {
            api_err(StatusCode::UNPROCESSABLE_ENTITY, "该邮箱已被注册")
        } else {
            api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("注册失败: {e}"))
        }
    })?;

    let payload = issue_session(hub, &user, req.device_id.as_deref()).await?;
    api_created(payload)
}

#[derive(Deserialize)]
pub struct LoginReq {
    pub account: String,
    pub password: String,
    #[serde(default)]
    pub device_id: Option<String>,
}

pub async fn login(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<LoginReq>,
) -> Response {
    finish(login_inner(&headers, &hub, req).await)
}

async fn login_inner(headers: &HeaderMap, hub: &ImHub, req: LoginReq) -> ApiResult {
    let ip = client_ip(headers);
    if !hub.check_rate_limit(&format!("login:{ip}"), 15, 60).await {
        return Err(api_err(
            StatusCode::TOO_MANY_REQUESTS,
            "登录尝试次数过多，请 1 分钟后再试",
        ));
    }
    let account = req.account.trim().to_lowercase();
    let row: Option<(i64, Option<String>)> = sqlx::query_as(
        r#"
        SELECT id, password
        FROM users
        WHERE user_type = 'human' AND (LOWER(username) = $1 OR LOWER(email) = $1)
        LIMIT 1
        "#,
    )
    .bind(&account)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((uid, Some(stored_hash))) = row else {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "账号或密码错误"));
    };

    if !laravel::hash::check(&req.password, &stored_hash).await {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "账号或密码错误"));
    }

    let user = find_user_by_id(&hub.db, uid)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "用户不存在"))?;

    let payload = issue_session(hub, &user, req.device_id.as_deref()).await?;
    api_ok(payload)
}

#[derive(Deserialize)]
pub struct RefreshReq {
    pub refresh_token: String,
    #[serde(default)]
    pub device_id: Option<String>,
}

pub async fn refresh(hub: Inject<ImHub>, AxumJson(req): AxumJson<RefreshReq>) -> Response {
    finish(refresh_inner(&hub, req).await)
}

async fn refresh_inner(hub: &ImHub, req: RefreshReq) -> ApiResult {
    let hash = sha256_hex(&req.refresh_token);
    let row: Option<(i64, i64, Option<String>)> = sqlx::query_as(
        r#"
        SELECT id, user_id, device_id
        FROM refresh_tokens
        WHERE token_hash = $1 AND revoked_at IS NULL AND expires_at > NOW()
        LIMIT 1
        "#,
    )
    .bind(&hash)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((token_id, user_id, old_device)) = row else {
        return Err(api_err(
            StatusCode::UNAUTHORIZED,
            "Refresh token invalid or expired",
        ));
    };

    let _ = sqlx::query("UPDATE refresh_tokens SET revoked_at = NOW() WHERE id = $1")
        .bind(token_id)
        .execute(&hub.db)
        .await;

    let user = find_user_by_id(&hub.db, user_id)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|u| u.user_type == "human")
        .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "User not found"))?;

    let dev = req.device_id.or(old_device);
    let payload = issue_session(hub, &user, dev.as_deref()).await?;
    api_ok(payload)
}

#[derive(Deserialize, Default)]
pub struct LogoutReq {
    #[serde(default)]
    pub refresh_token: Option<String>,
}

pub async fn logout(hub: Inject<ImHub>, AxumJson(req): AxumJson<LogoutReq>) -> Response {
    if let Some(tok) = req.refresh_token.filter(|s| !s.is_empty()) {
        let hash = sha256_hex(&tok);
        let _ = sqlx::query("UPDATE refresh_tokens SET revoked_at = NOW() WHERE token_hash = $1")
            .bind(hash)
            .execute(&hub.db)
            .await;
    }
    finish(api_ok(json!({ "ok": true })))
}

pub async fn me(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(me_inner(&headers, &hub).await)
}

async fn me_inner(headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let user = find_user_by_id(&hub.db, claims.sub)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|u| u.user_type == "human")
        .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "User not found"))?;

    api_ok(json!({ "user": user.to_public_json() }))
}

#[derive(Deserialize)]
pub struct UpdateMeReq {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub avatar_color: Option<String>,
}

pub async fn update_me(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<UpdateMeReq>,
) -> Response {
    finish(update_me_inner(&headers, &hub, req).await)
}

async fn update_me_inner(headers: &HeaderMap, hub: &ImHub, req: UpdateMeReq) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let current = find_user_by_id(&hub.db, claims.sub)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| api_err(StatusCode::UNAUTHORIZED, "User not found"))?;

    let next_name = req
        .display_name
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or(current.display_name);
    let next_bio = req.bio.or(current.bio);
    let next_color = req
        .avatar_color
        .filter(|c| c.starts_with('#') && c.len() == 7)
        .unwrap_or(current.avatar_color);

    let updated = sqlx::query_as::<_, UserRow>(
        r#"
        UPDATE users
        SET name = $1, display_name = $1, bio = $2, avatar_color = $3, updated_at = NOW()
        WHERE id = $4
        RETURNING id, username, display_name, avatar_color, bio, user_type,
                  bot_owner_id, bot_description, bot_token_prefix,
                  bot_commands, bot_capabilities, bot_is_public
        "#,
    )
    .bind(&next_name)
    .bind(&next_bio)
    .bind(&next_color)
    .bind(claims.sub)
    .fetch_one(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let access_token = issue_ed25519_jwt(
        &hub.config.jwt_signing_key,
        updated.id,
        &updated.username,
        &updated.display_name,
        &updated.avatar_color,
        &updated.user_type,
        hub.config.access_ttl_secs,
    );

    api_ok(json!({
        "user": updated.to_public_json(),
        "access_token": access_token,
    }))
}

async fn issue_session(hub: &ImHub, user: &UserRow, device_id: Option<&str>) -> Result<Value, Response> {
    let access_token = issue_ed25519_jwt(
        &hub.config.jwt_signing_key,
        user.id,
        &user.username,
        &user.display_name,
        &user.avatar_color,
        &user.user_type,
        hub.config.access_ttl_secs,
    );

    let plain_refresh = format!("pk_rt_{}", random_hex(32));
    let hash = sha256_hex(&plain_refresh);
    let expires_at = Utc::now() + Duration::days(hub.config.refresh_ttl_days);

    sqlx::query(
        "INSERT INTO refresh_tokens (user_id, token_hash, device_id, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(user.id)
    .bind(&hash)
    .bind(device_id)
    .bind(expires_at)
    .execute(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(json!({
        "user": user.to_public_json(),
        "access_token": access_token,
        "refresh_token": plain_refresh,
        "expires_in": hub.config.access_ttl_secs,
    }))
}
