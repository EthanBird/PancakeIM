<script setup lang="ts">
import { computed, ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import { api } from '@/services/api'
import Avatar from './Avatar.vue'
import type { UserProfile } from '@/types/im'
import {
  Bot,
  Download,
  Trash2,
  UserPlus,
  X,
  Search,
  Check,
} from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'open-agent-studio'): void
}>()

const store = useImStore()
const conv = computed(() => store.activeConversation)
const inviteOpen = ref(false)
const searchQ = ref('')

const candidates = computed<UserProfile[]>(() => {
  const existing = new Set((conv.value?.members || []).map((m) => m.id))
  const map = new Map<number, UserProfile>()
  for (const f of store.friends) {
    if (!existing.has(f.id)) map.set(f.id, f)
  }
  for (const b of [...store.myBots, ...store.publicBots]) {
    if (!existing.has(b.id)) map.set(b.id, b)
  }
  const kw = searchQ.value.trim().toLowerCase()
  const all = Array.from(map.values())
  if (!kw) return all
  return all.filter(
    (u) => u.display_name.toLowerCase().includes(kw) || u.username.toLowerCase().includes(kw)
  )
})

async function openInvite() {
  inviteOpen.value = !inviteOpen.value
  if (inviteOpen.value) {
    await Promise.all([store.refreshFriends(), store.refreshBots()])
  }
}

async function inviteUser(u: UserProfile) {
  if (!conv.value) return
  try {
    await store.inviteMembersToGroup(conv.value.id, [u.id])
  } catch (e: any) {
    store.showToast(e?.message || '邀请失败')
  }
}

async function leaveGroup() {
  if (!conv.value || !store.user) return
  if (!window.confirm(`确定退出群聊「${conv.value.title}」吗？`)) return
  try {
    await api.removeMember(conv.value.id, store.user.id)
    await store.refreshConversations()
    store.activeConversationId = null
    emit('close')
    store.showToast('已退出群聊')
  } catch (e: any) {
    store.showToast(e?.message || '退出群聊失败')
  }
}

async function clearThisChat() {
  if (!conv.value) return
  if (window.confirm(`确定清空「${conv.value.title}」在当前浏览器的本地聊天记录吗？建议先导出备份。`)) {
    await store.wipeLocalStorage(conv.value.id)
  }
}
</script>

<template>
  <div
    v-if="conv"
    class="fixed inset-0 z-40 flex justify-end bg-black/35 backdrop-blur-xs md:static md:inset-auto md:z-auto md:block md:bg-transparent md:backdrop-blur-none"
    @click.self="emit('close')"
  >
    <aside
      class="apple-sidebar pt-safe pb-safe flex h-full w-[86vw] max-w-[340px] shrink-0 flex-col overflow-y-auto shadow-2xl md:w-[320px] md:shadow-none"
      style="border-left: 0.5px solid var(--separator);"
    >
    <!-- Header -->
    <div class="flex h-[60px] shrink-0 items-center justify-between px-4" style="border-bottom: 0.5px solid var(--separator);">
      <span class="text-[14px] font-semibold">会话详情</span>
      <button
        type="button"
        class="apple-press flex h-7 w-7 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)]"
        @click="emit('close')"
      >
        <X class="h-4 w-4" />
      </button>
    </div>

    <!-- Identity Card -->
    <div class="flex flex-col items-center px-5 py-6 text-center" style="border-bottom: 0.5px solid var(--separator);">
      <Avatar
        :name="conv.title"
        :color="conv.avatar_color"
        :is-bot="conv.type === 'direct' && conv.peer?.user_type === 'bot'"
        :online="conv.type === 'direct' && conv.peer ? store.isOnline(conv.peer.id) : false"
        size="xl"
      />
      <h3 class="mt-3 text-[16px] font-semibold">{{ conv.title }}</h3>
      <p class="mt-1 text-[12px] text-[var(--label-secondary)]">
        <template v-if="conv.type === 'direct' && conv.peer">
          @{{ conv.peer.username }}
          <span v-if="conv.peer.bot_description" class="mt-1 block">{{ conv.peer.bot_description }}</span>
        </template>
        <template v-else>
          群聊 · {{ conv.members.length }} 位成员
        </template>
      </p>

      <button
        v-if="conv.type === 'direct' && conv.peer?.user_type === 'bot'"
        type="button"
        class="apple-press mt-3 inline-flex items-center gap-1.5 rounded-full px-3.5 py-1.5 text-[12px] font-medium"
        style="background: rgba(88,86,214,0.12); color: var(--accent-indigo);"
        @click="emit('open-agent-studio')"
      >
        <Bot class="h-3.5 w-3.5" />
        查看 Agent SDK 接入指南
      </button>
    </div>

    <!-- Members List -->
    <div class="px-4 py-4" style="border-bottom: 0.5px solid var(--separator);">
      <div class="mb-2.5 flex items-center justify-between">
        <span class="text-[12px] font-semibold text-[var(--label-secondary)]">
          会话成员 ({{ conv.members.length }})
        </span>
        <button
          v-if="conv.type === 'group'"
          type="button"
          class="apple-press flex items-center gap-1 rounded-full px-2.5 py-1 text-[11.5px] font-medium text-[var(--accent-blue)] hover:bg-[var(--surface-hover)]"
          @click="openInvite"
        >
          <UserPlus class="h-3.5 w-3.5" />
          邀请成员/AI
        </button>
      </div>

      <!-- Inline Invite Drawer -->
      <div
        v-if="inviteOpen && conv.type === 'group'"
        class="mb-3 rounded-[12px] p-2.5"
        style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
      >
        <div class="flex items-center gap-1.5 rounded-[8px] px-2 py-1" style="background: var(--surface-subtle);">
          <Search class="h-3.5 w-3.5 text-[var(--label-tertiary)]" />
          <input
            v-model="searchQ"
            type="text"
            placeholder="筛选我的好友或 AI Bot…"
            class="w-full bg-transparent text-[12.5px] outline-none"
          />
        </div>
        <div class="mt-2 max-h-40 space-y-1 overflow-y-auto">
          <p v-if="candidates.length === 0" class="py-2 text-center text-[11.5px] text-[var(--label-tertiary)]">
            没有可邀请的好友或 AI Bot
          </p>
          <div
            v-for="u in candidates"
            :key="u.id"
            class="flex items-center justify-between gap-2 rounded-[8px] px-1.5 py-1 hover:bg-[var(--surface-hover)]"
          >
            <div class="flex min-w-0 items-center gap-2">
              <Avatar :name="u.display_name" :color="u.avatar_color" :is-bot="u.user_type === 'bot'" :show-status="false" size="xs" />
              <span class="truncate text-[12.5px]">{{ u.display_name }}</span>
            </div>
            <button
              type="button"
              class="apple-press rounded-full px-2 py-0.5 text-[11px] font-medium text-white"
              style="background: var(--accent-blue);"
              @click="inviteUser(u)"
            >
              添加
            </button>
          </div>
        </div>
      </div>

      <div class="space-y-1.5">
        <div
          v-for="m in conv.members"
          :key="m.id"
          class="flex items-center justify-between gap-2 rounded-[10px] px-2 py-1.5"
        >
          <div class="flex min-w-0 items-center gap-2.5">
            <Avatar
              :name="m.display_name"
              :color="m.avatar_color"
              :is-bot="m.user_type === 'bot'"
              :online="store.isOnline(m.id)"
              size="sm"
            />
            <div class="min-w-0">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-[13px] font-medium">{{ m.display_name }}</span>
                <span
                  v-if="m.user_type === 'bot'"
                  class="rounded px-1 py-0.2 text-[10px] font-medium"
                  style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);"
                >
                  Bot
                </span>
              </div>
              <div class="text-[11px] text-[var(--label-tertiary)]">
                @{{ m.username }} · {{ store.isOnline(m.id) ? '在线' : '离线' }}
              </div>
            </div>
          </div>
          <Check v-if="m.id === store.user?.id" class="h-3.5 w-3.5 text-[var(--label-tertiary)]" />
        </div>
      </div>
    </div>

    <!-- Local Data Controls for This Conversation -->
    <div class="space-y-2 px-4 py-4">
      <div class="text-[12px] font-semibold text-[var(--label-secondary)]">本地聊天记录（仅存于此浏览器）</div>
      <button
        type="button"
        class="apple-press flex w-full items-center justify-center gap-2 rounded-[11px] px-3 py-2 text-[13px] font-medium"
        style="background: var(--surface-canvas); border: 0.5px solid var(--separator-strong);"
        @click="store.exportBackupFile(true, conv.id)"
      >
        <Download class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
        导出此会话记录 (.pancake.json)
      </button>

      <button
        type="button"
        class="apple-press flex w-full items-center justify-center gap-2 rounded-[11px] px-3 py-2 text-[13px] font-medium"
        style="background: rgba(255,59,48,0.08); color: var(--accent-red);"
        @click="clearThisChat"
      >
        <Trash2 class="h-4 w-4" :stroke-width="2" />
        清空此会话本地记录
      </button>

      <button
        v-if="conv.type === 'group'"
        type="button"
        class="apple-press flex w-full items-center justify-center gap-2 rounded-[11px] px-3 py-2 text-[13px] font-medium text-[var(--accent-red)]"
        style="border: 0.5px solid rgba(255,59,48,0.28);"
        @click="leaveGroup"
      >
        退出该群聊
      </button>
    </div>
    </aside>
  </div>
</template>
