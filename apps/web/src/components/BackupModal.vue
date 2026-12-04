<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import { formatBytes } from '@/utils/markdown'
import {
  Database,
  Download,
  HardDrive,
  ShieldCheck,
  Trash2,
  Upload,
  X,
} from 'lucide-vue-next'

const emit = defineEmits<{ (e: 'close'): void }>()
const store = useImStore()

const stats = ref({ messageCount: 0, blobCount: 0, blobBytes: 0, estimatedJsonBytes: 0 })
const includeBlobs = ref(true)
const fileInput = ref<HTMLInputElement | null>(null)
const busy = ref(false)
const importReport = ref<string | null>(null)

async function refreshStats() {
  stats.value = await store.fetchLocalStats()
}

async function doExport() {
  busy.value = true
  try {
    await store.exportBackupFile(includeBlobs.value)
  } finally {
    busy.value = false
  }
}

async function onImportFile(e: Event) {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  if (!file) return
  busy.value = true
  importReport.value = null
  try {
    const res = await store.importBackupFile(file)
    importReport.value = `导入完成：新增 ${res.importedMessages} 条消息、${res.importedBlobs} 个本地附件，自动跳过重复 ${res.skippedDuplicates} 条。`
    await refreshStats()
  } catch (err: any) {
    importReport.value = `导入失败：${err?.message || '文件格式不正确'}`
  } finally {
    busy.value = false
    input.value = ''
  }
}

async function clearAll() {
  if (!window.confirm('确定清空当前浏览器中保存的所有聊天记录与本地缓存文件吗？服务器不保存历史记录，建议先导出备份！')) {
    return
  }
  await store.wipeLocalStorage()
  await refreshStats()
}

onMounted(refreshStats)
</script>

<template>
  <div class="fixed inset-0 z-50 flex items-end justify-center bg-black/35 p-0 backdrop-blur-sm sm:items-center sm:p-4" @click.self="emit('close')">
    <div class="apple-sheet apple-sheet-mobile sheet-card pb-safe w-full max-w-[500px] overflow-hidden">
      <div class="flex justify-center pt-2 sm:hidden">
        <div class="h-1 w-10 rounded-full" style="background: var(--separator-strong);" />
      </div>
      <div class="flex items-center justify-between px-5 py-3.5 sm:py-4" style="border-bottom: 0.5px solid var(--separator);">
        <div class="flex items-center gap-2.5">
          <div class="flex h-9 w-9 items-center justify-center rounded-[11px] text-white" style="background: linear-gradient(145deg, #007AFF, #34C759);">
            <Database class="h-5 w-5" :stroke-width="1.9" />
          </div>
          <div>
            <h2 class="text-[15.5px] font-semibold">本地存储与聊天记录备份</h2>
            <p class="text-[11.5px] text-[var(--label-secondary)]">IndexedDB 端侧存储 · 服务端不留存长期历史</p>
          </div>
        </div>
        <button type="button" class="apple-press flex h-7 w-7 items-center justify-center rounded-full hover:bg-[var(--surface-hover)]" @click="emit('close')">
          <X class="h-4 w-4" />
        </button>
      </div>

      <div class="space-y-4 p-5">
        <!-- Privacy Notice -->
        <div class="flex items-start gap-2.5 rounded-[13px] p-3 text-[12.5px] text-[var(--label-secondary)]" style="background: rgba(52,199,89,0.09);">
          <ShieldCheck class="mt-0.5 h-4 w-4 shrink-0 text-[var(--accent-green)]" />
          <span>
            PancakeIM 服务器仅保留账号/群组元数据及离线暂存队列（收件确认后立即删除），所有聊天记录与文件均保存在当前浏览器的 IndexedDB 中。
          </span>
        </div>

        <!-- Storage Metrics -->
        <div class="grid grid-cols-3 gap-2.5">
          <div class="rounded-[12px] p-3 text-center" style="background: var(--surface-subtle);">
            <div class="tabular-nums text-[18px] font-semibold">{{ stats.messageCount }}</div>
            <div class="mt-0.5 text-[11px] text-[var(--label-secondary)]">本地消息数</div>
          </div>
          <div class="rounded-[12px] p-3 text-center" style="background: var(--surface-subtle);">
            <div class="tabular-nums text-[18px] font-semibold">{{ stats.blobCount }}</div>
            <div class="mt-0.5 text-[11px] text-[var(--label-secondary)]">本地缓存文件</div>
          </div>
          <div class="rounded-[12px] p-3 text-center" style="background: var(--surface-subtle);">
            <div class="tabular-nums text-[18px] font-semibold">
              {{ formatBytes(stats.estimatedJsonBytes + stats.blobBytes) }}
            </div>
            <div class="mt-0.5 text-[11px] text-[var(--label-secondary)]">占用空间</div>
          </div>
        </div>

        <!-- Export / Import Controls -->
        <div class="space-y-2.5">
          <label class="flex cursor-pointer items-center gap-2 text-[12.5px] text-[var(--label-secondary)]">
            <input v-model="includeBlobs" type="checkbox" class="h-4 w-4 accent-[var(--accent-blue)]" />
            <span>导出时一并打包本地已缓存的图片与附件</span>
          </label>

          <div class="grid grid-cols-2 gap-2.5">
            <button
              type="button"
              :disabled="busy"
              class="apple-press flex items-center justify-center gap-2 rounded-[12px] py-2.5 text-[13.5px] font-medium text-white disabled:opacity-50"
              style="background: var(--accent-blue);"
              @click="doExport"
            >
              <Download class="h-4 w-4" :stroke-width="2" />
              导出全部记录
            </button>

            <input ref="fileInput" type="file" accept=".json,.pancake.json" class="hidden" @change="onImportFile" />
            <button
              type="button"
              :disabled="busy"
              class="apple-press flex items-center justify-center gap-2 rounded-[12px] py-2.5 text-[13.5px] font-medium disabled:opacity-50"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator-strong);"
              @click="fileInput?.click()"
            >
              <Upload class="h-4 w-4 text-[var(--accent-blue)]" :stroke-width="2" />
              导入记录并合并
            </button>
          </div>

          <p
            v-if="importReport"
            class="rounded-[10px] px-3 py-2 text-[12px]"
            style="background: var(--surface-subtle); color: var(--label-primary);"
          >
            {{ importReport }}
          </p>
        </div>

        <!-- Danger Zone -->
        <div class="pt-3" style="border-top: 0.5px solid var(--separator);">
          <button
            type="button"
            class="apple-press flex w-full items-center justify-center gap-1.5 rounded-[11px] py-2 text-[13px] font-medium"
            style="background: rgba(255,59,48,0.08); color: var(--accent-red);"
            @click="clearAll"
          >
            <Trash2 class="h-4 w-4" />
            清空当前浏览器所有本地聊天记录
          </button>
          <p class="mt-1.5 flex items-center justify-center gap-1 text-[11px] text-[var(--label-tertiary)]">
            <HardDrive class="h-3 w-3" />
            数据按账号独立隔离存储于 IndexedDB (PancakeIM_u_{{ store.user?.id }})
          </p>
        </div>
      </div>
    </div>
  </div>
</template>
