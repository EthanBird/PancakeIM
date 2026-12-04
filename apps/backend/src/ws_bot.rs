use axum::extract::Query;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::IntoResponse as _;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use laravel::container::Inject;
use laravel::http::Response;
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use tokio::time::{Duration, timeout};
use tracing::{info, warn};
use uuid::Uuid;

use crate::auth::{BotRecord, authenticate_bot_token};
use crate::hub::{BotConn, ImHub};
use crate::proto::{
    BotAuthPayload, BotSendPayload, BotStreamBlockPayload, BotStreamDeltaPayload,
    BotStreamDonePayload, BotStreamStartPayload, Envelope, TypingPayload,
};
use crate::router;

#[derive(Deserialize, Default)]
pub struct BotWsQuery {
    pub token: Option<String>,
}

pub async fn ws_bot_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<BotWsQuery>,
    hub: Inject<ImHub>,
) -> Response {
    let hub_arc: Arc<ImHub> = hub.into();
    Response::from_http(
        ws.max_message_size(1024 * 1024)
            .on_upgrade(move |socket| handle_bot_socket(socket, query, hub_arc))
            .into_response(),
    )
}

async fn resolve_bot(hub: &ImHub, token: &str) -> anyhow::Result<BotRecord> {
    if let Some(cached) = hub.bot_token_cache.get(token) {
        return Ok(cached.clone());
    }
    let rec = authenticate_bot_token(&hub.db, token).await?;
    hub.bot_token_cache.insert(token.to_string(), rec.clone());
    Ok(rec)
}

async fn handle_bot_socket(socket: WebSocket, query: BotWsQuery, hub: Arc<ImHub>) {
    let (mut ws_sink, mut ws_stream) = socket.split();

    let bot = if let Some(tok) = query.token {
        match resolve_bot(&hub, &tok).await {
            Ok(b) => b,
            Err(e) => {
                let err = Envelope::error(None, "UNAUTHORIZED", e.to_string()).to_bytes();
                let _ = ws_sink
                    .send(Message::Text(String::from_utf8_lossy(&err).into_owned().into()))
                    .await;
                return;
            }
        }
    } else {
        match timeout(Duration::from_secs(10), ws_stream.next()).await {
            Ok(Some(Ok(Message::Text(txt)))) => match serde_json::from_str::<Envelope>(&txt) {
                Ok(env) if env.op == "bot.auth" => {
                    match serde_json::from_value::<BotAuthPayload>(env.data) {
                        Ok(auth) => match resolve_bot(&hub, &auth.token).await {
                            Ok(b) => b,
                            Err(e) => {
                                let err = Envelope::error(env.req_id, "UNAUTHORIZED", e.to_string())
                                    .to_bytes();
                                let _ = ws_sink
                                    .send(Message::Text(
                                        String::from_utf8_lossy(&err).into_owned().into(),
                                    ))
                                    .await;
                                return;
                            }
                        },
                        Err(e) => {
                            let err = Envelope::error(env.req_id, "BAD_AUTH", e.to_string()).to_bytes();
                            let _ = ws_sink
                                .send(Message::Text(
                                    String::from_utf8_lossy(&err).into_owned().into(),
                                ))
                                .await;
                            return;
                        }
                    }
                }
                _ => {
                    let err = Envelope::error(None, "AUTH_REQUIRED", "First frame must be bot.auth")
                        .to_bytes();
                    let _ = ws_sink
                        .send(Message::Text(String::from_utf8_lossy(&err).into_owned().into()))
                        .await;
                    return;
                }
            },
            _ => return,
        }
    };

    let bot_id = bot.id;
    let conn_id = Uuid::new_v4().to_string();
    let (tx, mut rx) = mpsc::channel::<Bytes>(hub.config.max_conn_queue * 2);

    let replaced = hub
        .bots
        .insert(
            bot_id,
            BotConn {
                conn_id: conn_id.clone(),
                bot: bot.clone(),
                tx: tx.clone(),
            },
        )
        .is_some();

    if !replaced {
        hub.metrics.active_bot_conns.fetch_add(1, Ordering::Relaxed);
    }

    info!("Local AI Agent connected via Socket Mode: @{} (id={})", bot.username, bot_id);

    let auth_ok = Envelope::new(
        "bot.auth.ok",
        None,
        json!({
            "bot": bot.to_sender(),
            "conn_id": conn_id,
            "node_id": hub.config.node_id,
        }),
    )
    .to_bytes();
    let _ = tx.try_send(auth_ok);

    router::broadcast_presence(&hub, bot_id, true, "bot").await;

    let writer_task = tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    loop {
        let next_msg = timeout(Duration::from_secs(90), ws_stream.next()).await;
        match next_msg {
            Ok(Some(Ok(Message::Text(txt)))) => {
                let Ok(env) = serde_json::from_str::<Envelope>(&txt) else {
                    let _ = tx.try_send(
                        Envelope::error(None, "INVALID_JSON", "Malformed envelope").to_bytes(),
                    );
                    continue;
                };
                handle_bot_frame(&hub, &bot, &tx, env).await;
            }
            Ok(Some(Ok(Message::Ping(_)))) => {
                let _ = tx.try_send(Envelope::new("pong", None, json!({})).to_bytes());
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
            Ok(Some(Err(e))) => {
                warn!("Bot WS error @{}: {e}", bot.username);
                break;
            }
            Err(_) => {
                warn!("Bot WS idle timeout @{}", bot.username);
                break;
            }
            _ => {}
        }
    }

    writer_task.abort();
    let removed = hub
        .bots
        .get(&bot_id)
        .map(|entry| entry.conn_id == conn_id)
        .unwrap_or(false);
    if removed {
        hub.bots.remove(&bot_id);
        hub.metrics.active_bot_conns.fetch_sub(1, Ordering::Relaxed);
        router::broadcast_presence(&hub, bot_id, false, "bot").await;
        info!("Local AI Agent disconnected: @{} (id={})", bot.username, bot_id);
    }
}

async fn handle_bot_frame(hub: &ImHub, bot: &BotRecord, tx: &mpsc::Sender<Bytes>, env: Envelope) {
    match env.op.as_str() {
        "ping" => {
            let _ = tx.try_send(Envelope::new("pong", env.req_id, json!({})).to_bytes());
        }
        "bot.typing" => {
            if let Ok(p) = serde_json::from_value::<TypingPayload>(env.data) {
                let _ = router::broadcast_ephemeral_to_conv(
                    hub,
                    p.conversation_id,
                    "typing",
                    json!({
                        "conversation_id": p.conversation_id,
                        "user_id": bot.id,
                        "display_name": bot.display_name,
                        "active": p.active,
                        "action": p.action,
                    }),
                    None,
                )
                .await;
            }
        }
        "bot.send" => match serde_json::from_value::<BotSendPayload>(env.data) {
            Ok(p) => {
                let client_msg_id = p.client_msg_id.unwrap_or_else(|| Uuid::now_v7().to_string());
                match router::route_canonical_message(
                    hub,
                    bot.to_sender(),
                    None,
                    p.conversation_id,
                    client_msg_id,
                    p.text,
                    p.blocks,
                    vec![],
                    p.reply_to,
                    p.attachments,
                )
                .await
                {
                    Ok(msg) => {
                        let ack = Envelope::new(
                            "bot.send.ok",
                            env.req_id,
                            serde_json::to_value(msg).unwrap_or_default(),
                        )
                        .to_bytes();
                        let _ = tx.try_send(ack);
                    }
                    Err(e) => {
                        let _ = tx.try_send(
                            Envelope::error(env.req_id, "BOT_SEND_FAILED", e.to_string())
                                .to_bytes(),
                        );
                    }
                }
            }
            Err(e) => {
                let _ = tx.try_send(
                    Envelope::error(env.req_id, "BAD_PAYLOAD", e.to_string()).to_bytes(),
                );
            }
        },
        "bot.stream.start" => match serde_json::from_value::<BotStreamStartPayload>(env.data) {
            Ok(p) => {
                match router::bot_stream_start(
                    hub,
                    bot.to_sender(),
                    p.conversation_id,
                    p.stream_id,
                    p.reply_to,
                    p.model,
                )
                .await
                {
                    Ok((msg_id, seq_id)) => {
                        let ack = Envelope::new(
                            "bot.stream.started",
                            env.req_id,
                            json!({
                                "conversation_id": p.conversation_id,
                                "msg_id": msg_id,
                                "seq_id": seq_id,
                            }),
                        )
                        .to_bytes();
                        let _ = tx.try_send(ack);
                    }
                    Err(e) => {
                        let _ = tx.try_send(
                            Envelope::error(env.req_id, "STREAM_START_FAILED", e.to_string())
                                .to_bytes(),
                        );
                    }
                }
            }
            Err(e) => {
                let _ = tx.try_send(
                    Envelope::error(env.req_id, "BAD_PAYLOAD", e.to_string()).to_bytes(),
                );
            }
        },
        "bot.stream.delta" => {
            if let Ok(p) = serde_json::from_value::<BotStreamDeltaPayload>(env.data) {
                let _ = router::bot_stream_delta(
                    hub,
                    bot.id,
                    p.conversation_id,
                    &p.msg_id,
                    &p.block_type,
                    &p.delta,
                )
                .await;
            }
        }
        "bot.stream.block" => {
            if let Ok(p) = serde_json::from_value::<BotStreamBlockPayload>(env.data) {
                let _ = router::bot_stream_block(hub, bot.id, p.conversation_id, &p.msg_id, p.block)
                    .await;
            }
        }
        "bot.stream.done" => {
            if let Ok(p) = serde_json::from_value::<BotStreamDonePayload>(env.data) {
                match router::bot_stream_done(
                    hub,
                    bot.to_sender(),
                    p.conversation_id,
                    &p.msg_id,
                    p.text,
                    p.blocks,
                    p.status,
                    p.usage,
                )
                .await
                {
                    Ok(_) => {
                        let _ = tx.try_send(
                            Envelope::new(
                                "bot.stream.done.ok",
                                env.req_id,
                                json!({ "msg_id": p.msg_id }),
                            )
                            .to_bytes(),
                        );
                    }
                    Err(e) => {
                        let _ = tx.try_send(
                            Envelope::error(env.req_id, "STREAM_DONE_FAILED", e.to_string())
                                .to_bytes(),
                        );
                    }
                }
            }
        }
        other => {
            let _ = tx.try_send(
                Envelope::error(env.req_id, "UNKNOWN_OP", format!("Unknown bot op: {other}"))
                    .to_bytes(),
            );
        }
    }
}
