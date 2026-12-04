"""
PancakeIM Local AI Agent Demo (Hermes / OpenAI-compatible + Native Interactive Cards).

Usage:
    export PANCAKE_SERVER="http://127.0.0.1:9000"
    export PANCAKE_BOT_TOKEN="pk_bot_..."
    # Optional: plug in any OpenAI-compatible LLM (OpenAI / DeepSeek / Ollama / vLLM):
    export OPENAI_API_KEY="sk-..."
    export OPENAI_BASE_URL="https://api.openai.com/v1"
    export OPENAI_MODEL="gpt-4o-mini"

    python examples/hermes_agent.py
"""

import asyncio
import os
import platform
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

import httpx
from pancake_agent import ActionContext, MessageContext, PancakeBot

SERVER = os.environ.get("PANCAKE_SERVER", "http://127.0.0.1:9000")
TOKEN = os.environ.get("PANCAKE_BOT_TOKEN", "")
OPENAI_KEY = os.environ.get("OPENAI_API_KEY", "")
OPENAI_BASE = os.environ.get("OPENAI_BASE_URL", "https://api.openai.com/v1").rstrip("/")
OPENAI_MODEL = os.environ.get("OPENAI_MODEL", "gpt-4o-mini")

if not TOKEN:
    print("请先设置环境变量 PANCAKE_BOT_TOKEN（在 PancakeIM 的 Agent Studio 中创建 Bot 获取）")
    sys.exit(1)

bot = PancakeBot(server=SERVER, token=TOKEN)


@bot.on_command("help")
async def cmd_help(ctx: MessageContext, _args: str) -> None:
    await ctx.reply(
        "### PancakeIM 本地 AI Agent 已就绪\n"
        "- 直接发消息：流式思考 + 工具调用 + Markdown 回复\n"
        "- `/status`：查看运行我这台本地机器的环境信息\n"
        "- `/approve`：演示 Apple 风格人机审批确认卡片\n"
    )


@bot.on_command("status")
async def cmd_status(ctx: MessageContext, _args: str) -> None:
    async with ctx.stream(model=OPENAI_MODEL if OPENAI_KEY else "local-hermes-demo") as s:
        cid = await s.tool_call("system_probe", {"host": platform.node()}, status="running")
        await asyncio.sleep(0.25)
        info = {
            "host": platform.node(),
            "os": f"{platform.system()} {platform.release()}",
            "python": platform.python_version(),
            "llm_mode": f"OpenAI-compatible ({OPENAI_MODEL})" if OPENAI_KEY else "Local Demo Mode",
        }
        await s.tool_call(
            "system_probe",
            {"host": platform.node()},
            call_id=cid,
            status="success",
            output_summary=f"{info['host']} ({info['os']})",
            output=info,
            duration_ms=250,
        )
        await s.delta(
            f"本地 Agent 运行正常：\n\n"
            f"- **主机**：`{info['host']}`\n"
            f"- **系统**：`{info['os']}`\n"
            f"- **推理后端**：`{info['llm_mode']}`\n"
        )


@bot.on_command("approve")
async def cmd_approve(ctx: MessageContext, args: str) -> None:
    target = args.strip() or "部署 PancakeIM v0.2 到生产环境"
    async with ctx.stream(model="local-hermes-demo") as s:
        await s.thinking("该操作涉及关键变更，先向用户发送交互式审批卡片确认。")
        await s.delta(f"收到高权限指令：**{target}**，请确认是否继续执行：")
        await s.card(
            title="操作审批确认",
            description=f"Agent 请求执行：{target}",
            actions=[
                {"id": "approve", "label": "批准执行", "style": "primary"},
                {"id": "reject", "label": "取消操作", "style": "destructive"},
            ],
        )


@bot.on_action
async def on_card_action(ctx: ActionContext) -> None:
    if ctx.action_id == "approve":
        async with ctx.stream(model="local-hermes-demo") as s:
            cid = await s.tool_call("execute_approved_task", {"card_id": ctx.card_id}, status="running")
            await asyncio.sleep(0.4)
            await s.tool_call(
                "execute_approved_task",
                {"card_id": ctx.card_id},
                call_id=cid,
                status="success",
                output_summary="任务已安全执行完成",
                duration_ms=400,
            )
            await s.delta(f"已收到 **{ctx.actor_name}** 的批准，任务已顺利执行完成。")
    else:
        await ctx.reply(f"收到 **{ctx.actor_name}** 的取消指令，已安全中止操作。")


@bot.on_message
async def on_message(ctx: MessageContext) -> None:
    if OPENAI_KEY:
        async with ctx.stream(model=OPENAI_MODEL, quote=ctx.conversation_type == "group") as s:
            async with httpx.AsyncClient(timeout=60) as client:
                async with client.stream(
                    "POST",
                    f"{OPENAI_BASE}/chat/completions",
                    headers={"Authorization": f"Bearer {OPENAI_KEY}"},
                    json={
                        "model": OPENAI_MODEL,
                        "stream": True,
                        "messages": [
                            {"role": "system", "content": "You are a helpful AI assistant connected to PancakeIM."},
                            {"role": "user", "content": ctx.text},
                        ],
                    },
                ) as resp:
                    async for line in resp.aiter_lines():
                        if s.aborted:
                            break
                        if not line.startswith("data: "):
                            continue
                        chunk = line[6:].strip()
                        if chunk == "[DONE]":
                            break
                        try:
                            obj = httpx._models.jsonlib.loads(chunk)
                            delta = obj["choices"][0]["delta"]
                            if delta.get("reasoning_content"):
                                await s.thinking(delta["reasoning_content"])
                            if delta.get("content"):
                                await s.delta(delta["content"])
                        except Exception:
                            continue
        return

    # Local zero-API-key interactive showcase
    t0 = time.perf_counter()
    async with ctx.stream(model="local-hermes-demo", quote=ctx.conversation_type == "group") as s:
        await s.thinking(f"正在分析来自 @{ctx.sender_username} 的输入：{ctx.text}\n准备调用本地工具检索上下文...")
        await asyncio.sleep(0.25)
        cid = await s.tool_call("local_context_lookup", {"query": ctx.text[:60]}, status="running")
        await asyncio.sleep(0.3)
        await s.tool_call(
            "local_context_lookup",
            {"query": ctx.text[:60]},
            call_id=cid,
            status="success",
            output_summary="命中本地工作区上下文（0.3s）",
            duration_ms=int((time.perf_counter() - t0) * 1000),
        )
        reply = (
            f"你好 **{ctx.sender_name}**！我是运行在你本地的 **PancakeIM Agent**（通过 Socket Mode 零穿透连接）。\n\n"
            f"你刚才发送了：\n> {ctx.text}\n\n"
            f"你可以随时：\n"
            f"1. 输入 `/status` 探测本地运行节点\n"
            f"2. 输入 `/approve` 体验人机审批交互卡片\n"
            f"3. 设置 `OPENAI_API_KEY` 即刻接入任意大模型流式推理。"
        )
        for i in range(0, len(reply), 8):
            if s.aborted:
                break
            await s.delta(reply[i : i + 8])
            await asyncio.sleep(0.02)


if __name__ == "__main__":
    print(f"Starting PancakeIM Local Agent -> {SERVER}")
    bot.run()
