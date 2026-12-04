use axum::Json as AxumJson;
use chrono::{DateTime, Utc};
use laravel::container::Inject;
use laravel::http::{HeaderMap, Response, StatusCode};
use laravel::routing::Params;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::auth::{random_hex, require_jwt};
use crate::http::conversations::serialize_single_conversation;
use crate::http::{ApiResult, UserRow, api_created, api_err, api_ok, find_user_by_id, finish};
use crate::hub::ImHub;

pub async fn are_friends(db: &PgPool, u1: i64, u2: i64) -> bool {
    sqlx::query_as::<_, (i64,)>(
        "SELECT 1::bigint FROM friendships WHERE user_id = $1 AND friend_id = $2 LIMIT 1",
    )
    .bind(u1)
    .bind(u2)
    .fetch_optional(db)
    .await
    .ok()
    .flatten()
    .is_some()
}

async fn ensure_user_qr_token(db: &PgPool, user_id: i64) -> Result<String, Response> {
    let existing: Option<(Option<String>,)> =
        sqlx::query_as("SELECT qr_token FROM users WHERE id = $1")
            .bind(user_id)
            .fetch_optional(db)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some((Some(tok),)) = existing
        && !tok.is_empty()
    {
        return Ok(tok);
    }

    let tok = random_hex(16);
    sqlx::query("UPDATE users SET qr_token = $1 WHERE id = $2")
        .bind(&tok)
        .bind(user_id)
        .execute(db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(tok)
}

#[derive(sqlx::FromRow)]
struct FriendJoinRow {
    remark: Option<String>,
    friend_since: DateTime<Utc>,
    direct_conv_id: Option<i64>,
    id: i64,
    username: String,
    display_name: String,
    avatar_color: String,
    bio: Option<String>,
    user_type: String,
    bot_owner_id: Option<i64>,
    bot_description: Option<String>,
    bot_token_prefix: Option<String>,
    bot_commands: Option<Value>,
    bot_capabilities: Option<Value>,
    bot_is_public: bool,
}

#[derive(sqlx::FromRow)]
struct RequestJoinRow {
    req_id: i64,
    message: Option<String>,
    source: String,
    status: String,
    created_at: DateTime<Utc>,
    id: i64,
    username: String,
    display_name: String,
    avatar_color: String,
    bio: Option<String>,
    user_type: String,
    bot_owner_id: Option<i64>,
    bot_description: Option<String>,
    bot_token_prefix: Option<String>,
    bot_commands: Option<Value>,
    bot_capabilities: Option<Value>,
    bot_is_public: bool,
}

impl RequestJoinRow {
    fn to_user_json(&self) -> Value {
        UserRow {
            id: self.id,
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            avatar_color: self.avatar_color.clone(),
            bio: self.bio.clone(),
            user_type: self.user_type.clone(),
            bot_owner_id: self.bot_owner_id,
            bot_description: self.bot_description.clone(),
            bot_token_prefix: self.bot_token_prefix.clone(),
            bot_commands: self.bot_commands.clone(),
            bot_capabilities: self.bot_capabilities.clone(),
            bot_is_public: self.bot_is_public,
        }
        .to_public_json()
    }
}

pub async fn index(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(index_inner(&headers, &hub).await)
}

async fn index_inner(headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;

    let friends_rows = sqlx::query_as::<_, FriendJoinRow>(
        r#"
        SELECT f.remark, f.created_at AS friend_since,
               c.id AS direct_conv_id,
               u.id, u.username, u.display_name, u.avatar_color, u.bio, u.user_type,
               u.bot_owner_id, u.bot_description, u.bot_token_prefix,
               u.bot_commands, u.bot_capabilities, u.bot_is_public
        FROM friendships f
        JOIN users u ON u.id = f.friend_id
        LEFT JOIN conversations c
          ON c.direct_key = (LEAST(f.user_id, f.friend_id)::text || ':' || GREATEST(f.user_id, f.friend_id)::text)
        WHERE f.user_id = $1
        ORDER BY LOWER(COALESCE(f.remark, u.display_name)) ASC
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let friends: Vec<Value> = friends_rows
        .into_iter()
        .map(|r| {
            let mut u = UserRow {
                id: r.id,
                username: r.username,
                display_name: r.display_name,
                avatar_color: r.avatar_color,
                bio: r.bio,
                user_type: r.user_type,
                bot_owner_id: r.bot_owner_id,
                bot_description: r.bot_description,
                bot_token_prefix: r.bot_token_prefix,
                bot_commands: r.bot_commands,
                bot_capabilities: r.bot_capabilities,
                bot_is_public: r.bot_is_public,
            }
            .to_public_json();
            if let Some(obj) = u.as_object_mut() {
                obj.insert("remark".to_string(), json!(r.remark));
                obj.insert("friend_since".to_string(), json!(r.friend_since.to_rfc3339()));
                obj.insert("direct_conversation_id".to_string(), json!(r.direct_conv_id));
                obj.insert("online".to_string(), json!(hub.is_user_online(r.id)));
            }
            u
        })
        .collect();

    let incoming_rows = sqlx::query_as::<_, RequestJoinRow>(
        r#"
        SELECT fr.id AS req_id, fr.message, fr.source, fr.status, fr.created_at,
               u.id, u.username, u.display_name, u.avatar_color, u.bio, u.user_type,
               u.bot_owner_id, u.bot_description, u.bot_token_prefix,
               u.bot_commands, u.bot_capabilities, u.bot_is_public
        FROM friend_requests fr
        JOIN users u ON u.id = fr.from_user_id
        WHERE fr.to_user_id = $1 AND fr.status = 'pending'
        ORDER BY fr.created_at DESC
        LIMIT 50
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let incoming: Vec<Value> = incoming_rows
        .iter()
        .map(|r| {
            json!({
                "id": r.req_id,
                "from_user": r.to_user_json(),
                "message": r.message,
                "source": r.source,
                "status": r.status,
                "created_at": r.created_at.to_rfc3339(),
            })
        })
        .collect();

    let outgoing_rows = sqlx::query_as::<_, RequestJoinRow>(
        r#"
        SELECT fr.id AS req_id, fr.message, fr.source, fr.status, fr.created_at,
               u.id, u.username, u.display_name, u.avatar_color, u.bio, u.user_type,
               u.bot_owner_id, u.bot_description, u.bot_token_prefix,
               u.bot_commands, u.bot_capabilities, u.bot_is_public
        FROM friend_requests fr
        JOIN users u ON u.id = fr.to_user_id
        WHERE fr.from_user_id = $1 AND fr.status = 'pending'
        ORDER BY fr.created_at DESC
        LIMIT 50
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let outgoing: Vec<Value> = outgoing_rows
        .iter()
        .map(|r| {
            json!({
                "id": r.req_id,
                "to_user": r.to_user_json(),
                "message": r.message,
                "source": r.source,
                "status": r.status,
                "created_at": r.created_at.to_rfc3339(),
            })
        })
        .collect();

    api_ok(json!({
        "friends": friends,
        "incoming_requests": incoming,
        "outgoing_requests": outgoing,
    }))
}

pub async fn get_my_qrcode(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(qrcode_inner(&headers, &hub, false).await)
}

pub async fn reset_my_qrcode(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(qrcode_inner(&headers, &hub, true).await)
}

async fn qrcode_inner(headers: &HeaderMap, hub: &ImHub, reset: bool) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let tok = if reset {
        let new_tok = random_hex(16);
        sqlx::query("UPDATE users SET qr_token = $1 WHERE id = $2")
            .bind(&new_tok)
            .bind(claims.sub)
            .execute(&hub.db)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        new_tok
    } else {
        ensure_user_qr_token(&hub.db, claims.sub).await?
    };

    let code = format!("{}.{}", claims.sub, tok);
    api_ok(json!({
        "qr_code": code,
        "qr_uri": format!("pancakeim://friend/{}.{}", claims.sub, tok),
    }))
}

#[derive(Deserialize)]
pub struct ResolveQrReq {
    pub raw: String,
}

/// Parse scanned QR text (supports full URL `?add_friend=uid.tok`, `pancakeim://friend/uid.tok`, or raw `uid.tok`).
pub fn parse_qr_payload(raw: &str) -> Option<(i64, String)> {
    let s = raw.trim();
    let token_part = if let Some(idx) = s.find("add_friend=") {
        let after = &s[idx + "add_friend=".len()..];
        after.split('&').next().unwrap_or("")
    } else if let Some(rest) = s.strip_prefix("pancakeim://friend/") {
        rest
    } else {
        s
    };

    let (id_str, tok) = token_part.split_once('.')?;
    let uid = id_str.parse::<i64>().ok()?;
    if tok.len() < 16 || !tok.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some((uid, tok.to_string()))
}

pub async fn preview_qr(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<ResolveQrReq>,
) -> Response {
    finish(preview_qr_inner(&headers, &hub, req).await)
}

async fn preview_qr_inner(headers: &HeaderMap, hub: &ImHub, req: ResolveQrReq) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let (target_id, qr_tok) = parse_qr_payload(&req.raw)
        .ok_or_else(|| api_err(StatusCode::UNPROCESSABLE_ENTITY, "无效的 PancakeIM 好友二维码"))?;

    let row: Option<(Option<String>,)> =
        sqlx::query_as("SELECT qr_token FROM users WHERE id = $1 AND user_type = 'human'")
            .bind(target_id)
            .fetch_optional(&hub.db)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((Some(saved_tok),)) = row else {
        return Err(api_err(StatusCode::NOT_FOUND, "二维码已失效或用户不存在"));
    };
    if saved_tok != qr_tok {
        return Err(api_err(StatusCode::GONE, "该二维码已被用户重置失效"));
    }

    let target = find_user_by_id(&hub.db, target_id)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "用户不存在"))?;

    let is_friend = are_friends(&hub.db, claims.sub, target.id).await;
    api_ok(json!({
        "user": target.to_public_json(),
        "is_friend": is_friend,
        "is_self": claims.sub == target.id,
        "qr_code": format!("{}.{}", target.id, qr_tok),
    }))
}

#[derive(Deserialize)]
pub struct SendFriendRequestReq {
    #[serde(default)]
    pub target_user_id: Option<i64>,
    #[serde(default)]
    pub qr_code: Option<String>,
    #[serde(default)]
    pub message: Option<String>,
}

pub async fn send_request(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<SendFriendRequestReq>,
) -> Response {
    finish(send_request_inner(&headers, &hub, req).await)
}

async fn send_request_inner(
    headers: &HeaderMap,
    hub: &ImHub,
    req: SendFriendRequestReq,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    if !hub
        .check_rate_limit(&format!("friend_req:{}", claims.sub), 20, 60)
        .await
    {
        return Err(api_err(StatusCode::TOO_MANY_REQUESTS, "好友申请过于频繁，请稍后再试"));
    }

    let (target_id, source) = if let Some(ref qr) = req.qr_code
        && !qr.trim().is_empty()
    {
        let (uid, tok) = parse_qr_payload(qr)
            .ok_or_else(|| api_err(StatusCode::UNPROCESSABLE_ENTITY, "无效的好友二维码"))?;
        let row: Option<(Option<String>,)> =
            sqlx::query_as("SELECT qr_token FROM users WHERE id = $1 AND user_type = 'human'")
                .bind(uid)
                .fetch_optional(&hub.db)
                .await
                .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        let Some((Some(saved_tok),)) = row else {
            return Err(api_err(StatusCode::NOT_FOUND, "二维码无效或用户不存在"));
        };
        if saved_tok != tok {
            return Err(api_err(StatusCode::GONE, "该二维码已被重置失效"));
        }
        (uid, "qrcode")
    } else if let Some(uid) = req.target_user_id {
        (uid, "search")
    } else {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "请指定目标用户或二维码"));
    };

    if target_id == claims.sub {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "不能添加自己为好友"));
    }

    let target = find_user_by_id(&hub.db, target_id)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .filter(|u| u.user_type == "human")
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "目标用户不存在"))?;

    if are_friends(&hub.db, claims.sub, target.id).await {
        return api_ok(json!({ "status": "already_friends", "message": "你们已经是好友了" }));
    }

    // Check if the other person ALREADY sent us a pending request -> auto-accept!
    let reverse_pending: Option<(i64,)> = sqlx::query_as(
        "SELECT id FROM friend_requests WHERE from_user_id = $1 AND to_user_id = $2 AND status = 'pending' LIMIT 1",
    )
    .bind(target.id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if let Some((rev_id,)) = reverse_pending {
        let conv = accept_friendship_tx(hub, rev_id, target.id, claims.sub).await?;
        return api_ok(json!({
            "status": "accepted",
            "conversation": conv,
            "message": "对方也向你发送过申请，已自动成为好友",
        }));
    }

    let existing_pending: Option<(i64,)> = sqlx::query_as(
        "SELECT id FROM friend_requests WHERE from_user_id = $1 AND to_user_id = $2 AND status = 'pending' LIMIT 1",
    )
    .bind(claims.sub)
    .bind(target.id)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let msg_clean = req
        .message
        .map(|m| m.trim().chars().take(180).collect::<String>())
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| format!("我是 {}，请求添加你为好友", claims.display_name));

    let req_id = if let Some((eid,)) = existing_pending {
        sqlx::query(
            "UPDATE friend_requests SET message = $1, source = $2, updated_at = NOW() WHERE id = $3",
        )
        .bind(&msg_clean)
        .bind(source)
        .bind(eid)
        .execute(&hub.db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        eid
    } else {
        let (id,): (i64,) = sqlx::query_as(
            "INSERT INTO friend_requests (from_user_id, to_user_id, message, source, status) VALUES ($1, $2, $3, $4, 'pending') RETURNING id",
        )
        .bind(claims.sub)
        .bind(target.id)
        .bind(&msg_clean)
        .bind(source)
        .fetch_one(&hub.db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        id
    };

    hub.notify_user_event(
        target.id,
        "friend.updated",
        json!({
            "event": "friend.request",
            "request_id": req_id,
            "from_user": claims.to_sender(),
            "message": msg_clean,
        }),
    );

    api_created(json!({
        "status": "pending",
        "request_id": req_id,
        "message": "好友申请已发送",
    }))
}

pub async fn accept_request(
    Params(req_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(accept_request_inner(req_id, &headers, &hub).await)
}

async fn accept_request_inner(req_id: i64, headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let row: Option<(i64, i64, String)> = sqlx::query_as(
        "SELECT from_user_id, to_user_id, status FROM friend_requests WHERE id = $1",
    )
    .bind(req_id)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((from_id, to_id, status)) = row else {
        return Err(api_err(StatusCode::NOT_FOUND, "好友申请不存在"));
    };
    if to_id != claims.sub {
        return Err(api_err(StatusCode::FORBIDDEN, "无权操作此好友申请"));
    }
    if status != "pending" {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "该申请已处理"));
    }

    let conv = accept_friendship_tx(hub, req_id, from_id, to_id).await?;
    api_ok(json!({
        "ok": true,
        "conversation": conv,
    }))
}

async fn accept_friendship_tx(
    hub: &ImHub,
    req_id: i64,
    u1: i64,
    viewer_id: i64,
) -> Result<Value, Response> {
    let mut tx = hub
        .db
        .begin()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    sqlx::query("UPDATE friend_requests SET status = 'accepted', updated_at = NOW() WHERE id = $1")
        .bind(req_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    // Clean any reverse pending requests too
    let _ = sqlx::query(
        "UPDATE friend_requests SET status = 'accepted', updated_at = NOW() WHERE ((from_user_id = $1 AND to_user_id = $2) OR (from_user_id = $2 AND to_user_id = $1)) AND status = 'pending'",
    )
    .bind(u1)
    .bind(viewer_id)
    .execute(&mut *tx)
    .await;

    sqlx::query(
        "INSERT INTO friendships (user_id, friend_id) VALUES ($1, $2), ($2, $1) ON CONFLICT DO NOTHING",
    )
    .bind(u1)
    .bind(viewer_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (a, b) = if u1 < viewer_id {
        (u1, viewer_id)
    } else {
        (viewer_id, u1)
    };
    let direct_key = format!("{a}:{b}");

    let existing_conv: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE direct_key = $1")
            .bind(&direct_key)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let conv_id = if let Some((cid,)) = existing_conv {
        cid
    } else {
        let (cid,): (i64,) = sqlx::query_as(
            "INSERT INTO conversations (type, title, avatar_color, direct_key, created_by) VALUES ('direct', NULL, '#007AFF', $1, $2) RETURNING id",
        )
        .bind(&direct_key)
        .bind(viewer_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, 'member'), ($1, $3, 'member') ON CONFLICT DO NOTHING",
        )
        .bind(cid)
        .bind(u1)
        .bind(viewer_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        cid
    };

    tx.commit()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    hub.notify_conv_changed("conv.created", conv_id, &[u1, viewer_id]);
    hub.notify_user_event(u1, "friend.updated", json!({ "event": "friend.accepted", "conversation_id": conv_id }));
    hub.notify_user_event(viewer_id, "friend.updated", json!({ "event": "friend.accepted", "conversation_id": conv_id }));

    serialize_single_conversation(&hub.db, conv_id, viewer_id).await
}

pub async fn reject_request(
    Params(req_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(reject_request_inner(req_id, &headers, &hub).await)
}

async fn reject_request_inner(req_id: i64, headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let res = sqlx::query(
        "UPDATE friend_requests SET status = 'rejected', updated_at = NOW() WHERE id = $1 AND to_user_id = $2 AND status = 'pending'",
    )
    .bind(req_id)
    .bind(claims.sub)
    .execute(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if res.rows_affected() == 0 {
        return Err(api_err(StatusCode::NOT_FOUND, "申请不存在或已处理"));
    }
    api_ok(json!({ "ok": true }))
}

pub async fn remove_friend(
    Params(friend_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(remove_friend_inner(friend_id, &headers, &hub).await)
}

async fn remove_friend_inner(friend_id: i64, headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    sqlx::query(
        "DELETE FROM friendships WHERE (user_id = $1 AND friend_id = $2) OR (user_id = $2 AND friend_id = $1)",
    )
    .bind(claims.sub)
    .bind(friend_id)
    .execute(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (a, b) = if claims.sub < friend_id {
        (claims.sub, friend_id)
    } else {
        (friend_id, claims.sub)
    };
    let direct_key = format!("{a}:{b}");
    if let Ok(Some((cid,))) =
        sqlx::query_as::<_, (i64,)>("SELECT id FROM conversations WHERE direct_key = $1")
            .bind(&direct_key)
            .fetch_optional(&hub.db)
            .await
    {
        hub.conv_cache.remove(&cid);
    }

    hub.notify_user_event(friend_id, "friend.updated", json!({ "event": "friend.removed", "user_id": claims.sub }));
    hub.notify_user_event(claims.sub, "friend.updated", json!({ "event": "friend.removed", "user_id": friend_id }));

    api_ok(json!({ "ok": true }))
}
