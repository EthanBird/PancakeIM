use axum::Json as AxumJson;
use chrono::{DateTime, Utc};
use laravel::container::Inject;
use laravel::http::{HeaderMap, Response, StatusCode};
use laravel::routing::Params;
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::PgPool;

use crate::auth::require_jwt;
use crate::http::friends::are_friends;
use crate::http::{ApiResult, UserRow, api_created, api_err, api_ok, find_user_by_id, finish};
use crate::hub::ImHub;

const GROUP_COLORS: &[&str] = &["#5856D6", "#007AFF", "#AF52DE", "#34C759", "#FF9500", "#00C7BE"];

#[derive(sqlx::FromRow)]
struct ConvRow {
    id: i64,
    conv_type: String,
    title: Option<String>,
    avatar_color: String,
    pinned: bool,
    muted: bool,
    role: String,
    created_at: Option<DateTime<Utc>>,
    updated_at: Option<DateTime<Utc>>,
}

#[derive(Clone, sqlx::FromRow)]
struct MemberJoinRow {
    conversation_id: i64,
    role: String,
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

impl MemberJoinRow {
    fn to_member_json(&self) -> Value {
        let user = UserRow {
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
        };
        let mut obj = user.to_public_json();
        if let Some(m) = obj.as_object_mut() {
            m.insert("role".to_string(), json!(self.role));
        }
        obj
    }
}

pub async fn serialize_single_conversation(
    db: &PgPool,
    conv_id: i64,
    viewer_id: i64,
) -> Result<Value, Response> {
    let row = sqlx::query_as::<_, ConvRow>(
        r#"
        SELECT c.id, c.type AS conv_type, c.title, c.avatar_color,
               cm.pinned, cm.muted, cm.role, c.created_at, c.updated_at
        FROM conversations c
        JOIN conversation_members cm ON cm.conversation_id = c.id
        WHERE c.id = $1 AND cm.user_id = $2
        "#,
    )
    .bind(conv_id)
    .bind(viewer_id)
    .fetch_optional(db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "Conversation not found"))?;

    let members = sqlx::query_as::<_, MemberJoinRow>(
        r#"
        SELECT cm.conversation_id, cm.role,
               u.id, u.username, u.display_name, u.avatar_color, u.bio, u.user_type,
               u.bot_owner_id, u.bot_description, u.bot_token_prefix,
               u.bot_commands, u.bot_capabilities, u.bot_is_public
        FROM conversation_members cm
        JOIN users u ON u.id = cm.user_id
        WHERE cm.conversation_id = $1
        ORDER BY cm.joined_at ASC
        "#,
    )
    .bind(conv_id)
    .fetch_all(db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    Ok(build_conv_json(&row, &members, viewer_id))
}

fn build_conv_json(row: &ConvRow, members: &[MemberJoinRow], viewer_id: i64) -> Value {
    let mut title = row.title.clone().unwrap_or_default();
    let mut avatar_color = row.avatar_color.clone();
    let mut peer = Value::Null;

    if row.conv_type == "direct"
        && let Some(other) = members.iter().find(|m| m.id != viewer_id)
    {
        title = other.display_name.clone();
        avatar_color = other.avatar_color.clone();
        peer = other.to_member_json();
    }

    let has_bot = members.iter().any(|m| m.user_type == "bot");
    let member_list: Vec<Value> = members.iter().map(MemberJoinRow::to_member_json).collect();

    json!({
        "id": row.id,
        "type": row.conv_type,
        "title": if title.is_empty() { "未命名会话".to_string() } else { title },
        "avatar_color": avatar_color,
        "peer": peer,
        "members": member_list,
        "pinned": row.pinned,
        "muted": row.muted,
        "role": row.role,
        "has_bot": has_bot,
        "created_at": row.created_at.map(|t| t.to_rfc3339()),
        "updated_at": row.updated_at.map(|t| t.to_rfc3339()),
    })
}

pub async fn index(headers: HeaderMap, hub: Inject<ImHub>) -> Response {
    finish(index_inner(&headers, &hub).await)
}

async fn index_inner(headers: &HeaderMap, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let convs = sqlx::query_as::<_, ConvRow>(
        r#"
        SELECT c.id, c.type AS conv_type, c.title, c.avatar_color,
               cm.pinned, cm.muted, cm.role, c.created_at, c.updated_at
        FROM conversations c
        JOIN conversation_members cm ON cm.conversation_id = c.id
        WHERE cm.user_id = $1
        ORDER BY cm.pinned DESC, c.updated_at DESC
        "#,
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if convs.is_empty() {
        return api_ok(json!({ "conversations": [] }));
    }

    let ids: Vec<i64> = convs.iter().map(|c| c.id).collect();
    let all_members = sqlx::query_as::<_, MemberJoinRow>(
        r#"
        SELECT cm.conversation_id, cm.role,
               u.id, u.username, u.display_name, u.avatar_color, u.bio, u.user_type,
               u.bot_owner_id, u.bot_description, u.bot_token_prefix,
               u.bot_commands, u.bot_capabilities, u.bot_is_public
        FROM conversation_members cm
        JOIN users u ON u.id = cm.user_id
        WHERE cm.conversation_id = ANY($1)
        ORDER BY cm.joined_at ASC
        "#,
    )
    .bind(&ids)
    .fetch_all(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut result = Vec::with_capacity(convs.len());
    for c in &convs {
        let members: Vec<MemberJoinRow> = all_members
            .iter()
            .filter(|m| m.conversation_id == c.id)
            .cloned()
            .collect();
        result.push(build_conv_json(c, &members, claims.sub));
    }

    api_ok(json!({ "conversations": result }))
}

#[derive(Deserialize)]
pub struct CreateDirectReq {
    pub target_user_id: i64,
}

pub async fn create_direct(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<CreateDirectReq>,
) -> Response {
    finish(create_direct_inner(&headers, &hub, req).await)
}

async fn create_direct_inner(headers: &HeaderMap, hub: &ImHub, req: CreateDirectReq) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    if req.target_user_id == claims.sub {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "不能与自己创建私聊"));
    }

    let target = find_user_by_id(&hub.db, req.target_user_id)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .ok_or_else(|| api_err(StatusCode::NOT_FOUND, "目标用户不存在"))?;

    if target.user_type == "bot" && !target.bot_is_public && target.bot_owner_id != Some(claims.sub) {
        return Err(api_err(StatusCode::FORBIDDEN, "该 AI Agent 未公开，无法发起会话"));
    }
    if target.user_type == "human" && !are_friends(&hub.db, claims.sub, target.id).await {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "请先添加对方为好友后再发起私聊",
        ));
    }

    let (a, b) = if claims.sub < target.id {
        (claims.sub, target.id)
    } else {
        (target.id, claims.sub)
    };
    let direct_key = format!("{a}:{b}");

    let existing: Option<(i64,)> =
        sqlx::query_as("SELECT id FROM conversations WHERE direct_key = $1")
            .bind(&direct_key)
            .fetch_optional(&hub.db)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (conv_id, created) = if let Some((id,)) = existing {
        (id, false)
    } else {
        let mut tx = hub
            .db
            .begin()
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let (id,): (i64,) = sqlx::query_as(
            r#"
            INSERT INTO conversations (type, title, avatar_color, direct_key, created_by)
            VALUES ('direct', NULL, $1, $2, $3)
            RETURNING id
            "#,
        )
        .bind(&target.avatar_color)
        .bind(&direct_key)
        .bind(claims.sub)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        let target_role = if target.user_type == "bot" { "bot" } else { "member" };
        sqlx::query(
            "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, 'member'), ($1, $3, $4)",
        )
        .bind(id)
        .bind(claims.sub)
        .bind(target.id)
        .bind(target_role)
        .execute(&mut *tx)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

        tx.commit()
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
        (id, true)
    };

    if created {
        hub.notify_conv_changed("conv.created", conv_id, &[claims.sub, target.id]);
    }
    let payload = serialize_single_conversation(&hub.db, conv_id, claims.sub).await?;
    if created {
        api_created(json!({ "conversation": payload }))
    } else {
        api_ok(json!({ "conversation": payload }))
    }
}

#[derive(Deserialize)]
pub struct CreateGroupReq {
    pub title: String,
    #[serde(default)]
    pub member_ids: Vec<i64>,
}

pub async fn create_group(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<CreateGroupReq>,
) -> Response {
    finish(create_group_inner(&headers, &hub, req).await)
}

async fn create_group_inner(headers: &HeaderMap, hub: &ImHub, req: CreateGroupReq) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let title = req.title.trim().to_string();
    if title.is_empty() || title.len() > 80 {
        return Err(api_err(StatusCode::UNPROCESSABLE_ENTITY, "请输入有效的群聊名称"));
    }

    let color = GROUP_COLORS[(Utc::now().timestamp_subsec_nanos() as usize) % GROUP_COLORS.len()];
    let mut tx = hub
        .db
        .begin()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let (conv_id,): (i64,) = sqlx::query_as(
        "INSERT INTO conversations (type, title, avatar_color, created_by) VALUES ('group', $1, $2, $3) RETURNING id",
    )
    .bind(&title)
    .bind(color)
    .bind(claims.sub)
    .fetch_one(&mut *tx)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, 'owner')",
    )
    .bind(conv_id)
    .bind(claims.sub)
    .execute(&mut *tx)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let mut all_ids = vec![claims.sub];
    for uid in req.member_ids {
        if uid == claims.sub || all_ids.contains(&uid) {
            continue;
        }
        if let Ok(Some(u)) = find_user_by_id(&hub.db, uid).await {
            if u.user_type == "bot" && !u.bot_is_public && u.bot_owner_id != Some(claims.sub) {
                continue;
            }
            if u.user_type == "human" && !are_friends(&hub.db, claims.sub, u.id).await {
                continue;
            }
            let role = if u.user_type == "bot" { "bot" } else { "member" };
            let _ = sqlx::query(
                "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(conv_id)
            .bind(u.id)
            .bind(role)
            .execute(&mut *tx)
            .await;
            all_ids.push(u.id);
        }
    }

    tx.commit()
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    hub.notify_conv_changed("conv.created", conv_id, &all_ids);
    let payload = serialize_single_conversation(&hub.db, conv_id, claims.sub).await?;
    api_created(json!({ "conversation": payload }))
}

#[derive(Deserialize)]
pub struct AddMembersReq {
    pub user_ids: Vec<i64>,
}

pub async fn add_members(
    Params(conv_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<AddMembersReq>,
) -> Response {
    finish(add_members_inner(conv_id, &headers, &hub, req).await)
}

async fn add_members_inner(
    conv_id: i64,
    headers: &HeaderMap,
    hub: &ImHub,
    req: AddMembersReq,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let conv: Option<(String,)> = sqlx::query_as("SELECT type FROM conversations WHERE id = $1")
        .bind(conv_id)
        .fetch_optional(&hub.db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((ctype,)) = conv else {
        return Err(api_err(StatusCode::NOT_FOUND, "群聊不存在"));
    };
    if ctype != "group" {
        return Err(api_err(
            StatusCode::UNPROCESSABLE_ENTITY,
            "私聊不支持添加成员，请创建群组",
        ));
    }

    let is_member: Option<(i64,)> = sqlx::query_as(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    if is_member.is_none() {
        return Err(api_err(StatusCode::FORBIDDEN, "无权操作该群组"));
    }

    for uid in req.user_ids {
        if let Ok(Some(u)) = find_user_by_id(&hub.db, uid).await {
            if u.user_type == "bot" && !u.bot_is_public && u.bot_owner_id != Some(claims.sub) {
                continue;
            }
            if u.user_type == "human" && !are_friends(&hub.db, claims.sub, u.id).await {
                continue;
            }
            if u.user_type == "human" && !are_friends(&hub.db, claims.sub, u.id).await {
                continue;
            }
            let role = if u.user_type == "bot" { "bot" } else { "member" };
            let _ = sqlx::query(
                "INSERT INTO conversation_members (conversation_id, user_id, role) VALUES ($1, $2, $3) ON CONFLICT DO NOTHING",
            )
            .bind(conv_id)
            .bind(u.id)
            .bind(role)
            .execute(&hub.db)
            .await;
        }
    }
    let _ = sqlx::query("UPDATE conversations SET updated_at = NOW() WHERE id = $1")
        .bind(conv_id)
        .execute(&hub.db)
        .await;

    let all_ids: Vec<(i64,)> =
        sqlx::query_as("SELECT user_id FROM conversation_members WHERE conversation_id = $1")
            .bind(conv_id)
            .fetch_all(&hub.db)
            .await
            .unwrap_or_default();
    let uids: Vec<i64> = all_ids.into_iter().map(|(x,)| x).collect();
    hub.notify_conv_changed("conv.members_changed", conv_id, &uids);

    let payload = serialize_single_conversation(&hub.db, conv_id, claims.sub).await?;
    api_ok(json!({ "conversation": payload }))
}

pub async fn remove_member(
    Params((conv_id, member_id)): Params<(i64, i64)>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    finish(remove_member_inner(conv_id, member_id, &headers, &hub).await)
}

async fn remove_member_inner(
    conv_id: i64,
    member_id: i64,
    headers: &HeaderMap,
    hub: &ImHub,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    let my_role: Option<(String,)> = sqlx::query_as(
        "SELECT role FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    let Some((role,)) = my_role else {
        return Err(api_err(StatusCode::FORBIDDEN, "Forbidden"));
    };
    if member_id != claims.sub && role != "owner" && role != "admin" {
        return Err(api_err(StatusCode::FORBIDDEN, "仅群主或管理员可移除成员"));
    }
    if member_id != claims.sub {
        let target_role: Option<(String,)> = sqlx::query_as(
            "SELECT role FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
        )
        .bind(conv_id)
        .bind(member_id)
        .fetch_optional(&hub.db)
        .await
        .ok()
        .flatten();
        if target_role.as_ref().map(|(r,)| r.as_str()) == Some("owner") {
            return Err(api_err(StatusCode::FORBIDDEN, "无法移除群主"));
        }
    }

    let affected: Vec<(i64,)> =
        sqlx::query_as("SELECT user_id FROM conversation_members WHERE conversation_id = $1")
            .bind(conv_id)
            .fetch_all(&hub.db)
            .await
            .unwrap_or_default();
    let uids: Vec<i64> = affected.into_iter().map(|(x,)| x).collect();

    let _ = sqlx::query(
        "DELETE FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conv_id)
    .bind(member_id)
    .execute(&hub.db)
    .await;

    // If owner left the group, transfer ownership to earliest human member or delete empty group
    if member_id == claims.sub && role == "owner" {
        let next_owner: Option<(i64,)> = sqlx::query_as(
            r#"
            SELECT cm.user_id
            FROM conversation_members cm
            JOIN users u ON u.id = cm.user_id
            WHERE cm.conversation_id = $1 AND u.user_type = 'human'
            ORDER BY cm.joined_at ASC
            LIMIT 1
            "#,
        )
        .bind(conv_id)
        .fetch_optional(&hub.db)
        .await
        .ok()
        .flatten();

        if let Some((next_uid,)) = next_owner {
            let _ = sqlx::query(
                "UPDATE conversation_members SET role = 'owner' WHERE conversation_id = $1 AND user_id = $2",
            )
            .bind(conv_id)
            .bind(next_uid)
            .execute(&hub.db)
            .await;
        } else {
            let _ = sqlx::query("DELETE FROM conversations WHERE id = $1")
                .bind(conv_id)
                .execute(&hub.db)
                .await;
        }
    }

    hub.notify_conv_changed("conv.members_changed", conv_id, &uids);
    let conv_val = if member_id == claims.sub {
        Value::Null
    } else {
        serialize_single_conversation(&hub.db, conv_id, claims.sub)
            .await
            .unwrap_or(Value::Null)
    };
    api_ok(json!({ "ok": true, "conversation": conv_val }))
}

#[derive(Deserialize)]
pub struct UpdatePrefsReq {
    #[serde(default)]
    pub pinned: Option<bool>,
    #[serde(default)]
    pub muted: Option<bool>,
}

pub async fn update_preferences(
    Params(conv_id): Params<i64>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<UpdatePrefsReq>,
) -> Response {
    finish(update_preferences_inner(conv_id, &headers, &hub, req).await)
}

async fn update_preferences_inner(
    conv_id: i64,
    headers: &HeaderMap,
    hub: &ImHub,
    req: UpdatePrefsReq,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    if let Some(p) = req.pinned {
        let _ = sqlx::query(
            "UPDATE conversation_members SET pinned = $1 WHERE conversation_id = $2 AND user_id = $3",
        )
        .bind(p)
        .bind(conv_id)
        .bind(claims.sub)
        .execute(&hub.db)
        .await;
    }
    if let Some(m) = req.muted {
        let _ = sqlx::query(
            "UPDATE conversation_members SET muted = $1 WHERE conversation_id = $2 AND user_id = $3",
        )
        .bind(m)
        .bind(conv_id)
        .bind(claims.sub)
        .execute(&hub.db)
        .await;
    }
    api_ok(json!({ "ok": true }))
}
