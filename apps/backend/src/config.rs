use anyhow::{Context, Result};
use base64::Engine;
use ed25519_dalek::{SigningKey, VerifyingKey};
use std::env;
use std::path::PathBuf;

#[derive(Clone, Debug)]
pub struct PancakeConfig {
    pub node_id: String,
    pub database_url: String,
    pub redis_url: String,
    pub jwt_signing_key: SigningKey,
    pub jwt_verifying_key: VerifyingKey,
    pub access_ttl_secs: i64,
    pub refresh_ttl_days: i64,
    pub inbox_ttl_secs: i64,
    pub inbox_max_len: usize,
    pub bot_updates_ttl_secs: i64,
    pub temp_file_dir: PathBuf,
    pub temp_file_ttl_hours: i64,
    pub max_upload_bytes: usize,
    pub max_conn_queue: usize,
}

impl PancakeConfig {
    pub fn from_env() -> Result<Self> {
        let node_id = env::var("NODE_ID").unwrap_or_else(|_| "gw-1".to_string());
        let database_url = env::var("DATABASE_URL")
            .context("DATABASE_URL must be set")?;
        let redis_url = env::var("REDIS_URL")
            .unwrap_or_else(|_| "redis://127.0.0.1:6379/0".to_string());

        // Accept either 32-byte Ed25519 seed OR 64-byte libsodium secret key (first 32 bytes are the seed)
        let sk_b64 = env::var("JWT_PRIVATE_KEY_B64")
            .context("JWT_PRIVATE_KEY_B64 must be set")?;
        let sk_raw = base64::engine::general_purpose::STANDARD
            .decode(sk_b64.trim())
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(sk_b64.trim()))
            .context("Invalid base64 in JWT_PRIVATE_KEY_B64")?;

        let seed: [u8; 32] = if sk_raw.len() == 32 {
            sk_raw.try_into().unwrap()
        } else if sk_raw.len() == 64 {
            sk_raw[..32].try_into().unwrap()
        } else {
            anyhow::bail!("JWT_PRIVATE_KEY_B64 must decode to 32 or 64 bytes");
        };

        let jwt_signing_key = SigningKey::from_bytes(&seed);
        let jwt_verifying_key = jwt_signing_key.verifying_key();

        let access_ttl_secs = env::var("PANCAKE_ACCESS_TTL")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(7200);
        let refresh_ttl_days = env::var("PANCAKE_REFRESH_TTL_DAYS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(30);
        let inbox_ttl_secs = env::var("INBOX_TTL_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(72 * 3600);
        let inbox_max_len = env::var("INBOX_MAX_LEN")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(2000);
        let bot_updates_ttl_secs = env::var("BOT_UPDATES_TTL_SECS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(3600);
        let temp_file_dir = PathBuf::from(
            env::var("PANCAKE_TEMP_FILE_DIR")
                .unwrap_or_else(|_| "/opt/pancakeim/storage/temp_relay".to_string()),
        );
        let temp_file_ttl_hours = env::var("PANCAKE_TEMP_FILE_TTL_HOURS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(24);
        let max_upload_bytes = env::var("PANCAKE_MAX_UPLOAD_MB")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(20)
            * 1024
            * 1024;
        let max_conn_queue = env::var("MAX_CONN_QUEUE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(256);

        Ok(Self {
            node_id,
            database_url,
            redis_url,
            jwt_signing_key,
            jwt_verifying_key,
            access_ttl_secs,
            refresh_ttl_days,
            inbox_ttl_secs,
            inbox_max_len,
            bot_updates_ttl_secs,
            temp_file_dir,
            temp_file_ttl_hours,
            max_upload_bytes,
            max_conn_queue,
        })
    }
}
