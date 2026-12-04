# PancakeIM 🥞

**High-Performance, Ephemeral, AI-Agent-Native Self-Hosted Instant Messaging System**
Built with **Laravel for Rust (`laravel-rust 0.2.0`)** + **Vue 3 (Apple HIG Design)** + **Local AI Agent SDKs**.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](./LICENSE)
[![Backend: Laravel for Rust](https://img.shields.io/badge/Backend-Laravel%20Rust%200.2-orange.svg)](https://crates.io/crates/laravel-rust)
[![Frontend: Vue 3 + TypeScript](https://img.shields.io/badge/Frontend-Vue%203%20%2B%20Apple%20HIG-007AFF.svg)](./apps/web)

---

## Overview / 项目简介

**PancakeIM** 是一套专为 **人类沟通 + 本地 AI Agent 协同** 打造的高性能、低延迟自建 IM 系统：

1. **100% 纯 Rust 单二进制后端 (`laravel-rust 0.2.0`)**：零 PHP 运行时开销，单进程（常驻内存约 `~22 MB`）同时承载 REST API 控制面、高并发用户 WebSocket 网关 (`/ws`)、本地 AI Agent Socket Mode 网关 (`/bot/ws`)、类 Telegram HTTP Bot API (`/bot/{token}/*`) 以及每小时自动清理任务 (`ticks`)。
2. **Client-First 隐私优先（服务端不长期留存聊天记录与文件）**：
   - **消息热路径零 PostgreSQL 写入**：在线消息经 Rust `DashMap` + `Bytes` 内存直推；离线消息仅暂存于 Redis Stream (`pk:inbox:{uid}`)，客户端收到并回传 `inbox.ack` 后**立即从服务端 `XDEL` 销毁**。
   - **附件 24h 临时中继**：上传文件仅做最高 24 小时中继并由定时任务自动清理磁盘与数据库记录；客户端自动将聊天记录与附件持久化在浏览器本地 `IndexedDB`，支持一键导出/导入 `.pancake.json` 加密/归档包。
3. **AI Agent 原生一等公民（零公网 IP + 自助读取文档接入）**：
   - 内置 **Agent Studio** 签发 `pk_bot_...` Token，并提供专供 LLM / Coding Agent 直接读取的纯文本协议指南 **`/agent-guide.md`**（及 `/llms.txt`）和单文件 SDK 直链（`/sdk/python/pancake_agent.py`、`/sdk/ts/pancake_agent.ts`）。
   - 把文档链接与 Token 发给你的本地 AI Agent（如 Claude Code、Cursor、Antigravity、Hermes、OpenClaw 等），Agent 即可自行通过 **WebSocket Socket Mode**（无需公网 IP 或内网穿透）连接上线，流式输出 **Thinking 思考胶囊**、**Tool Call 工具执行条**、**Markdown 正文** 与 **人机审批交互卡片 (Interactive Cards)**。
4. **完整社交关系链与安全边界 + Apple HIG 双端体验**：
   - 人类用户之间支持搜索加好友、验证申请、**个人二维码名片** 与 **手机拍照/相册扫一扫加好友**（支持系统相机扫码深链唤起）。
   - 桌面端 macOS 三栏毛玻璃布局 + 移动端 iOS 原生推栈导航、底部抽屉与灵动安全区适配。

---

## Architecture / 系统架构

```mermaid
flowchart TD
    Web["Vue 3 Client (Desktop & Mobile Apple HIG / IndexedDB / QR Contacts)"]
    LocalAgent["Local AI Agent (Python / TS SDK / Claude Code / Hermes)"]
    Edge["Nginx Edge (HTTP/2, WSS, Dotfile & CSP Hardening)"]

    subgraph Backend["PancakeIM Single Binary (laravel-rust 0.2.0 + Tokio + Axum)"]
        API["REST API (/api/v1/* Auth, Friends/QR, Groups, Bot Studio, 24h File Relay)"]
        Docs["Autonomous Agent Guide (/agent-guide.md, /llms.txt, /sdk/*)"]
        UserWS["User WS Hub (/ws Ed25519 Verify, Zero-Copy Push, Outbox ACK)"]
        BotWS["Agent Socket Mode (/bot/ws Outbound Zero-NAT Streaming)"]
        BotHTTP["Telegram-Style Bot API (/bot/:token/getMe|getUpdates|sendMessage|setCommands|getFile)"]
        Ticks["Hourly Ephemeral Pruner (laravel-rust Ticks)"]
    end

    subgraph Data["Metadata & Transient State"]
        PG["PostgreSQL 16 (Users, Friendships, Groups, Bots ONLY — Zero Chat Logs)"]
        Redis["Redis 7 (Atomic seq_id, Transient Offline Inbox Streams, Rate Limits)"]
    end

    Web <-->|"HTTPS / WSS"| Edge
    LocalAgent <-->|"WSS /bot/ws or HTTP /bot/*"| Edge
    Edge <--> Backend
    Backend --> PG
    Backend <--> Redis
```

---

## Repository Layout / 目录结构

```text
PancakeIM/
├── apps/
│   ├── backend/          # Pure Laravel for Rust (laravel-rust 0.2.0) single-binary server
│   │   ├── src/          # Hub, WS routers, Ed25519 JWT, Friends/QR, Bot Studio, Agent Docs
│   │   └── sdk_assets/   # Embedded single-file SDKs served at /sdk/*
│   └── web/              # Vue 3 + TypeScript + Tailwind v4 + Dexie IndexedDB frontend
├── sdks/
│   ├── python/           # Official Python Local AI Agent SDK + Hermes/OpenAI streaming demo
│   └── ts/               # Zero-dependency TypeScript / Node 22+ / Bun / Deno Agent SDK
├── deploy/
│   ├── nginx/            # Production Nginx reverse-proxy & security config
│   └── systemd/          # systemd unit file
└── docker-compose.yml    # One-command PostgreSQL 16 + Redis 7 for local development
```

---

## Quickstart / 本地快速启动

### Prerequisites
- **Rust** `>= 1.99` (required by `laravel-rust = "0.2.0"`, Edition 2024)
- **Node.js** `>= 22` + `pnpm`
- **PostgreSQL 16+** & **Redis 7+** (or Docker)

### 1. Start PostgreSQL & Redis
```bash
docker compose up -d
```

### 2. Run the Laravel Rust Backend
```bash
cd apps/backend
cp .env.example .env

# Generate a 32-byte Ed25519 seed and write it into JWT_PRIVATE_KEY_B64 in .env:
openssl rand -base64 32

mkdir -p storage/temp_relay
cargo run --release -- serve --host 127.0.0.1 --port 9000
```
*(Database tables and indexes are migrated automatically on startup.)*

### 3. Run the Vue 3 Frontend
```bash
cd apps/web
pnpm install
pnpm dev
```
Open `http://localhost:5173` in desktop or mobile browser!

---

## Connect Your Local AI Agent / 接入本地 AI Agent

### Method 1: Autonomous AI Onboarding (Zero Manual Coding)
1. Sign in to PancakeIM → click the **Bot icon (Agent Studio)** → **+ 新建 AI Agent** to get a `pk_bot_...` token.
2. Click **一键复制「发给 AI Agent 的自助接入指令」** and paste it directly into your AI Agent (Claude Code, Cursor, Antigravity, Codex, OpenClaw, etc.):
   - Your Agent will read `http://<your-server>/agent-guide.md`, pull the single-file SDK from `/sdk/python/pancake_agent.py` or `/sdk/ts/pancake_agent.ts`, verify `getMe`, and connect via WebSocket Socket Mode automatically!

### Method 2: Python SDK (Socket Mode — No Public IP Needed)
```bash
pip install websockets httpx
curl -fsSL "http://127.0.0.1:9000/sdk/python/pancake_agent.py" -o pancake_agent.py
```

```python
from pancake_agent import PancakeBot

bot = PancakeBot(server="http://127.0.0.1:9000", token="pk_bot_your_token")

@bot.on_message
async def handle(ctx):
    async with ctx.stream(model="local-agent") as s:
        await s.thinking("Analyzing user request...")
        call_id = await s.tool_call("shell", {"cmd": "uptime"}, status="running")
        await s.tool_call("shell", {"cmd": "uptime"}, call_id=call_id, status="success", output_summary="ok", duration_ms=18)
        await s.delta(f"Hello **{ctx.sender_name}**! You said: {ctx.text}")

bot.run()
```

### Method 3: Telegram-Compatible HTTP Long-Polling API
```bash
# Verify bot identity
curl "http://127.0.0.1:9000/bot/${PANCAKE_BOT_TOKEN}/getMe"

# Long-poll updates (zero CPU Redis XREAD BLOCK)
curl "http://127.0.0.1:9000/bot/${PANCAKE_BOT_TOKEN}/getUpdates?offset=0-0&timeout=25"

# Send markdown or interactive card message
curl -X POST "http://127.0.0.1:9000/bot/${PANCAKE_BOT_TOKEN}/sendMessage" \
  -H "Content-Type: application/json" \
  -d '{"conversation_id": 1, "text": "Hello from HTTP Bot!"}'
```

---

## Security Highlights / 安全机制

- **Ed25519 Asymmetric JWT** + rotating refresh tokens & SHA-256 hashed Bot tokens.
- **Strict Social Boundaries**: Human 1:1 DMs and group invitations require mutual friendship; anti-enumeration search requires `>= 2` characters; deleting a friend immediately blocks DM delivery.
- **Anti-Spoof Message Recall**: Redis short-TTL sender ownership verification (`pk:msg_owner:*`) restricts recall strictly to the original sender (within 2 minutes) or group owner/admin.
- **Attachment XSS Sandbox**: Non-raster uploads (SVG, HTML, scripts) force `Content-Disposition: attachment`, `X-Content-Type-Options: nosniff`, and `Content-Security-Policy: default-src 'none'; sandbox`; client Markdown is sanitized with `DOMPurify`.

---

## License

Released under the [MIT License](./LICENSE).
