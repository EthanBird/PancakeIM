use axum::body::Body;
use axum::extract::Multipart;
use chrono::{DateTime, Duration, Utc};
use laravel::container::Inject;
use laravel::http::{HeaderMap, IntoResponse as _, Json, Response, StatusCode, header};
use laravel::routing::Params;
use serde_json::json;
use tracing::info;
use uuid::Uuid;

use crate::auth::require_jwt;
use crate::http::{ApiResult, api_created, api_err, finish};
use crate::hub::ImHub;

pub async fn upload(
    headers: HeaderMap,
    hub: Inject<ImHub>,
    multipart: Multipart,
) -> Response {
    finish(upload_inner(&headers, &hub, multipart).await)
}

async fn upload_inner(
    headers: &HeaderMap,
    hub: &ImHub,
    mut multipart: Multipart,
) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;

    let mut conv_id: Option<i64> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut filename = "attachment.bin".to_string();
    let mut mime_type = "application/octet-stream".to_string();

    while let Ok(Some(field)) = multipart.next_field().await {
        let name = field.name().unwrap_or("").to_string();
        if name == "conversation_id" {
            if let Ok(txt) = field.text().await {
                conv_id = txt.trim().parse::<i64>().ok();
            }
        } else if name == "file" {
            if let Some(fname) = field.file_name() {
                let sanitized: String = fname
                    .chars()
                    .filter(|c| !c.is_control() && *c != '/' && *c != '\\')
                    .take(200)
                    .collect();
                if !sanitized.trim().is_empty() {
                    filename = sanitized;
                }
            }
            if let Some(ct) = field.content_type() {
                mime_type = ct.to_string();
            }
            let bytes = field
                .bytes()
                .await
                .map_err(|e| api_err(StatusCode::BAD_REQUEST, format!("读取上传文件失败: {e}")))?;
            if bytes.len() > hub.config.max_upload_bytes {
                return Err(api_err(
                    StatusCode::PAYLOAD_TOO_LARGE,
                    "文件超出单次中继大小限制 (20 MB)",
                ));
            }
            file_bytes = Some(bytes.to_vec());
        }
    }

    let conversation_id =
        conv_id.ok_or_else(|| api_err(StatusCode::UNPROCESSABLE_ENTITY, "缺少 conversation_id"))?;
    let data = file_bytes.ok_or_else(|| api_err(StatusCode::UNPROCESSABLE_ENTITY, "缺少上传文件"))?;

    let is_member: Option<(i64,)> = sqlx::query_as(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(conversation_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    if is_member.is_none() {
        return Err(api_err(StatusCode::FORBIDDEN, "无权向该会话上传文件"));
    }

    let file_id = Uuid::new_v4();
    let storage_path = hub.config.temp_file_dir.join(file_id.to_string());
    tokio::fs::write(&storage_path, &data)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, format!("写入临时文件失败: {e}")))?;

    let expires_at = Utc::now() + Duration::hours(hub.config.temp_file_ttl_hours);
    let size_bytes = data.len() as i64;

    sqlx::query(
        r#"
        INSERT INTO temp_files (id, uploader_id, conversation_id, filename, mime_type, size_bytes, storage_path, expires_at)
        VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
        "#,
    )
    .bind(file_id)
    .bind(claims.sub)
    .bind(conversation_id)
    .bind(&filename)
    .bind(&mime_type)
    .bind(size_bytes)
    .bind(storage_path.to_string_lossy().as_ref())
    .bind(expires_at)
    .execute(&hub.db)
    .await
    .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;

    api_created(json!({
        "file_id": file_id.to_string(),
        "filename": filename,
        "mime_type": mime_type,
        "size_bytes": size_bytes,
        "url": format!("/api/v1/files/{file_id}"),
        "expires_at": expires_at.to_rfc3339(),
    }))
}

#[derive(sqlx::FromRow)]
struct TempFileRow {
    id: Uuid,
    conversation_id: i64,
    filename: String,
    mime_type: String,
    storage_path: String,
    expires_at: DateTime<Utc>,
}

pub async fn download(
    Params(file_id_str): Params<String>,
    headers: HeaderMap,
    hub: Inject<ImHub>,
) -> Response {
    let claims = match require_jwt(&headers, &hub.config.jwt_verifying_key) {
        Ok(c) => c,
        Err(resp) => return resp,
    };

    let Ok(file_id) = Uuid::parse_str(&file_id_str) else {
        return Json(json!({ "message": "Invalid file_id" })).with_status(StatusCode::BAD_REQUEST);
    };

    let rec = sqlx::query_as::<_, TempFileRow>(
        "SELECT id, conversation_id, filename, mime_type, storage_path, expires_at FROM temp_files WHERE id = $1",
    )
    .bind(file_id)
    .fetch_optional(&hub.db)
    .await
    .ok()
    .flatten();

    let Some(rec) = rec else {
        return Json(json!({ "message": "临时文件不存在或已过期自动清理" }))
            .with_status(StatusCode::GONE);
    };

    if rec.expires_at <= Utc::now() {
        let _ = tokio::fs::remove_file(&rec.storage_path).await;
        let _ = sqlx::query("DELETE FROM temp_files WHERE id = $1")
            .bind(rec.id)
            .execute(&hub.db)
            .await;
        return Json(json!({ "message": "临时中继文件已过期自动清理" }))
            .with_status(StatusCode::GONE);
    }

    let is_member: Option<(i64,)> = sqlx::query_as(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND user_id = $2",
    )
    .bind(rec.conversation_id)
    .bind(claims.sub)
    .fetch_optional(&hub.db)
    .await
    .ok()
    .flatten();

    if is_member.is_none() {
        return Json(json!({ "message": "Forbidden" })).with_status(StatusCode::FORBIDDEN);
    }

    let Ok(bytes) = tokio::fs::read(&rec.storage_path).await else {
        let _ = sqlx::query("DELETE FROM temp_files WHERE id = $1")
            .bind(rec.id)
            .execute(&hub.db)
            .await;
        return Json(json!({ "message": "临时文件已被清理" })).with_status(StatusCode::GONE);
    };

    let is_safe_inline_image = matches!(
        rec.mime_type.as_str(),
        "image/png" | "image/jpeg" | "image/webp" | "image/gif"
    );
    let safe_ct = if is_safe_inline_image {
        rec.mime_type.as_str()
    } else {
        "application/octet-stream"
    };

    let mut resp = axum::http::Response::new(Body::from(bytes));
    if let Ok(ct) = safe_ct.parse() {
        resp.headers_mut().insert(header::CONTENT_TYPE, ct);
    }
    resp.headers_mut().insert(
        header::CACHE_CONTROL,
        "private, max-age=86400".parse().unwrap(),
    );
    resp.headers_mut().insert(
        header::X_CONTENT_TYPE_OPTIONS,
        "nosniff".parse().unwrap(),
    );
    resp.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; img-src 'self'; sandbox".parse().unwrap(),
    );
    let safe_name: String = rec
        .filename
        .chars()
        .filter(|c| !c.is_control() && *c != '"' && *c != ';' && *c != '\\' && *c != '/')
        .collect();
    let disp_mode = if is_safe_inline_image { "inline" } else { "attachment" };
    if let Ok(cd) = format!("{disp_mode}; filename=\"{safe_name}\"").parse() {
        resp.headers_mut().insert(header::CONTENT_DISPOSITION, cd);
    }
    Response::from_http(resp)
}

pub async fn prune_ephemeral_tick(hub: Inject<ImHub>) -> laravel::Result<()> {
    let expired: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT id, storage_path FROM temp_files WHERE expires_at <= NOW()")
            .fetch_all(&hub.db)
            .await
            .unwrap_or_default();

    let count = expired.len();
    for (id, path) in expired {
        let _ = tokio::fs::remove_file(&path).await;
        let _ = sqlx::query("DELETE FROM temp_files WHERE id = $1")
            .bind(id)
            .execute(&hub.db)
            .await;
    }

    let _ = sqlx::query(
        "DELETE FROM refresh_tokens WHERE expires_at <= NOW() OR revoked_at IS NOT NULL",
    )
    .execute(&hub.db)
    .await;

    if count > 0 {
        info!("Pruned {count} expired ephemeral relay files");
    }
    Ok(())
}
