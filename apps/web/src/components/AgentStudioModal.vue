<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import { api } from '@/services/api'
import { copyToClipboard } from '@/utils/markdown'
import Avatar from './Avatar.vue'
import {
  BookOpen,
  Bot,
  Check,
  Copy,
  ExternalLink,
  KeyRound,
  MessageSquare,
  Plus,
  RefreshCw,
  Sparkles,
  Terminal,
  Trash2,
  X,
} from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'chat-opened'): void
}>()
const store = useImStore()

const tab = ref<'list' | 'create' | 'sdk'>('list')
const username = ref('')
const displayName = ref('')
const description = ref('')
const isPublic = ref(false)
const creating = ref(false)
const error = ref('')
const revealedToken = ref<string | null>(null)
const revealedBotName = ref('')
const copiedKey = ref<string | null>(null)
const sdkLang = ref<'python' | 'ts' | 'telegram'>('python')

const originWs = computed(() => {
  const proto = location.protocol === 'https:' ? 'wss:' : 'ws:'
  return `${proto}//${location.host}`
})
const originHttp = computed(() => location.origin)
const agentGuideUrl = computed(() => `${originHttp.value}/agent-guide.md`)

const sampleToken = computed(() => revealedToken.value || 'pk_bot_你的BotToken')

const agentOnboardingPrompt = computed(() => {
  const tok = revealedToken.value || 'pk_bot_创建后生成的Token'
  return `请访问并阅读 PancakeIM 官方 AI Agent 自助接入文档：${agentGuideUrl.value}
按照文档中的协议说明或单文件 SDK 下载地址，使用以下参数将你自己接入到我的 PancakeIM（优先使用 WebSocket Socket Mode 零公网 IP 长连接）：
- Server URL: ${originHttp.value}
- Socket Mode WS: ${originWs.value}/bot/ws
- Bot Token: ${tok}`
})

const sdkSnippet = computed(() => {
  if (sdkLang.value === 'python') {
    return `# 1. 安装轻量依赖并从本服务直接拉取单文件 SDK
pip install websockets httpx
curl -fsSL "${originHttp.value}/sdk/python/pancake_agent.py" -o pancake_agent.py

# 2. 运行你的本地 AI Agent（Socket Mode，无需公网 IP！）
from pancake_agent import PancakeBot

bot = PancakeBot(
    server="${originHttp.value}",
    token="${sampleToken.value}",
)

@bot.on_message
async def handle(ctx):
    async with ctx.stream(model="local-agent") as s:
        await s.thinking("正在分析用户请求并检索本地上下文...")
        await s.tool_call("local_shell", {"cmd": "uptime"}, status="running")
        await s.tool_call("local_shell", {"cmd": "uptime"}, status="success", output_summary="运行正常", duration_ms=42)
        await s.delta(f"你好 **{ctx.sender_name}**！我收到你的消息：{ctx.text}")

bot.run()`
  }
  if (sdkLang.value === 'ts') {
    return `# 1. 直接下载零依赖单文件 TypeScript SDK（Node 22+ / Bun / Deno 原生支持）
curl -fsSL "${originHttp.value}/sdk/ts/pancake_agent.ts" -o pancake_agent.ts

// 2. 创建 agent.ts 并运行
import { PancakeBot } from './pancake_agent.ts'

const bot = new PancakeBot({
  server: '${originHttp.value}',
  token: '${sampleToken.value}',
})

bot.onMessage(async (ctx) => {
  const s = await ctx.startStream({ model: 'local-ts-agent' })
  s.thinking('分析请求中...')
  s.delta(\`收到消息：\${ctx.text}\`)
  s.done()
})

bot.connect()`
  }
  return `# 类 Telegram Bot HTTP API（适配 Hermes / LangGraph / 长轮询脚本）
# 完整协议规范见：${agentGuideUrl.value}

# 1. 验证 Bot 身份
curl "${originHttp.value}/bot/${sampleToken.value}/getMe"

# 2. 长轮询拉取新消息 (timeout=25s)
curl "${originHttp.value}/bot/${sampleToken.value}/getUpdates?timeout=25"

# 3. 发送回复消息
curl -X POST "${originHttp.value}/bot/${sampleToken.value}/sendMessage" \\
  -H "Content-Type: application/json" \\
  -d '{"conversation_id": 1, "text": "Hello from Local AI Agent!"}'`
})

async function createBot() {
  error.value = ''
  creating.value = true
  try {
    const res = await api.createBot({
      username: username.value.trim(),
      display_name: displayName.value.trim() || username.value.trim(),
      bot_description: description.value.trim() || undefined,
      bot_is_public: isPublic.value,
    })
    revealedToken.value = res.bot_token
    revealedBotName.value = res.bot.display_name
    store.upsertConversation(res.conversation)
    await store.refreshBots()
    username.value = ''
    displayName.value = ''
    description.value = ''
    tab.value = 'list'
    store.showToast(`AI Agent「${res.bot.display_name}」创建成功，可一键复制接入指令发给 Agent`)
  } catch (e: any) {
    error.value = e?.message || '创建失败'
  } finally {
    creating.value = false
  }
}

async function rotateToken(botId: number, name: string) {
  if (!window.confirm(`确定重置「${name}」的 Token 吗？旧连接会立即断开。`)) return
  const res = await api.rotateBotToken(botId)
  revealedToken.value = res.bot_token
  revealedBotName.value = res.bot.display_name
  await store.refreshBots()
  store.showToast('Bot Token 已重置')
}

async function deleteBot(botId: number, name: string) {
  if (!window.confirm(`确定删除 AI Agent「${name}」吗？`)) return
  await api.deleteBot(botId)
  await Promise.all([store.refreshBots(), store.refreshConversations()])
  store.showToast('已删除 AI Agent')
}

async function chatWithBot(botId: number) {
  await store.startDirectChat(botId)
  emit('chat-opened')
  emit('close')
}

async function copy(val: string, key: string) {
  const ok = await copyToClipboard(val)
  if (ok) {
    copiedKey.value = key
    window.setTimeout(() => (copiedKey.value = null), 1800)
  } else {
    store.showToast('复制失败，请手动选中复制')
  }
}

onMounted(() => {
  store.refreshBots()
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/35 p-0 backdrop-blur-sm sm:items-center sm:p-4"
    @click.self="emit('close')"
  >
    <div
      class="apple-sheet apple-sheet-mobile sheet-card pb-safe flex max-h-[90dvh] w-full max-w-[680px] flex-col overflow-hidden sm:max-h-[86vh]"
    >
      <!-- iOS Sheet Grab Handle -->
      <div class="flex justify-center pt-2 sm:hidden">
        <div class="h-1 w-10 rounded-full" style="background: var(--separator-strong);" />
      </div>

      <!-- Header -->
      <div
        class="flex items-center justify-between px-4 py-3.5 sm:px-6 sm:py-4"
        style="border-bottom: 0.5px solid var(--separator);"
      >
        <div class="flex items-center gap-2.5">
          <div
            class="flex h-9 w-9 items-center justify-center rounded-[11px] text-white"
            style="background: linear-gradient(145deg, #5856D6, #AF52DE);"
          >
            <Bot class="h-5 w-5" :stroke-width="1.9" />
          </div>
          <div>
            <h2 class="text-[16px] font-semibold">Agent Studio · 本地 AI Agent 接入中心</h2>
            <p class="text-[12px] text-[var(--label-secondary)]">
              类 Telegram Bot / Hermes Socket Mode，支持本地零穿透实时流式接入
            </p>
          </div>
        </div>
        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full hover:bg-[var(--surface-hover)]"
          @click="emit('close')"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <!-- Segmented Tabs -->
      <div class="px-6 pt-3">
        <div
          class="grid grid-cols-3 rounded-[10px] p-1 text-[13px] font-medium"
          style="background: var(--surface-subtle);"
        >
          <button
            v-for="t in [
              { id: 'list', label: `我的 Agents (${store.myBots.length})` },
              { id: 'create', label: '+ 新建 AI Agent' },
              { id: 'sdk', label: 'SDK 快速接入' },
            ]"
            :key="t.id"
            type="button"
            class="apple-press rounded-[8px] py-1.5"
            :style="tab === t.id
              ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 3px rgba(0,0,0,0.08)' }
              : { color: 'var(--label-secondary)' }"
            @click="tab = t.id as any"
          >
            {{ t.label }}
          </button>
        </div>
      </div>

      <!-- One-time Revealed Token + One-Click AI Onboarding Prompt Banner -->
      <div
        v-if="revealedToken"
        class="mx-6 mt-3 space-y-2.5 rounded-[14px] p-3.5"
        style="background: rgba(52,199,89,0.1); border: 0.5px solid rgba(52,199,89,0.35);"
      >
        <div class="flex flex-wrap items-center justify-between gap-2">
          <div class="flex items-center gap-1.5 text-[12.5px] font-semibold text-[var(--accent-green)]">
            <KeyRound class="h-4 w-4" />
            <span>{{ revealedBotName }} 的一次性 Bot Token（请妥善保存）</span>
          </div>
          <a
            :href="agentGuideUrl"
            target="_blank"
            rel="noopener noreferrer"
            class="inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--accent-indigo)] hover:underline"
          >
            <BookOpen class="h-3.5 w-3.5" />
            <span>查看 Agent 接入文档</span>
            <ExternalLink class="h-3 w-3" />
          </a>
        </div>

        <div class="flex items-center gap-2">
          <code
            class="font-mono-apple flex-1 truncate rounded-lg bg-black/5 px-2.5 py-1.5 text-[12.5px] dark:bg-white/10"
          >
            {{ revealedToken }}
          </code>
          <button
            type="button"
            class="apple-press flex shrink-0 items-center gap-1 rounded-lg px-3 py-1.5 text-[12px] font-medium text-white"
            style="background: var(--accent-green);"
            @click="copy(revealedToken!, 'tok')"
          >
            <Check v-if="copiedKey === 'tok'" class="h-3.5 w-3.5" />
            <Copy v-else class="h-3.5 w-3.5" />
            {{ copiedKey === 'tok' ? '已复制' : '复制 Token' }}
          </button>
        </div>

        <button
          type="button"
          class="apple-press flex w-full items-center justify-center gap-1.5 rounded-[10px] py-2 text-[12.5px] font-semibold text-white"
          style="background: linear-gradient(135deg, #5856D6, #007AFF);"
          @click="copy(agentOnboardingPrompt, 'prompt')"
        >
          <Check v-if="copiedKey === 'prompt'" class="h-3.5 w-3.5" />
          <Sparkles v-else class="h-3.5 w-3.5" />
          {{ copiedKey === 'prompt' ? '已复制！直接粘贴发给你的 AI Agent 即可自动接入' : '一键复制「发给 AI Agent 的自助接入指令（含文档链接 + Token）」' }}
        </button>
      </div>

      <!-- Body -->
      <div class="flex-1 overflow-y-auto px-6 py-4">
        <!-- Tab 1: List -->
        <div v-if="tab === 'list'" class="space-y-3">
          <div
            v-if="store.myBots.length === 0"
            class="rounded-[14px] px-4 py-10 text-center"
            style="background: var(--surface-subtle);"
          >
            <Bot class="mx-auto h-9 w-9 text-[var(--accent-indigo)] opacity-70" />
            <p class="mt-2 text-[14px] font-medium">还没有创建本地 AI Agent</p>
            <p class="mt-1 text-[12px] text-[var(--label-secondary)]">
              创建 Bot 获取 Token，将接入文档链接发给你的 AI Agent 即可让它自行完成配置与连接
            </p>
            <div class="mt-4 flex flex-wrap items-center justify-center gap-2.5">
              <button
                type="button"
                class="apple-press inline-flex items-center gap-1.5 rounded-full px-4 py-2 text-[13px] font-medium text-white"
                style="background: var(--accent-indigo);"
                @click="tab = 'create'"
              >
                <Plus class="h-4 w-4" />
                创建第一个 AI Agent
              </button>
              <a
                :href="agentGuideUrl"
                target="_blank"
                rel="noopener noreferrer"
                class="apple-press inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-[12.5px] font-medium"
                style="background: var(--surface-elevated); border: 0.5px solid var(--separator-strong);"
              >
                <BookOpen class="h-3.5 w-3.5 text-[var(--accent-indigo)]" />
                Agent 接入文档
                <ExternalLink class="h-3 w-3 opacity-60" />
              </a>
            </div>
          </div>

          <div
            v-for="b in store.myBots"
            :key="b.id"
            class="flex flex-wrap items-center justify-between gap-3 rounded-[14px] p-3.5 sm:flex-nowrap"
            style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
          >
            <div class="flex min-w-0 items-center gap-3">
              <Avatar
                :name="b.display_name"
                :color="b.avatar_color"
                is-bot
                :online="store.isOnline(b.id)"
                size="md"
              />
              <div class="min-w-0">
                <div class="flex items-center gap-2">
                  <span class="truncate text-[14px] font-semibold">{{ b.display_name }}</span>
                  <span
                    class="rounded-full px-2 py-0.5 text-[10.5px] font-medium"
                    :style="store.isOnline(b.id)
                      ? { background: 'rgba(52,199,89,0.14)', color: 'var(--accent-green)' }
                      : { background: 'var(--surface-hover)', color: 'var(--label-tertiary)' }"
                  >
                    {{ store.isOnline(b.id) ? 'Socket 在线' : '未连接' }}
                  </span>
                </div>
                <div class="mt-0.5 text-[12px] text-[var(--label-secondary)]">
                  @{{ b.username }} · Token: <span class="font-mono-apple">{{ b.bot_token_prefix }}</span>
                </div>
              </div>
            </div>

            <div class="flex shrink-0 items-center gap-1.5">
              <button
                type="button"
                class="apple-press flex items-center gap-1 rounded-full px-3 py-1.5 text-[12px] font-medium text-white"
                style="background: var(--accent-blue);"
                @click="chatWithBot(b.id)"
              >
                <MessageSquare class="h-3.5 w-3.5" />
                对话
              </button>
              <button
                type="button"
                class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)]"
                title="重置 Bot Token"
                @click="rotateToken(b.id, b.display_name)"
              >
                <RefreshCw class="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--accent-red)]"
                title="删除 Bot"
                @click="deleteBot(b.id, b.display_name)"
              >
                <Trash2 class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>

          <div v-if="store.publicBots.length > 0" class="pt-3">
            <div class="mb-2 text-[12px] font-semibold text-[var(--label-secondary)]">
              公开可发现的 AI Agents
            </div>
            <div class="grid gap-2 sm:grid-cols-2">
              <button
                v-for="b in store.publicBots"
                :key="b.id"
                type="button"
                class="apple-press flex items-center gap-2.5 rounded-[12px] p-2.5 text-left"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
                @click="chatWithBot(b.id)"
              >
                <Avatar
                  :name="b.display_name"
                  :color="b.avatar_color"
                  is-bot
                  :online="store.isOnline(b.id)"
                  size="sm"
                />
                <div class="min-w-0">
                  <div class="truncate text-[13px] font-semibold">{{ b.display_name }}</div>
                  <div class="truncate text-[11px] text-[var(--label-secondary)]">@{{ b.username }}</div>
                </div>
              </button>
            </div>
          </div>
        </div>

        <!-- Tab 2: Create -->
        <form v-else-if="tab === 'create'" class="space-y-4" @submit.prevent="createBot">
          <!-- AI Agent Autonomous Onboarding Guide Link Card -->
          <div
            class="rounded-[14px] p-3.5"
            style="background: rgba(88,86,214,0.08); border: 0.5px solid rgba(88,86,214,0.28);"
          >
            <div class="flex flex-wrap items-center justify-between gap-2">
              <div class="flex items-center gap-1.5 text-[13px] font-semibold text-[var(--accent-indigo)]">
                <BookOpen class="h-4 w-4" :stroke-width="2" />
                <span>AI Agent 自助接入文档（让 Agent 自己看文档完成连接）</span>
              </div>
              <div class="flex items-center gap-1.5">
                <button
                  type="button"
                  class="apple-press inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11.5px] font-medium text-white"
                  style="background: var(--accent-indigo);"
                  @click="copy(agentGuideUrl, 'guide-url')"
                >
                  <Check v-if="copiedKey === 'guide-url'" class="h-3 w-3" />
                  <Copy v-else class="h-3 w-3" />
                  {{ copiedKey === 'guide-url' ? '已复制链接' : '复制文档链接' }}
                </button>
                <a
                  :href="agentGuideUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="apple-press inline-flex items-center gap-1 rounded-full px-2.5 py-1 text-[11.5px] font-medium"
                  style="background: var(--surface-elevated); border: 0.5px solid var(--separator-strong);"
                >
                  <span>打开文档</span>
                  <ExternalLink class="h-3 w-3 opacity-70" />
                </a>
              </div>
            </div>

            <div class="mt-2 flex items-center gap-2">
              <a
                :href="agentGuideUrl"
                target="_blank"
                rel="noopener noreferrer"
                class="font-mono-apple block w-full truncate rounded-[9px] px-2.5 py-1.5 text-[12px] text-[var(--accent-indigo)] underline decoration-[var(--accent-indigo)]/40 hover:decoration-[var(--accent-indigo)]"
                style="background: var(--surface-canvas);"
              >
                {{ agentGuideUrl }}
              </a>
            </div>

            <p class="mt-2 text-[11.5px] leading-relaxed text-[var(--label-secondary)]">
              创建下方 Agent 获得 Token 后，将此链接与 Token 一并发给你的 AI Agent（如 Claude Code、Cursor、Antigravity、Hermes、OpenClaw 等），Agent 访问该纯 Markdown 文档即可读取完整通信协议、拉取单文件 SDK 并自动连接上线。
            </p>
          </div>

          <div class="grid gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">
                Bot 用户名 (用于 @提及)
              </label>
              <input
                v-model="username"
                required
                pattern="[a-zA-Z0-9_]{3,32}"
                placeholder="hermes_agent"
                class="w-full rounded-[11px] px-3 py-2 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-indigo)]/40 sm:text-[14px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              />
            </div>
            <div>
              <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">展示名称</label>
              <input
                v-model="displayName"
                required
                placeholder="Hermes Assistant"
                class="w-full rounded-[11px] px-3 py-2 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-indigo)]/40 sm:text-[14px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              />
            </div>
          </div>

          <div>
            <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">简介说明</label>
            <textarea
              v-model="description"
              rows="2"
              placeholder="例如：运行在我本地工作站的开发运维 Agent，支持代码审查、服务器巡检与审批执行。"
              class="w-full rounded-[11px] px-3 py-2 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-indigo)]/40 sm:text-[13.5px]"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
            />
          </div>

          <label class="flex cursor-pointer items-center gap-2.5 text-[13px]">
            <input v-model="isPublic" type="checkbox" class="h-4 w-4 accent-[var(--accent-indigo)]" />
            <span>公开允许其他注册用户搜索并添加该 Agent</span>
          </label>

          <p
            v-if="error"
            class="rounded-lg px-3 py-2 text-[12.5px]"
            style="background: rgba(255,59,48,0.1); color: var(--accent-red);"
          >
            {{ error }}
          </p>

          <button
            type="submit"
            :disabled="creating"
            class="apple-press flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[14px] font-medium text-white disabled:opacity-50"
            style="background: linear-gradient(135deg, #5856D6, #007AFF);"
          >
            <Bot class="h-4 w-4" />
            {{ creating ? '创建中…' : '创建 AI Agent 并签发 Token' }}
          </button>
        </form>

        <!-- Tab 3: SDK Quickstart -->
        <div v-else class="space-y-3">
          <!-- Guide Link Bar -->
          <div
            class="flex flex-wrap items-center justify-between gap-2 rounded-[12px] px-3.5 py-2.5 text-[12px]"
            style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
          >
            <span class="flex min-w-0 items-center gap-1.5 text-[var(--label-secondary)]">
              <BookOpen class="h-3.5 w-3.5 shrink-0 text-[var(--accent-indigo)]" />
              <span class="truncate">供 AI 直接读取的完整协议文档：</span>
              <a
                :href="agentGuideUrl"
                target="_blank"
                rel="noopener noreferrer"
                class="font-mono-apple truncate font-medium text-[var(--accent-indigo)] underline"
              >
                {{ agentGuideUrl }}
              </a>
            </span>
            <button
              type="button"
              class="apple-press shrink-0 rounded-full px-2.5 py-1 text-[11.5px] font-medium text-[var(--accent-indigo)] hover:bg-[var(--surface-hover)]"
              @click="copy(agentGuideUrl, 'guide-sdk')"
            >
              {{ copiedKey === 'guide-sdk' ? '已复制' : '复制链接' }}
            </button>
          </div>

          <div class="flex flex-wrap items-center justify-between gap-2">
            <div class="flex flex-wrap gap-1.5">
              <button
                v-for="l in [
                  { id: 'python', label: 'Python SDK (Socket)' },
                  { id: 'ts', label: 'TypeScript SDK' },
                  { id: 'telegram', label: 'Telegram 风格 API' },
                ]"
                :key="l.id"
                type="button"
                class="apple-press rounded-full px-3 py-1 text-[12px] font-medium"
                :style="sdkLang === l.id
                  ? { background: 'var(--accent-indigo)', color: '#fff' }
                  : { background: 'var(--surface-subtle)', color: 'var(--label-secondary)' }"
                @click="sdkLang = l.id as any"
              >
                {{ l.label }}
              </button>
            </div>

            <button
              type="button"
              class="apple-press flex items-center gap-1 rounded-full px-3 py-1 text-[12px] font-medium"
              style="background: var(--surface-subtle);"
              @click="copy(sdkSnippet, 'sdk')"
            >
              <Check v-if="copiedKey === 'sdk'" class="h-3.5 w-3.5 text-[var(--accent-green)]" />
              <Copy v-else class="h-3.5 w-3.5" />
              {{ copiedKey === 'sdk' ? '已复制' : '复制代码' }}
            </button>
          </div>

          <div class="overflow-hidden rounded-[13px] bg-[#161618] text-[#f2f2f7]">
            <div class="flex items-center gap-2 border-b border-white/10 px-3.5 py-2 text-[11.5px] text-white/60">
              <Terminal class="h-3.5 w-3.5" />
              <span>
                {{
                  sdkLang === 'python'
                    ? 'Python Socket Mode Quickstart'
                    : sdkLang === 'ts'
                    ? 'TypeScript / Node 22+ Socket Mode Quickstart'
                    : 'Bot HTTP API (getUpdates / sendMessage)'
                }}
              </span>
            </div>
            <pre class="font-mono-apple max-h-[300px] overflow-auto p-4 text-[12px] leading-relaxed">{{ sdkSnippet }}</pre>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
