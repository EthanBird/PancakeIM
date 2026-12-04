use anyhow::Result;
use bytes::Bytes;
use dashmap::DashMap;
use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use tokio::sync::mpsc;

use crate::auth::BotRecord;
use crate::config::PancakeConfig;
use crate::proto::{Envelope, ReplyRef, SenderSummary};

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct UserConn {
    pub conn_id: String,
    pub device_id: String,
    pub tx: mpsc::Sender<Bytes>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct BotConn {
    pub conn_id: String,
    pub bot: BotRecord,
    pub tx: mpsc::Sender<Bytes>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MemberInfo {
    pub user_id: i64,
    pub username: String,
    pub user_type: String,
    pub role: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ConvMeta {
    pub id: i64,
    pub conv_type: String,
    pub members: Vec<MemberInfo>,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub struct ActiveStream {
    pub msg_id: String,
    pub conversation_id: i64,
    pub seq_id: i64,
    pub bot: SenderSummary,
    pub reply_to: Option<ReplyRef>,
    pub markdown_buf: String,
    pub thinking_buf: String,
    pub blocks: Vec<Value>,
    pub aborted: bool,
    pub started_at: i64,
}

#[derive(Default)]
pub struct Metrics {
    pub active_user_conns: AtomicI64,
    pub active_bot_conns: AtomicI64,
    pub messages_routed: AtomicU64,
    pub stream_deltas_routed: AtomicU64,
    pub inbox_enqueued: AtomicU64,
    pub inbox_acked: AtomicU64,
    pub dropped_slow_frames: AtomicU64,
}

impl Metrics {
    pub fn render_prometheus(&self) -> String {
        format!(
            concat!(
                "# HELP pancake_active_user_connections Current active human WebSocket connections\n",
                "# TYPE pancake_active_user_connections gauge\n",
                "pancake_active_user_connections {}\n",
                "# HELP pancake_active_bot_connections Current active AI Agent Socket Mode connections\n",
                "# TYPE pancake_active_bot_connections gauge\n",
                "pancake_active_bot_connections {}\n",
                "# HELP pancake_messages_routed_total Total canonical messages routed\n",
                "# TYPE pancake_messages_routed_total counter\n",
                "pancake_messages_routed_total {}\n",
                "# HELP pancake_stream_deltas_routed_total Total AI streaming chunks forwarded\n",
                "# TYPE pancake_stream_deltas_routed_total counter\n",
                "pancake_stream_deltas_routed_total {}\n",
                "# HELP pancake_inbox_enqueued_total Total ephemeral offline inbox writes\n",
                "# TYPE pancake_inbox_enqueued_total counter\n",
                "pancake_inbox_enqueued_total {}\n",
                "# HELP pancake_inbox_acked_total Total ephemeral inbox items acknowledged and purged\n",
                "# TYPE pancake_inbox_acked_total counter\n",
                "pancake_inbox_acked_total {}\n",
                "# HELP pancake_dropped_slow_frames_total Total frames dropped due to slow client backpressure\n",
                "# TYPE pancake_dropped_slow_frames_total counter\n",
                "pancake_dropped_slow_frames_total {}\n"
            ),
            self.active_user_conns.load(Ordering::Relaxed),
            self.active_bot_conns.load(Ordering::Relaxed),
            self.messages_routed.load(Ordering::Relaxed),
            self.stream_deltas_routed.load(Ordering::Relaxed),
            self.inbox_enqueued.load(Ordering::Relaxed),
            self.inbox_acked.load(Ordering::Relaxed),
            self.dropped_slow_frames.load(Ordering::Relaxed),
        )
    }
}

pub struct ImHub {
    pub config: PancakeConfig,
    pub db: PgPool,
    pub redis: ConnectionManager,
    pub redis_client: redis::Client,
    pub users: DashMap<i64, Vec<UserConn>>,
    pub bots: DashMap<i64, BotConn>,
    pub conv_cache: DashMap<i64, ConvMeta>,
    pub active_streams: DashMap<String, ActiveStream>,
    pub bot_token_cache: DashMap<String, BotRecord>,
    pub metrics: Arc<Metrics>,
}

impl ImHub {
    pub async fn connect() -> Result<Self> {
        let config = PancakeConfig::from_env()?;
        tokio::fs::create_dir_all(&config.temp_file_dir).await?;

        let db = PgPoolOptions::new()
            .max_connections(20)
            .min_connections(2)
            .connect(&config.database_url)
            .await?;

        ensure_schema(&db).await?;

        let redis_client = redis::Client::open(config.redis_url.as_str())?;
        let redis = ConnectionManager::new(redis_client.clone()).await?;

        Ok(Self {
            config,
            db,
            redis,
            redis_client,
            users: DashMap::new(),
            bots: DashMap::new(),
            conv_cache: DashMap::new(),
            active_streams: DashMap::new(),
            bot_token_cache: DashMap::new(),
            metrics: Arc::new(Metrics::default()),
        })
    }

    /// Fixed-window Redis rate limiter: returns `true` if allowed, `false` if exceeded.
    pub async fn check_rate_limit(&self, key_suffix: &str, max_count: i64, window_secs: i64) -> bool {
        let mut conn = self.redis.clone();
        let key = format!("pk:rl:{key_suffix}");
        let count: i64 = match conn.incr(&key, 1).await {
            Ok(c) => c,
            Err(_) => return true,
        };
        if count == 1 {
            let _: Result<(), _> = conn.expire(&key, window_secs).await;
        }
        count <= max_count
    }

    pub fn is_user_online(&self, user_id: i64) -> bool {
        self.users
            .get(&user_id)
            .map(|v| !v.is_empty())
            .unwrap_or(false)
            || self.bots.contains_key(&user_id)
    }

    pub fn send_to_user(&self, user_id: i64, frame: &Bytes, exclude_conn_id: Option<&str>) -> bool {
        let mut delivered = false;
        if let Some(conns) = self.users.get(&user_id) {
            for c in conns.iter() {
                if exclude_conn_id.map(|ex| ex == c.conn_id).unwrap_or(false) {
                    continue;
                }
                match c.tx.try_send(frame.clone()) {
                    Ok(_) => delivered = true,
                    Err(_) => {
                        self.metrics
                            .dropped_slow_frames
                            .fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        }
        delivered
    }

    pub fn notify_user_event(&self, user_id: i64, op: &str, data: Value) {
        let frame = Envelope::new(op, None, data).to_bytes();
        self.send_to_user(user_id, &frame, None);
    }

    pub fn send_to_bot(&self, bot_id: i64, frame: Bytes) -> bool {
        if let Some(bot_conn) = self.bots.get(&bot_id) {
            match bot_conn.tx.try_send(frame) {
                Ok(_) => return true,
                Err(_) => {
                    self.metrics
                        .dropped_slow_frames
                        .fetch_add(1, Ordering::Relaxed);
                }
            }
        }
        false
    }

    pub fn notify_conv_changed(&self, event: &str, conv_id: i64, user_ids: &[i64]) {
        self.conv_cache.remove(&conv_id);
        if user_ids.is_empty() {
            return;
        }
        let frame = Envelope::new(
            "conv.updated",
            None,
            json!({
                "event": event,
                "conversation_id": conv_id,
            }),
        )
        .to_bytes();
        for &uid in user_ids {
            self.send_to_user(uid, &frame, None);
        }
    }

    pub fn revoke_bot(&self, bot_id: i64, owner_id: Option<i64>) {
        self.bot_token_cache.retain(|_, v| v.id != bot_id);
        let removed = self.bots.remove(&bot_id).is_some();
        if removed {
            self.metrics.active_bot_conns.fetch_sub(1, Ordering::Relaxed);
            let frame = Envelope::new(
                "presence",
                None,
                json!({ "user_id": bot_id, "online": false, "user_type": "bot" }),
            )
            .to_bytes();
            for entry in self.users.iter() {
                for c in entry.value().iter() {
                    let _ = c.tx.try_send(frame.clone());
                }
            }
        }
        if let Some(uid) = owner_id {
            let f = Envelope::new(
                "conv.updated",
                None,
                json!({ "event": "bot.revoked", "bot_id": bot_id }),
            )
            .to_bytes();
            self.send_to_user(uid, &f, None);
        }
    }
}

async fn ensure_schema(db: &PgPool) -> Result<()> {
    let stmts = [
        r#"
        CREATE TABLE IF NOT EXISTS users (
            id BIGSERIAL PRIMARY KEY,
            name VARCHAR(255) NOT NULL DEFAULT '',
            username VARCHAR(64) NOT NULL UNIQUE,
            display_name VARCHAR(100) NOT NULL,
            email VARCHAR(255) UNIQUE,
            password VARCHAR(255),
            avatar_color VARCHAR(24) NOT NULL DEFAULT '#007AFF',
            bio VARCHAR(280),
            qr_token VARCHAR(64),
            user_type VARCHAR(16) NOT NULL DEFAULT 'human',
            bot_owner_id BIGINT REFERENCES users(id) ON DELETE SET NULL,
            bot_description TEXT,
            bot_token_hash VARCHAR(64),
            bot_token_prefix VARCHAR(24),
            bot_commands JSONB,
            bot_capabilities JSONB,
            bot_is_public BOOLEAN NOT NULL DEFAULT FALSE,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        "ALTER TABLE users ADD COLUMN IF NOT EXISTS qr_token VARCHAR(64)",
        "CREATE INDEX IF NOT EXISTS idx_users_type ON users(user_type)",
        "CREATE INDEX IF NOT EXISTS idx_users_bot_owner ON users(bot_owner_id)",
        "CREATE INDEX IF NOT EXISTS idx_users_bot_token_hash ON users(bot_token_hash)",
        r#"
        CREATE TABLE IF NOT EXISTS friendships (
            user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            friend_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            remark VARCHAR(60),
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            PRIMARY KEY (user_id, friend_id)
        )
        "#,
        "CREATE INDEX IF NOT EXISTS idx_friendships_friend ON friendships(friend_id)",
        r#"
        CREATE TABLE IF NOT EXISTS friend_requests (
            id BIGSERIAL PRIMARY KEY,
            from_user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            to_user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            message VARCHAR(200),
            source VARCHAR(24) NOT NULL DEFAULT 'search',
            status VARCHAR(16) NOT NULL DEFAULT 'pending',
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        "CREATE INDEX IF NOT EXISTS idx_friend_requests_to_status ON friend_requests(to_user_id, status)",
        "CREATE INDEX IF NOT EXISTS idx_friend_requests_from_status ON friend_requests(from_user_id, status)",
        r#"
        CREATE TABLE IF NOT EXISTS conversations (
            id BIGSERIAL PRIMARY KEY,
            type VARCHAR(16) NOT NULL,
            title VARCHAR(120),
            avatar_color VARCHAR(24) NOT NULL DEFAULT '#5856D6',
            direct_key VARCHAR(64) UNIQUE,
            created_by BIGINT REFERENCES users(id) ON DELETE SET NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        r#"
        CREATE TABLE IF NOT EXISTS conversation_members (
            conversation_id BIGINT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            role VARCHAR(16) NOT NULL DEFAULT 'member',
            pinned BOOLEAN NOT NULL DEFAULT FALSE,
            muted BOOLEAN NOT NULL DEFAULT FALSE,
            joined_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            PRIMARY KEY (conversation_id, user_id)
        )
        "#,
        "CREATE INDEX IF NOT EXISTS idx_conv_members_user_pinned ON conversation_members(user_id, pinned)",
        r#"
        CREATE TABLE IF NOT EXISTS refresh_tokens (
            id BIGSERIAL PRIMARY KEY,
            user_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            token_hash VARCHAR(64) NOT NULL UNIQUE,
            device_id VARCHAR(128),
            expires_at TIMESTAMPTZ NOT NULL,
            revoked_at TIMESTAMPTZ,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
            updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        "CREATE INDEX IF NOT EXISTS idx_refresh_tokens_expires ON refresh_tokens(expires_at)",
        r#"
        CREATE TABLE IF NOT EXISTS temp_files (
            id UUID PRIMARY KEY,
            uploader_id BIGINT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
            conversation_id BIGINT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
            filename VARCHAR(255) NOT NULL,
            mime_type VARCHAR(128) NOT NULL,
            size_bytes BIGINT NOT NULL,
            storage_path VARCHAR(512) NOT NULL,
            expires_at TIMESTAMPTZ NOT NULL,
            created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
        )
        "#,
        "CREATE INDEX IF NOT EXISTS idx_temp_files_expires ON temp_files(expires_at)",
    ];

    for sql in stmts {
        sqlx::query(sql).execute(db).await?;
    }
    Ok(())
}
