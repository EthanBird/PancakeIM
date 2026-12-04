<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import { api } from '@/services/api'
import Avatar from './Avatar.vue'
import type { UserProfile } from '@/types/im'
import {
  Check,
  Loader2,
  MessageSquare,
  ScanLine,
  Search,
  UserPlus,
  Users,
  X,
} from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'chat-opened'): void
  (e: 'open-qr'): void
}>()
const store = useImStore()

const mode = ref<'direct' | 'group'>('direct')
const q = ref('')
const searchResults = ref<UserProfile[]>([])
const searching = ref(false)
const groupTitle = ref('')
const selectedIds = ref<number[]>([])
const submitting = ref(false)

// Inline friend request composer
const requestingUserId = ref<number | null>(null)
const greetingText = ref('')
const sendingReq = ref(false)

// Deduplicated pool of accepted friends + accessible bots for quick chat & group creation
const contactsAndBots = computed<UserProfile[]>(() => {
  const map = new Map<number, UserProfile>()
  for (const f of store.friends) {
    map.set(f.id, { ...f, is_friend: true, relation: 'friends' })
  }
  for (const b of [...store.myBots, ...store.publicBots]) {
    map.set(b.id, { ...b, relation: 'bot' })
  }
  return Array.from(map.values())
})

const groupCandidates = computed<UserProfile[]>(() => {
  const kw = q.value.trim().toLowerCase()
  if (!kw) return contactsAndBots.value
  return contactsAndBots.value.filter(
    (u) => u.display_name.toLowerCase().includes(kw) || u.username.toLowerCase().includes(kw)
  )
})

const displayedDirectList = computed<UserProfile[]>(() => {
  if (q.value.trim().length >= 2) {
    return searchResults.value
  }
  const kw = q.value.trim().toLowerCase()
  if (!kw) return contactsAndBots.value
  return contactsAndBots.value.filter(
    (u) => u.display_name.toLowerCase().includes(kw) || u.username.toLowerCase().includes(kw)
  )
})

let debounceTimer: number | null = null
function onQueryInput() {
  if (mode.value === 'group') return
  if (debounceTimer) window.clearTimeout(debounceTimer)
  if (q.value.trim().length < 2) {
    searchResults.value = []
    return
  }
  debounceTimer = window.setTimeout(() => {
    void runSearch()
  }, 220)
}

async function runSearch() {
  if (q.value.trim().length < 2) return
  searching.value = true
  try {
    const res = await api.searchUsers(q.value.trim())
    searchResults.value = res.users
  } catch (e: any) {
    store.showToast(e?.message || '搜索失败')
  } finally {
    searching.value = false
  }
}

function toggleSelect(id: number) {
  const idx = selectedIds.value.indexOf(id)
  if (idx >= 0) selectedIds.value.splice(idx, 1)
  else selectedIds.value.push(id)
}

async function pickDirect(u: UserProfile) {
  submitting.value = true
  try {
    await store.startDirectChat(u.id)
    emit('chat-opened')
    emit('close')
  } catch (e: any) {
    store.showToast(e?.message || '无法发起会话')
  } finally {
    submitting.value = false
  }
}

function openRequestBox(u: UserProfile) {
  requestingUserId.value = u.id
  greetingText.value = `我是 ${store.user?.display_name || ''}，请求添加你为好友`
}

async function submitFriendReq(u: UserProfile) {
  sendingReq.value = true
  try {
    const res = await store.sendFriendRequest({
      target_user_id: u.id,
      message: greetingText.value.trim(),
    })
    requestingUserId.value = null
    if (res.conversation) {
      await store.selectConversation(res.conversation.id)
      emit('chat-opened')
      emit('close')
      return
    }
    u.relation = 'outgoing'
  } catch (e: any) {
    store.showToast(e?.message || '发送好友申请失败')
  } finally {
    sendingReq.value = false
  }
}

async function acceptIncomingFromSearch(u: UserProfile) {
  const incoming = store.incomingRequests.find((r) => r.from_user?.id === u.id)
  if (!incoming) {
    await store.refreshFriends()
    const retry = store.incomingRequests.find((r) => r.from_user?.id === u.id)
    if (!retry) return
    await store.acceptFriendRequest(retry.id)
  } else {
    await store.acceptFriendRequest(incoming.id)
  }
  emit('chat-opened')
  emit('close')
}

async function createGroup() {
  if (!groupTitle.value.trim()) return
  submitting.value = true
  try {
    await store.createGroupChat(groupTitle.value.trim(), selectedIds.value)
    emit('chat-opened')
    emit('close')
  } catch (e: any) {
    store.showToast(e?.message || '创建群聊失败')
  } finally {
    submitting.value = false
  }
}

onMounted(() => {
  void store.refreshFriends()
  void store.refreshBots()
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/35 p-0 backdrop-blur-sm sm:items-center sm:p-4"
    @click.self="emit('close')"
  >
    <div
      class="apple-sheet apple-sheet-mobile sheet-card pb-safe flex max-h-[88dvh] w-full max-w-[480px] flex-col overflow-hidden sm:max-h-[82vh]"
    >
      <div class="flex justify-center pt-2 sm:hidden">
        <div class="h-1 w-10 rounded-full" style="background: var(--separator-strong);" />
      </div>

      <div
        class="flex items-center justify-between px-5 py-3.5 sm:py-4"
        style="border-bottom: 0.5px solid var(--separator);"
      >
        <h2 class="text-[15.5px] font-semibold">添加好友 / 发起群聊</h2>
        <button
          type="button"
          class="apple-press flex h-7 w-7 items-center justify-center rounded-full hover:bg-[var(--surface-hover)]"
          @click="emit('close')"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="space-y-3 px-5 pt-3.5">
        <div
          class="grid grid-cols-2 rounded-[10px] p-1 text-[13px] font-medium"
          style="background: var(--surface-subtle);"
        >
          <button
            type="button"
            class="apple-press rounded-[8px] py-1.5"
            :style="mode === 'direct'
              ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
              : { color: 'var(--label-secondary)' }"
            @click="mode = 'direct'"
          >
            添加好友 / 找 AI
          </button>
          <button
            type="button"
            class="apple-press rounded-[8px] py-1.5"
            :style="mode === 'group'
              ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
              : { color: 'var(--label-secondary)' }"
            @click="mode = 'group'"
          >
            创建群聊（好友与 AI）
          </button>
        </div>

        <!-- Scan QR Shortcut Banner -->
        <button
          v-if="mode === 'direct'"
          type="button"
          class="apple-press flex w-full items-center justify-between rounded-[12px] px-3.5 py-2.5 text-left"
          style="background: rgba(0,122,255,0.08); border: 0.5px solid rgba(0,122,255,0.2);"
          @click="emit('open-qr')"
        >
          <div class="flex items-center gap-2.5">
            <ScanLine class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
            <div>
              <div class="text-[13px] font-semibold text-[var(--accent-blue)]">扫一扫二维码加好友 / 展示我的名片</div>
              <div class="text-[11px] text-[var(--label-secondary)]">支持手机拍照识图、相册二维码与加好友链接</div>
            </div>
          </div>
        </button>

        <input
          v-if="mode === 'group'"
          v-model="groupTitle"
          type="text"
          placeholder="输入群聊名称，例如：产品研发组"
          class="w-full rounded-[11px] px-3.5 py-2 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[14px]"
          style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
        />

        <div class="flex items-center gap-2 rounded-[11px] px-3 py-2" style="background: var(--surface-subtle);">
          <Loader2 v-if="searching" class="h-4 w-4 animate-spin text-[var(--accent-blue)]" />
          <Search v-else class="h-4 w-4 text-[var(--label-tertiary)]" />
          <input
            v-model="q"
            type="text"
            :placeholder="mode === 'direct' ? '输入至少 2 个字符搜索用户名 / 昵称加好友…' : '筛选我的好友或 AI Agent…'"
            class="w-full bg-transparent text-[16px] outline-none sm:text-[13.5px]"
            @input="onQueryInput"
          />
        </div>
      </div>

      <!-- DIRECT / ADD FRIEND LIST -->
      <div v-if="mode === 'direct'" class="flex-1 overflow-y-auto px-3 py-3">
        <div
          v-if="q.trim().length < 2"
          class="mb-2 px-2 text-[11.5px] font-medium text-[var(--label-tertiary)]"
        >
          {{ contactsAndBots.length > 0 ? '我的好友与 AI Agent（输入 2 个字符以上可全站搜索新朋友）' : '在上方输入对方用户名或昵称（至少 2 个字符）搜索加好友' }}
        </div>

        <p
          v-if="displayedDirectList.length === 0"
          class="py-8 text-center text-[13px] text-[var(--label-tertiary)]"
        >
          {{ q.trim().length >= 2 ? '未找到匹配的用户或 AI Agent' : '暂无好友，可输入账号搜索或使用扫一扫添加' }}
        </p>

        <div
          v-for="u in displayedDirectList"
          :key="u.id"
          class="mb-1.5 rounded-[12px] px-3 py-2 transition-colors hover:bg-[var(--surface-hover)]"
        >
          <div class="flex items-center justify-between gap-3">
            <div class="flex min-w-0 items-center gap-2.5">
              <Avatar
                :name="u.display_name"
                :color="u.avatar_color"
                :is-bot="u.user_type === 'bot'"
                :online="store.isOnline(u.id)"
                size="sm"
              />
              <div class="min-w-0">
                <div class="flex items-center gap-1.5">
                  <span class="truncate text-[13.5px] font-semibold">{{ u.display_name }}</span>
                  <span
                    v-if="u.user_type === 'bot'"
                    class="rounded px-1.5 py-0.5 text-[10px] font-medium"
                    style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);"
                  >
                    AI Agent
                  </span>
                  <span
                    v-else-if="u.is_friend || u.relation === 'friends'"
                    class="rounded px-1.5 py-0.5 text-[10px] font-medium"
                    style="background: rgba(52,199,89,0.14); color: var(--accent-green);"
                  >
                    好友
                  </span>
                </div>
                <div class="truncate text-[11.5px] text-[var(--label-secondary)]">
                  @{{ u.username }}{{ u.bot_description ? ` · ${u.bot_description}` : '' }}
                </div>
              </div>
            </div>

            <!-- Action by relationship -->
            <button
              v-if="u.user_type === 'bot' || u.is_friend || u.relation === 'friends'"
              type="button"
              :disabled="submitting"
              class="apple-press flex shrink-0 items-center gap-1 rounded-full px-3 py-1.5 text-[12px] font-medium text-white"
              style="background: var(--accent-blue);"
              @click="pickDirect(u)"
            >
              <MessageSquare class="h-3.5 w-3.5" />
              发消息
            </button>

            <span
              v-else-if="u.relation === 'outgoing'"
              class="shrink-0 rounded-full px-3 py-1 text-[11.5px] text-[var(--label-tertiary)]"
              style="background: var(--surface-subtle);"
            >
              等待验证
            </span>

            <button
              v-else-if="u.relation === 'incoming'"
              type="button"
              class="apple-press shrink-0 rounded-full px-3 py-1.5 text-[12px] font-medium text-white"
              style="background: var(--accent-green);"
              @click="acceptIncomingFromSearch(u)"
            >
              通过验证
            </button>

            <button
              v-else
              type="button"
              class="apple-press flex shrink-0 items-center gap-1 rounded-full px-3 py-1.5 text-[12px] font-medium"
              style="background: rgba(0,122,255,0.12); color: var(--accent-blue);"
              @click="openRequestBox(u)"
            >
              <UserPlus class="h-3.5 w-3.5" />
              加好友
            </button>
          </div>

          <!-- Expandable Verification Greeting Form -->
          <div
            v-if="requestingUserId === u.id"
            class="mt-2.5 flex items-center gap-2 pt-2"
            style="border-top: 0.5px solid var(--separator);"
          >
            <input
              v-model="greetingText"
              type="text"
              maxlength="100"
              placeholder="输入验证招呼语…"
              class="min-w-0 flex-1 rounded-[9px] px-2.5 py-1.5 text-[15px] outline-none sm:text-[12.5px]"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
            />
            <button
              type="button"
              :disabled="sendingReq"
              class="apple-press shrink-0 rounded-[9px] px-3 py-1.5 text-[12px] font-semibold text-white"
              style="background: var(--accent-blue);"
              @click="submitFriendReq(u)"
            >
              发送申请
            </button>
          </div>
        </div>
      </div>

      <!-- GROUP CREATION LIST (Friends + Bots) -->
      <div v-else class="flex-1 overflow-y-auto px-3 py-3">
        <p
          v-if="groupCandidates.length === 0"
          class="py-10 text-center text-[13px] text-[var(--label-tertiary)]"
        >
          暂无可拉入群聊的好友或 AI Agent，请先添加好友
        </p>

        <button
          v-for="u in groupCandidates"
          :key="u.id"
          type="button"
          class="apple-press mb-1 flex w-full items-center justify-between gap-3 rounded-[12px] px-3 py-2 text-left hover:bg-[var(--surface-hover)]"
          @click="toggleSelect(u.id)"
        >
          <div class="flex min-w-0 items-center gap-2.5">
            <Avatar
              :name="u.display_name"
              :color="u.avatar_color"
              :is-bot="u.user_type === 'bot'"
              :online="store.isOnline(u.id)"
              size="sm"
            />
            <div class="min-w-0">
              <div class="flex items-center gap-1.5">
                <span class="truncate text-[13.5px] font-semibold">{{ u.display_name }}</span>
                <span
                  v-if="u.user_type === 'bot'"
                  class="rounded px-1.5 py-0.5 text-[10px] font-medium"
                  style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);"
                >
                  AI Agent
                </span>
              </div>
              <div class="truncate text-[11.5px] text-[var(--label-secondary)]">
                @{{ u.username }}
              </div>
            </div>
          </div>

          <div
            class="flex h-5 w-5 items-center justify-center rounded-full border"
            :style="selectedIds.includes(u.id)
              ? { background: 'var(--accent-blue)', borderColor: 'var(--accent-blue)', color: '#fff' }
              : { borderColor: 'var(--separator-strong)' }"
          >
            <Check v-if="selectedIds.includes(u.id)" class="h-3 w-3" :stroke-width="3" />
          </div>
        </button>
      </div>

      <div v-if="mode === 'group'" class="px-5 py-3.5" style="border-top: 0.5px solid var(--separator);">
        <button
          type="button"
          :disabled="!groupTitle.trim() || submitting"
          class="apple-press flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[14px] font-medium text-white disabled:opacity-40"
          style="background: var(--accent-blue);"
          @click="createGroup"
        >
          <Users class="h-4 w-4" />
          创建群聊（已选 {{ selectedIds.length }} 位成员）
        </button>
      </div>
    </div>
  </div>
</template>
