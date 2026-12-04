use anyhow::{Result, anyhow};
use base64::Engine;
use chrono::Utc;
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use laravel::http::{HeaderMap, IntoResponse as _, Json, Response, StatusCode, header};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

use crate::proto::SenderSummary;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JwtClaims {
    pub sub: i64,
    pub username: String,
    pub display_name: String,
    #[serde(default = "default_avatar_color")]
    pub avatar_color: String,
    #[serde(default = "default_human")]
    pub user_type: String,
    pub exp: i64,
    pub iat: i64,
    #[serde(default)]
    pub jti: String,
}

fn default_avatar_color() -> String {
    "#007AFF".to_string()
}

fn default_human() -> String {
    "human".to_string()
}

impl JwtClaims {
    pub fn to_sender(&self) -> SenderSummary {
        SenderSummary {
            id: self.sub,
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            avatar_color: self.avatar_color.clone(),
            user_type: self.user_type.clone(),
        }
    }
}

pub fn issue_ed25519_jwt(
    signing_key: &SigningKey,
    user_id: i64,
    username: &str,
    display_name: &str,
    avatar_color: &str,
    user_type: &str,
    ttl_secs: i64,
) -> String {
    let now = Utc::now().timestamp();
    let header_json = serde_json::to_vec(&json!({ "alg": "EdDSA", "typ": "JWT" })).unwrap();
    let claims = JwtClaims {
        sub: user_id,
        username: username.to_string(),
        display_name: display_name.to_string(),
        avatar_color: avatar_color.to_string(),
        user_type: user_type.to_string(),
        iat: now,
        exp: now + ttl_secs,
        jti: Uuid::new_v4().to_string(),
    };
    let payload_json = serde_json::to_vec(&claims).unwrap();
    let h = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(header_json);
    let p = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(payload_json);
    let signing_input = format!("{h}.{p}");
    let sig = signing_key.sign(signing_input.as_bytes());
    let s = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sig.to_bytes());
    format!("{signing_input}.{s}")
}

pub fn verify_ed25519_jwt(token: &str, verifying_key: &VerifyingKey) -> Result<JwtClaims> {
    let parts: Vec<&str> = token.split('.').collect();
    if parts.len() != 3 {
        return Err(anyhow!("Malformed JWT"));
    }

    let signing_input = format!("{}.{}", parts[0], parts[1]);
    let sig_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[2])
        .map_err(|_| anyhow!("Invalid JWT signature encoding"))?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| anyhow!("Invalid Ed25519 signature length"))?;
    let signature = Signature::from_bytes(&sig_arr);

    verifying_key
        .verify(signing_input.as_bytes(), &signature)
        .map_err(|_| anyhow!("Invalid JWT signature"))?;

    let payload_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(parts[1])
        .map_err(|_| anyhow!("Invalid JWT payload encoding"))?;
    let claims: JwtClaims =
        serde_json::from_slice(&payload_bytes).map_err(|e| anyhow!("Invalid JWT claims: {e}"))?;

    if claims.exp < Utc::now().timestamp() {
        return Err(anyhow!("JWT expired"));
    }

    Ok(claims)
}

pub fn extract_bearer(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    raw.strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

pub fn require_jwt(headers: &HeaderMap, verifying_key: &VerifyingKey) -> Result<JwtClaims, Response> {
    let token = extract_bearer(headers).ok_or_else(|| {
        Json(json!({ "message": "Unauthorized: missing token" }))
            .with_status(StatusCode::UNAUTHORIZED)
    })?;

    verify_ed25519_jwt(&token, verifying_key).map_err(|e| {
        Json(json!({ "message": format!("Unauthorized: {e}") }))
            .with_status(StatusCode::UNAUTHORIZED)
    })
}

pub fn sha256_hex(input: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn random_hex(bytes_len: usize) -> String {
    let mut out = String::with_capacity(bytes_len * 2);
    while out.len() < bytes_len * 2 {
        out.push_str(&Uuid::new_v4().simple().to_string());
    }
    out.truncate(bytes_len * 2);
    out
}

#[derive(Debug, Clone, sqlx::FromRow)]
#[allow(dead_code)]
pub struct BotRecord {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    pub avatar_color: String,
    pub bot_owner_id: Option<i64>,
    pub bot_description: Option<String>,
}

impl BotRecord {
    pub fn to_sender(&self) -> SenderSummary {
        SenderSummary {
            id: self.id,
            username: self.username.clone(),
            display_name: self.display_name.clone(),
            avatar_color: self.avatar_color.clone(),
            user_type: "bot".to_string(),
        }
    }
}

pub async fn authenticate_bot_token(pool: &PgPool, token: &str) -> Result<BotRecord> {
    if !token.starts_with("pk_bot_") || token.len() < 20 {
        return Err(anyhow!("Invalid bot token format"));
    }
    let hash = sha256_hex(token);
    let rec = sqlx::query_as::<_, BotRecord>(
        r#"
        SELECT id, username, display_name, COALESCE(avatar_color, '#5856D6') AS avatar_color,
               bot_owner_id, bot_description
        FROM users
        WHERE user_type = 'bot' AND bot_token_hash = $1
        LIMIT 1
        "#,
    )
    .bind(hash)
    .fetch_optional(pool)
    .await?
    .ok_or_else(|| anyhow!("Invalid or revoked bot token"))?;

    Ok(rec)
}
