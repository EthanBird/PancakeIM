use axum::extract::Query;
use laravel::container::Inject;
use laravel::http::{HeaderMap, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

use crate::auth::require_jwt;
use crate::http::{ApiResult, UserRow, api_err, api_ok, finish};
use crate::hub::ImHub;

#[derive(Deserialize, Default)]
pub struct SearchQuery {
    #[serde(default)]
    pub q: String,
    #[serde(default, rename = "type")]
    pub user_type: Option<String>,
}

pub async fn search(
    headers: HeaderMap,
    Query(query): Query<SearchQuery>,
    hub: Inject<ImHub>,
) -> Response {
    finish(search_inner(&headers, query, &hub).await)
}

async fn search_inner(headers: &HeaderMap, query: SearchQuery, hub: &ImHub) -> ApiResult {
    let claims = require_jwt(headers, &hub.config.jwt_verifying_key)?;
    if !hub
        .check_rate_limit(&format!("search:{}", claims.sub), 30, 10)
        .await
    {
        return Err(api_err(StatusCode::TOO_MANY_REQUESTS, "搜索过于频繁，请稍后再试"));
    }

    let q = query.q.trim().to_lowercase();
    let type_filter = query.user_type.filter(|t| t == "human" || t == "bot");

    // Privacy boundary: prevent enumerating all human users when search query is shorter than 2 chars
    let rows = if q.chars().count() < 2 {
        if type_filter.as_deref() == Some("human") {
            vec![]
        } else {
            sqlx::query_as::<_, UserRow>(
                r#"
                SELECT id, username, display_name, avatar_color, bio, user_type,
                       bot_owner_id, bot_description, bot_token_prefix,
                       bot_commands, bot_capabilities, bot_is_public
                FROM users
                WHERE user_type = 'bot' AND (bot_owner_id = $1 OR bot_is_public = TRUE)
                ORDER BY id DESC
                LIMIT 25
                "#,
            )
            .bind(claims.sub)
            .fetch_all(&hub.db)
            .await
            .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        }
    } else {
        let like = format!("%{}%", q.replace('%', "").replace('_', "\\_"));
        sqlx::query_as::<_, UserRow>(
            r#"
            SELECT id, username, display_name, avatar_color, bio, user_type,
                   bot_owner_id, bot_description, bot_token_prefix,
                   bot_commands, bot_capabilities, bot_is_public
            FROM users
            WHERE id != $1
              AND (
                  user_type = 'human'
                  OR (user_type = 'bot' AND (bot_owner_id = $1 OR bot_is_public = TRUE))
              )
              AND ($2::text IS NULL OR user_type = $2)
              AND (
                  LOWER(username) LIKE $3
                  OR LOWER(display_name) LIKE $3
                  OR (user_type = 'bot' AND LOWER(COALESCE(bot_description, '')) LIKE $3)
              )
            ORDER BY CASE WHEN LOWER(username) = $4 THEN 0 WHEN user_type = 'bot' THEN 1 ELSE 2 END, id DESC
            LIMIT 25
            "#,
        )
        .bind(claims.sub)
        .bind(&type_filter)
        .bind(&like)
        .bind(&q)
        .fetch_all(&hub.db)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
    };

    let friend_ids: HashSet<i64> = sqlx::query_as::<_, (i64,)>(
        "SELECT friend_id FROM friendships WHERE user_id = $1",
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id,)| id)
    .collect();

    let outgoing_ids: HashSet<i64> = sqlx::query_as::<_, (i64,)>(
        "SELECT to_user_id FROM friend_requests WHERE from_user_id = $1 AND status = 'pending'",
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id,)| id)
    .collect();

    let incoming_ids: HashSet<i64> = sqlx::query_as::<_, (i64,)>(
        "SELECT from_user_id FROM friend_requests WHERE to_user_id = $1 AND status = 'pending'",
    )
    .bind(claims.sub)
    .fetch_all(&hub.db)
    .await
    .unwrap_or_default()
    .into_iter()
    .map(|(id,)| id)
    .collect();

    let users: Vec<Value> = rows
        .iter()
        .map(|u| {
            let mut val = u.to_public_json();
            if let Some(obj) = val.as_object_mut() {
                let is_friend = friend_ids.contains(&u.id);
                let rel = if u.user_type == "bot" {
                    "bot"
                } else if is_friend {
                    "friends"
                } else if outgoing_ids.contains(&u.id) {
                    "outgoing"
                } else if incoming_ids.contains(&u.id) {
                    "incoming"
                } else {
                    "none"
                };
                obj.insert("is_friend".to_string(), json!(is_friend));
                obj.insert("relation".to_string(), json!(rel));
            }
            val
        })
        .collect();

    api_ok(json!({ "users": users }))
}
