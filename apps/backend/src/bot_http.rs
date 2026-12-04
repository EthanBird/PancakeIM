use axum::Json as AxumJson;
use axum::body::Body;
use axum::extract::Query;
use chrono::{DateTime, Utc};
use laravel::container::Inject;
use laravel::http::{IntoResponse as _, Json, Response, StatusCode, header};
use laravel::routing::Params;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::auth::{BotRecord, authenticate_bot_token};
use crate::hub::ImHub;
use crate::proto::{AttachmentRef, ReplyRef};
use crate::router;

async fn auth_bot(hub: &ImHub, token: &str) -> Result<BotRecord, Response> {
    if let Some(cached) = hub.bot_token_cache.get(token) {
        return Ok(cached.clone());
    }
    match authenticate_bot_token(&hub.db, token).await {
        Ok(b) => {
            hub.bot_token_cache.insert(token.to_string(), b.clone());
            Ok(b)
        }
        Err(e) => Err(Json(json!({ "ok": false, "error": e.to_string() }))
            .with_status(StatusCode::UNAUTHORIZED)),
    }
}

pub async fn get_me(Params(token): Params<String>, hub: Inject<ImHub>) -> Response {
    match auth_bot(&hub, &token).await {
        Ok(bot) => Json(json!({
            "ok": true,
            "result": {
                "id": bot.id,
                "username": bot.username,
                "display_name": bot.display_name,
                "avatar_color": bot.avatar_color,
                "description": bot.bot_description,
                "socket_online": hub.bots.contains_key(&bot.id),
            }
        }))
        .into_response(),
        Err(err) => err,
    }
}

#[derive(Deserialize)]
pub struct GetUpdatesQuery {
    #[serde(default)]
    pub offset: Option<String>,
    #[serde(default = "default_timeout")]
    pub timeout: u64,
    #[serde(default = "default_limit")]
    pub limit: usize,
}

fn default_timeout() -> u64 {
    20
}

fn default_limit() -> usize {
    50
}

pub async fn get_updates(
    Params(token): Params<String>,
    Query(q): Query<GetUpdatesQuery>,
    hub: Inject<ImHub>,
) -> Response {
    let bot = match auth_bot(&hub, &token).await {
        Ok(b) => b,
        Err(err) => return err,
    };

    let Ok(mut conn) = hub.redis_client.get_multiplexed_async_connection().await else {
        return Json(json!({ "ok": false, "error": "Redis unavailable" }))
            .with_status(StatusCode::INTERNAL_SERVER_ERROR);
    };

    let key = format!("pk:bot:updates:{}", bot.id);
    let block_ms = q.timeout.min(30) * 1000;
    let start_id = q.offset.unwrap_or_else(|| "0-0".to_string());

    if start_id != "0-0" && start_id.contains('-') {
        let stale: Vec<(String, Vec<(String, String)>)> = redis::cmd("XRANGE")
            .arg(&key)
            .arg("-")
            .arg(&start_id)
            .query_async(&mut conn)
            .await
            .unwrap_or_default();
        if !stale.is_empty() {
            let mut del_cmd = redis::cmd("XDEL");
            del_cmd.arg(&key);
            for (sid, _) in stale {
                del_cmd.arg(sid);
            }
            let _: Result<u64, _> = del_cmd.query_async(&mut conn).await;
        }
    }

    type StreamReply = Vec<(String, Vec<(String, Vec<(String, String)>)>)>;
    let res: Result<Option<StreamReply>, _> = redis::cmd("XREAD")
        .arg("COUNT")
        .arg(q.limit.min(100))
        .arg("BLOCK")
        .arg(block_ms)
        .arg("STREAMS")
        .arg(&key)
        .arg(&start_id)
        .query_async(&mut conn)
        .await;

    let mut updates = Vec::new();
    if let Ok(Some(streams)) = res {
        for (_stream_name, entries) in streams {
            for (entry_id, fields) in entries {
                for (k, v) in fields {
                    if k == "payload"
                        && let Ok(parsed) = serde_json::from_str::<Value>(&v)
                    {
                        updates.push(json!({
                            "update_id": entry_id,
                            "event": parsed,
                        }));
                    }
                }
            }
        }
    }

    Json(json!({ "ok": true, "result": updates })).into_response()
}

#[derive(Deserialize)]
pub struct HttpSendMessageReq {
    pub conversation_id: i64,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub blocks: Vec<Value>,
    #[serde(default)]
    pub reply_to: Option<ReplyRef>,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
}

pub async fn send_message(
    Params(token): Params<String>,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<HttpSendMessageReq>,
) -> Response {
    let bot = match auth_bot(&hub, &token).await {
        Ok(b) => b,
        Err(err) => return err,
    };

    match router::route_canonical_message(
        &hub,
        bot.to_sender(),
        None,
        req.conversation_id,
        Uuid::now_v7().to_string(),
        req.text,
        req.blocks,
        vec![],
        req.reply_to,
        req.attachments,
    )
    .await
    {
        Ok(msg) => Json(json!({ "ok": true, "result": msg })).into_response(),
        Err(e) => Json(json!({ "ok": false, "error": e.to_string() }))
            .with_status(StatusCode::BAD_REQUEST),
    }
}

#[derive(Deserialize)]
pub struct HttpChatActionReq {
    pub conversation_id: i64,
    #[serde(default = "default_typing")]
    pub action: String,
    #[serde(default = "default_true")]
    pub active: bool,
}

fn default_typing() -> String {
    "typing".to_string()
}

fn default_true() -> bool {
    true
}

pub async fn send_chat_action(
    Params(token): Params<String>,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<HttpChatActionReq>,
) -> Response {
    let bot = match auth_bot(&hub, &token).await {
        Ok(b) => b,
        Err(err) => return err,
    };

    let _ = router::broadcast_ephemeral_to_conv(
        &hub,
        req.conversation_id,
        "typing",
        json!({
            "conversation_id": req.conversation_id,
            "user_id": bot.id,
            "display_name": bot.display_name,
            "active": req.active,
            "action": req.action,
        }),
        None,
    )
    .await;

    Json(json!({ "ok": true })).into_response()
}

#[derive(Deserialize, Serialize)]
pub struct BotCommandSpec {
    pub command: String,
    pub description: String,
}

#[derive(Deserialize)]
pub struct SetCommandsReq {
    pub commands: Vec<BotCommandSpec>,
}

pub async fn set_commands(
    Params(token): Params<String>,
    hub: Inject<ImHub>,
    AxumJson(req): AxumJson<SetCommandsReq>,
) -> Response {
    let bot = match auth_bot(&hub, &token).await {
        Ok(b) => b,
        Err(err) => return err,
    };

    let cleaned: Vec<BotCommandSpec> = req
        .commands
        .into_iter()
        .take(30)
        .filter_map(|c| {
            let cmd: String = c
                .command
                .trim()
                .trim_start_matches('/')
                .to_lowercase()
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
                .take(32)
                .collect();
            let desc = c.description.trim().chars().take(100).collect::<String>();
            if cmd.is_empty() {
                None
            } else {
                Some(BotCommandSpec {
                    command: cmd,
                    description: if desc.is_empty() {
                        "AI Agent 快捷指令".to_string()
                    } else {
                        desc
                    },
                })
            }
        })
        .collect();

    let cmds_json = serde_json::to_value(&cleaned).unwrap_or_else(|_| json!([]));
    if let Err(e) = sqlx::query("UPDATE users SET bot_commands = $1, updated_at = NOW() WHERE id = $2")
        .bind(&cmds_json)
        .bind(bot.id)
        .execute(&hub.db)
        .await
    {
        return Json(json!({ "ok": false, "error": e.to_string() }))
            .with_status(StatusCode::INTERNAL_SERVER_ERROR);
    }

    hub.bot_token_cache.remove(&token);

    // Notify human members of conversations containing this bot so slash command menu refreshes live
    let conv_ids: Vec<(i64,)> =
        sqlx::query_as("SELECT conversation_id FROM conversation_members WHERE user_id = $1")
            .bind(bot.id)
            .fetch_all(&hub.db)
            .await
            .unwrap_or_default();
    for (cid,) in conv_ids {
        let members: Vec<(i64,)> =
            sqlx::query_as("SELECT user_id FROM conversation_members WHERE conversation_id = $1")
                .bind(cid)
                .fetch_all(&hub.db)
                .await
                .unwrap_or_default();
        let uids: Vec<i64> = members.into_iter().map(|(u,)| u).collect();
        hub.notify_conv_changed("conv.updated", cid, &uids);
    }

    Json(json!({ "ok": true, "commands": cleaned })).into_response()
}

#[derive(sqlx::FromRow)]
struct BotTempFileRow {
    id: Uuid,
    conversation_id: i64,
    filename: String,
    mime_type: String,
    storage_path: String,
    expires_at: DateTime<Utc>,
}

pub async fn get_file(
    Params((token, file_id_str)): Params<(String, String)>,
    hub: Inject<ImHub>,
) -> Response {
    let bot = match auth_bot(&hub, &token).await {
        Ok(b) => b,
        Err(err) => return err,
    };

    let Ok(file_id) = Uuid::parse_str(&file_id_str) else {
        return Json(json!({ "ok": false, "error": "Invalid file_id" }))
            .with_status(StatusCode::BAD_REQUEST);
    };

    let rec = sqlx::query_as::<_, BotTempFileRow>(
        "SELECT id, conversation_id, filename, mime_type, storage_path, expires_at FROM temp_files WHERE id = $1",
    )
    .bind(file_id)
    .fetch_optional(&hub.db)
    .await
    .ok()
    .flatten();

    let Some(rec) = rec else {
        return Json(json!({ "ok": false, "error": "File not found or expired" }))
            .with_status(StatusCode::GONE);
    };

    if rec.expires_at <= Utc::now() {
        return Json(json!({ "ok": false, "error": "File expired" })).with_status(StatusCode::GONE);
    }

    let is_member: Option<(i64,)> = sqlx::query_as(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(rec.conversation_id)
    .bind(bot.id)
    .fetch_optional(&hub.db)
    .await
    .ok()
    .flatten();

    if is_member.is_none() {
        return Json(json!({ "ok": false, "error": "Forbidden: bot is not in this conversation" }))
            .with_status(StatusCode::FORBIDDEN);
    }

    let Ok(bytes) = tokio::fs::read(&rec.storage_path).await else {
        return Json(json!({ "ok": false, "error": "File missing on disk" }))
            .with_status(StatusCode::GONE);
    };

    let mut resp = axum::http::Response::new(Body::from(bytes));
    if let Ok(ct) = rec.mime_type.parse() {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    let safe_name: String = rec
        .filename
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != ';' && *c != '\\' && *c != '/')
        .collect();
    if let Ok(cd) = format!("attachment; filename=\"{safe_name}\"").parse() {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    Response::from_http(resp)
}
