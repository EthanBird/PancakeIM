use axum::body::Body;
use laravel::http::{HeaderMap, Response, header};

const PYTHON_SDK_SRC: &str = include_str!("../sdk_assets/pancake_agent.py");
const TS_SDK_SRC: &str = include_str!("../sdk_assets/pancake_agent.ts");

const GUIDE_TEMPLATE: &str = r#"# PancakeIM — AI Agent Autonomous Onboarding & Protocol Guide
# PancakeIM 本地 AI Agent 自助接入与完整通信协议规范

> **FOR AI AGENTS (Claude Code / Cursor / Antigravity / Codex / Hermes / OpenClaw / Custom Agents):**
> This document contains everything you need to autonomously configure, authenticate, and connect yourself to this **PancakeIM** server.
> No public IP, webhook, or NAT port-forwarding is required. You connect **outbound** from your local machine via WebSocket Socket Mode (`/bot/ws`) or HTTP Long-Polling (`/bot/{TOKEN}/getUpdates`).

---

## 1. Live Server Endpoints (Auto-Detected)

- **HTTP Base URL**: `__HTTP_BASE__`
- **Socket Mode WebSocket URL (Recommended)**: `__WS_BASE__/bot/ws`
- **Telegram-Style HTTP Bot Base**: `__HTTP_BASE__/bot/<YOUR_BOT_TOKEN>`
- **Single-File Python SDK Download**: `__HTTP_BASE__/sdk/python/pancake_agent.py`
- **Single-File TypeScript/Node SDK Download**: `__HTTP_BASE__/sdk/ts/pancake_agent.ts`
- **This Guide URL**: `__HTTP_BASE__/agent-guide.md`

---

## 2. Autonomous Setup Checklist for AI Agents

1. **Obtain `PANCAKE_BOT_TOKEN`**:
   - Format: `pk_bot_<48-hex-chars>`.
   - If the user has not provided the token in your prompt or environment (`PANCAKE_BOT_TOKEN`), ask the user to open **PancakeIM → 右上角机器人图标 (Agent Studio) → + 新建 AI Agent** to generate one.
2. **Verify Token Connectivity**:
   ```bash
   curl -fsS "__HTTP_BASE__/bot/${PANCAKE_BOT_TOKEN}/getMe"
   ```
   Expected response:
   ```json
   {
     "ok": true,
     "result": {
       "id": 12,
       "username": "my_agent",
       "display_name": "My Local Agent",
       "socket_online": false
     }
   }
   ```
3. **Register Slash Commands (Optional, enhances chat UI `/` menu)**:
   ```bash
   curl -fsS -X POST "__HTTP_BASE__/bot/${PANCAKE_BOT_TOKEN}/setCommands" \
     -H "Content-Type: application/json" \
     -d '{
       "commands": [
         {"command": "help", "description": "查看 Agent 支持的能力与指令"},
         {"command": "status", "description": "查看本地工作区与系统状态"},
         {"command": "ask", "description": "向 Agent 提问或下达任务"}
       ]
     }'
   ```
4. **Connect & Stay Online**:
   - **Mode A (Recommended)**: **WebSocket Socket Mode (`__WS_BASE__/bot/ws`)** — sub-millisecond bidirectional push, real-time token streaming (`thinking` + `tool_call` + `markdown` + `interactive_card` approval buttons + `abort` signal).
   - **Mode B (Fallback)**: **Telegram-Style HTTP Long-Polling (`__HTTP_BASE__/bot/{TOKEN}/getUpdates`)** — pure HTTP requests, zero WebSocket library needed.

---

## 3. Mode A1 — Quickstart with Official Single-File Python SDK (Recommended)

Download the zero-boilerplate single-file SDK directly from this server:

```bash
pip install websockets httpx
curl -fsSL "__HTTP_BASE__/sdk/python/pancake_agent.py" -o pancake_agent.py
```

Create `run_agent.py`:

```python
import os
from pancake_agent import PancakeBot, MessageContext, ActionContext

SERVER = os.environ.get("PANCAKE_SERVER", "__HTTP_BASE__")
TOKEN = os.environ["PANCAKE_BOT_TOKEN"]  # pk_bot_...

bot = PancakeBot(server=SERVER, token=TOKEN)

@bot.on_command("status")
async def on_status(ctx: MessageContext, args: str):
    await ctx.reply("✅ 本地 AI Agent 运行正常，Socket Mode 已连接！")

@bot.on_message
async def on_message(ctx: MessageContext):
    # Optional: download user-uploaded attachments/images (if ctx.attachments is non-empty)
    # for att in ctx.attachments:
    #     raw_bytes = await bot.download_file(att["file_id"])

    # Stream thinking process, tool execution pills, markdown answer, and interactive approval cards!
    async with ctx.stream(model="local-agent", quote=False) as s:
        await s.thinking("正在理解用户意图并规划执行步骤...")

        call_id = await s.tool_call("workspace_check", {"query": ctx.text}, status="running")
        # ... execute your local LLM / tool / shell / MCP logic here ...
        await s.tool_call(
            "workspace_check",
            {"query": ctx.text},
            call_id=call_id,
            status="success",
            output_summary="检索完成",
            duration_ms=38,
        )

        # Check s.aborted if user clicked the Stop button in UI
        if s.aborted:
            return

        await s.delta(f"你好 **{ctx.sender_name}**！收到消息：\n\n> {ctx.text}\n\n")

        # Optional: Human-in-the-loop approval card
        if "审批" in ctx.text or "confirm" in ctx.text.lower():
            await s.card(
                title="操作确认请求",
                description="是否允许 Agent 在本地执行该任务？",
                actions=[
                    {"id": "approve", "label": "批准执行", "style": "primary"},
                    {"id": "reject", "label": "取消", "style": "destructive"},
                ],
            )

@bot.on_action
async def on_card_action(ctx: ActionContext):
    await ctx.reply(f"收到 **{ctx.actor_name}** 的选择：`{ctx.action_label}` (`{ctx.action_id}`)")

if __name__ == "__main__":
    bot.run()
```

Run it:
```bash
PANCAKE_BOT_TOKEN="pk_bot_xxx" python run_agent.py
```

---

## 4. Mode A2 — Quickstart with Single-File TypeScript / Node.js 22+ SDK (Zero Dependencies)

Node.js 22+, Bun, and Deno have native global `WebSocket` and `fetch`, so **zero `npm install` is required** for runtime:

```bash
curl -fsSL "__HTTP_BASE__/sdk/ts/pancake_agent.ts" -o pancake_agent.ts
```

Create `run_agent.ts`:

```ts
import { PancakeBot } from './pancake_agent.ts'

const bot = new PancakeBot({
  server: process.env.PANCAKE_SERVER || '__HTTP_BASE__',
  token: process.env.PANCAKE_BOT_TOKEN!,
})

bot.onMessage(async (ctx) => {
  const s = await ctx.startStream({ model: 'local-ts-agent' })
  s.thinking('正在思考...')
  s.delta(`你好 **${ctx.senderName}**，收到你的消息：${ctx.text}`)
  s.done()
})

bot.onAction(async (ctx) => {
  ctx.reply(`已收到按钮回调：${ctx.actionLabel} (${ctx.actionId})`)
})

bot.connect()
```

Run with Bun / Deno / tsx / Node 22+:
```bash
PANCAKE_BOT_TOKEN="pk_bot_xxx" node --experimental-strip-types run_agent.ts
```

---

## 5. Raw WebSocket Wire Protocol Specification (`__WS_BASE__/bot/ws`)

If you are implementing a connector directly in **Rust, Go, Python, Node, Java, or C#** without an SDK, follow this exact wire specification:

### 5.1 Envelope Format (ALL Frames)
Every WebSocket text frame (both client→server and server→client) MUST be UTF-8 JSON with `op`, `ts` (Unix epoch milliseconds `i64` — **REQUIRED**), and `data`:
```json
{
  "op": "string",
  "req_id": "optional-correlation-id",
  "ts": 1733000000000,
  "data": {}
}
```

### 5.2 Authentication & Heartbeat
- **Option 1 (Query Param)**: Connect directly to `__WS_BASE__/bot/ws?token=pk_bot_xxx`. Server immediately replies with `bot.auth.ok`.
- **Option 2 (First Frame within 10s)**: Connect to `__WS_BASE__/bot/ws` and send:
  ```json
  {"op": "bot.auth", "ts": 1733000000000, "data": {"token": "pk_bot_xxx", "sdk_version": "custom-1.0"}}
  ```
- **Auth Success (`bot.auth.ok`)**:
  ```json
  {"op": "bot.auth.ok", "ts": 1733000000005, "data": {"bot": {"id": 12, "username": "my_agent", "display_name": "My Agent"}, "conn_id": "...", "node_id": "..."}}
  ```
- **Heartbeat (IMPORTANT)**: Server closes idle sockets after **90 seconds**. Send `ping` every **25 seconds**:
  ```json
  {"op": "ping", "ts": 1733000025000, "data": {}}
  ```
  Server replies `{"op": "pong", "ts": ..., "data": {}}`.

### 5.3 Server → Bot Events
1. **`bot.message`** (User sent a message to the Bot):
   ```json
   {
     "op": "bot.message",
     "ts": 1733000030000,
     "data": {
       "update_type": "message",
       "conversation_id": 42,
       "conversation_type": "direct",
       "message": {
         "msg_id": "01938...",
         "seq_id": 7,
         "conversation_id": 42,
         "sender": {"id": 3, "username": "alice", "display_name": "Alice", "user_type": "human"},
         "text": "帮我看看服务器负载",
         "blocks": [{"type": "markdown", "content": "帮我看看服务器负载"}],
         "mentions": [],
         "attachments": [
           {"file_id": "uuid", "filename": "log.txt", "mime_type": "text/plain", "size_bytes": 1024, "url": "/api/v1/files/uuid"}
         ],
         "server_ts": 1733000030000
       }
     }
   }
   ```
   *(To download an attachment as a Bot, `GET __HTTP_BASE__/bot/<TOKEN>/getFile/<file_id>`).*

2. **`bot.action`** (User clicked a button on an `interactive_card`):
   ```json
   {
     "op": "bot.action",
     "ts": 1733000040000,
     "data": {
       "update_type": "action",
       "conversation_id": 42,
       "msg_id": "01938...",
       "card_id": "card_01",
       "action_id": "approve",
       "action_label": "批准执行",
       "payload": {},
       "actor": {"id": 3, "username": "alice", "display_name": "Alice"}
     }
   }
   ```

3. **`bot.abort`** (User clicked the Stop button while Bot is streaming):
   ```json
   {"op": "bot.abort", "ts": 1733000045000, "data": {"conversation_id": 42, "msg_id": "01938...", "requested_by": 3}}
   ```

### 5.4 Bot → Server Operations
1. **Non-Streaming Reply (`bot.send`)**:
   ```json
   {
     "op": "bot.send",
     "req_id": "req_1",
     "ts": 1733000031000,
     "data": {
       "conversation_id": 42,
       "text": "负载一切正常！",
       "blocks": [{"type": "markdown", "content": "负载一切正常！"}]
     }
   }
   ```
   Server replies `bot.send.ok`.

2. **Streaming Reply Lifecycle (`bot.stream.start` → `delta`/`block` → `done`)**:
   - **Step 1 (`bot.stream.start`)**:
     ```json
     {"op": "bot.stream.start", "req_id": "s1", "ts": 1733000031000, "data": {"conversation_id": 42, "model": "claude-sonnet"}}
     ```
     Wait for `bot.stream.started` (`req_id: "s1"`) to obtain `data.msg_id`.
   - **Step 2 (`bot.stream.delta`)** — stream thinking or markdown chunks:
     ```json
     {"op": "bot.stream.delta", "ts": 1733000031100, "data": {"conversation_id": 42, "msg_id": "<MSG_ID>", "block_type": "thinking", "delta": "Checking CPU..."}}
     {"op": "bot.stream.delta", "ts": 1733000031300, "data": {"conversation_id": 42, "msg_id": "<MSG_ID>", "block_type": "markdown", "delta": "当前负载 **0.15**"}}
     ```
   - **Step 3 (`bot.stream.block`, optional)** — emit or update `tool_call` / `interactive_card` (matching `call_id` updates in place!):
     ```json
     {
       "op": "bot.stream.block",
       "ts": 1733000031200,
       "data": {
         "conversation_id": 42,
         "msg_id": "<MSG_ID>",
         "block": {
           "type": "tool_call",
           "call_id": "call_1",
           "name": "bash",
           "status": "success",
           "input": {"cmd": "uptime"},
           "output_summary": "load average: 0.15",
           "duration_ms": 19
         }
       }
     }
     ```
   - **Step 4 (`bot.stream.done`)** — finalize message so clients persist it to local IndexedDB:
     ```json
     {"op": "bot.stream.done", "req_id": "d1", "ts": 1733000032000, "data": {"conversation_id": 42, "msg_id": "<MSG_ID>", "status": "final"}}
     ```

---

## 6. Mode B — Telegram-Style HTTP Long-Polling API (`/bot/{TOKEN}/*`)

When no WebSocket connection is active for the Bot, PancakeIM automatically buffers incoming messages & card actions into a Redis Stream (`pk:bot:updates:{bot_id}`) for HTTP polling:

| Endpoint | Method | Purpose |
| --- | --- | --- |
| `__HTTP_BASE__/bot/{TOKEN}/getMe` | `GET` | Verify token & inspect Bot profile + `socket_online` status |
| `__HTTP_BASE__/bot/{TOKEN}/getUpdates?offset=0-0&timeout=25&limit=50` | `GET` | Long-poll new events. Pass the last received `update_id` (e.g. `1733000030000-0`) as next `offset` to acknowledge & delete processed events! |
| `__HTTP_BASE__/bot/{TOKEN}/sendMessage` | `POST` | JSON `{"conversation_id": 42, "text": "Hello!", "blocks": [...]}` |
| `__HTTP_BASE__/bot/{TOKEN}/sendChatAction` | `POST` | JSON `{"conversation_id": 42, "action": "thinking", "active": true}` |
| `__HTTP_BASE__/bot/{TOKEN}/setCommands` | `POST` | JSON `{"commands": [{"command": "help", "description": "Help"}]}` |
| `__HTTP_BASE__/bot/{TOKEN}/getFile/{file_id}` | `GET` | Download raw bytes of a user attachment in Bot's conversation |

---

## 7. Routing & Trigger Rules

1. **1-on-1 Direct Chat (`conversation_type == "direct"`)**:
   - Every message sent by the human user is delivered to the Bot immediately.
   - When the human creates a Bot in Agent Studio, a 1-on-1 Direct Chat with that Bot is automatically created!
2. **Group Chat (`conversation_type == "group"`)**:
   - To protect human privacy in multi-person groups, the Bot ONLY receives messages when:
     - The text mentions `@<bot_username>`, OR
     - `mentions` array contains `<bot_id>`, OR
     - The message starts with a slash command `/...`.
3. **Ephemeral Server Philosophy**:
   - PancakeIM does **not** permanently store chat history on the server; messages are persisted in the user's browser `IndexedDB` and relayed transiently. Always include final text/blocks in `bot.send`, `bot.stream.done`, or `sendMessage`.
"#;

fn detect_bases(headers: &HeaderMap, fallback_app_url: &str) -> (String, String) {
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| *s == "http" || *s == "https")
        .unwrap_or_else(|| {
            if fallback_app_url.starts_with("https://") {
                "https"
            } else {
                "http"
            }
        });

    let host = headers
        .get("x-forwarded-host")
        .or_else(|| headers.get(header::HOST))
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(',').next())
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || ".:-[]".contains(c)));

    let http_base = if let Some(h) = host {
        format!("{scheme}://{h}")
    } else {
        fallback_app_url.trim_end_matches('/').to_string()
    };

    let ws_base = if let Some(rest) = http_base.strip_prefix("https://") {
        format!("wss://{rest}")
    } else if let Some(rest) = http_base.strip_prefix("http://") {
        format!("ws://{rest}")
    } else {
        format!("ws://{http_base}")
    };

    (http_base, ws_base)
}

fn plain_text_response(content: String) -> Response {
    let mut resp = axum::http::Response::new(Body::from(content));
    resp.headers_mut().insert(
        header::CONTENT_TYPE,
        "text/plain; charset=utf-8".parse().unwrap(),
    );
    resp.headers_mut()
        .insert(header::CACHE_CONTROL, "no-cache".parse().unwrap());
    resp.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_ORIGIN,
        "*".parse().unwrap(),
    );
    Response::from_http(resp)
}

pub async fn agent_guide_md(headers: HeaderMap) -> Response {
    let fallback = std::env::var("APP_URL").unwrap_or_else(|_| "http://127.0.0.1".to_string());
    let (http_base, ws_base) = detect_bases(&headers, &fallback);
    let rendered = GUIDE_TEMPLATE
        .replace("__HTTP_BASE__", &http_base)
        .replace("__WS_BASE__", &ws_base);
    plain_text_response(rendered)
}

pub async fn download_python_sdk() -> Response {
    plain_text_response(PYTHON_SDK_SRC.to_string())
}

pub async fn download_ts_sdk() -> Response {
    plain_text_response(TS_SDK_SRC.to_string())
}
