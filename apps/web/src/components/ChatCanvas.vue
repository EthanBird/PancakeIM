<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import { useImStore } from '@/stores/imStore'
import Avatar from './Avatar.vue'
import MessageBubble from './MessageBubble.vue'
import { formatBytes } from '@/utils/markdown'
import type { AttachmentRef, LocalMessage, ReplyRef, UserProfile } from '@/types/im'
import {
  ArrowUp,
  Bot,
  ChevronLeft,
  FileUp,
  Info,
  Loader2,
  Paperclip,
  Pin,
  Sparkles,
  Square,
  Users,
  X,
} from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'mobile-back'): void
  (e: 'toggle-inspector'): void
  (e: 'open-new-chat'): void
  (e: 'open-agent-studio'): void
}>()

defineProps<{
  inspectorOpen: boolean
  showMobileBack?: boolean
}>()

const store = useImStore()
const scrollRef = ref<HTMLElement | null>(null)
const inputRef = ref<HTMLTextAreaElement | null>(null)
const fileInputRef = ref<HTMLInputElement | null>(null)

const draft = ref('')
const replyTo = ref<ReplyRef | null>(null)
const pendingAttachments = ref<AttachmentRef[]>([])
const uploading = ref(false)
const dragging = ref(false)
const selectedMentionIds = ref<number[]>([])
let typingThrottle = 0

const conv = computed(() => store.activeConversation)
const messages = computed(() => store.activeMessages)
const streamingMsg = computed(() => store.activeStreamingMsg)

const totalOtherUnread = computed(() => {
  let sum = 0
  for (const [cid, count] of Object.entries(store.unreadByConv)) {
    if (Number(cid) !== store.activeConversationId) sum += count || 0
  }
  return sum
})

const typingState = computed(() =>
  conv.value ? store.typingByConv[conv.value.id] || null : null
)

const botMembers = computed<UserProfile[]>(() =>
  (conv.value?.members || []).filter((m) => m.user_type === 'bot')
)

const mentionCandidates = computed(() => {
  const m = draft.value.match(/@([a-zA-Z0-9_]*)$/)
  if (!m || !conv.value) return []
  const q = m[1].toLowerCase()
  return conv.value.members.filter(
    (u) =>
      u.id !== store.user?.id &&
      (u.username.toLowerCase().includes(q) || u.display_name.toLowerCase().includes(q))
  )
})

const slashCandidates = computed(() => {
  if (!draft.value.startsWith('/') || draft.value.includes(' ')) return []
  const q = draft.value.slice(1).toLowerCase()
  const cmds: Array<{ command: string; description: string; botName: string }> = []
  for (const b of botMembers.value) {
    for (const c of b.bot_commands || []) {
      if (c.command.toLowerCase().includes(q) || c.description.toLowerCase().includes(q)) {
        cmds.push({ command: c.command, description: c.description, botName: b.display_name })
      }
    }
  }
  return cmds
})

const peerOnline = computed(() => {
  if (!conv.value) return false
  if (conv.value.type === 'direct' && conv.value.peer) {
    return store.isOnline(conv.value.peer.id)
  }
  return conv.value.members.some((m) => m.id !== store.user?.id && store.isOnline(m.id))
})

const subtitleText = computed(() => {
  if (!conv.value) return ''
  if (typingState.value) {
    return typingState.value.action === 'thinking'
      ? `${typingState.value.name} 正在深度思考…`
      : `${typingState.value.name} 正在输入…`
  }
  if (conv.value.type === 'direct' && conv.value.peer) {
    if (conv.value.peer.user_type === 'bot') {
      return peerOnline.value
        ? '本地 AI Agent · Socket Mode 在线'
        : '本地 AI Agent · 等待 SDK 连接'
    }
    return peerOnline.value ? '在线' : `@${conv.value.peer.username}`
  }
  const bots = botMembers.value.length
  return `${conv.value.members.length} 位成员${bots > 0 ? ` · 含 ${bots} 个 AI Agent` : ''}`
})

function shouldShowDateSeparator(idx: number): boolean {
  if (idx === 0) return true
  const prev = messages.value[idx - 1]
  const cur = messages.value[idx]
  return cur.server_ts - prev.server_ts > 15 * 60 * 1000
}

function formatDividerTime(ts: number): string {
  const d = new Date(ts)
  const now = new Date()
  const sameDay = d.toDateString() === now.toDateString()
  const time = `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`
  if (sameDay) return `今天 ${time}`
  return `${d.getMonth() + 1}月${d.getDate()}日 ${time}`
}

function isGroupedPrev(idx: number): boolean {
  if (idx === 0) return false
  const prev = messages.value[idx - 1]
  const cur = messages.value[idx]
  return (
    prev.status !== 'recalled' &&
    cur.status !== 'recalled' &&
    prev.sender.id === cur.sender.id &&
    cur.server_ts - prev.server_ts < 2 * 60 * 1000
  )
}

function isGroupedNext(idx: number): boolean {
  if (idx >= messages.value.length - 1) return false
  const cur = messages.value[idx]
  const next = messages.value[idx + 1]
  return (
    cur.status !== 'recalled' &&
    next.status !== 'recalled' &&
    cur.sender.id === next.sender.id &&
    next.server_ts - cur.server_ts < 2 * 60 * 1000
  )
}

function scrollToBottom(smooth = false) {
  nextTick(() => {
    const el = scrollRef.value
    if (!el) return
    el.scrollTo({
      top: el.scrollHeight,
      behavior: smooth ? 'smooth' : 'auto',
    })
  })
}

watch(
  () => store.activeConversationId,
  () => {
    replyTo.value = null
    pendingAttachments.value = []
    scrollToBottom(false)
  }
)

watch(
  () => [messages.value.length, streamingMsg.value?.text.length, streamingMsg.value?.blocks.length],
  () => {
    const el = scrollRef.value
    if (!el) return
    const distFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight
    if (distFromBottom < 220) {
      scrollToBottom(false)
    }
  }
)

function handleInput() {
  if (inputRef.value) {
    inputRef.value.style.height = 'auto'
    inputRef.value.style.height = Math.min(160, inputRef.value.scrollHeight) + 'px'
  }
  const now = Date.now()
  if (conv.value && now - typingThrottle > 2500) {
    typingThrottle = now
    store.sendTyping(conv.value.id, true)
  }
}

function insertMention(u: UserProfile) {
  draft.value = draft.value.replace(/@[a-zA-Z0-9_]*$/, `@${u.username} `)
  if (!selectedMentionIds.value.includes(u.id)) {
    selectedMentionIds.value.push(u.id)
  }
  inputRef.value?.focus()
}

function insertSlash(cmd: string) {
  draft.value = `/${cmd} `
  inputRef.value?.focus()
}

function setReply(msg: LocalMessage) {
  replyTo.value = {
    msg_id: msg.msg_id,
    seq_id: msg.seq_id,
    sender_name: msg.sender.display_name,
    preview: (msg.text || '[文件/卡片消息]').slice(0, 80),
  }
  inputRef.value?.focus()
}

async function handleFiles(files: FileList | File[]) {
  if (!conv.value) return
  uploading.value = true
  try {
    for (const file of Array.from(files)) {
      if (file.size > 20 * 1024 * 1024) {
        store.showToast(`${file.name} 超过 20MB 临时中继限制`)
        continue
      }
      const att = await store.uploadAndCacheFile(conv.value.id, file)
      pendingAttachments.value.push(att)
    }
  } catch (e: any) {
    store.showToast(e?.message || '上传失败')
  } finally {
    uploading.value = false
  }
}

function onFileChange(e: Event) {
  const input = e.target as HTMLInputElement
  if (input.files?.length) {
    handleFiles(input.files)
    input.value = ''
  }
}

function onDrop(e: DragEvent) {
  dragging.value = false
  if (e.dataTransfer?.files?.length) {
    handleFiles(e.dataTransfer.files)
  }
}

async function handleSend() {
  if (!conv.value) return
  const targetConvId = conv.value.id
  const text = draft.value
  const atts = pendingAttachments.value.map((a) => ({ ...a }))
  if (!text.trim() && atts.length === 0) return

  // Extract explicit @mentions from text
  const mentions = new Set<number>(selectedMentionIds.value)
  for (const m of conv.value.members) {
    if (text.includes(`@${m.username}`)) mentions.add(m.id)
  }

  draft.value = ''
  pendingAttachments.value = []
  selectedMentionIds.value = []
  const rep = replyTo.value ? { ...replyTo.value } : null
  replyTo.value = null
  if (inputRef.value) inputRef.value.style.height = 'auto'

  try {
    await store.sendMessage(targetConvId, text, {
      mentions: Array.from(mentions),
      replyTo: rep,
      attachments: atts,
    })
    scrollToBottom(true)
  } catch (e: any) {
    store.showToast(e?.message || '发送异常，请重试')
  }
}

function onKeydown(e: KeyboardEvent) {
  if (e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
    e.preventDefault()
    handleSend()
  }
}
</script>

<template>
  <main
    class="relative flex h-full min-w-0 flex-1 flex-col"
    style="background: var(--surface-canvas);"
    @dragover.prevent="dragging = true"
    @dragleave.self="dragging = false"
    @drop.prevent="onDrop"
  >
    <!-- Empty State -->
    <div v-if="!conv" class="flex flex-1 flex-col items-center justify-center px-8 text-center">
      <div
        class="mb-5 flex h-16 w-16 items-center justify-center rounded-[20px] text-white shadow-md"
        style="background: linear-gradient(145deg, #007AFF, #5856D6);"
      >
        <Sparkles class="h-8 w-8" :stroke-width="1.7" />
      </div>
      <h2 class="text-[20px] font-semibold tracking-tight">欢迎使用 PancakeIM</h2>
      <p class="mt-2 max-w-md text-[13.5px] leading-relaxed text-[var(--label-secondary)]">
        基于 Laravel Rust 打造的高并发极简中继 IM。聊天记录与接收文件默认保存在你的浏览器本地，随时一键导出与导入。
      </p>
      <div class="mt-6 flex flex-wrap justify-center gap-3">
        <button
          type="button"
          class="apple-press flex items-center gap-2 rounded-full px-5 py-2.5 text-[13.5px] font-medium text-white"
          style="background: var(--accent-blue);"
          @click="emit('open-new-chat')"
        >
          <Users class="h-4 w-4" :stroke-width="2" />
          发起新聊天
        </button>
        <button
          type="button"
          class="apple-press flex items-center gap-2 rounded-full px-5 py-2.5 text-[13.5px] font-medium"
          style="background: var(--surface-subtle); border: 0.5px solid var(--separator-strong);"
          @click="emit('open-agent-studio')"
        >
          <Bot class="h-4 w-4 text-[var(--accent-indigo)]" :stroke-width="2" />
          接入本地 AI Agent
        </button>
      </div>
    </div>

    <template v-else>
      <!-- Floating Translucent Header -->
      <header
        class="apple-floating pt-safe z-10 flex min-h-[58px] shrink-0 items-center justify-between px-3 sm:px-5"
        style="border-bottom: 0.5px solid var(--separator);"
      >
        <div class="flex min-w-0 items-center gap-2 sm:gap-3">
          <!-- Native iOS Back Button on Mobile -->
          <button
            v-if="showMobileBack"
            type="button"
            class="apple-press -ml-1 flex items-center gap-0.5 rounded-full py-1.5 pl-1 pr-2 text-[15px] font-medium"
            style="color: var(--accent-blue);"
            @click="emit('mobile-back')"
          >
            <ChevronLeft class="h-5 w-5" :stroke-width="2.4" />
            <span v-if="totalOtherUnread > 0" class="tabular-nums rounded-full px-1.5 py-0.5 text-[11px] font-semibold text-white" style="background: var(--accent-blue);">
              {{ totalOtherUnread > 99 ? '99+' : totalOtherUnread }}
            </span>
          </button>

          <Avatar
            :name="conv.title"
            :color="conv.avatar_color"
            :is-bot="conv.type === 'direct' && conv.peer?.user_type === 'bot'"
            :online="peerOnline"
            size="sm"
          />
          <div class="min-w-0">
            <div class="flex items-center gap-1.5">
              <h2 class="truncate text-[15px] font-semibold tracking-[-0.01em]">{{ conv.title }}</h2>
              <span
                v-if="conv.has_bot"
                class="rounded-md px-1.5 py-0.5 text-[10px] font-medium"
                style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);"
              >
                AI Agent
              </span>
            </div>
            <p
              class="truncate text-[12px]"
              :style="typingState ? { color: 'var(--accent-blue)' } : { color: 'var(--label-secondary)' }"
            >
              {{ subtitleText }}
            </p>
          </div>
        </div>

        <div class="flex items-center gap-1">
          <button
            type="button"
            class="apple-press flex h-8 w-8 items-center justify-center rounded-full transition-colors hover:bg-[var(--surface-hover)]"
            :style="conv.pinned ? { color: 'var(--accent-blue)' } : { color: 'var(--label-secondary)' }"
            :title="conv.pinned ? '取消置顶' : '置顶会话'"
            @click="store.togglePin(conv.id)"
          >
            <Pin class="h-4 w-4" :stroke-width="1.9" />
          </button>

          <button
            type="button"
            class="apple-press flex h-8 w-8 items-center justify-center rounded-full transition-colors hover:bg-[var(--surface-hover)]"
            :style="inspectorOpen ? { color: 'var(--accent-blue)', background: 'var(--surface-active)' } : { color: 'var(--label-secondary)' }"
            title="会话详情、Agent 接入与本地备份"
            @click="emit('toggle-inspector')"
          >
            <Info class="h-[18px] w-[18px]" :stroke-width="1.9" />
          </button>
        </div>
      </header>

      <!-- Scrollable Message Canvas -->
      <div ref="scrollRef" class="flex-1 overflow-y-auto py-4">
        <div
          v-if="messages.length === 0"
          class="flex h-full flex-col items-center justify-center px-6 text-center"
        >
          <Avatar
            :name="conv.title"
            :color="conv.avatar_color"
            :is-bot="conv.type === 'direct' && conv.peer?.user_type === 'bot'"
            :online="peerOnline"
            size="xl"
          />
          <h3 class="mt-3 text-[16px] font-semibold">{{ conv.title }}</h3>
          <p class="mt-1 max-w-sm text-[12.5px] text-[var(--label-secondary)]">
            <template v-if="conv.type === 'direct' && conv.peer?.user_type === 'bot'">
              {{ conv.peer.bot_description || '通过本地 Python / TypeScript SDK 连接即可实时流式对话、展示思考与工具调用卡片。' }}
            </template>
            <template v-else>
              消息由 Rust 引擎实时直推，仅保存在双方浏览器本地 IndexedDB，服务器不留存历史记录。
            </template>
          </p>
        </div>

        <template v-else>
          <template v-for="(msg, idx) in messages" :key="msg.msg_id">
            <div v-if="shouldShowDateSeparator(idx)" class="my-4 flex justify-center">
              <span
                class="tabular-nums rounded-full px-3 py-0.5 text-[11px] font-medium text-[var(--label-secondary)]"
                style="background: var(--surface-subtle);"
              >
                {{ formatDividerTime(msg.server_ts) }}
              </span>
            </div>

            <MessageBubble
              :message="msg"
              :is-self="msg.sender.id === store.user?.id"
              :is-group="conv.type === 'group'"
              :show-header="!isGroupedPrev(idx)"
              :is-grouped-prev="isGroupedPrev(idx)"
              :is-grouped-next="isGroupedNext(idx)"
              :is-read="(store.readCursorByConv[conv.id] || 0) >= msg.seq_id"
              @reply="setReply"
            />
          </template>
        </template>
      </div>

      <!-- Floating Glass Composer Area -->
      <div class="pb-safe relative shrink-0 px-2.5 pb-3 pt-1 sm:px-4 sm:pb-4">
        <!-- @Mention Popover -->
        <div
          v-if="mentionCandidates.length > 0"
          class="apple-popover absolute bottom-full left-3 right-3 z-20 mb-2 overflow-hidden p-1.5 sm:left-4 sm:right-auto sm:w-64"
        >
          <div class="px-2 py-1 text-[11px] font-medium text-[var(--label-tertiary)]">提及成员或 AI Agent</div>
          <button
            v-for="u in mentionCandidates"
            :key="u.id"
            type="button"
            class="apple-press flex w-full items-center gap-2 rounded-[9px] px-2 py-1.5 text-left text-[13px] hover:bg-[var(--surface-hover)]"
            @click="insertMention(u)"
          >
            <Avatar
              :name="u.display_name"
              :color="u.avatar_color"
              :is-bot="u.user_type === 'bot'"
              :online="store.isOnline(u.id)"
              size="xs"
            />
            <span class="truncate font-medium">{{ u.display_name }}</span>
            <span class="ml-auto text-[11px] text-[var(--label-tertiary)]">@{{ u.username }}</span>
          </button>
        </div>

        <!-- /Slash Command Popover -->
        <div
          v-if="slashCandidates.length > 0"
          class="apple-popover absolute bottom-full left-3 right-3 z-20 mb-2 overflow-hidden p-1.5 sm:left-4 sm:right-auto sm:w-72"
        >
          <div class="px-2 py-1 text-[11px] font-medium text-[var(--label-tertiary)]">AI Agent 快捷指令</div>
          <button
            v-for="c in slashCandidates"
            :key="`${c.botName}-${c.command}`"
            type="button"
            class="apple-press flex w-full items-center justify-between gap-2 rounded-[9px] px-2.5 py-1.5 text-left hover:bg-[var(--surface-hover)]"
            @click="insertSlash(c.command)"
          >
            <div>
              <div class="font-mono-apple text-[13px] font-medium text-[var(--accent-indigo)]">/{{ c.command }}</div>
              <div class="text-[11.5px] text-[var(--label-secondary)]">{{ c.description }}</div>
            </div>
            <span class="text-[10.5px] text-[var(--label-tertiary)]">{{ c.botName }}</span>
          </button>
        </div>

        <!-- Composer Capsule Card -->
        <div
          class="apple-floating rounded-[22px] p-2 transition-shadow"
          style="box-shadow: var(--shadow-composer);"
        >
          <!-- Reply Preview Banner -->
          <div
            v-if="replyTo"
            class="mb-2 flex items-center justify-between gap-2 rounded-[12px] px-3 py-1.5 text-[12px]"
            style="background: var(--surface-hover); border-left: 2.5px solid var(--accent-blue);"
          >
            <div class="min-w-0">
              <span class="font-semibold text-[var(--accent-blue)]">回复 {{ replyTo.sender_name }}</span>
              <p class="truncate text-[var(--label-secondary)]">{{ replyTo.preview }}</p>
            </div>
            <button
              type="button"
              class="rounded-full p-1 text-[var(--label-tertiary)] hover:bg-[var(--surface-hover)]"
              @click="replyTo = null"
            >
              <X class="h-3.5 w-3.5" />
            </button>
          </div>

          <!-- Uploading Progress Pill -->
          <div
            v-if="uploading"
            class="mb-2 flex items-center gap-2 rounded-[11px] px-3 py-1.5 text-[12px] text-[var(--accent-blue)]"
            style="background: rgba(0,122,255,0.08);"
          >
            <Loader2 class="h-3.5 w-3.5 animate-spin" />
            <span>正在上传附件至临时中继缓存…</span>
          </div>

          <!-- Pending Attachments Strip -->
          <div v-if="pendingAttachments.length > 0" class="mb-2 space-y-1.5 px-1.5">
            <div class="flex flex-wrap gap-1.5">
              <div
                v-for="(att, i) in pendingAttachments"
                :key="att.file_id"
                class="flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[12px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              >
                <span class="max-w-[160px] truncate font-medium">{{ att.filename }}</span>
                <span class="text-[11px] text-[var(--label-tertiary)]">{{ formatBytes(att.size_bytes) }}</span>
                <button
                  type="button"
                  class="text-[var(--label-tertiary)] hover:text-[var(--accent-red)]"
                  @click="pendingAttachments.splice(i, 1)"
                >
                  <X class="h-3 w-3" />
                </button>
              </div>
            </div>
            <div class="text-[11px] text-[var(--label-tertiary)]">
              附件已上传就绪，点击右侧蓝色箭头立即发送
            </div>
          </div>

          <!-- Input Row -->
          <div class="flex items-end gap-2">
            <input ref="fileInputRef" type="file" multiple class="hidden" @change="onFileChange" />
            <button
              type="button"
              :disabled="uploading"
              class="apple-press flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
              title="发送临时中继文件（24h 服务端自动销毁，客户端本地留存）"
              @click="fileInputRef?.click()"
            >
              <Loader2 v-if="uploading" class="h-4 w-4 animate-spin text-[var(--accent-blue)]" />
              <Paperclip v-else class="h-[18px] w-[18px]" :stroke-width="1.9" />
            </button>

            <textarea
              ref="inputRef"
              v-model="draft"
              rows="1"
              :placeholder="conv.has_bot ? '发消息，输入 @ 提及 AI 或 / 快捷指令…' : '输入消息…'"
              class="max-h-36 flex-1 resize-none bg-transparent py-2 text-[16px] leading-[1.45] outline-none placeholder:text-[var(--label-tertiary)] md:text-[14.5px]"
              @input="handleInput"
              @keydown="onKeydown"
            />

            <!-- Stop Streaming Button OR Apple Blue Send Button -->
            <button
              v-if="streamingMsg"
              type="button"
              class="apple-press flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-white"
              style="background: var(--accent-red);"
              title="停止 AI Agent 生成"
              @click="store.abortActiveStream(conv.id, streamingMsg.msg_id)"
            >
              <Square class="h-3.5 w-3.5 fill-current" />
            </button>

            <button
              v-else
              type="button"
              :disabled="!draft.trim() && pendingAttachments.length === 0"
              class="apple-press flex h-9 w-9 shrink-0 items-center justify-center rounded-full text-white transition-all disabled:opacity-30"
              style="background: var(--accent-blue);"
              title="发送"
              @click="handleSend"
            >
              <ArrowUp class="h-[18px] w-[18px]" :stroke-width="2.4" />
            </button>
          </div>
        </div>
      </div>

      <!-- Drag & Drop Overlay -->
      <div
        v-if="dragging"
        class="pointer-events-none absolute inset-3 z-30 flex flex-col items-center justify-center rounded-[20px] border-2 border-dashed border-[var(--accent-blue)]"
        style="background: rgba(0,122,255,0.08); backdrop-filter: blur(8px);"
      >
        <FileUp class="h-10 w-10 text-[var(--accent-blue)]" :stroke-width="1.7" />
        <p class="mt-2 text-[15px] font-semibold text-[var(--accent-blue)]">松开发送文件</p>
        <p class="mt-0.5 text-[12px] text-[var(--label-secondary)]">服务端仅做 24 小时临时中继，双方本地自动留存</p>
      </div>
    </template>
  </main>
</template>
