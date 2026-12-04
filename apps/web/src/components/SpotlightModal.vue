<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue'
import { useImStore } from '@/stores/imStore'
import Avatar from './Avatar.vue'
import { formatShortTime } from '@/utils/markdown'
import type { LocalMessage } from '@/types/im'
import { MessageSquare, Search, X } from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'chat-opened'): void
}>()
const store = useImStore()
const inputRef = ref<HTMLInputElement | null>(null)
const q = ref('')
const localHits = ref<LocalMessage[]>([])

const matchedConvs = computed(() => {
  const s = q.value.trim().toLowerCase()
  if (!s) return store.conversations.slice(0, 6)
  return store.conversations.filter(
    (c) =>
      c.title.toLowerCase().includes(s) ||
      c.members.some((m) => m.username.toLowerCase().includes(s) || m.display_name.toLowerCase().includes(s))
  )
})

watch(q, async (val) => {
  if (!val.trim()) {
    localHits.value = []
    return
  }
  localHits.value = await store.searchLocal(val)
})

async function jumpToConv(convId: number) {
  await store.selectConversation(convId)
  emit('chat-opened')
  emit('close')
}

function convTitle(convId: number): string {
  return store.conversations.find((c) => c.id === convId)?.title || `会话 #${convId}`
}

onMounted(() => {
  inputRef.value?.focus()
})
</script>

<template>
  <div class="fixed inset-0 z-50 flex items-start justify-center bg-black/30 px-3 pt-[8dvh] backdrop-blur-sm sm:px-4 sm:pt-[12vh]" @click.self="emit('close')">
    <div class="apple-sheet sheet-card w-full max-w-[560px] overflow-hidden">
      <div class="flex items-center gap-3 px-4 py-3.5" style="border-bottom: 0.5px solid var(--separator);">
        <Search class="h-5 w-5 text-[var(--accent-blue)]" :stroke-width="2" />
        <input
          ref="inputRef"
          v-model="q"
          type="text"
          placeholder="搜索会话、AI Agent 或本地历史聊天记录…"
          class="flex-1 bg-transparent text-[16px] outline-none placeholder:text-[var(--label-tertiary)] sm:text-[15px]"
          @keydown.esc="emit('close')"
        />
        <button type="button" class="rounded-full p-1 text-[var(--label-tertiary)] hover:bg-[var(--surface-hover)]" @click="emit('close')">
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="max-h-[55vh] overflow-y-auto p-2.5">
        <div v-if="matchedConvs.length > 0" class="mb-2">
          <div class="px-2.5 py-1 text-[11px] font-semibold uppercase tracking-wide text-[var(--label-tertiary)]">
            会话与 AI Agents
          </div>
          <button
            v-for="c in matchedConvs"
            :key="c.id"
            type="button"
            class="apple-press flex w-full items-center gap-2.5 rounded-[10px] px-2.5 py-2 text-left hover:bg-[var(--surface-hover)]"
            @click="jumpToConv(c.id)"
          >
            <Avatar
              :name="c.title"
              :color="c.avatar_color"
              :is-bot="c.type === 'direct' && c.peer?.user_type === 'bot'"
              :show-status="false"
              size="xs"
            />
            <span class="text-[13.5px] font-medium">{{ c.title }}</span>
            <span v-if="c.has_bot" class="rounded px-1.5 py-0.5 text-[10px]" style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);">
              AI
            </span>
          </button>
        </div>

        <div v-if="localHits.length > 0">
          <div class="px-2.5 py-1 text-[11px] font-semibold uppercase tracking-wide text-[var(--label-tertiary)]">
            本地聊天记录匹配 ({{ localHits.length }})
          </div>
          <button
            v-for="m in localHits"
            :key="m.msg_id"
            type="button"
            class="apple-press mb-0.5 flex w-full items-start gap-2.5 rounded-[10px] px-2.5 py-2 text-left hover:bg-[var(--surface-hover)]"
            @click="jumpToConv(m.conversation_id)"
          >
            <MessageSquare class="mt-0.5 h-4 w-4 shrink-0 text-[var(--label-tertiary)]" />
            <div class="min-w-0 flex-1">
              <div class="flex items-center justify-between gap-2 text-[12px]">
                <span class="font-semibold">{{ convTitle(m.conversation_id) }} · {{ m.sender.display_name }}</span>
                <span class="tabular-nums text-[11px] text-[var(--label-tertiary)]">{{ formatShortTime(m.server_ts) }}</span>
              </div>
              <p class="mt-0.5 truncate text-[12.5px] text-[var(--label-secondary)]">{{ m.text }}</p>
            </div>
          </button>
        </div>

        <p
          v-if="q.trim() && matchedConvs.length === 0 && localHits.length === 0"
          class="py-10 text-center text-[13px] text-[var(--label-tertiary)]"
        >
          未找到与「{{ q }}」相关的本地消息或会话
        </p>
      </div>
    </div>
  </div>
</template>
