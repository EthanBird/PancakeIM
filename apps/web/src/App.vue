<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { useImStore } from '@/stores/imStore'
import AuthView from '@/components/AuthView.vue'
import Sidebar from '@/components/Sidebar.vue'
import ChatCanvas from '@/components/ChatCanvas.vue'
import InspectorPanel from '@/components/InspectorPanel.vue'
import AgentStudioModal from '@/components/AgentStudioModal.vue'
import NewChatModal from '@/components/NewChatModal.vue'
import QrFriendModal from '@/components/QrFriendModal.vue'
import BackupModal from '@/components/BackupModal.vue'
import SpotlightModal from '@/components/SpotlightModal.vue'

const store = useImStore()
const ready = ref(false)
const inspectorOpen = ref(false)
const showAgentStudio = ref(false)
const showNewChat = ref(false)
const showQrModal = ref(false)
const qrModalTab = ref<'my-qr' | 'scan'>('my-qr')
const qrInitialValue = ref<string | null>(null)
const showBackup = ref(false)
const showSpotlight = ref(false)

// iOS-style Master -> Detail stack state on mobile (< 768px)
const isMobile = ref(window.innerWidth < 768)
const mobileShowChat = ref(false)

function updateViewport() {
  isMobile.value = window.innerWidth < 768
}

function openMobileChat() {
  if (isMobile.value) {
    if (!mobileShowChat.value) {
      window.history.pushState({ pancakeChat: true }, '')
    }
    mobileShowChat.value = true
  }
}

function backToMobileList() {
  mobileShowChat.value = false
  inspectorOpen.value = false
}

function handlePopState() {
  if (isMobile.value && mobileShowChat.value) {
    mobileShowChat.value = false
    inspectorOpen.value = false
  }
}

function openQrModal(tab: 'my-qr' | 'scan' = 'my-qr', initialQr: string | null = null) {
  qrModalTab.value = tab
  qrInitialValue.value = initialQr
  showQrModal.value = true
}

// Automatically open chat pane on mobile when user creates a new chat/group/bot chat
watch(
  () => store.activeConversationId,
  (next, prev) => {
    if (isMobile.value && next && prev !== null && next !== prev) {
      openMobileChat()
    }
  }
)

// Auto-open QR Add Friend modal if user opened a deep link (?add_friend=...)
watch(
  [() => store.user, () => store.pendingScanQr],
  ([u, pendingQr]) => {
    if (u && pendingQr) {
      store.pendingScanQr = null
      openQrModal('scan', pendingQr)
    }
  },
  { immediate: true }
)

function handleGlobalKeydown(e: KeyboardEvent) {
  if (!store.user) return
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
    e.preventDefault()
    showSpotlight.value = !showSpotlight.value
  } else if (e.key === 'Escape') {
    if (showSpotlight.value) showSpotlight.value = false
    else if (showQrModal.value) showQrModal.value = false
    else if (showAgentStudio.value) showAgentStudio.value = false
    else if (showNewChat.value) showNewChat.value = false
    else if (showBackup.value) showBackup.value = false
    else if (inspectorOpen.value) inspectorOpen.value = false
    else if (store.activeStreamingMsg && store.activeConversationId) {
      store.abortActiveStream(store.activeConversationId, store.activeStreamingMsg.msg_id)
    }
  }
}

onMounted(async () => {
  window.addEventListener('resize', updateViewport)
  window.addEventListener('popstate', handlePopState)
  window.addEventListener('keydown', handleGlobalKeydown)
  await store.bootstrap()
  ready.value = true
})

onBeforeUnmount(() => {
  window.removeEventListener('resize', updateViewport)
  window.removeEventListener('popstate', handlePopState)
  window.removeEventListener('keydown', handleGlobalKeydown)
})
</script>

<template>
  <div class="relative h-full w-full overflow-hidden">
    <div v-if="!ready" class="flex h-full w-full items-center justify-center text-[13px] text-[var(--label-secondary)]">
      正在初始化 PancakeIM…
    </div>

    <AuthView v-else-if="!store.user" />

    <div v-else class="relative flex h-full w-full overflow-hidden">
      <!-- Left Sidebar: Full-width root screen on mobile when chat closed; fixed 296px column on desktop -->
      <Sidebar
        :class="isMobile && mobileShowChat ? 'hidden' : 'flex'"
        @conversation-selected="openMobileChat"
        @open-new-chat="showNewChat = true"
        @open-qr-modal="(t) => openQrModal(t)"
        @open-agent-studio="showAgentStudio = true"
        @open-backup="showBackup = true"
        @open-spotlight="showSpotlight = true"
      />

      <!-- Center Chat Canvas: Full-width detail screen on mobile when chat open; flex-1 on desktop -->
      <ChatCanvas
        :class="isMobile && !mobileShowChat ? 'hidden' : 'flex'"
        :inspector-open="inspectorOpen"
        :show-mobile-back="isMobile"
        @mobile-back="backToMobileList"
        @toggle-inspector="inspectorOpen = !inspectorOpen"
        @open-new-chat="showNewChat = true"
        @open-agent-studio="showAgentStudio = true"
      />

      <!-- Right Inspector: Slide-over modal drawer on mobile, docked panel on desktop -->
      <InspectorPanel
        v-if="inspectorOpen && store.activeConversation"
        @close="inspectorOpen = false"
        @open-agent-studio="inspectorOpen = false; showAgentStudio = true"
      />
    </div>

    <!-- Apple Sheet Modals (Bottom Sheet on mobile, Centered Sheet on desktop) -->
    <Transition name="sheet">
      <AgentStudioModal
        v-if="showAgentStudio"
        @close="showAgentStudio = false"
        @chat-opened="openMobileChat"
      />
    </Transition>
    <Transition name="sheet">
      <NewChatModal
        v-if="showNewChat"
        @close="showNewChat = false"
        @chat-opened="openMobileChat"
        @open-qr="showNewChat = false; openQrModal('scan')"
      />
    </Transition>
    <Transition name="sheet">
      <QrFriendModal
        v-if="showQrModal"
        :initial-tab="qrModalTab"
        :initial-qr="qrInitialValue"
        @close="showQrModal = false; qrInitialValue = null"
        @chat-opened="openMobileChat"
      />
    </Transition>
    <Transition name="sheet">
      <BackupModal v-if="showBackup" @close="showBackup = false" />
    </Transition>
    <Transition name="sheet">
      <SpotlightModal
        v-if="showSpotlight"
        @close="showSpotlight = false"
        @chat-opened="openMobileChat"
      />
    </Transition>

    <!-- Apple Floating Toast Pill -->
    <Transition name="sheet">
      <div
        v-if="store.toastMessage"
        class="apple-popover pointer-events-none fixed bottom-6 left-1/2 z-50 max-w-[90vw] -translate-x-1/2 truncate rounded-full px-4 py-2 text-[13px] font-medium"
      >
        {{ store.toastMessage }}
      </div>
    </Transition>
  </div>
</template>
