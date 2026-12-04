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
use tracing::{debug, warn};
use uuid::Uuid;

use crate::auth::{JwtClaims, verify_ed25519_jwt};
use crate::hub::{ImHub, UserConn};
use crate::proto::{
    ActionInvokePayload, AuthPayload, Envelope, InboxAckPayload, InboxPullPayload,
    PresenceQueryPayload, ReadAckPayload, RecallPayload, SendMessagePayload, StreamAbortPayload,
    TypingPayload,
};
use crate::router;

#[derive(Deserialize, Default)]
pub struct WsQuery {
    pub token: Option<String>,
    pub device_id: Option<String>,
}

pub async fn ws_user_handler(
    ws: WebSocketUpgrade,
    Query(query): Query<WsQuery>,
    hub: Inject<ImHub>,
) -> Response {
    let hub_arc: Arc<ImHub> = hub.into();
    Response::from_http(
        ws.max_message_size(512 * 1024)
            .on_upgrade(move |socket| handle_user_socket(socket, query, hub_arc))
            .into_response(),
    )
}

async fn handle_user_socket(socket: WebSocket, query: WsQuery, hub: Arc<ImHub>) {
    let (mut ws_sink, mut ws_stream) = socket.split();

    let (claims, device_id): (JwtClaims, String) = if let Some(tok) = query.token {
        match verify_ed25519_jwt(&tok, &hub.config.jwt_verifying_key) {
            Ok(c) => (
                c,
                query.device_id.unwrap_or_else(|| Uuid::new_v4().to_string()),
            ),
            Err(e) => {
                let err = Envelope::error(None, "UNAUTHORIZED", e.to_string()).to_bytes();
                let _ = ws_sink
                    .send(Message::Text(String::from_utf8_lossy(&err).into_owned().into()))
                    .await;
                return;
            }
        }
    } else {
        match timeout(Duration::from_secs(8), ws_stream.next()).await {
            Ok(Some(Ok(Message::Text(txt)))) => match serde_json::from_str::<Envelope>(&txt) {
                Ok(env) if env.op == "auth" => match serde_json::from_value::<AuthPayload>(env.data) {
                    Ok(auth) => match verify_ed25519_jwt(&auth.token, &hub.config.jwt_verifying_key) {
                        Ok(c) => (c, auth.device_id),
                        Err(e) => {
                            let err = Envelope::error(env.req_id, "UNAUTHORIZED", e.to_string())
                                .to_bytes();
                            let _ = ws_sink
                                .send(Message::Text(String::from_utf8_lossy(&err).into_owned().into()))
                                .await;
                            return;
                        }
                    },
                    Err(e) => {
                        let err = Envelope::error(env.req_id, "BAD_AUTH", e.to_string()).to_bytes();
                        let _ = ws_sink
                            .send(Message::Text(String::from_utf8_lossy(&err).into_owned().into()))
                            .await;
                        return;
                    }
                },
                _ => {
                    let err = Envelope::error(None, "AUTH_REQUIRED", "First frame must be auth")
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

    let user_id = claims.sub;
    let conn_id = Uuid::new_v4().to_string();
    let (tx, mut rx) = mpsc::channel::<Bytes>(hub.config.max_conn_queue);

    let was_online = hub.is_user_online(user_id);
    hub.users.entry(user_id).or_default().push(UserConn {
        conn_id: conn_id.clone(),
        device_id: device_id.clone(),
        tx: tx.clone(),
    });
    hub.metrics
        .active_user_conns
        .fetch_add(1, Ordering::Relaxed);

    let online_bots: Vec<i64> = hub.bots.iter().map(|b| *b.key()).collect();
    let online_users: Vec<i64> = hub.users.iter().map(|u| *u.key()).collect();
    let auth_ok = Envelope::new(
        "auth.ok",
        None,
        json!({
            "user_id": user_id,
            "conn_id": conn_id,
            "device_id": device_id,
            "node_id": hub.config.node_id,
            "online_users": online_users,
            "online_bots": online_bots,
        }),
    )
    .to_bytes();
    let _ = tx.try_send(auth_ok);

    if !was_online {
        router::broadcast_presence(&hub, user_id, true, "human").await;
    }

    let writer_task = tokio::spawn(async move {
        while let Some(bytes) = rx.recv().await {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if ws_sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });

    if let Ok(items) = router::pull_inbox(&hub, user_id, 200).await
        && !items.is_empty()
    {
        let batch: Vec<serde_json::Value> = items
            .into_iter()
            .map(|(id, event)| json!({ "inbox_id": id, "event": event }))
            .collect();
        let frame = Envelope::new("inbox.batch", None, json!({ "items": batch })).to_bytes();
        let _ = tx.try_send(frame);
    }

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
                handle_user_frame(&hub, &claims, &conn_id, &tx, env).await;
            }
            Ok(Some(Ok(Message::Ping(_)))) => {
                let _ = tx.try_send(Envelope::new("pong", None, json!({})).to_bytes());
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) => break,
            Ok(Some(Err(e))) => {
                debug!("User WS error uid={user_id}: {e}");
                break;
            }
            Err(_) => {
                debug!("User WS idle timeout uid={user_id}");
                break;
            }
            _ => {}
        }
    }

    writer_task.abort();
    if let Some(mut conns) = hub.users.get_mut(&user_id) {
        conns.retain(|c| c.conn_id != conn_id);
        if conns.is_empty() {
            drop(conns);
            hub.users.remove(&user_id);
            router::broadcast_presence(&hub, user_id, false, "human").await;
        }
    }
    hub.metrics
        .active_user_conns
        .fetch_sub(1, Ordering::Relaxed);
}

async fn handle_user_frame(
    hub: &ImHub,
    claims: &JwtClaims,
    conn_id: &str,
    tx: &mpsc::Sender<Bytes>,
    env: Envelope,
) {
    match env.op.as_str() {
        "ping" => {
            let pong = Envelope::new("pong", env.req_id, json!({ "echo_ts": env.ts })).to_bytes();
            let _ = tx.try_send(pong);
        }
        "msg.send" => match serde_json::from_value::<SendMessagePayload>(env.data) {
            Ok(p) => {
                match router::route_canonical_message(
                    hub,
                    claims.to_sender(),
                    Some(conn_id),
                    p.conversation_id,
                    p.client_msg_id,
                    p.text,
                    p.blocks,
                    p.mentions,
                    p.reply_to,
                    p.attachments,
                )
                .await
                {
                    Ok(msg) => {
                        let ack = Envelope::new(
                            "msg.ack",
                            env.req_id,
                            serde_json::to_value(msg).unwrap_or_default(),
                        )
                        .to_bytes();
                        let _ = tx.try_send(ack);
                    }
                    Err(e) => {
                        let _ = tx.try_send(
                            Envelope::error(env.req_id, "SEND_FAILED", e.to_string()).to_bytes(),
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
        "inbox.pull" => {
            let p = serde_json::from_value::<InboxPullPayload>(env.data)
                .unwrap_or(InboxPullPayload { limit: 200 });
            match router::pull_inbox(hub, claims.sub, p.limit).await {
                Ok(items) => {
                    let batch: Vec<serde_json::Value> = items
                        .into_iter()
                        .map(|(id, event)| json!({ "inbox_id": id, "event": event }))
                        .collect();
                    let frame =
                        Envelope::new("inbox.batch", env.req_id, json!({ "items": batch }))
                            .to_bytes();
                    let _ = tx.try_send(frame);
                }
                Err(e) => warn!("inbox.pull error: {e}"),
            }
        }
        "inbox.ack" => {
            if let Ok(p) = serde_json::from_value::<InboxAckPayload>(env.data) {
                let _ = router::ack_inbox(hub, claims.sub, &p.ids).await;
            }
        }
        "typing" => {
            if let Ok(p) = serde_json::from_value::<TypingPayload>(env.data) {
                let _ = router::broadcast_ephemeral_to_conv(
                    hub,
                    p.conversation_id,
                    "typing",
                    json!({
                        "conversation_id": p.conversation_id,
                        "user_id": claims.sub,
                        "display_name": claims.display_name,
                        "active": p.active,
                        "action": p.action,
                    }),
                    Some(conn_id),
                )
                .await;
            }
        }
        "read.ack" => {
            if let Ok(p) = serde_json::from_value::<ReadAckPayload>(env.data) {
                let _ = router::broadcast_ephemeral_to_conv(
                    hub,
                    p.conversation_id,
                    "read.ack",
                    json!({
                        "conversation_id": p.conversation_id,
                        "user_id": claims.sub,
                        "last_read_seq": p.last_read_seq,
                    }),
                    Some(conn_id),
                )
                .await;
            }
        }
        "msg.recall" => {
            if let Ok(p) = serde_json::from_value::<RecallPayload>(env.data)
                && let Err(e) = router::handle_recall(hub, claims.sub, conn_id, p).await
            {
                let _ = tx.try_send(
                    Envelope::error(env.req_id, "RECALL_FAILED", e.to_string()).to_bytes(),
                );
            }
        }
        "stream.abort" => {
            if let Ok(p) = serde_json::from_value::<StreamAbortPayload>(env.data) {
                let _ = router::abort_stream(hub, claims.sub, p.conversation_id, &p.msg_id).await;
            }
        }
        "action.invoke" => {
            if let Ok(p) = serde_json::from_value::<ActionInvokePayload>(env.data)
                && let Err(e) = router::handle_action_invoke(hub, claims.to_sender(), p).await
            {
                let _ = tx.try_send(
                    Envelope::error(env.req_id, "ACTION_FAILED", e.to_string()).to_bytes(),
                );
            }
        }
        "presence.query" => {
            if let Ok(p) = serde_json::from_value::<PresenceQueryPayload>(env.data) {
                let map: serde_json::Map<String, serde_json::Value> = p
                    .user_ids
                    .into_iter()
                    .map(|uid| (uid.to_string(), json!(hub.is_user_online(uid))))
                    .collect();
                let frame = Envelope::new("presence.state", env.req_id, json!({ "online": map }))
                    .to_bytes();
                let _ = tx.try_send(frame);
            }
        }
        other => {
            let _ = tx.try_send(
                Envelope::error(env.req_id, "UNKNOWN_OP", format!("Unknown op: {other}")).to_bytes(),
            );
        }
    }
}
