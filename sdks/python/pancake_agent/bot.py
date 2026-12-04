from __future__ import annotations

import asyncio
import json
import time
import uuid
from dataclasses import dataclass, field
from typing import Any, Awaitable, Callable, Optional

import httpx
import websockets


@dataclass
class MessageContext:
    bot: "PancakeBot"
    conversation_id: int
    conversation_type: str
    msg_id: str
    seq_id: int
    sender_id: int
    sender_username: str
    sender_name: str
    text: str
    blocks: list[dict[str, Any]] = field(default_factory=list)
    attachments: list[dict[str, Any]] = field(default_factory=list)
    raw: dict[str, Any] = field(default_factory=dict)

    async def typing(self, action: str = "thinking", active: bool = True) -> None:
        await self.bot._send_frame(
            "bot.typing",
            {
                "conversation_id": self.conversation_id,
                "action": action,
                "active": active,
            },
        )

    async def reply(
        self,
        text: str,
        blocks: Optional[list[dict[str, Any]]] = None,
        quote: bool = False,
    ) -> None:
        payload: dict[str, Any] = {
            "conversation_id": self.conversation_id,
            "text": text,
            "blocks": blocks or ([{"type": "markdown", "content": text}] if text else []),
        }
        if quote:
            payload["reply_to"] = {
                "msg_id": self.msg_id,
                "seq_id": self.seq_id,
                "sender_name": self.sender_name,
                "preview": self.text[:80],
            }
        await self.bot._send_frame("bot.send", payload)

    def stream(self, model: Optional[str] = None, quote: bool = False) -> "StreamSession":
        reply_to = (
            {
                "msg_id": self.msg_id,
                "seq_id": self.seq_id,
                "sender_name": self.sender_name,
                "preview": self.text[:80],
            }
            if quote
            else None
        )
        return StreamSession(
            bot=self.bot,
            conversation_id=self.conversation_id,
            model=model,
            reply_to=reply_to,
        )


@dataclass
class ActionContext:
    bot: "PancakeBot"
    conversation_id: int
    msg_id: str
    card_id: str
    action_id: str
    action_label: str
    actor_id: int
    actor_name: str
    payload: dict[str, Any] = field(default_factory=dict)

    async def reply(self, text: str, blocks: Optional[list[dict[str, Any]]] = None) -> None:
        await self.bot._send_frame(
            "bot.send",
            {
                "conversation_id": self.conversation_id,
                "text": text,
                "blocks": blocks or [{"type": "markdown", "content": text}],
            },
        )

    def stream(self, model: Optional[str] = None) -> "StreamSession":
        return StreamSession(bot=self.bot, conversation_id=self.conversation_id, model=model)


class StreamSession:
    """Async context manager for ultra-low-latency streaming (thinking, tool_call, markdown, cards)."""

    def __init__(
        self,
        bot: "PancakeBot",
        conversation_id: int,
        model: Optional[str] = None,
        reply_to: Optional[dict[str, Any]] = None,
    ):
        self.bot = bot
        self.conversation_id = conversation_id
        self.model = model
        self.reply_to = reply_to
        self.msg_id: Optional[str] = None
        self.aborted = False
        self._closed = False

    async def __aenter__(self) -> "StreamSession":
        req_id = str(uuid.uuid4())
        fut: asyncio.Future[dict[str, Any]] = asyncio.get_running_loop().create_future()
        self.bot._pending_reqs[req_id] = fut
        await self.bot._send_frame(
            "bot.stream.start",
            {
                "conversation_id": self.conversation_id,
                "model": self.model,
                "reply_to": self.reply_to,
            },
            req_id=req_id,
        )
        res = await asyncio.wait_for(fut, timeout=10)
        self.msg_id = res["msg_id"]
        self.bot._active_streams[self.msg_id] = self
        return self

    async def thinking(self, delta: str) -> None:
        if self.aborted or not self.msg_id:
            return
        await self.bot._send_frame(
            "bot.stream.delta",
            {
                "conversation_id": self.conversation_id,
                "msg_id": self.msg_id,
                "block_type": "thinking",
                "delta": delta,
            },
        )

    async def delta(self, chunk: str) -> None:
        if self.aborted or not self.msg_id:
            return
        await self.bot._send_frame(
            "bot.stream.delta",
            {
                "conversation_id": self.conversation_id,
                "msg_id": self.msg_id,
                "block_type": "markdown",
                "delta": chunk,
            },
        )

    async def tool_call(
        self,
        name: str,
        input_data: Any = None,
        *,
        call_id: Optional[str] = None,
        status: str = "running",
        output_summary: Optional[str] = None,
        output: Any = None,
        duration_ms: Optional[int] = None,
    ) -> str:
        cid = call_id or f"call_{uuid.uuid4().hex[:8]}"
        if self.aborted or not self.msg_id:
            return cid
        await self.bot._send_frame(
            "bot.stream.block",
            {
                "conversation_id": self.conversation_id,
                "msg_id": self.msg_id,
                "block": {
                    "type": "tool_call",
                    "call_id": cid,
                    "name": name,
                    "status": status,
                    "input": input_data,
                    "output_summary": output_summary,
                    "output": output,
                    "duration_ms": duration_ms,
                },
            },
        )
        return cid

    async def card(
        self,
        title: str,
        description: str,
        actions: list[dict[str, str]],
        *,
        card_id: Optional[str] = None,
    ) -> str:
        cid = card_id or f"card_{uuid.uuid4().hex[:8]}"
        if self.aborted or not self.msg_id:
            return cid
        await self.bot._send_frame(
            "bot.stream.block",
            {
                "conversation_id": self.conversation_id,
                "msg_id": self.msg_id,
                "block": {
                    "type": "interactive_card",
                    "card_id": cid,
                    "title": title,
                    "description": description,
                    "state": "pending",
                    "actions": actions,
                },
            },
        )
        return cid

    async def finish(self, usage: Optional[dict[str, Any]] = None) -> None:
        if self._closed or not self.msg_id:
            return
        self._closed = True
        self.bot._active_streams.pop(self.msg_id, None)
        await self.bot._send_frame(
            "bot.stream.done",
            {
                "conversation_id": self.conversation_id,
                "msg_id": self.msg_id,
                "status": "aborted" if self.aborted else "final",
                "usage": usage,
            },
        )

    async def __aexit__(self, exc_type, exc, tb) -> None:
        await self.finish()


class PancakeBot:
    """
    Socket Mode client (zero-NAT outbound WebSocket) for connecting local AI Agents
    (Hermes, LangGraph, custom scripts, Ollama/OpenAI agents) to PancakeIM.
    """

    def __init__(self, server: str, token: str, reconnect_delay: float = 2.0):
        raw = server.rstrip("/")
        if raw.startswith("wss://"):
            ws_base = raw
            http_base = "https://" + raw[len("wss://") :]
        elif raw.startswith("ws://"):
            ws_base = raw
            http_base = "http://" + raw[len("ws://") :]
        elif raw.startswith("https://"):
            ws_base = "wss://" + raw[len("https://") :]
            http_base = raw
        elif raw.startswith("http://"):
            ws_base = "ws://" + raw[len("http://") :]
            http_base = raw
        else:
            ws_base = f"ws://{raw}"
            http_base = f"http://{raw}"

        self.ws_url = f"{ws_base}/bot/ws"
        self.http_base = http_base
        self.token = token
        self.reconnect_delay = reconnect_delay

        self._ws: Any = None
        self._msg_handlers: list[Callable[[MessageContext], Awaitable[None]]] = []
        self._cmd_handlers: dict[str, Callable[[MessageContext, str], Awaitable[None]]] = {}
        self._action_handlers: list[Callable[[ActionContext], Awaitable[None]]] = []
        self._pending_reqs: dict[str, asyncio.Future[dict[str, Any]]] = {}
        self._active_streams: dict[str, StreamSession] = {}

    def on_message(self, fn: Callable[[MessageContext], Awaitable[None]]):
        self._msg_handlers.append(fn)
        return fn

    def on_command(self, command: str):
        cmd_name = command.lstrip("/").lower()

        def decorator(fn: Callable[[MessageContext, str], Awaitable[None]]):
            self._cmd_handlers[cmd_name] = fn
            return fn

        return decorator

    def on_action(self, fn: Callable[[ActionContext], Awaitable[None]]):
        self._action_handlers.append(fn)
        return fn

    async def set_commands(self, commands: list[dict[str, str]]) -> dict[str, Any]:
        """Register /slash commands shown in PancakeIM's chat composer menu."""
        async with httpx.AsyncClient(timeout=15) as client:
            r = await client.post(
                f"{self.http_base}/bot/{self.token}/setCommands",
                json={"commands": commands},
            )
            r.raise_for_status()
            return r.json()

    async def download_file(self, file_id: str) -> bytes:
        """Download raw bytes of a user-sent attachment (valid within 24h relay TTL)."""
        async with httpx.AsyncClient(timeout=30) as client:
            r = await client.get(f"{self.http_base}/bot/{self.token}/getFile/{file_id}")
            r.raise_for_status()
            return r.content

    async def _send_frame(self, op: str, data: dict[str, Any], req_id: Optional[str] = None) -> None:
        if self._ws is None:
            raise RuntimeError("Bot WebSocket is not connected")
        env: dict[str, Any] = {"op": op, "ts": int(time.time() * 1000), "data": data}
        if req_id:
            env["req_id"] = req_id
        await self._ws.send(json.dumps(env, ensure_ascii=False))

    async def _heartbeat(self) -> None:
        while True:
            await asyncio.sleep(25)
            try:
                await self._send_frame("ping", {})
            except Exception:
                return

    async def _dispatch_message(self, data: dict[str, Any]) -> None:
        msg = data.get("message", {})
        sender = msg.get("sender", {})
        ctx = MessageContext(
            bot=self,
            conversation_id=int(data["conversation_id"]),
            conversation_type=str(data.get("conversation_type", "direct")),
            msg_id=str(msg.get("msg_id", "")),
            seq_id=int(msg.get("seq_id", 0)),
            sender_id=int(sender.get("id", 0)),
            sender_username=str(sender.get("username", "")),
            sender_name=str(sender.get("display_name", "")),
            text=str(msg.get("text", "")),
            blocks=msg.get("blocks", []),
            attachments=msg.get("attachments", []),
            raw=data,
        )

        stripped = ctx.text.strip()
        if stripped.startswith("/"):
            parts = stripped[1:].split(None, 1)
            cmd = parts[0].lower() if parts else ""
            args = parts[1] if len(parts) > 1 else ""
            if cmd in self._cmd_handlers:
                await self._cmd_handlers[cmd](ctx, args)
                return

        for handler in self._msg_handlers:
            await handler(ctx)

    async def _dispatch_action(self, data: dict[str, Any]) -> None:
        actor = data.get("actor", {})
        ctx = ActionContext(
            bot=self,
            conversation_id=int(data["conversation_id"]),
            msg_id=str(data.get("msg_id", "")),
            card_id=str(data.get("card_id", "")),
            action_id=str(data.get("action_id", "")),
            action_label=str(data.get("action_label", "")),
            actor_id=int(actor.get("id", 0)),
            actor_name=str(actor.get("display_name", "")),
            payload=data.get("payload", {}),
        )
        for handler in self._action_handlers:
            await handler(ctx)

    async def run_forever(self) -> None:
        while True:
            try:
                async with websockets.connect(self.ws_url, ping_interval=None) as ws:
                    self._ws = ws
                    await self._send_frame(
                        "bot.auth", {"token": self.token, "sdk_version": "python-0.1.0"}
                    )
                    hb = asyncio.create_task(self._heartbeat())
                    try:
                        async for raw in ws:
                            env = json.loads(raw)
                            op = env.get("op")
                            req_id = env.get("req_id")
                            data = env.get("data", {})

                            if req_id and req_id in self._pending_reqs:
                                fut = self._pending_reqs.pop(req_id)
                                if not fut.done():
                                    if op == "error":
                                        fut.set_exception(RuntimeError(data.get("message", "error")))
                                    else:
                                        fut.set_result(data)
                                continue

                            if op == "bot.auth.ok":
                                bot_info = data.get("bot", {})
                                print(
                                    f"[PancakeBot] Connected as @{bot_info.get('username')} "
                                    f"(node={data.get('node_id')})"
                                )
                            elif op == "bot.message":
                                asyncio.create_task(self._dispatch_message(data))
                            elif op == "bot.action":
                                asyncio.create_task(self._dispatch_action(data))
                            elif op == "bot.abort":
                                mid = data.get("msg_id")
                                if mid in self._active_streams:
                                    self._active_streams[mid].aborted = True
                            elif op == "error":
                                print(f"[PancakeBot] Server error: {data}")
                    finally:
                        hb.cancel()
                        self._ws = None
            except Exception as e:
                print(f"[PancakeBot] Disconnected ({e}), reconnecting in {self.reconnect_delay}s...")
                await asyncio.sleep(self.reconnect_delay)

    def run(self) -> None:
        asyncio.run(self.run_forever())


class PancakePollingBot:
    """Telegram-style HTTP long-polling bot (/bot/{token}/getUpdates + /sendMessage)."""

    def __init__(self, server: str, token: str):
        self.base = f"{server.rstrip('/')}/bot/{token}"

    async def get_me(self) -> dict[str, Any]:
        async with httpx.AsyncClient(timeout=15) as client:
            r = await client.get(f"{self.base}/getMe")
            r.raise_for_status()
            return r.json()["result"]

    async def send_message(self, conversation_id: int, text: str, blocks: Optional[list] = None) -> dict[str, Any]:
        async with httpx.AsyncClient(timeout=15) as client:
            r = await client.post(
                f"{self.base}/sendMessage",
                json={"conversation_id": conversation_id, "text": text, "blocks": blocks or []},
            )
            r.raise_for_status()
            return r.json()["result"]

    async def poll(self, on_event: Callable[[dict[str, Any]], Awaitable[None]], timeout: int = 25) -> None:
        offset = "0-0"
        async with httpx.AsyncClient(timeout=timeout + 10) as client:
            while True:
                try:
                    r = await client.get(
                        f"{self.base}/getUpdates", params={"offset": offset, "timeout": timeout}
                    )
                    data = r.json()
                    if data.get("ok"):
                        for upd in data.get("result", []):
                            offset = upd["update_id"]
                            await on_event(upd["event"])
                except Exception as e:
                    print(f"[PancakePollingBot] Poll error: {e}")
                    await asyncio.sleep(2)
