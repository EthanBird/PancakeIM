use anyhow::{Result, anyhow};
use chrono::Utc;
use redis::AsyncCommands;
use serde_json::{Value, json};
use std::sync::atomic::Ordering;
use uuid::Uuid;

use crate::http::friends::are_friends;
use crate::hub::{ActiveStream, ConvMeta, ImHub, MemberInfo};
use crate::proto::{
    ActionInvokePayload, AttachmentRef, CanonicalMessage, Envelope, RecallPayload, ReplyRef,
    SenderSummary,
};

pub async fn get_conv_meta(hub: &ImHub, conv_id: i64) -> Result<ConvMeta> {
    if let Some(cached) = hub.conv_cache.get(&conv_id) {
        return Ok(cached.clone());
    }

    let row: Option<(i64, String)> =
        sqlx::query_as("SELECT id, type FROM conversations WHERE id = $1")
            .bind(conv_id)
            .fetch_optional(&hub.db)
            .await?;

    let (id, conv_type) = row.ok_or_else(|| anyhow!("会话不存在"))?;

    let rows: Vec<(i64, String, String, String)> = sqlx::query_as(
        r#"
        SELECT u.id, u.username, u.user_type, cm.role
        FROM conversation_members cm
        JOIN users u ON u.id = cm.user_id
        WHERE cm.conversation_id = $1
        "#,
    )
    .bind(conv_id)
    .fetch_all(&hub.db)
    .await?;

    let members: Vec<MemberInfo> = rows
        .into_iter()
        .map(|(user_id, username, user_type, role)| MemberInfo {
            user_id,
            username,
            user_type,
            role,
        })
        .collect();

    let meta = ConvMeta {
        id,
        conv_type,
        members,
    };
    hub.conv_cache.insert(conv_id, meta.clone());
    Ok(meta)
}

pub async fn next_seq_id(hub: &ImHub, conv_id: i64) -> Result<i64> {
    let mut conn = hub.redis.clone();
    let key = format!("pk:seq:{conv_id}");
    let seq: i64 = conn.incr(&key, 1).await?;
    Ok(seq)
}

pub async fn enqueue_inbox(hub: &ImHub, user_id: i64, event_json: &str) -> Result<String> {
    let mut conn = hub.redis.clone();
    let key = format!("pk:inbox:{user_id}");
    let id: String = redis::cmd("XADD")
        .arg(&key)
        .arg("MAXLEN")
        .arg("~")
        .arg(hub.config.inbox_max_len)
        .arg("*")
        .arg("payload")
        .arg(event_json)
        .query_async(&mut conn)
        .await?;

    let _: () = conn.expire(&key, hub.config.inbox_ttl_secs).await?;
    hub.metrics.inbox_enqueued.fetch_add(1, Ordering::Relaxed);
    Ok(id)
}

pub async fn pull_inbox(hub: &ImHub, user_id: i64, limit: usize) -> Result<Vec<(String, Value)>> {
    let mut conn = hub.redis.clone();
    let key = format!("pk:inbox:{user_id}");
    let entries: Vec<(String, Vec<(String, String)>)> = redis::cmd("XRANGE")
        .arg(&key)
        .arg("-")
        .arg("+")
        .arg("COUNT")
        .arg(limit.min(500))
        .query_async(&mut conn)
        .await
        .unwrap_or_default();

    let mut items = Vec::with_capacity(entries.len());
    for (entry_id, fields) in entries {
        for (k, v) in fields {
            if k == "payload"
                && let Ok(parsed) = serde_json::from_str::<Value>(&v)
            {
                items.push((entry_id.clone(), parsed));
            }
        }
    }
    Ok(items)
}

pub async fn ack_inbox(hub: &ImHub, user_id: i64, ids: &[String]) -> Result<u64> {
    if ids.is_empty() {
        return Ok(0);
    }
    let mut conn = hub.redis.clone();
    let key = format!("pk:inbox:{user_id}");
    let mut cmd = redis::cmd("XDEL");
    cmd.arg(&key);
    for id in ids {
        cmd.arg(id);
    }
    let deleted: u64 = cmd.query_async(&mut conn).await.unwrap_or(0);
    hub.metrics.inbox_acked.fetch_add(deleted, Ordering::Relaxed);
    Ok(deleted)
}

pub async fn enqueue_bot_update(hub: &ImHub, bot_id: i64, update_json: &str) -> Result<String> {
    let mut conn = hub.redis.clone();
    let key = format!("pk:bot:updates:{bot_id}");
    let id: String = redis::cmd("XADD")
        .arg(&key)
        .arg("MAXLEN")
        .arg("~")
        .arg(500)
        .arg("*")
        .arg("payload")
        .arg(update_json)
        .query_async(&mut conn)
        .await?;
    let _: () = conn.expire(&key, hub.config.bot_updates_ttl_secs).await?;
    Ok(id)
}

#[allow(clippy::too_many_arguments)]
pub async fn route_canonical_message(
    hub: &ImHub,
    sender: SenderSummary,
    sender_conn_id: Option<&str>,
    conversation_id: i64,
    client_msg_id: String,
    text: String,
    blocks: Vec<Value>,
    mentions: Vec<i64>,
    reply_to: Option<ReplyRef>,
    attachments: Vec<AttachmentRef>,
) -> Result<CanonicalMessage> {
    // 1. Input boundary & security checks
    if client_msg_id.is_empty() || client_msg_id.len() > 128 {
        return Err(anyhow!("无效的 client_msg_id"));
    }
    if text.len() > 16_000 {
        return Err(anyhow!("单条消息长度超出限制 (最大 16,000 字符)"));
    }
    if blocks.len() > 24 || mentions.len() > 50 || attachments.len() > 10 {
        return Err(anyhow!("消息结构超出数量限制"));
    }
    if text.trim().is_empty() && blocks.is_empty() && attachments.is_empty() {
        return Err(anyhow!("不能发送空消息"));
    }
    for att in &attachments {
        if !att.url.starts_with("/api/v1/files/") || att.url.contains("..") {
            return Err(anyhow!("非法的附件链接"));
        }
    }

    if sender.user_type == "human"
        && !hub
            .check_rate_limit(&format!("msg_send:{}", sender.id), 30, 5)
            .await
    {
        return Err(anyhow!("发送消息过于频繁，请稍后再试"));
    }

    // 2. Conversation membership & human-to-human friendship boundary check
    let meta = get_conv_meta(hub, conversation_id).await?;
    if !meta.members.iter().any(|m| m.user_id == sender.id) {
        return Err(anyhow!("你已不在该会话中，无法发送消息"));
    }

    if meta.conv_type == "direct"
        && sender.user_type == "human"
        && let Some(peer) = meta.members.iter().find(|m| m.user_id != sender.id)
        && peer.user_type == "human"
        && !are_friends(&hub.db, sender.id, peer.user_id).await
    {
        return Err(anyhow!("对方还不是你的好友（或已解除好友关系），无法发送消息"));
    }

    // 3. Idempotent dedup check
    let dedup_key = format!("pk:dedup:{}:{}", conversation_id, client_msg_id);
    let mut rconn = hub.redis.clone();
    let existing: Option<String> = rconn.get(&dedup_key).await.ok().flatten();
    if let Some(raw) = existing
        && let Ok(prev_msg) = serde_json::from_str::<CanonicalMessage>(&raw)
    {
        return Ok(prev_msg);
    }

    let seq_id = next_seq_id(hub, conversation_id).await?;
    let msg_id = Uuid::now_v7().to_string();
    let server_ts = Utc::now().timestamp_millis();

    let canonical = CanonicalMessage {
        msg_id: msg_id.clone(),
        client_msg_id,
        conversation_id,
        seq_id,
        sender: sender.clone(),
        text,
        blocks,
        mentions,
        reply_to,
        attachments,
        status: "final".to_string(),
        server_ts,
        stream_id: None,
    };

    if let Ok(serialized) = serde_json::to_string(&canonical) {
        let _: Result<(), _> = rconn.set_ex(&dedup_key, serialized, 300).await;
    }

    // Record short-TTL message ownership so recall cannot be spoofed by other members
    let owner_key = format!("pk:msg_owner:{}:{}", conversation_id, msg_id);
    let _: Result<(), _> = rconn
        .set_ex(&owner_key, format!("{}:{}", sender.id, server_ts), 600)
        .await;

    deliver_canonical_message(hub, &meta, &canonical, sender_conn_id).await?;
    hub.metrics.messages_routed.fetch_add(1, Ordering::Relaxed);
    Ok(canonical)
}

pub async fn deliver_canonical_message(
    hub: &ImHub,
    meta: &ConvMeta,
    canonical: &CanonicalMessage,
    sender_conn_id: Option<&str>,
) -> Result<()> {
    let base_data = serde_json::to_value(canonical)?;
    let inbox_json = serde_json::to_string(&json!({
        "kind": "msg.push",
        "data": base_data,
    }))?;

    for member in &meta.members {
        if member.user_type != "human" {
            continue;
        }
        if member.user_id == canonical.sender.id {
            let push_frame = Envelope::new("msg.push", None, base_data.clone()).to_bytes();
            hub.send_to_user(member.user_id, &push_frame, sender_conn_id);
            continue;
        }

        let inbox_id = enqueue_inbox(hub, member.user_id, &inbox_json).await.ok();
        let mut push_data = base_data.clone();
        if let (Some(obj), Some(eid)) = (push_data.as_object_mut(), &inbox_id) {
            obj.insert("_inbox_id".to_string(), json!(eid));
        }
        let push_frame = Envelope::new("msg.push", None, push_data).to_bytes();
        hub.send_to_user(member.user_id, &push_frame, None);
    }

    if canonical.sender.user_type == "human" {
        for member in &meta.members {
            if member.user_type != "bot" {
                continue;
            }
            let should_trigger = if meta.conv_type == "direct" {
                true
            } else {
                let mention_tag = format!("@{}", member.username);
                canonical.mentions.contains(&member.user_id)
                    || canonical.text.contains(&mention_tag)
                    || canonical.text.trim_start().starts_with('/')
            };

            if !should_trigger {
                continue;
            }

            let bot_event = json!({
                "update_type": "message",
                "conversation_id": meta.id,
                "conversation_type": meta.conv_type,
                "message": canonical,
            });
            let bot_frame = Envelope::new("bot.message", None, bot_event.clone()).to_bytes();
            if !hub.send_to_bot(member.user_id, bot_frame)
                && let Ok(raw) = serde_json::to_string(&bot_event)
            {
                let _ = enqueue_bot_update(hub, member.user_id, &raw).await;
            }
        }
    }

    Ok(())
}

pub async fn broadcast_ephemeral_to_conv(
    hub: &ImHub,
    conv_id: i64,
    op: &str,
    data: Value,
    exclude_conn_id: Option<&str>,
) -> Result<()> {
    let meta = get_conv_meta(hub, conv_id).await?;
    let frame = Envelope::new(op, None, data).to_bytes();
    for m in &meta.members {
        if m.user_type == "human" {
            hub.send_to_user(m.user_id, &frame, exclude_conn_id);
        }
    }
    Ok(())
}

pub async fn handle_recall(
    hub: &ImHub,
    sender_id: i64,
    sender_conn_id: &str,
    payload: RecallPayload,
) -> Result<()> {
    let meta = get_conv_meta(hub, payload.conversation_id).await?;
    let Some(my_member) = meta.members.iter().find(|m| m.user_id == sender_id) else {
        return Err(anyhow!("无权操作该会话"));
    };

    // Strict ownership verification: only original sender (within 2 mins) or group owner/admin can recall
    let is_group_admin =
        meta.conv_type == "group" && (my_member.role == "owner" || my_member.role == "admin");

    if !is_group_admin {
        let mut rconn = hub.redis.clone();
        let owner_key = format!("pk:msg_owner:{}:{}", payload.conversation_id, payload.msg_id);
        let owner_val: Option<String> = rconn.get(&owner_key).await.ok().flatten();
        let Some(raw) = owner_val else {
            return Err(anyhow!("超过可撤回时间（2 分钟）或消息不存在"));
        };
        let (owner_id_str, ts_str) = raw.split_once(':').unwrap_or(("0", "0"));
        let owner_id = owner_id_str.parse::<i64>().unwrap_or(0);
        let msg_ts = ts_str.parse::<i64>().unwrap_or(0);
        if owner_id != sender_id {
            return Err(anyhow!("只能撤回自己发送的消息"));
        }
        if Utc::now().timestamp_millis() - msg_ts > 2 * 60 * 1000 {
            return Err(anyhow!("发送超过 2 分钟的消息无法撤回"));
        }
    }

    let event_data = json!({
        "conversation_id": payload.conversation_id,
        "msg_id": payload.msg_id,
        "seq_id": payload.seq_id,
        "recalled_by": sender_id,
        "server_ts": Utc::now().timestamp_millis(),
    });
    let inbox_json = serde_json::to_string(&json!({
        "kind": "msg.recall",
        "data": event_data,
    }))?;

    for m in &meta.members {
        if m.user_type != "human" {
            continue;
        }
        if m.user_id == sender_id {
            let f = Envelope::new("msg.recall", None, event_data.clone()).to_bytes();
            hub.send_to_user(m.user_id, &f, Some(sender_conn_id));
            continue;
        }
        let inbox_id = enqueue_inbox(hub, m.user_id, &inbox_json).await.ok();
        let mut push_data = event_data.clone();
        if let (Some(obj), Some(eid)) = (push_data.as_object_mut(), &inbox_id) {
            obj.insert("_inbox_id".to_string(), json!(eid));
        }
        let f = Envelope::new("msg.recall", None, push_data).to_bytes();
        hub.send_to_user(m.user_id, &f, None);
    }
    Ok(())
}

pub async fn handle_action_invoke(
    hub: &ImHub,
    actor: SenderSummary,
    payload: ActionInvokePayload,
) -> Result<()> {
    let meta = get_conv_meta(hub, payload.conversation_id).await?;
    if !meta.members.iter().any(|m| m.user_id == actor.id) {
        return Err(anyhow!("Forbidden"));
    }

    let update_data = json!({
        "conversation_id": payload.conversation_id,
        "msg_id": payload.msg_id,
        "card_id": payload.card_id,
        "action_id": payload.action_id,
        "action_label": payload.action_label,
        "actor": actor,
        "server_ts": Utc::now().timestamp_millis(),
    });

    let inbox_json = serde_json::to_string(&json!({
        "kind": "action.update",
        "data": update_data,
    }))?;
    for m in &meta.members {
        if m.user_type == "human" {
            let inbox_id = if m.user_id != actor.id {
                enqueue_inbox(hub, m.user_id, &inbox_json).await.ok()
            } else {
                None
            };
            let mut d = update_data.clone();
            if let (Some(obj), Some(eid)) = (d.as_object_mut(), &inbox_id) {
                obj.insert("_inbox_id".to_string(), json!(eid));
            }
            let f = Envelope::new("action.update", None, d).to_bytes();
            hub.send_to_user(m.user_id, &f, None);
        } else if m.user_type == "bot" {
            let bot_event = json!({
                "update_type": "action",
                "conversation_id": payload.conversation_id,
                "msg_id": payload.msg_id,
                "card_id": payload.card_id,
                "action_id": payload.action_id,
                "action_label": payload.action_label,
                "payload": payload.payload,
                "actor": actor,
            });
            let f = Envelope::new("bot.action", None, bot_event.clone()).to_bytes();
            if !hub.send_to_bot(m.user_id, f)
                && let Ok(raw) = serde_json::to_string(&bot_event)
            {
                let _ = enqueue_bot_update(hub, m.user_id, &raw).await;
            }
        }
    }

    Ok(())
}

pub async fn bot_stream_start(
    hub: &ImHub,
    bot: SenderSummary,
    conversation_id: i64,
    stream_id: Option<String>,
    reply_to: Option<ReplyRef>,
    model: Option<String>,
) -> Result<(String, i64)> {
    let meta = get_conv_meta(hub, conversation_id).await?;
    if !meta.members.iter().any(|m| m.user_id == bot.id) {
        return Err(anyhow!("Bot is not a member of conversation"));
    }

    let seq_id = next_seq_id(hub, conversation_id).await?;
    let msg_id = Uuid::now_v7().to_string();
    let sid = stream_id.unwrap_or_else(|| msg_id.clone());
    let now = Utc::now().timestamp_millis();

    let stream = ActiveStream {
        msg_id: msg_id.clone(),
        conversation_id,
        seq_id,
        bot: bot.clone(),
        reply_to: reply_to.clone(),
        markdown_buf: String::new(),
        thinking_buf: String::new(),
        blocks: Vec::new(),
        aborted: false,
        started_at: now,
    };
    hub.active_streams.insert(msg_id.clone(), stream);

    let data = json!({
        "msg_id": msg_id,
        "stream_id": sid,
        "conversation_id": conversation_id,
        "seq_id": seq_id,
        "sender": bot,
        "reply_to": reply_to,
        "model": model,
        "server_ts": now,
    });
    broadcast_ephemeral_to_conv(hub, conversation_id, "stream.start", data, None).await?;
    Ok((msg_id, seq_id))
}

pub async fn bot_stream_delta(
    hub: &ImHub,
    bot_id: i64,
    conversation_id: i64,
    msg_id: &str,
    block_type: &str,
    delta: &str,
) -> Result<bool> {
    if let Some(mut entry) = hub.active_streams.get_mut(msg_id) {
        if entry.bot.id != bot_id {
            return Err(anyhow!("Stream owned by different bot"));
        }
        if entry.aborted {
            return Ok(false);
        }
        if block_type == "thinking" {
            entry.thinking_buf.push_str(delta);
        } else {
            entry.markdown_buf.push_str(delta);
        }
    }

    let data = json!({
        "conversation_id": conversation_id,
        "msg_id": msg_id,
        "block_type": block_type,
        "delta": delta,
    });
    broadcast_ephemeral_to_conv(hub, conversation_id, "stream.delta", data, None).await?;
    hub.metrics
        .stream_deltas_routed
        .fetch_add(1, Ordering::Relaxed);
    Ok(true)
}

pub async fn bot_stream_block(
    hub: &ImHub,
    bot_id: i64,
    conversation_id: i64,
    msg_id: &str,
    block: Value,
) -> Result<()> {
    if let Some(mut entry) = hub.active_streams.get_mut(msg_id) {
        if entry.bot.id != bot_id {
            return Err(anyhow!("Stream owned by different bot"));
        }
        let match_key = block
            .get("call_id")
            .and_then(|v| v.as_str())
            .or_else(|| block.get("card_id").and_then(|v| v.as_str()))
            .map(|s| s.to_string());

        if let Some(k) = match_key {
            if let Some(existing) = entry.blocks.iter_mut().find(|b| {
                b.get("call_id").and_then(|v| v.as_str()) == Some(k.as_str())
                    || b.get("card_id").and_then(|v| v.as_str()) == Some(k.as_str())
            }) {
                *existing = block.clone();
            } else {
                entry.blocks.push(block.clone());
            }
        } else {
            entry.blocks.push(block.clone());
        }
    }

    let data = json!({
        "conversation_id": conversation_id,
        "msg_id": msg_id,
        "block": block,
    });
    broadcast_ephemeral_to_conv(hub, conversation_id, "stream.block", data, None).await?;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub async fn bot_stream_done(
    hub: &ImHub,
    bot: SenderSummary,
    conversation_id: i64,
    msg_id: &str,
    override_text: Option<String>,
    override_blocks: Option<Vec<Value>>,
    status: String,
    usage: Option<Value>,
) -> Result<()> {
    let meta = get_conv_meta(hub, conversation_id).await?;
    let active = hub.active_streams.remove(msg_id).map(|(_, s)| s);
    let now = Utc::now().timestamp_millis();

    let (seq_id, final_text, final_blocks, reply_to, duration_ms) = if let Some(s) = active {
        let mut blocks = Vec::new();
        if !s.thinking_buf.is_empty() {
            blocks.push(json!({
                "type": "thinking",
                "status": "done",
                "duration_ms": (now - s.started_at).max(0),
                "content": s.thinking_buf,
            }));
        }
        blocks.extend(s.blocks);
        let text = override_text.unwrap_or(s.markdown_buf);
        if !text.is_empty() {
            blocks.push(json!({
                "type": "markdown",
                "content": text,
            }));
        }
        let final_blocks = override_blocks.unwrap_or(blocks);
        (s.seq_id, text, final_blocks, s.reply_to, (now - s.started_at).max(0))
    } else {
        let seq_id = next_seq_id(hub, conversation_id).await?;
        let text = override_text.unwrap_or_default();
        let blocks = override_blocks.unwrap_or_else(|| {
            if text.is_empty() {
                vec![]
            } else {
                vec![json!({"type": "markdown", "content": text})]
            }
        });
        (seq_id, text, blocks, None, 0)
    };

    let canonical = CanonicalMessage {
        msg_id: msg_id.to_string(),
        client_msg_id: msg_id.to_string(),
        conversation_id,
        seq_id,
        sender: bot,
        text: final_text,
        blocks: final_blocks,
        mentions: vec![],
        reply_to,
        attachments: vec![],
        status: status.clone(),
        server_ts: now,
        stream_id: Some(msg_id.to_string()),
    };

    let done_data = json!({
        "conversation_id": conversation_id,
        "msg_id": msg_id,
        "status": status,
        "duration_ms": duration_ms,
        "usage": usage,
        "message": canonical,
    });

    let inbox_json = serde_json::to_string(&json!({
        "kind": "msg.push",
        "data": canonical,
    }))?;

    for m in &meta.members {
        if m.user_type != "human" {
            continue;
        }
        let inbox_id = enqueue_inbox(hub, m.user_id, &inbox_json).await.ok();
        let mut d = done_data.clone();
        if let (Some(obj), Some(eid)) = (d.as_object_mut(), &inbox_id) {
            obj.insert("_inbox_id".to_string(), json!(eid));
        }
        let f = Envelope::new("stream.done", None, d).to_bytes();
        hub.send_to_user(m.user_id, &f, None);
    }

    hub.metrics.messages_routed.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

pub async fn abort_stream(
    hub: &ImHub,
    actor_id: i64,
    conversation_id: i64,
    msg_id: &str,
) -> Result<()> {
    let meta = get_conv_meta(hub, conversation_id).await?;
    if !meta.members.iter().any(|m| m.user_id == actor_id) {
        return Err(anyhow!("Forbidden"));
    }

    if let Some(mut s) = hub.active_streams.get_mut(msg_id) {
        s.aborted = true;
        let bot_id = s.bot.id;
        let abort_frame = Envelope::new(
            "bot.abort",
            None,
            json!({
                "conversation_id": conversation_id,
                "msg_id": msg_id,
                "requested_by": actor_id,
            }),
        )
        .to_bytes();
        hub.send_to_bot(bot_id, abort_frame);
    }
    Ok(())
}

pub async fn broadcast_presence(hub: &ImHub, user_id: i64, online: bool, user_type: &str) {
    let frame = Envelope::new(
        "presence",
        None,
        json!({
            "user_id": user_id,
            "online": online,
            "user_type": user_type,
        }),
    )
    .to_bytes();

    for entry in hub.users.iter() {
        for conn in entry.value().iter() {
            let _ = conn.tx.try_send(frame.clone());
        }
    }
}
