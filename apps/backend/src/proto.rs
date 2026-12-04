use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub op: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub req_id: Option<String>,
    pub ts: i64,
    #[serde(default)]
    pub data: Value,
}

impl Envelope {
    pub fn new(op: impl Into<String>, req_id: Option<String>, data: Value) -> Self {
        Self {
            op: op.into(),
            req_id,
            ts: Utc::now().timestamp_millis(),
            data,
        }
    }

    pub fn error(req_id: Option<String>, code: &str, message: impl Into<String>) -> Self {
        Self::new(
            "error",
            req_id,
            serde_json::json!({
                "code": code,
                "message": message.into()
            }),
        )
    }

    pub fn to_bytes(&self) -> bytes::Bytes {
        let vec = serde_json::to_vec(self).unwrap_or_else(|_| b"{}".to_vec());
        bytes::Bytes::from(vec)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthPayload {
    pub token: String,
    #[serde(default = "default_device_id")]
    pub device_id: String,
    #[serde(default = "default_platform")]
    pub platform: String,
}

fn default_device_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn default_platform() -> String {
    "web".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotAuthPayload {
    pub token: String,
    #[serde(default)]
    pub sdk_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendMessagePayload {
    pub conversation_id: i64,
    pub client_msg_id: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub blocks: Vec<Value>,
    #[serde(default)]
    pub mentions: Vec<i64>,
    #[serde(default)]
    pub reply_to: Option<ReplyRef>,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplyRef {
    pub msg_id: String,
    pub seq_id: i64,
    pub sender_name: String,
    pub preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentRef {
    pub file_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SenderSummary {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub avatar_color: String,
    pub user_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CanonicalMessage {
    pub msg_id: String,
    pub client_msg_id: String,
    pub conversation_id: i64,
    pub seq_id: i64,
    pub sender: SenderSummary,
    pub text: String,
    pub blocks: Vec<Value>,
    pub mentions: Vec<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<ReplyRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    pub status: String,
    pub server_ts: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxAckPayload {
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InboxPullPayload {
    #[serde(default = "default_pull_limit")]
    pub limit: usize,
}

fn default_pull_limit() -> usize {
    200
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TypingPayload {
    pub conversation_id: i64,
    #[serde(default = "default_true")]
    pub active: bool,
    #[serde(default = "default_typing_action")]
    pub action: String,
}

fn default_true() -> bool {
    true
}

fn default_typing_action() -> String {
    "typing".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadAckPayload {
    pub conversation_id: i64,
    pub last_read_seq: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecallPayload {
    pub conversation_id: i64,
    pub msg_id: String,
    pub seq_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StreamAbortPayload {
    pub conversation_id: i64,
    pub msg_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActionInvokePayload {
    pub conversation_id: i64,
    pub msg_id: String,
    pub card_id: String,
    pub action_id: String,
    #[serde(default)]
    pub action_label: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PresenceQueryPayload {
    pub user_ids: Vec<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotSendPayload {
    pub conversation_id: i64,
    #[serde(default)]
    pub client_msg_id: Option<String>,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub blocks: Vec<Value>,
    #[serde(default)]
    pub reply_to: Option<ReplyRef>,
    #[serde(default)]
    pub attachments: Vec<AttachmentRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotStreamStartPayload {
    pub conversation_id: i64,
    #[serde(default)]
    pub stream_id: Option<String>,
    #[serde(default)]
    pub reply_to: Option<ReplyRef>,
    #[serde(default)]
    pub model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotStreamDeltaPayload {
    pub conversation_id: i64,
    pub msg_id: String,
    #[serde(default = "default_markdown")]
    pub block_type: String,
    pub delta: String,
}

fn default_markdown() -> String {
    "markdown".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotStreamBlockPayload {
    pub conversation_id: i64,
    pub msg_id: String,
    pub block: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BotStreamDonePayload {
    pub conversation_id: i64,
    pub msg_id: String,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub blocks: Option<Vec<Value>>,
    #[serde(default = "default_final")]
    pub status: String,
    #[serde(default)]
    pub usage: Option<Value>,
}

fn default_final() -> String {
    "final".to_string()
}
