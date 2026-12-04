<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import QRCode from 'qrcode'
import jsQR from 'jsqr'
import { useImStore } from '@/stores/imStore'
import { api } from '@/services/api'
import { copyToClipboard } from '@/utils/markdown'
import Avatar from './Avatar.vue'
import type { UserProfile } from '@/types/im'
import {
  Camera,
  Check,
  Copy,
  Download,
  Image as ImageIcon,
  Loader2,
  MessageSquare,
  QrCode as QrCodeIcon,
  RefreshCw,
  ScanLine,
  UserPlus,
  Video,
  X,
} from 'lucide-vue-next'

const props = defineProps<{
  initialTab?: 'my-qr' | 'scan'
  initialQr?: string | null
}>()

const emit = defineEmits<{
  (e: 'close'): void
  (e: 'chat-opened'): void
}>()

const store = useImStore()
const tab = ref<'my-qr' | 'scan'>(props.initialQr ? 'scan' : props.initialTab || 'my-qr')

// --- My QR Code State ---
const myQrCode = ref('')
const qrDataUrl = ref('')
const loadingMyQr = ref(false)
const resettingQr = ref(false)
const linkCopied = ref(false)

const shareLink = computed(() => {
  if (!myQrCode.value) return ''
  return `${location.origin}/?add_friend=${encodeURIComponent(myQrCode.value)}`
})

// --- Scan / Preview State ---
const canLiveCamera = computed(
  () => typeof window !== 'undefined' && window.isSecureContext && Boolean(navigator.mediaDevices?.getUserMedia)
)
const videoRef = ref<HTMLVideoElement | null>(null)
const captureInputRef = ref<HTMLInputElement | null>(null)
const albumInputRef = ref<HTMLInputElement | null>(null)
const cameraActive = ref(false)
const decoding = ref(false)
const manualInput = ref('')
const scanError = ref('')

const scannedPreview = ref<{
  user: UserProfile
  is_friend: boolean
  is_self: boolean
  qr_code: string
} | null>(null)
const greetingMsg = ref('')
const sendingReq = ref(false)
const reqSent = ref(false)

let mediaStream: MediaStream | null = null
let scanLoopTimer: number | null = null

async function loadMyQr() {
  loadingMyQr.value = true
  try {
    const res = await api.getMyQrCode()
    myQrCode.value = res.qr_code
    await renderQrImage()
  } catch (e: any) {
    store.showToast(e?.message || '获取二维码失败')
  } finally {
    loadingMyQr.value = false
  }
}

async function renderQrImage() {
  if (!shareLink.value) return
  qrDataUrl.value = await QRCode.toDataURL(shareLink.value, {
    width: 300,
    margin: 2,
    errorCorrectionLevel: 'M',
    color: {
      dark: '#111111',
      light: '#FFFFFF',
    },
  })
}

async function handleResetQr() {
  if (!window.confirm('重置后，旧的二维码截图和加好友链接将立即失效，确定重置吗？')) return
  resettingQr.value = true
  try {
    const res = await api.resetMyQrCode()
    myQrCode.value = res.qr_code
    await renderQrImage()
    store.showToast('二维码已重置，旧二维码已失效')
  } catch (e: any) {
    store.showToast(e?.message || '重置失败')
  } finally {
    resettingQr.value = false
  }
}

async function copyShareLink() {
  if (!shareLink.value) return
  const ok = await copyToClipboard(shareLink.value)
  if (ok) {
    linkCopied.value = true
    store.showToast('已复制加好友链接')
    window.setTimeout(() => (linkCopied.value = false), 1800)
  } else {
    store.showToast('复制失败，请长按链接手动复制')
  }
}

async function downloadQrCard() {
  if (!qrDataUrl.value || !store.user) return
  const canvas = document.createElement('canvas')
  canvas.width = 680
  canvas.height = 840
  const ctx = canvas.getContext('2d')
  if (!ctx) return

  // Clean white card background
  ctx.fillStyle = '#FFFFFF'
  ctx.fillRect(0, 0, canvas.width, canvas.height)

  // Avatar circle
  ctx.fillStyle = store.user.avatar_color || '#007AFF'
  ctx.beginPath()
  ctx.arc(110, 110, 46, 0, Math.PI * 2)
  ctx.fill()

  ctx.fillStyle = '#FFFFFF'
  ctx.font = 'bold 38px -apple-system, BlinkMacSystemFont, sans-serif'
  ctx.textAlign = 'center'
  ctx.textBaseline = 'middle'
  ctx.fillText((store.user.display_name || 'U').slice(0, 1).toUpperCase(), 110, 112)

  // User display name & username
  ctx.textAlign = 'left'
  ctx.fillStyle = '#111111'
  ctx.font = 'bold 34px -apple-system, BlinkMacSystemFont, sans-serif'
  ctx.fillText(store.user.display_name.slice(0, 16), 178, 96)

  ctx.fillStyle = '#6E6E73'
  ctx.font = '24px -apple-system, BlinkMacSystemFont, sans-serif'
  ctx.fillText(`@${store.user.username}`, 178, 134)

  // Draw QR code image centered
  const img = new Image()
  await new Promise<void>((resolve, reject) => {
    img.onload = () => resolve()
    img.onerror = () => reject(new Error('QR load failed'))
    img.src = qrDataUrl.value
  })
  ctx.drawImage(img, 90, 190, 500, 500)

  // Footer caption
  ctx.textAlign = 'center'
  ctx.fillStyle = '#8E8E93'
  ctx.font = '22px -apple-system, BlinkMacSystemFont, sans-serif'
  ctx.fillText('扫一扫上面的二维码图案，加我为 PancakeIM 好友', 340, 755)

  const url = canvas.toDataURL('image/png')
  const a = document.createElement('a')
  a.href = url
  a.download = `pancakeim-qrcode-${store.user.username}.png`
  a.click()
  store.showToast('二维码名片已保存')
}

// --- Camera & Image QR Decoding ---
function stopCamera() {
  if (scanLoopTimer) {
    window.clearTimeout(scanLoopTimer)
    scanLoopTimer = null
  }
  if (mediaStream) {
    mediaStream.getTracks().forEach((t) => t.stop())
    mediaStream = null
  }
  cameraActive.value = false
}

async function startLiveCamera() {
  scanError.value = ''
  if (!canLiveCamera.value) {
    scanError.value = '当前非 HTTPS 环境浏览器限制实时视频流，请点击下方「拍照识别」或「相册识图」'
    return
  }
  try {
    mediaStream = await navigator.mediaDevices.getUserMedia({
      video: { facingMode: { ideal: 'environment' }, width: { ideal: 720 }, height: { ideal: 720 } },
      audio: false,
    })
    cameraActive.value = true
    await new Promise((r) => setTimeout(r, 60))
    if (videoRef.value) {
      videoRef.value.srcObject = mediaStream
      await videoRef.value.play()
      scheduleFrameDecode()
    }
  } catch {
    cameraActive.value = false
    scanError.value = '无法访问摄像头权限，请使用下方「拍照识别」或「相册选图」'
  }
}

function scheduleFrameDecode() {
  if (!cameraActive.value || !videoRef.value) return
  const video = videoRef.value
  if (video.readyState >= video.HAVE_ENOUGH_DATA && video.videoWidth > 0) {
    const canvas = document.createElement('canvas')
    const scale = Math.min(1, 640 / Math.max(video.videoWidth, video.videoHeight))
    canvas.width = Math.floor(video.videoWidth * scale)
    canvas.height = Math.floor(video.videoHeight * scale)
    const ctx = canvas.getContext('2d')
    if (ctx) {
      ctx.drawImage(video, 0, 0, canvas.width, canvas.height)
      const imageData = ctx.getImageData(0, 0, canvas.width, canvas.height)
      const hit = jsQR(imageData.data, imageData.width, imageData.height, {
        inversionAttempts: 'attemptBoth',
      })
      if (hit?.data) {
        stopCamera()
        void resolveQrRaw(hit.data)
        return
      }
    }
  }
  scanLoopTimer = window.setTimeout(scheduleFrameDecode, 180)
}

async function decodeImageFile(file: File): Promise<string | null> {
  const bitmapUrl = URL.createObjectURL(file)
  try {
    const img = new Image()
    await new Promise<void>((resolve, reject) => {
      img.onload = () => resolve()
      img.onerror = () => reject(new Error('图片加载失败'))
      img.src = bitmapUrl
    })

    // Try multiple target resolutions so high-res phone camera photos & small screenshots both decode fast
    for (const maxDim of [1000, 1600, 600]) {
      const scale = Math.min(1, maxDim / Math.max(img.naturalWidth || img.width, img.naturalHeight || img.height))
      const w = Math.max(1, Math.floor((img.naturalWidth || img.width) * scale))
      const h = Math.max(1, Math.floor((img.naturalHeight || img.height) * scale))
      const canvas = document.createElement('canvas')
      canvas.width = w
      canvas.height = h
      const ctx = canvas.getContext('2d')
      if (!ctx) continue
      ctx.drawImage(img, 0, 0, w, h)
      const imageData = ctx.getImageData(0, 0, w, h)
      const code = jsQR(imageData.data, w, h, { inversionAttempts: 'attemptBoth' })
      if (code?.data) return code.data
    }
    return null
  } finally {
    URL.revokeObjectURL(bitmapUrl)
  }
}

async function onImageSelected(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file) return

  scanError.value = ''
  decoding.value = true
  try {
    const raw = await decodeImageFile(file)
    if (!raw) {
      scanError.value = '未在图片中识别到有效二维码，请确保二维码清晰完整'
      return
    }
    await resolveQrRaw(raw)
  } catch (err: any) {
    scanError.value = err?.message || '二维码识别失败'
  } finally {
    decoding.value = false
  }
}

async function resolveQrRaw(raw: string) {
  const trimmed = raw.trim()
  if (!trimmed) return
  scanError.value = ''
  decoding.value = true
  reqSent.value = false
  try {
    const res = await api.previewQrCode(trimmed)
    scannedPreview.value = res
    greetingMsg.value = `我是 ${store.user?.display_name || ''}，通过扫一扫添加你为好友`
  } catch (err: any) {
    scanError.value = err?.message || '无效或已过期的好友二维码'
  } finally {
    decoding.value = false
  }
}

async function confirmAddByQr() {
  if (!scannedPreview.value) return
  sendingReq.value = true
  try {
    const res = await store.sendFriendRequest({
      qr_code: scannedPreview.value.qr_code,
      message: greetingMsg.value.trim(),
    })
    if (res.conversation) {
      await store.selectConversation(res.conversation.id)
      emit('chat-opened')
      emit('close')
    } else {
      reqSent.value = true
    }
  } catch (err: any) {
    scanError.value = err?.message || '发送好友申请失败'
  } finally {
    sendingReq.value = false
  }
}

async function openFriendChat() {
  if (!scannedPreview.value) return
  await store.startDirectChat(scannedPreview.value.user.id)
  emit('chat-opened')
  emit('close')
}

function resetScanView() {
  scannedPreview.value = null
  scanError.value = ''
  reqSent.value = false
}

watch(tab, (next) => {
  if (next !== 'scan') {
    stopCamera()
  }
})

onMounted(() => {
  void loadMyQr()
  if (props.initialQr) {
    tab.value = 'scan'
    void resolveQrRaw(props.initialQr)
  }
})

onBeforeUnmount(() => {
  stopCamera()
})
</script>

<template>
  <div
    class="fixed inset-0 z-50 flex items-end justify-center bg-black/40 p-0 backdrop-blur-sm sm:items-center sm:p-4"
    @click.self="emit('close')"
  >
    <div
      class="apple-sheet apple-sheet-mobile sheet-card pb-safe flex max-h-[90dvh] w-full max-w-[440px] flex-col overflow-hidden sm:max-h-[85vh]"
    >
      <!-- Mobile Grabber -->
      <div class="flex justify-center pt-2 sm:hidden">
        <div class="h-1 w-10 rounded-full" style="background: var(--separator-strong);" />
      </div>

      <!-- Header -->
      <div
        class="flex items-center justify-between px-5 py-3.5"
        style="border-bottom: 0.5px solid var(--separator);"
      >
        <div class="flex items-center gap-2">
          <QrCodeIcon class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
          <h2 class="text-[15.5px] font-semibold">二维码名片与扫一扫</h2>
        </div>
        <button
          type="button"
          class="apple-press flex h-7 w-7 items-center justify-center rounded-full hover:bg-[var(--surface-hover)]"
          @click="emit('close')"
        >
          <X class="h-4 w-4" />
        </button>
      </div>

      <!-- Segmented Switch -->
      <div class="px-5 pt-3.5">
        <div
          class="grid grid-cols-2 rounded-[10px] p-1 text-[13px] font-medium"
          style="background: var(--surface-subtle);"
        >
          <button
            type="button"
            class="apple-press flex items-center justify-center gap-1.5 rounded-[8px] py-1.5"
            :style="tab === 'my-qr'
              ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
              : { color: 'var(--label-secondary)' }"
            @click="tab = 'my-qr'"
          >
            <QrCodeIcon class="h-3.5 w-3.5" />
            我的二维码
          </button>
          <button
            type="button"
            class="apple-press flex items-center justify-center gap-1.5 rounded-[8px] py-1.5"
            :style="tab === 'scan'
              ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 2px rgba(0,0,0,0.08)' }
              : { color: 'var(--label-secondary)' }"
            @click="tab = 'scan'"
          >
            <ScanLine class="h-3.5 w-3.5" />
            扫一扫加好友
          </button>
        </div>
      </div>

      <!-- TAB 1: MY QR CODE CARD -->
      <div v-if="tab === 'my-qr'" class="flex-1 overflow-y-auto px-5 py-4">
        <div
          class="flex flex-col items-center rounded-[20px] p-5 text-center"
          style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
        >
          <div v-if="store.user" class="mb-4 flex w-full items-center gap-3 text-left">
            <Avatar :name="store.user.display_name" :color="store.user.avatar_color" :show-status="false" size="md" />
            <div class="min-w-0">
              <div class="truncate text-[15px] font-semibold">{{ store.user.display_name }}</div>
              <div class="truncate text-[12px] text-[var(--label-secondary)]">@{{ store.user.username }}</div>
            </div>
          </div>

          <div
            class="flex h-[236px] w-[236px] items-center justify-center rounded-[18px] bg-white p-3 shadow-xs"
            style="border: 0.5px solid rgba(0,0,0,0.08);"
          >
            <Loader2 v-if="loadingMyQr" class="h-7 w-7 animate-spin text-[var(--accent-blue)]" />
            <img
              v-else-if="qrDataUrl"
              :src="qrDataUrl"
              alt="我的好友二维码"
              class="h-full w-full rounded-[10px] object-contain select-none"
            />
          </div>

          <p class="mt-3.5 text-[12px] text-[var(--label-secondary)]">
            扫一扫二维码图案（支持本应用扫一扫或系统相机直接扫码）
          </p>
        </div>

        <div class="mt-4 grid grid-cols-2 gap-2.5">
          <button
            type="button"
            :disabled="!qrDataUrl"
            class="apple-press flex items-center justify-center gap-1.5 rounded-[12px] py-2.5 text-[13px] font-medium text-white disabled:opacity-40"
            style="background: var(--accent-blue);"
            @click="downloadQrCard"
          >
            <Download class="h-4 w-4" :stroke-width="2" />
            保存二维码名片
          </button>

          <button
            type="button"
            :disabled="!shareLink"
            class="apple-press flex items-center justify-center gap-1.5 rounded-[12px] py-2.5 text-[13px] font-medium disabled:opacity-40"
            style="background: var(--surface-subtle); border: 0.5px solid var(--separator-strong);"
            @click="copyShareLink"
          >
            <Check v-if="linkCopied" class="h-4 w-4 text-[var(--accent-green)]" />
            <Copy v-else class="h-4 w-4 text-[var(--accent-blue)]" />
            {{ linkCopied ? '已复制链接' : '复制加好友链接' }}
          </button>
        </div>

        <button
          type="button"
          :disabled="resettingQr"
          class="apple-press mt-2.5 flex w-full items-center justify-center gap-1.5 rounded-[11px] py-2 text-[12px] text-[var(--label-secondary)] hover:bg-[var(--surface-hover)]"
          @click="handleResetQr"
        >
          <RefreshCw :class="['h-3.5 w-3.5', resettingQr ? 'animate-spin' : '']" />
          重置二维码（使旧截图失效）
        </button>
      </div>

      <!-- TAB 2: SCAN QR CODE / RECOGNIZE PHOTO -->
      <div v-else class="flex-1 overflow-y-auto px-5 py-4">
        <!-- Scanned User Card Preview -->
        <div
          v-if="scannedPreview"
          class="space-y-4 rounded-[20px] p-5"
          style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
        >
          <div class="flex items-center gap-3.5">
            <Avatar
              :name="scannedPreview.user.display_name"
              :color="scannedPreview.user.avatar_color"
              :show-status="false"
              size="lg"
            />
            <div class="min-w-0 flex-1">
              <div class="truncate text-[16px] font-semibold">{{ scannedPreview.user.display_name }}</div>
              <div class="truncate text-[12.5px] text-[var(--label-secondary)]">
                @{{ scannedPreview.user.username }}
              </div>
              <p v-if="scannedPreview.user.bio" class="mt-1 text-[12px] text-[var(--label-tertiary)]">
                {{ scannedPreview.user.bio }}
              </p>
            </div>
          </div>

          <div
            v-if="scannedPreview.is_self"
            class="rounded-[12px] px-3.5 py-2.5 text-center text-[13px] text-[var(--label-secondary)]"
            style="background: var(--surface-subtle);"
          >
            这是你自己的二维码名片
          </div>

          <button
            v-else-if="scannedPreview.is_friend"
            type="button"
            class="apple-press flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[14px] font-medium text-white"
            style="background: var(--accent-blue);"
            @click="openFriendChat"
          >
            <MessageSquare class="h-4 w-4" />
            已是好友，立即发消息
          </button>

          <div v-else-if="reqSent" class="space-y-2 text-center">
            <div
              class="rounded-[12px] px-3.5 py-2.5 text-[13px] font-medium text-[var(--accent-green)]"
              style="background: rgba(52,199,89,0.12);"
            >
              好友申请已发送，等待对方通过验证
            </div>
          </div>

          <div v-else class="space-y-3">
            <div>
              <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">
                验证消息（对方将在「好友 → 新的朋友」中看到）
              </label>
              <input
                v-model="greetingMsg"
                type="text"
                maxlength="100"
                placeholder="输入打招呼验证信息…"
                class="w-full rounded-[11px] px-3 py-2 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[13.5px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              />
            </div>

            <button
              type="button"
              :disabled="sendingReq"
              class="apple-press flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[14px] font-medium text-white disabled:opacity-45"
              style="background: var(--accent-blue);"
              @click="confirmAddByQr"
            >
              <Loader2 v-if="sendingReq" class="h-4 w-4 animate-spin" />
              <UserPlus v-else class="h-4 w-4" />
              添加到通讯录
            </button>
          </div>

          <button
            type="button"
            class="apple-press w-full py-1.5 text-center text-[12.5px] text-[var(--label-secondary)] hover:text-[var(--label-primary)]"
            @click="resetScanView"
          >
            重新扫码 / 识别其他二维码
          </button>
        </div>

        <!-- Scanner Controls -->
        <div v-else class="space-y-3.5">
          <!-- Hidden file inputs for Camera Photo Capture & Album -->
          <input
            ref="captureInputRef"
            type="file"
            accept="image/*"
            capture="environment"
            class="hidden"
            @change="onImageSelected"
          />
          <input
            ref="albumInputRef"
            type="file"
            accept="image/*"
            class="hidden"
            @change="onImageSelected"
          />

          <!-- Live Camera Viewport (when active) -->
          <div
            v-if="cameraActive"
            class="relative aspect-square w-full overflow-hidden rounded-[20px] bg-black"
          >
            <video ref="videoRef" playsinline muted autoplay class="h-full w-full object-cover" />
            <div class="pointer-events-none absolute inset-8 rounded-[18px] border-2 border-white/75 shadow-[0_0_0_9999px_rgba(0,0,0,0.38)]" />
            <button
              type="button"
              class="apple-press absolute bottom-3 left-1/2 -translate-x-1/2 rounded-full bg-black/65 px-4 py-1.5 text-[12.5px] font-medium text-white backdrop-blur-md"
              @click="stopCamera"
            >
              关闭摄像头
            </button>
          </div>

          <!-- Primary Mobile/Desktop Scan Buttons -->
          <div v-else class="space-y-2.5">
            <div class="grid grid-cols-2 gap-2.5">
              <button
                type="button"
                :disabled="decoding"
                class="apple-press flex flex-col items-center justify-center gap-2 rounded-[16px] p-4 text-center text-white"
                style="background: var(--accent-blue);"
                @click="captureInputRef?.click()"
              >
                <Loader2 v-if="decoding" class="h-6 w-6 animate-spin" />
                <Camera v-else class="h-6 w-6" :stroke-width="1.9" />
                <div>
                  <div class="text-[13.5px] font-semibold">拍照识别二维码</div>
                  <div class="mt-0.5 text-[11px] opacity-85">调起手机后置相机</div>
                </div>
              </button>

              <button
                type="button"
                :disabled="decoding"
                class="apple-press flex flex-col items-center justify-center gap-2 rounded-[16px] p-4 text-center"
                style="background: var(--surface-canvas); border: 0.5px solid var(--separator-strong);"
                @click="albumInputRef?.click()"
              >
                <ImageIcon class="h-6 w-6 text-[var(--accent-blue)]" :stroke-width="1.9" />
                <div>
                  <div class="text-[13.5px] font-semibold">从相册选二维码</div>
                  <div class="mt-0.5 text-[11px] text-[var(--label-secondary)]">识别保存的名片截图</div>
                </div>
              </button>
            </div>

            <button
              v-if="canLiveCamera"
              type="button"
              class="apple-press flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[13px] font-medium"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              @click="startLiveCamera"
            >
              <Video class="h-4 w-4 text-[var(--accent-blue)]" />
              开启实时取景框扫码
            </button>
          </div>

          <!-- Error Banner -->
          <div
            v-if="scanError"
            class="rounded-[12px] px-3.5 py-2.5 text-[12.5px] text-[var(--accent-red)]"
            style="background: rgba(255,59,48,0.1);"
          >
            {{ scanError }}
          </div>

          <!-- Paste Friend Link / QR Token -->
          <div
            class="rounded-[16px] p-3.5"
            style="background: var(--surface-canvas); border: 0.5px solid var(--separator);"
          >
            <div class="mb-2 text-[12px] font-medium text-[var(--label-secondary)]">
              或者粘贴好友分享的加好友链接 / 口令
            </div>
            <div class="flex items-center gap-2">
              <input
                v-model="manualInput"
                type="text"
                placeholder="粘贴加好友链接…"
                class="min-w-0 flex-1 rounded-[10px] px-3 py-2 text-[16px] outline-none sm:text-[13px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
                @keydown.enter.prevent="resolveQrRaw(manualInput)"
              />
              <button
                type="button"
                :disabled="!manualInput.trim() || decoding"
                class="apple-press shrink-0 rounded-[10px] px-3.5 py-2 text-[13px] font-medium text-white disabled:opacity-40"
                style="background: var(--accent-blue);"
                @click="resolveQrRaw(manualInput)"
              >
                识别
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
