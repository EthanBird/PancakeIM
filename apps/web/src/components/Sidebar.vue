<script setup lang="ts">
import { computed, ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import Avatar from './Avatar.vue'
import { formatShortTime } from '@/utils/markdown'
import type { UserProfile } from '@/types/im'
import {
  Bot,
  Check,
  Database,
  LogOut,
  Monitor,
  Moon,
  Pin,
  Plus,
  QrCode,
  ScanLine,
  Search,
  Sun,
  UserMinus,
  UserPlus,
  Users,
  X,
} from 'lucide-vue-next'

const emit = defineEmits<{
  (e: 'conversation-selected', id: number): void
  (e: 'open-new-chat'): void
  (e: 'open-qr-modal', tab: 'my-qr' | 'scan'): void
  (e: 'open-agent-studio'): void
  (e: 'open-backup'): void
  (e: 'open-spotlight'): void
}>()

const store = useImStore()
const tab = ref<'chats' | 'friends' | 'bot'>('chats')
const busyReqId = ref<number | null>(null)

async function handleSelect(convId: number) {
  await store.selectConversation(convId)
  emit('conversation-selected', convId)
}

const filteredConversations = computed(() => {
  return store.conversations.filter((c) => {
    if (tab.value === 'bot') return c.has_bot
    return true
  })
})

const pinnedConversations = computed(() =>
  store.conversations.filter((c) => c.pinned).slice(0, 6)
)

const sortedFriends = computed(() => {
  return [...store.friends].sort((a, b) => {
    const oa = store.isOnline(a.id) ? 1 : 0
    const ob = store.isOnline(b.id) ? 1 : 0
    if (oa !== ob) return ob - oa
    return a.display_name.localeCompare(b.display_name, 'zh-CN')
  })
})

function convOnline(c: (typeof store.conversations)[number]): boolean {
  if (c.type === 'direct' && c.peer) return store.isOnline(c.peer.id)
  return c.members.some((m) => m.id !== store.user?.id && store.isOnline(m.id))
}

function previewText(convId: number): string {
  const typing = store.typingByConv[convId]
  if (typing) {
    return typing.action === 'thinking' ? `${typing.name} 正在思考…` : `${typing.name} 正在输入…`
  }
  const last = store.latestPreviewByConv[convId]
  if (!last) return '暂无本地聊天记录'
  if (last.status === 'recalled') return '一条消息已撤回'
  if (last.status === 'failed') return `[发送失败] ${last.text || '点击会话重试'}`
  if (last.status === 'sending') return `[发送中…] ${last.text || '附件'}`
  if (last.status === 'streaming') return 'AI Agent 正在回复…'
  if (last.text) return last.text
  if (last.attachments && last.attachments.length > 0) {
    return `[文件] ${last.attachments[0].filename}`
  }
  return '结构化消息'
}

async function handleAcceptRequest(reqId: number) {
  busyReqId.value = reqId
  try {
    const conv = await store.acceptFriendRequest(reqId)
    tab.value = 'chats'
    emit('conversation-selected', conv.id)
  } catch (e: any) {
    store.showToast(e?.message || '处理失败')
  } finally {
    busyReqId.value = null
  }
}

async function handleRejectRequest(reqId: number) {
  busyReqId.value = reqId
  try {
    await store.rejectFriendRequest(reqId)
  } catch (e: any) {
    store.showToast(e?.message || '操作失败')
  } finally {
    busyReqId.value = null
  }
}

async function openFriendDirect(friend: UserProfile) {
  try {
    const conv = await store.startDirectChat(friend.id)
    tab.value = 'chats'
    emit('conversation-selected', conv.id)
  } catch (e: any) {
    store.showToast(e?.message || '打开会话失败')
  }
}

async function confirmRemoveFriend(friend: UserProfile) {
  if (!window.confirm(`确定将「${friend.display_name}」从好友列表中删除吗？删除后需重新验证才能发私聊消息。`)) {
    return
  }
  try {
    await store.removeFriend(friend.id)
  } catch (e: any) {
    store.showToast(e?.message || '删除好友失败')
  }
}

function cycleTheme() {
  const order: Array<'light' | 'dark' | 'system'> = ['light', 'dark', 'system']
  const next = order[(order.indexOf(store.theme) + 1) % order.length]
  store.applyTheme(next)
}
</script>

<template>
  <aside
    class="apple-sidebar pt-safe pb-safe h-full w-full shrink-0 flex-col select-none md:w-[296px]"
    style="border-right: 0.5px solid var(--separator);"
  >
    <!-- Top Header / Profile + Live Latency -->
    <div class="flex items-center justify-between px-4 pt-4 pb-3">
      <div class="flex min-w-0 items-center gap-2.5">
        <Avatar
          v-if="store.user"
          :name="store.user.display_name"
          :color="store.user.avatar_color"
          size="sm"
          :online="store.wsStatus === 'connected'"
        />
        <div class="min-w-0">
          <div class="truncate text-[14px] font-semibold leading-tight">
            {{ store.user?.display_name }}
          </div>
          <div class="mt-0.5 flex items-center gap-1.5 text-[11px] text-[var(--label-secondary)]">
            <span
              class="inline-block h-1.5 w-1.5 rounded-full"
              :style="{
                backgroundColor:
                  store.wsStatus === 'connected'
                    ? 'var(--accent-green)'
                    : store.wsStatus === 'connecting'
                    ? 'var(--accent-orange)'
                    : 'var(--accent-red)',
              }"
            />
            <span v-if="store.wsStatus === 'connected'" class="tabular-nums">
              已连接{{ store.wsRttMs ? ` · ${store.wsRttMs}ms` : '' }}
            </span>
            <span v-else-if="store.wsStatus === 'connecting'">重连中…</span>
            <span v-else>离线</span>
          </div>
        </div>
      </div>

      <div class="flex items-center gap-0.5">
        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
          title="我的二维码与扫一扫加好友"
          @click="emit('open-qr-modal', 'my-qr')"
        >
          <QrCode class="h-[17px] w-[17px]" :stroke-width="2" />
        </button>
        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
          title="添加好友或创建群聊"
          @click="emit('open-new-chat')"
        >
          <Plus class="h-[18px] w-[18px]" :stroke-width="2" />
        </button>
        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--accent-indigo)] hover:bg-[var(--surface-hover)]"
          title="Agent Studio (接入本地 AI Agent)"
          @click="emit('open-agent-studio')"
        >
          <Bot class="h-[18px] w-[18px]" :stroke-width="1.9" />
        </button>
      </div>
    </div>

    <!-- Spotlight Trigger Search Bar -->
    <div class="px-3.5 pb-2.5">
      <button
        type="button"
        class="apple-press flex w-full items-center justify-between rounded-[10px] px-3 py-1.5 text-[13px] text-[var(--label-secondary)]"
        style="background: var(--surface-hover);"
        @click="emit('open-spotlight')"
      >
        <span class="flex items-center gap-2">
          <Search class="h-3.5 w-3.5 opacity-70" :stroke-width="2" />
          <span>搜索本地消息与会话</span>
        </span>
        <kbd
          class="font-mono-apple hidden rounded px-1.5 py-0.5 text-[10px] opacity-70 sm:inline"
          style="background: var(--surface-canvas);"
        >
          ⌘K
        </kbd>
      </button>
    </div>

    <!-- Apple Segmented Filter: 消息 / 好友(通讯录) / AI Agent -->
    <div class="px-3.5 pb-2.5">
      <div
        class="grid grid-cols-3 rounded-[9px] p-0.5 text-[12px] font-medium"
        style="background: var(--surface-hover);"
      >
        <button
          type="button"
          class="apple-press rounded-[7px] py-1 transition-all"
          :style="tab === 'chats'
            ? { background: 'var(--surface-elevated)', color: 'var(--label-primary)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
            : { color: 'var(--label-secondary)' }"
          @click="tab = 'chats'"
        >
          消息
        </button>

        <button
          type="button"
          class="apple-press relative flex items-center justify-center gap-1 rounded-[7px] py-1 transition-all"
          :style="tab === 'friends'
            ? { background: 'var(--surface-elevated)', color: 'var(--label-primary)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
            : { color: 'var(--label-secondary)' }"
          @click="tab = 'friends'"
        >
          <span>通讯录</span>
          <span
            v-if="store.incomingRequests.length > 0"
            class="tabular-nums flex h-4 min-w-4 items-center justify-center rounded-full px-1 text-[10px] font-bold text-white"
            style="background: var(--accent-red);"
          >
            {{ store.incomingRequests.length }}
          </span>
        </button>

        <button
          type="button"
          class="apple-press rounded-[7px] py-1 transition-all"
          :style="tab === 'bot'
            ? { background: 'var(--surface-elevated)', color: 'var(--label-primary)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
            : { color: 'var(--label-secondary)' }"
          @click="tab = 'bot'"
        >
          AI Agent
        </button>
      </div>
    </div>

    <!-- ================= FRIENDS / CONTACTS VIEW ================= -->
    <div v-if="tab === 'friends'" class="flex-1 space-y-3 overflow-y-auto px-3 py-2">
      <!-- Quick Actions: Scan QR / My QR / Search Add -->
      <div class="grid grid-cols-3 gap-1.5">
        <button
          type="button"
          class="apple-press flex flex-col items-center gap-1 rounded-[12px] py-2.5 text-[11.5px] font-medium"
          style="background: var(--surface-hover);"
          @click="emit('open-qr-modal', 'scan')"
        >
          <ScanLine class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
          <span>扫一扫</span>
        </button>
        <button
          type="button"
          class="apple-press flex flex-col items-center gap-1 rounded-[12px] py-2.5 text-[11.5px] font-medium"
          style="background: var(--surface-hover);"
          @click="emit('open-qr-modal', 'my-qr')"
        >
          <QrCode class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
          <span>我的二维码</span>
        </button>
        <button
          type="button"
          class="apple-press flex flex-col items-center gap-1 rounded-[12px] py-2.5 text-[11.5px] font-medium"
          style="background: var(--surface-hover);"
          @click="emit('open-new-chat')"
        >
          <UserPlus class="h-4 w-4 text-[var(--accent-green)]" :stroke-width="2" />
          <span>加好友</span>
        </button>
      </div>

      <!-- Incoming Friend Requests ("新的朋友") -->
      <div v-if="store.incomingRequests.length > 0" class="space-y-1.5">
        <div class="px-1 text-[11.5px] font-semibold text-[var(--label-secondary)]">
          新的朋友 ({{ store.incomingRequests.length }})
        </div>
        <div
          v-for="req in store.incomingRequests"
          :key="req.id"
          class="rounded-[13px] p-2.5"
          style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
        >
          <div v-if="req.from_user" class="flex items-center justify-between gap-2">
            <div class="flex min-w-0 items-center gap-2.5">
              <Avatar
                :name="req.from_user.display_name"
                :color="req.from_user.avatar_color"
                :show-status="false"
                size="sm"
              />
              <div class="min-w-0">
                <div class="flex items-center gap-1.5">
                  <span class="truncate text-[13.5px] font-semibold">{{ req.from_user.display_name }}</span>
                  <span
                    class="shrink-0 rounded px-1.5 py-0.5 text-[10px]"
                    style="background: var(--surface-hover); color: var(--label-secondary);"
                  >
                    {{ req.source === 'qrcode' ? '扫码添加' : '搜索添加' }}
                  </span>
                </div>
                <p class="truncate text-[11.5px] text-[var(--label-secondary)]">
                  {{ req.message || `我是 ${req.from_user.display_name}` }}
                </p>
              </div>
            </div>

            <div class="flex shrink-0 items-center gap-1">
              <button
                type="button"
                :disabled="busyReqId === req.id"
                class="apple-press flex h-7 items-center gap-1 rounded-full px-2.5 text-[11.5px] font-semibold text-white disabled:opacity-45"
                style="background: var(--accent-blue);"
                @click="handleAcceptRequest(req.id)"
              >
                <Check class="h-3 w-3" :stroke-width="2.5" />
                接受
              </button>
              <button
                type="button"
                :disabled="busyReqId === req.id"
                class="apple-press flex h-7 w-7 items-center justify-center rounded-full text-[var(--label-tertiary)] hover:bg-[var(--surface-hover)]"
                title="忽略"
                @click="handleRejectRequest(req.id)"
              >
                <X class="h-3.5 w-3.5" />
              </button>
            </div>
          </div>
        </div>
      </div>

      <!-- Outgoing Pending Requests -->
      <div v-if="store.outgoingRequests.length > 0" class="space-y-1">
        <div class="px-1 text-[11.5px] font-semibold text-[var(--label-tertiary)]">
          已发出的好友申请 ({{ store.outgoingRequests.length }})
        </div>
        <div
          v-for="req in store.outgoingRequests"
          :key="`out-${req.id}`"
          class="flex items-center justify-between gap-2 rounded-[11px] px-2.5 py-1.5"
          style="background: var(--surface-hover);"
        >
          <div v-if="req.to_user" class="flex min-w-0 items-center gap-2">
            <Avatar :name="req.to_user.display_name" :color="req.to_user.avatar_color" :show-status="false" size="xs" />
            <span class="truncate text-[12.5px] font-medium">{{ req.to_user.display_name }}</span>
          </div>
          <span class="shrink-0 text-[11px] text-[var(--label-tertiary)]">等待对方验证</span>
        </div>
      </div>

      <!-- Accepted Friends List -->
      <div class="space-y-1">
        <div class="px-1 text-[11.5px] font-semibold text-[var(--label-secondary)]">
          我的好友 ({{ sortedFriends.length }})
        </div>

        <div
          v-if="sortedFriends.length === 0"
          class="rounded-[14px] px-4 py-8 text-center"
          style="background: var(--surface-hover);"
        >
          <p class="text-[13px] font-medium text-[var(--label-secondary)]">还没有添加好友</p>
          <p class="mt-1 text-[11.5px] text-[var(--label-tertiary)]">
            使用「扫一扫」扫描好友二维码，或点击「加好友」搜索账号
          </p>
        </div>

        <div
          v-for="f in sortedFriends"
          :key="f.id"
          class="group flex items-center justify-between gap-2 rounded-[12px] px-2.5 py-2 transition-colors hover:bg-[var(--surface-hover)]"
        >
          <button
            type="button"
            class="apple-press flex min-w-0 flex-1 items-center gap-2.5 text-left"
            @click="openFriendDirect(f)"
          >
            <Avatar
              :name="f.display_name"
              :color="f.avatar_color"
              :online="store.isOnline(f.id)"
              size="sm"
            />
            <div class="min-w-0 flex-1">
              <div class="truncate text-[13.5px] font-semibold">{{ f.display_name }}</div>
              <div class="truncate text-[11.5px] text-[var(--label-secondary)]">
                @{{ f.username }} · {{ store.isOnline(f.id) ? '在线' : '离线' }}
              </div>
            </div>
          </button>

          <button
            type="button"
            class="apple-press flex h-7 w-7 shrink-0 items-center justify-center rounded-full text-[var(--label-tertiary)] opacity-70 hover:bg-black/5 hover:text-[var(--accent-red)] md:opacity-0 md:group-hover:opacity-100"
            title="删除好友"
            @click.stop="confirmRemoveFriend(f)"
          >
            <UserMinus class="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </div>

    <!-- ================= CONVERSATIONS / BOT CHATS VIEW ================= -->
    <template v-else>
      <!-- Pinned Avatars Row (iMessage style) -->
      <div
        v-if="pinnedConversations.length > 0 && tab === 'chats'"
        class="flex items-center gap-3 overflow-x-auto px-4 pb-3"
        style="border-bottom: 0.5px solid var(--separator);"
      >
        <button
          v-for="c in pinnedConversations"
          :key="`pin-${c.id}`"
          type="button"
          class="apple-press flex w-12 shrink-0 flex-col items-center gap-1"
          @click="handleSelect(c.id)"
        >
          <div
            class="rounded-full p-0.5"
            :style="store.activeConversationId === c.id ? { boxShadow: '0 0 0 2px var(--accent-blue)' } : {}"
          >
            <Avatar
              :name="c.title"
              :color="c.avatar_color"
              :is-bot="c.type === 'direct' && c.peer?.user_type === 'bot'"
              :online="convOnline(c)"
              size="md"
            />
          </div>
          <span class="w-full truncate text-center text-[11px] text-[var(--label-secondary)]">
            {{ c.title }}
          </span>
        </button>
      </div>

      <!-- Conversation List -->
      <div class="flex-1 overflow-y-auto px-2 py-2">
        <div
          v-if="filteredConversations.length === 0"
          class="flex flex-col items-center justify-center px-6 py-12 text-center"
        >
          <p class="text-[13px] font-medium text-[var(--label-secondary)]">还没有会话</p>
          <p class="mt-1 text-[12px] text-[var(--label-tertiary)]">
            点击右上角二维码/加号添加好友，或打开 Agent Studio 接入本地 AI
          </p>
        </div>

        <button
          v-for="c in filteredConversations"
          :key="c.id"
          type="button"
          class="apple-press group mb-0.5 flex w-full items-center gap-3 rounded-[12px] px-2.5 py-2.5 text-left transition-colors"
          :style="store.activeConversationId === c.id
            ? { background: 'var(--surface-active)' }
            : {}"
          @click="handleSelect(c.id)"
        >
          <Avatar
            :name="c.title"
            :color="c.avatar_color"
            :is-bot="c.type === 'direct' && c.peer?.user_type === 'bot'"
            :online="convOnline(c)"
            size="md"
          />

          <div class="min-w-0 flex-1">
            <div class="flex items-center justify-between gap-2">
              <div class="flex min-w-0 items-center gap-1">
                <Users
                  v-if="c.type === 'group'"
                  class="h-3.5 w-3.5 shrink-0 text-[var(--label-tertiary)]"
                  :stroke-width="2"
                />
                <span class="truncate text-[14px] font-semibold tracking-[-0.01em]">
                  {{ c.title }}
                </span>
                <span
                  v-if="c.has_bot"
                  class="shrink-0 rounded-md px-1.5 py-0.5 text-[10px] font-medium"
                  style="background: rgba(88,86,214,0.14); color: var(--accent-indigo);"
                >
                  AI
                </span>
              </div>

              <span
                v-if="store.latestPreviewByConv[c.id]"
                class="tabular-nums shrink-0 text-[11px] text-[var(--label-tertiary)]"
              >
                {{ formatShortTime(store.latestPreviewByConv[c.id].server_ts) }}
              </span>
            </div>

            <div class="mt-0.5 flex items-center justify-between gap-2">
              <p
                class="truncate text-[12.5px]"
                :style="store.typingByConv[c.id]
                  ? { color: 'var(--accent-blue)' }
                  : store.latestPreviewByConv[c.id]?.status === 'failed'
                  ? { color: 'var(--accent-red)' }
                  : { color: 'var(--label-secondary)' }"
              >
                {{ previewText(c.id) }}
              </p>

              <div class="flex shrink-0 items-center gap-1">
                <Pin
                  v-if="c.pinned"
                  class="h-3 w-3 text-[var(--label-tertiary)]"
                  :stroke-width="2"
                />
                <span
                  v-if="(store.unreadByConv[c.id] || 0) > 0"
                  class="tabular-nums flex h-[18px] min-w-[18px] items-center justify-center rounded-full px-1.5 text-[11px] font-semibold text-white"
                  style="background: var(--accent-blue);"
                >
                  {{ store.unreadByConv[c.id] > 99 ? '99+' : store.unreadByConv[c.id] }}
                </span>
              </div>
            </div>
          </div>
        </button>
      </div>
    </template>

    <!-- Bottom Utility Dock -->
    <div
      class="flex items-center justify-between px-3 py-2.5"
      style="border-top: 0.5px solid var(--separator);"
    >
      <button
        type="button"
        class="apple-press flex items-center gap-1.5 rounded-[9px] px-2.5 py-1.5 text-[12px] font-medium text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--label-primary)]"
        title="本地存储与聊天记录导出导入"
        @click="emit('open-backup')"
      >
        <Database class="h-3.5 w-3.5 text-[var(--accent-blue)]" :stroke-width="2" />
        <span>本地记录</span>
      </button>

      <div class="flex items-center gap-1">
        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)]"
          :title="`外观模式：${store.theme}`"
          @click="cycleTheme"
        >
          <Sun v-if="store.theme === 'light'" class="h-4 w-4" :stroke-width="1.9" />
          <Moon v-else-if="store.theme === 'dark'" class="h-4 w-4" :stroke-width="1.9" />
          <Monitor v-else class="h-4 w-4" :stroke-width="1.9" />
        </button>

        <button
          type="button"
          class="apple-press flex h-8 w-8 items-center justify-center rounded-full text-[var(--label-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--accent-red)]"
          title="退出登录"
          @click="store.logout(true)"
        >
          <LogOut class="h-4 w-4" :stroke-width="1.9" />
        </button>
      </div>
    </div>
  </aside>
</template>
