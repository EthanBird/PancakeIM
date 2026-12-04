mod agent_docs;
mod auth;
mod bot_http;
mod config;
mod http;
mod hub;
mod proto;
mod router;
mod ws_bot;
mod ws_user;

use std::process::ExitCode;

use laravel::container::Inject;
use laravel::http::middleware::{LimitUploads, Timeout};
use laravel::prelude::*;
use serde_json::{Value, json};

use crate::hub::ImHub;

async fn api_health(hub: Inject<ImHub>) -> Json<Value> {
    Json(json!({
        "ok": true,
        "service": "pancakeim-laravel-rust",
        "framework": format!("laravel-rust {}", laravel::VERSION),
        "storage_mode": "ephemeral-client-first",
        "node_id": hub.config.node_id,
        "active_users": hub.users.len(),
        "active_bots": hub.bots.len(),
    }))
}

async fn metrics_handler(hub: Inject<ImHub>) -> String {
    hub.metrics.render_prometheus()
}

fn api_routes(route: &mut Router) {
    route.prefix("/v1").group(|route| {
        route.get("/health", api_health);

        // Open Registration & Ed25519 JWT Auth
        route.post("/auth/register", http::auth::register);
        route.post("/auth/login", http::auth::login);
        route.post("/auth/refresh", http::auth::refresh);
        route.post("/auth/logout", http::auth::logout);
        route.get("/auth/me", http::auth::me);
        route.patch("/auth/me", http::auth::update_me);

        // Users & Discovery
        route.get("/users/search", http::users::search);

        // Friends & QR Code Social Graph (WeChat/QQ-style)
        route.get("/friends", http::friends::index);
        route.get("/friends/qrcode", http::friends::get_my_qrcode);
        route.post("/friends/qrcode/reset", http::friends::reset_my_qrcode);
        route.post("/friends/qrcode/preview", http::friends::preview_qr);
        route.post("/friends/requests", http::friends::send_request);
        route.post("/friends/requests/{id}/accept", http::friends::accept_request);
        route.post("/friends/requests/{id}/reject", http::friends::reject_request);
        route.delete("/friends/{id}", http::friends::remove_friend);

        // Conversations & Groups
        route.get("/conversations", http::conversations::index);
        route.post("/conversations/direct", http::conversations::create_direct);
        route.post("/conversations/group", http::conversations::create_group);
        route.post("/conversations/{id}/members", http::conversations::add_members);
        route.delete(
            "/conversations/{id}/members/{member_id}",
            http::conversations::remove_member,
        );
        route.patch(
            "/conversations/{id}/preferences",
            http::conversations::update_preferences,
        );

        // Local AI Agent Studio (BotFather)
        route.get("/bots/guide.md", agent_docs::agent_guide_md);
        route.get("/bots", http::bots::index);
        route.post("/bots", http::bots::store);
        route.patch("/bots/{id}", http::bots::update);
        route.post("/bots/{id}/rotate-token", http::bots::rotate_token);
        route.delete("/bots/{id}", http::bots::destroy);

        // Ephemeral 24h File Relay
        route
            .post("/files/upload", http::files::upload)
            .middleware(LimitUploads::megabytes(24));
        route.get("/files/{id}", http::files::download);
    });
}

fn realtime_routes(route: &mut Router) {
    route.get("/health", api_health);
    route.get("/metrics", metrics_handler);

    // AI Agent Autonomous Onboarding Guide & Single-File SDK Downloads
    route.get("/agent-guide.md", agent_docs::agent_guide_md);
    route.get("/llms.txt", agent_docs::agent_guide_md);
    route.get("/sdk/python/pancake_agent.py", agent_docs::download_python_sdk);
    route.get("/sdk/ts/pancake_agent.ts", agent_docs::download_ts_sdk);

    // High-concurrency WebSockets (no HTTP request timeout)
    route.get("/ws", ws_user::ws_user_handler).middleware(Timeout::none());
    route.get("/bot/ws", ws_bot::ws_bot_handler).middleware(Timeout::none());

    // Telegram-style Bot HTTP API (long-polling supported via Timeout::none)
    route.get("/bot/{token}/getMe", bot_http::get_me);
    route
        .get("/bot/{token}/getUpdates", bot_http::get_updates)
        .middleware(Timeout::none());
    route.post("/bot/{token}/sendMessage", bot_http::send_message);
    route.post("/bot/{token}/sendChatAction", bot_http::send_chat_action);
    route.post("/bot/{token}/setCommands", bot_http::set_commands);
    route.get("/bot/{token}/getFile/{file_id}", bot_http::get_file);
}

fn main() -> ExitCode {
    Application::configure()
        .with_services(|app| {
            app.singleton(|_| async {
                ImHub::connect()
                    .await
                    .map_err(|e| laravel::Error::from(e))
            });
        })
        .with_routing(|routing, _| {
            routing.health("/up");
            routing.api(api_routes);
            routing.routes(realtime_routes);
        })
        .with_ticks(|ticks, _| {
            ticks
                .every(1.hour(), http::files::prune_ephemeral_tick)
                .name("prune-ephemeral");
        })
        .run()
}
