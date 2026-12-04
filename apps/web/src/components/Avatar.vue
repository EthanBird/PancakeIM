<script setup lang="ts">
import { computed } from 'vue'
import { Bot } from 'lucide-vue-next'

const props = withDefaults(
  defineProps<{
    name: string
    color?: string
    isBot?: boolean
    online?: boolean
    size?: 'xs' | 'sm' | 'md' | 'lg' | 'xl'
    showStatus?: boolean
  }>(),
  {
    color: '#007AFF',
    isBot: false,
    online: false,
    size: 'md',
    showStatus: true,
  }
)

const sizeClass = computed(() => {
  switch (props.size) {
    case 'xs': return 'w-6 h-6 text-[10px]'
    case 'sm': return 'w-8 h-8 text-xs'
    case 'md': return 'w-10 h-10 text-sm'
    case 'lg': return 'w-12 h-12 text-base'
    case 'xl': return 'w-16 h-16 text-xl'
  }
})

const dotSizeClass = computed(() => {
  switch (props.size) {
    case 'xs': return 'w-2 h-2 right-0 bottom-0'
    case 'sm': return 'w-2.5 h-2.5 -right-0.5 -bottom-0.5'
    case 'md': return 'w-3 h-3 -right-0.5 -bottom-0.5'
    default: return 'w-3.5 h-3.5 right-0 bottom-0'
  }
})

const initials = computed(() => {
  const clean = (props.name || '?').trim()
  if (!clean) return '?'
  const parts = clean.split(/\s+/)
  if (parts.length >= 2) return (parts[0][0] + parts[1][0]).toUpperCase()
  return clean.slice(0, 2).toUpperCase()
})
</script>

<template>
  <div class="relative inline-flex shrink-0 select-none">
    <div
      :class="[
        sizeClass,
        'flex items-center justify-center font-semibold text-white shadow-xs',
        isBot ? 'rounded-[30%]' : 'rounded-full',
      ]"
      :style="{
        background: isBot
          ? `linear-gradient(145deg, ${color}, #AF52DE)`
          : `linear-gradient(160deg, ${color}, ${color}dd)`,
      }"
    >
      <Bot v-if="isBot && size !== 'xs'" :class="size === 'sm' ? 'w-4 h-4' : 'w-5 h-5'" :stroke-width="1.9" />
      <span v-else class="tracking-tight">{{ initials }}</span>
    </div>

    <span
      v-if="showStatus && online"
      :class="[
        dotSizeClass,
        'absolute rounded-full ring-2 ring-[var(--surface-canvas)]',
      ]"
      :style="{ backgroundColor: isBot ? 'var(--accent-indigo)' : 'var(--accent-green)' }"
      :title="isBot ? 'Agent Socket 已在线' : '在线'"
    />
  </div>
</template>
