<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useImStore } from '@/stores/imStore'
import Avatar from './Avatar.vue'
import { copyToClipboard, formatBytes, formatClock, renderMarkdown } from '@/utils/markdown'
import type {
  AttachmentRef,
  InteractiveCardBlock,
  LocalMessage,
  ThinkingBlock,
  ToolCallBlock,
} from '@/types/im'
import {
  AlertCircle,
  Brain,
  Check,
  CheckCircle2,
  ChevronDown,
  ChevronRight,
  Copy,
  Download,
  FileText,
  HardDrive,
  Loader2,
  RefreshCw,
  Reply,
  RotateCcw,
  Sparkles,
  Trash2,
  Wrench,
  XCircle,
} from 'lucide-vue-next'

const props = defineProps<{
  message: LocalMessage
  isSelf: boolean
  isGroup: boolean
  showHeader: boolean
  isGroupedPrev: boolean
  isGroupedNext: boolean
  isRead?: boolean
}>()

const emit = defineEmits<{
  (e: 'reply', msg: LocalMessage): void
}>()

const store = useImStore()
const expandedThinking = ref(false)
const expandedTools = ref<Record<string, boolean>>({})
const touchActionsOpen = ref(false)
const copied = ref(false)
const imageUrls = ref<Record<string, string>>({})
const cachedFlags = ref<Record<string, boolean>>({})
const downloadingId = ref<string | null>(null)

const isBot = computed(() => props.message.sender?.user_type === 'bot')
const isStreaming = computed(() => props.message.status === 'streaming')

const thinkingBlocks = computed(
  () => props.message.blocks.filter((b: any) => b.type === 'thinking') as ThinkingBlock[]
)
const toolBlocks = computed(
  () => props.message.blocks.filter((b: any) => b.type === 'tool_call') as ToolCallBlock[]
)
const cardBlocks = computed(
  () => props.message.blocks.filter((b: any) => b.type === 'interactive_card') as InteractiveCardBlock[]
)
const markdownText = computed(() => {
  const mdBlocks = props.message.blocks.filter((b: any) => b.type === 'markdown') as Array<{
    content: string
  }>
  if (mdBlocks.length > 0) return mdBlocks.map((b) => b.content).join('\n\n')
  return props.message.text || ''
})
const renderedHtml = computed(() => renderMarkdown(markdownText.value))

// Dynamic iMessage grouped corner radius
const bubbleRadius = computed(() => {
  if (props.isSelf) {
    if (props.isGroupedPrev && props.isGroupedNext) return 'rounded-[18px] rounded-r-[6px]'
    if (props.isGroupedPrev) return 'rounded-[18px] rounded-tr-[6px]'
    if (props.isGroupedNext) return 'rounded-[18px] rounded-br-[6px]'
    return 'rounded-[18px] rounded-br-[6px]'
  }
  if (props.isGroupedPrev && props.isGroupedNext) return 'rounded-[18px] rounded-l-[6px]'
  if (props.isGroupedPrev) return 'rounded-[18px] rounded-tl-[6px]'
  if (props.isGroupedNext) return 'rounded-[18px] rounded-bl-[6px]'
  return 'rounded-[18px] rounded-bl-[6px]'
})

async function hydrateAttachments() {
  if (!props.message.attachments?.length) return
  for (const att of props.message.attachments) {
    if (att.mime_type.startsWith('image/')) {
      try {
        const blob = await store.ensureAttachmentBlob(props.message.conversation_id, att)
        imageUrls.value[att.file_id] = URL.createObjectURL(blob)
        cachedFlags.value[att.file_id] = true
      } catch {
        // expired on server & not in local IndexedDB
      }
    }
  }
}

async function downloadAttachment(att: AttachmentRef) {
  downloadingId.value = att.file_id
  try {
    const blob = await store.ensureAttachmentBlob(props.message.conversation_id, att)
    cachedFlags.value[att.file_id] = true
    const url = URL.createObjectURL(blob)
    const a = document.createElement('a')
    a.href = url
    a.download = att.filename
    a.click()
    URL.revokeObjectURL(url)
  } catch (e: any) {
    store.showToast(e?.message || '文件下载失败')
  } finally {
    downloadingId.value = null
  }
}

async function copyText() {
  const txt = markdownText.value || props.message.text
  if (!txt) return
  const ok = await copyToClipboard(txt)
  if (ok) {
    copied.value = true
    window.setTimeout(() => (copied.value = false), 1500)
  }
}

function clickCardAction(card: InteractiveCardBlock, actionId: string, label: string) {
  if (card.state === 'resolved') return
  store.invokeCardAction(props.message.conversation_id, props.message.msg_id, card.card_id, actionId, label)
}

watch(
  () => props.message.attachments?.length,
  () => {
    void hydrateAttachments()
  }
)

onMounted(() => {
  void hydrateAttachments()
})

onBeforeUnmount(() => {
  Object.values(imageUrls.value).forEach((u) => URL.revokeObjectURL(u))
})
</script>

<template>
  <!-- Recalled tombstone -->
  <div v-if="message.status === 'recalled'" class="my-2 flex justify-center">
    <span
      class="rounded-full px-3 py-1 text-[11.5px] text-[var(--label-tertiary)]"
      style="background: var(--surface-subtle);"
    >
      {{ isSelf ? '你撤回了一条消息' : `${message.sender.display_name} 撤回了一条消息` }}
    </span>
  </div>

  <!-- Normal / AI Message Row -->
  <div
    v-else
    :class="[
      'group flex items-end gap-2 px-3 sm:gap-2.5 sm:px-4',
      isSelf ? 'flex-row-reverse' : 'flex-row',
      isGroupedPrev ? 'mt-0.5' : 'mt-3.5',
    ]"
  >
    <!-- Avatar Column -->
    <div v-if="!isSelf" class="w-7 shrink-0 sm:w-8">
      <Avatar
        v-if="!isGroupedNext"
        :name="message.sender.display_name"
        :color="message.sender.avatar_color"
        :is-bot="isBot"
        :show-status="false"
        size="sm"
      />
    </div>

    <div :class="['flex min-w-0 max-w-[84%] flex-col sm:max-w-[74%]', isSelf ? 'items-end' : 'items-start']">
      <!-- Sender Name in Group / Bot Header -->
      <div
        v-if="!isSelf && showHeader && (isGroup || isBot)"
        class="mb-1 flex items-center gap-1.5 px-1 text-[11.5px] text-[var(--label-secondary)]"
      >
        <span class="font-medium">{{ message.sender.display_name }}</span>
        <span
          v-if="isBot"
          class="inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10px] font-medium"
          style="background: rgba(88,86,214,0.12); color: var(--accent-indigo);"
        >
          <Sparkles class="h-2.5 w-2.5" />
          {{ message.model || 'AI Agent' }}
        </span>
      </div>

      <!-- Main Bubble Container -->
      <div class="relative flex max-w-full items-center gap-1.5" :class="isSelf ? 'flex-row-reverse' : 'flex-row'">
        <div
          :class="[
            bubbleRadius,
            'max-w-full overflow-hidden px-3.5 py-2.5 text-[15px] transition-all sm:text-[14.5px]',
            isStreaming ? 'ai-streaming-aura' : '',
          ]"
          @click="touchActionsOpen = !touchActionsOpen"
          :style="isStreaming
            ? { color: 'var(--label-primary)' }
            : isSelf
            ? { background: 'var(--surface-bubble-self)', color: '#ffffff' }
            : isBot
            ? { background: 'var(--surface-bubble-bot)', color: 'var(--label-primary)', border: '0.5px solid var(--separator)' }
            : { background: 'var(--surface-bubble-other)', color: 'var(--label-primary)' }"
        >
          <!-- Reply Quote -->
          <div
            v-if="message.reply_to"
            class="mb-2 rounded-[9px] px-2.5 py-1.5 text-[12px]"
            :style="isSelf
              ? { background: 'rgba(255,255,255,0.16)', borderLeft: '2.5px solid rgba(255,255,255,0.75)' }
              : { background: 'var(--surface-hover)', borderLeft: '2.5px solid var(--accent-blue)' }"
          >
            <div class="font-medium opacity-90">{{ message.reply_to.sender_name }}</div>
            <div class="truncate opacity-75">{{ message.reply_to.preview }}</div>
          </div>

          <!-- Thinking Block (Apple Intelligence Disclosure Pill) -->
          <div v-for="(tb, idx) in thinkingBlocks" :key="`tb-${idx}`" class="mb-2">
            <button
              type="button"
              class="apple-press flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[12px] font-medium"
              style="background: var(--surface-hover); color: var(--label-secondary);"
              @click="expandedThinking = !expandedThinking"
            >
              <Loader2 v-if="tb.status === 'running' || isStreaming" class="h-3.5 w-3.5 animate-spin text-[var(--accent-indigo)]" />
              <Brain v-else class="h-3.5 w-3.5 text-[var(--accent-indigo)]" :stroke-width="1.9" />
              <span>
                {{ tb.status === 'running' && isStreaming ? '正在深度思考…' : '思考过程' }}
                <template v-if="tb.duration_ms"> · {{ (tb.duration_ms / 1000).toFixed(1) }}s</template>
              </span>
              <ChevronDown v-if="expandedThinking" class="h-3.5 w-3.5 opacity-60" />
              <ChevronRight v-else class="h-3.5 w-3.5 opacity-60" />
            </button>
            <div
              v-if="expandedThinking || (isStreaming && !markdownText)"
              class="mt-1.5 rounded-[10px] px-3 py-2 text-[12.5px] leading-relaxed text-[var(--label-secondary)] whitespace-pre-wrap"
              style="background: var(--surface-hover); border-left: 2px solid var(--accent-indigo);"
            >
              {{ tb.content }}
            </div>
          </div>

          <!-- Tool Call Activity Pills -->
          <div v-if="toolBlocks.length > 0" class="mb-2.5 space-y-1.5">
            <div
              v-for="tc in toolBlocks"
              :key="tc.call_id"
              class="overflow-hidden rounded-[11px]"
              style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
            >
              <button
                type="button"
                class="flex w-full items-center justify-between gap-3 px-2.5 py-1.5 text-[12px]"
                @click="expandedTools[tc.call_id] = !expandedTools[tc.call_id]"
              >
                <span class="flex items-center gap-1.5 font-medium">
                  <Loader2 v-if="tc.status === 'running'" class="h-3.5 w-3.5 animate-spin text-[var(--accent-blue)]" />
                  <CheckCircle2 v-else-if="tc.status === 'success'" class="h-3.5 w-3.5 text-[var(--accent-green)]" />
                  <XCircle v-else class="h-3.5 w-3.5 text-[var(--accent-red)]" />
                  <Wrench class="h-3 w-3 opacity-55" />
                  <span class="font-mono-apple">{{ tc.name }}</span>
                </span>
                <span class="tabular-nums flex items-center gap-1.5 text-[11px] text-[var(--label-tertiary)]">
                  <span v-if="tc.duration_ms">{{ tc.duration_ms }}ms</span>
                  <ChevronDown v-if="expandedTools[tc.call_id]" class="h-3.5 w-3.5" />
                  <ChevronRight v-else class="h-3.5 w-3.5" />
                </span>
              </button>

              <div
                v-if="tc.output_summary && !expandedTools[tc.call_id]"
                class="truncate px-2.5 pb-1.5 text-[11.5px] text-[var(--label-secondary)]"
              >
                {{ tc.output_summary }}
              </div>

              <div
                v-if="expandedTools[tc.call_id]"
                class="font-mono-apple space-y-1.5 px-2.5 pb-2 pt-1 text-[11px] text-[var(--label-secondary)]"
                style="border-top: 0.5px solid var(--separator);"
              >
                <div v-if="tc.input">
                  <div class="mb-0.5 text-[10px] uppercase opacity-60">Input</div>
                  <pre class="max-h-32 overflow-auto rounded bg-black/5 p-1.5 dark:bg-white/5">{{ JSON.stringify(tc.input, null, 2) }}</pre>
                </div>
                <div v-if="tc.output || tc.output_summary">
                  <div class="mb-0.5 text-[10px] uppercase opacity-60">Result</div>
                  <pre class="max-h-40 overflow-auto rounded bg-black/5 p-1.5 dark:bg-white/5">{{ tc.output ? JSON.stringify(tc.output, null, 2) : tc.output_summary }}</pre>
                </div>
              </div>
            </div>
          </div>

          <!-- Markdown / Text Content -->
          <div
            v-if="markdownText"
            :class="['pk-markdown', isSelf ? 'pk-markdown-self' : '']"
            v-html="renderedHtml"
          />

          <!-- Streaming Pulse Cursor -->
          <span
            v-if="isStreaming"
            class="ml-1 inline-block h-3.5 w-1.5 animate-pulse rounded-full align-middle"
            style="background: var(--accent-indigo);"
          />

          <!-- Interactive Agent Cards (Human-in-the-Loop Approval) -->
          <div
            v-for="card in cardBlocks"
            :key="card.card_id"
            class="mt-2.5 rounded-[13px] p-3"
            style="background: var(--surface-canvas); border: 0.5px solid var(--separator-strong);"
          >
            <div class="text-[13.5px] font-semibold text-[var(--label-primary)]">{{ card.title }}</div>
            <p v-if="card.description" class="mt-1 text-[12.5px] text-[var(--label-secondary)]">
              {{ card.description }}
            </p>

            <div v-if="card.state === 'resolved'" class="mt-2.5 flex items-center gap-1.5 text-[12px] text-[var(--accent-green)]">
              <CheckCircle2 class="h-3.5 w-3.5" />
              <span>已由 {{ card.actor_name || '成员' }} 选择「{{ card.selected_action_label || card.selected_action_id }}」</span>
            </div>

            <div v-else class="mt-3 flex flex-wrap gap-2">
              <button
                v-for="act in card.actions"
                :key="act.id"
                type="button"
                class="apple-press rounded-full px-3.5 py-1.5 text-[12.5px] font-medium"
                :style="act.style === 'destructive'
                  ? { background: 'rgba(255,59,48,0.12)', color: 'var(--accent-red)' }
                  : act.style === 'secondary'
                  ? { background: 'var(--surface-hover)', color: 'var(--label-primary)' }
                  : { background: 'var(--accent-blue)', color: '#ffffff' }"
                @click="clickCardAction(card, act.id, act.label)"
              >
                {{ act.label }}
              </button>
            </div>
          </div>

          <!-- Ephemeral Attachments (Cached in Browser IndexedDB) -->
          <div v-if="message.attachments?.length" class="mt-2 space-y-2">
            <div v-for="att in message.attachments" :key="att.file_id">
              <div v-if="att.mime_type.startsWith('image/') && imageUrls[att.file_id]" class="overflow-hidden rounded-[12px]">
                <img
                  :src="imageUrls[att.file_id]"
                  :alt="att.filename"
                  class="max-h-72 max-w-full cursor-pointer object-contain"
                  @click="downloadAttachment(att)"
                />
              </div>

              <div
                v-else
                class="flex items-center justify-between gap-3 rounded-[11px] px-3 py-2"
                :style="isSelf
                  ? { background: 'rgba(255,255,255,0.16)' }
                  : { background: 'var(--surface-canvas)', border: '0.5px solid var(--separator)' }"
              >
                <div class="flex min-w-0 items-center gap-2.5">
                  <FileText class="h-5 w-5 shrink-0 opacity-80" :stroke-width="1.8" />
                  <div class="min-w-0">
                    <div class="truncate text-[13px] font-medium">{{ att.filename }}</div>
                    <div class="flex items-center gap-1.5 text-[11px] opacity-75">
                      <span>{{ formatBytes(att.size_bytes) }}</span>
                      <span v-if="cachedFlags[att.file_id]" class="inline-flex items-center gap-0.5">
                        · <HardDrive class="h-2.5 w-2.5" /> 已存本地
                      </span>
                      <span v-else>· 服务端 24h 自动清除</span>
                    </div>
                  </div>
                </div>
                <button
                  type="button"
                  class="apple-press flex h-8 w-8 shrink-0 items-center justify-center rounded-full hover:bg-black/10"
                  title="下载并缓存到本地"
                  @click="downloadAttachment(att)"
                >
                  <Loader2 v-if="downloadingId === att.file_id" class="h-4 w-4 animate-spin" />
                  <Download v-else class="h-4 w-4" :stroke-width="2" />
                </button>
              </div>
            </div>
          </div>
        </div>

        <!-- Sending / Failed Inline Indicators -->
        <div v-if="message.status === 'sending'" class="flex shrink-0 items-center text-[var(--label-tertiary)]">
          <Loader2 class="h-4 w-4 animate-spin" />
        </div>
        <div v-else-if="message.status === 'failed'" class="flex shrink-0 items-center gap-1">
          <button
            type="button"
            class="apple-press flex h-7 items-center gap-1 rounded-full px-2.5 text-[11.5px] font-semibold text-white shadow-xs"
            style="background: var(--accent-red);"
            title="重新发送此消息"
            @click.stop="store.retryMessage(message)"
          >
            <RefreshCw class="h-3 w-3" :stroke-width="2.4" />
            重发
          </button>
          <button
            type="button"
            class="apple-press flex h-7 w-7 items-center justify-center rounded-full text-[var(--label-tertiary)] hover:bg-[var(--surface-hover)] hover:text-[var(--accent-red)]"
            title="删除此条失败消息"
            @click.stop="store.removeLocalMessage(message)"
          >
            <Trash2 class="h-3.5 w-3.5" />
          </button>
        </div>

        <!-- Desktop Hover Floating Actions -->
        <div
          v-else-if="!isStreaming"
          class="apple-popover pointer-events-none hidden items-center gap-0.5 p-0.5 opacity-0 transition-opacity md:flex md:group-hover:pointer-events-auto md:group-hover:opacity-100"
        >
          <button
            type="button"
            class="apple-press flex h-7 w-7 items-center justify-center rounded-lg text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
            title="引用回复"
            @click="emit('reply', message)"
          >
            <Reply class="h-3.5 w-3.5" :stroke-width="2" />
          </button>
          <button
            type="button"
            class="apple-press flex h-7 w-7 items-center justify-center rounded-lg text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
            title="复制文本"
            @click="copyText"
          >
            <Check v-if="copied" class="h-3.5 w-3.5 text-[var(--accent-green)]" />
            <Copy v-else class="h-3.5 w-3.5" :stroke-width="2" />
          </button>
          <button
            v-if="isSelf && message.status === 'final'"
            type="button"
            class="apple-press flex h-7 w-7 items-center justify-center rounded-lg text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--accent-red)]"
            title="撤回消息（2分钟内可撤回）"
            @click="store.recallMessage(message)"
          >
            <RotateCcw class="h-3.5 w-3.5" :stroke-width="2" />
          </button>
        </div>
      </div>

      <!-- Mobile Touch Action Pill (tap bubble to toggle) -->
      <div
        v-if="!isStreaming && touchActionsOpen"
        class="apple-popover mt-1.5 flex items-center gap-1 px-1.5 py-1 md:hidden"
      >
        <button
          v-if="message.status === 'failed'"
          type="button"
          class="apple-press flex items-center gap-1 rounded-lg px-2 py-1 text-[12px] font-medium text-[var(--accent-red)]"
          @click="store.retryMessage(message); touchActionsOpen = false"
        >
          <RefreshCw class="h-3.5 w-3.5" />
          重新发送
        </button>
        <button
          type="button"
          class="apple-press flex items-center gap-1 rounded-lg px-2 py-1 text-[12px] text-[var(--label-primary)]"
          @click="emit('reply', message); touchActionsOpen = false"
        >
          <Reply class="h-3.5 w-3.5" />
          回复
        </button>
        <button
          type="button"
          class="apple-press flex items-center gap-1 rounded-lg px-2 py-1 text-[12px] text-[var(--label-primary)]"
          @click="copyText(); touchActionsOpen = false"
        >
          <Copy class="h-3.5 w-3.5" />
          {{ copied ? '已复制' : '复制' }}
        </button>
        <button
          v-if="isSelf && message.status === 'final'"
          type="button"
          class="apple-press flex items-center gap-1 rounded-lg px-2 py-1 text-[12px] text-[var(--accent-red)]"
          @click="store.recallMessage(message); touchActionsOpen = false"
        >
          <RotateCcw class="h-3.5 w-3.5" />
          撤回
        </button>
      </div>

      <!-- Timestamp & Delivery Status -->
      <div
        v-if="!isGroupedNext || isStreaming || message.status === 'sending' || message.status === 'failed'"
        class="tabular-nums mt-1 flex flex-wrap items-center gap-1.5 px-1 text-[10.5px] text-[var(--label-tertiary)]"
      >
        <span>{{ formatClock(message.server_ts) }}</span>
        <span v-if="message.status === 'aborted'" class="text-[var(--accent-orange)]">· 已中断</span>
        <span v-if="message.status === 'sending'" class="text-[var(--accent-blue)]">· 发送中…</span>
        <span
          v-if="message.status === 'failed'"
          class="inline-flex items-center gap-0.5 font-medium text-[var(--accent-red)]"
        >
          · <AlertCircle class="h-3 w-3" /> {{ message.error_reason || '发送失败，点击重发' }}
        </span>
        <span v-if="isSelf && message.status === 'final'" :style="isRead ? { color: 'var(--accent-blue)' } : {}">
          · {{ isRead ? '已读' : '已送达' }}
        </span>
      </div>
    </div>
  </div>
</template>
