<script setup lang="ts">
import { ref } from 'vue'
import { useImStore } from '@/stores/imStore'
import { Bot, ShieldCheck, Zap, ArrowRight, Sparkles } from 'lucide-vue-next'

const store = useImStore()
const mode = ref<'login' | 'register'>('login')
const account = ref('')
const username = ref('')
const displayName = ref('')
const email = ref('')
const password = ref('')
const loading = ref(false)
const error = ref('')

async function submit() {
  error.value = ''
  loading.value = true
  try {
    if (mode.value === 'login') {
      await store.login(account.value.trim(), password.value)
    } else {
      await store.register({
        username: username.value.trim(),
        display_name: displayName.value.trim() || username.value.trim(),
        email: email.value.trim() || undefined,
        password: password.value,
      })
    }
  } catch (e: any) {
    error.value = e?.message || '操作失败，请检查输入'
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <div class="pt-safe pb-safe relative flex h-full w-full items-center justify-center overflow-auto px-4 py-8"
       style="background: radial-gradient(circle at 20% 20%, rgba(0,122,255,0.12), transparent 45%), radial-gradient(circle at 80% 80%, rgba(175,82,222,0.12), transparent 45%), var(--surface-app);">
    <div class="apple-sheet w-full max-w-[420px] p-6 sm:p-9">
      <!-- Brand Header -->
      <div class="mb-7 flex flex-col items-center text-center">
        <div
          class="mb-4 flex h-14 w-14 items-center justify-center rounded-[16px] text-white shadow-md"
          style="background: linear-gradient(145deg, #007AFF, #5856D6);"
        >
          <Sparkles class="h-7 w-7" :stroke-width="1.8" />
        </div>
        <h1 class="text-[24px] font-semibold tracking-tight">PancakeIM</h1>
        <p class="mt-1 text-[13px] text-[var(--label-secondary)]">
          高性能极简中继 IM · 原生本地 AI Agent SDK
        </p>
      </div>

      <!-- Segmented Switch -->
      <div
        class="mb-6 grid grid-cols-2 rounded-[10px] p-1"
        style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
      >
        <button
          type="button"
          class="apple-press rounded-[8px] py-1.5 text-[13px] font-medium transition-all"
          :style="mode === 'login'
            ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 3px rgba(0,0,0,0.08)', color: 'var(--label-primary)' }
            : { color: 'var(--label-secondary)' }"
          @click="mode = 'login'; error = ''"
        >
          登录账号
        </button>
        <button
          type="button"
          class="apple-press rounded-[8px] py-1.5 text-[13px] font-medium transition-all"
          :style="mode === 'register'
            ? { background: 'var(--surface-elevated)', boxShadow: '0 1px 3px rgba(0,0,0,0.08)', color: 'var(--label-primary)' }
            : { color: 'var(--label-secondary)' }"
          @click="mode = 'register'; error = ''"
        >
          开放注册
        </button>
      </div>

      <form class="space-y-3.5" @submit.prevent="submit">
        <template v-if="mode === 'login'">
          <div>
            <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">用户名或邮箱</label>
            <input
              v-model="account"
              type="text"
              required
              autocomplete="username"
              placeholder="例如 alice 或 alice@example.com"
              class="w-full rounded-[11px] px-3.5 py-2.5 text-[16px] outline-none transition-shadow focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[14px]"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
            />
          </div>
        </template>

        <template v-else>
          <div class="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <div>
              <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">用户名 (唯一)</label>
              <input
                v-model="username"
                type="text"
                required
                pattern="[a-zA-Z0-9_]{3,32}"
                placeholder="alice_dev"
                class="w-full rounded-[11px] px-3 py-2.5 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[14px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              />
            </div>
            <div>
              <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">昵称</label>
              <input
                v-model="displayName"
                type="text"
                required
                placeholder="Alice"
                class="w-full rounded-[11px] px-3 py-2.5 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[14px]"
                style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
              />
            </div>
          </div>
          <div>
            <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">邮箱（可选）</label>
            <input
              v-model="email"
              type="email"
              placeholder="alice@example.com"
              class="w-full rounded-[11px] px-3.5 py-2.5 text-[16px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40 sm:text-[14px]"
              style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
            />
          </div>
        </template>

        <div>
          <label class="mb-1 block text-[12px] font-medium text-[var(--label-secondary)]">密码</label>
          <input
            v-model="password"
            type="password"
            required
            minlength="6"
            autocomplete="current-password"
            placeholder="至少 6 位字符"
            class="w-full rounded-[11px] px-3.5 py-2.5 text-[14px] outline-none focus:ring-2 focus:ring-[var(--accent-blue)]/40"
            style="background: var(--surface-subtle); border: 0.5px solid var(--separator);"
          />
        </div>

        <p
          v-if="error"
          class="rounded-[10px] px-3 py-2 text-[12.5px]"
          style="background: rgba(255,59,48,0.1); color: var(--accent-red);"
        >
          {{ error }}
        </p>

        <button
          type="submit"
          :disabled="loading"
          class="apple-press mt-2 flex w-full items-center justify-center gap-2 rounded-[12px] py-2.5 text-[14.5px] font-medium text-white disabled:opacity-50"
          style="background: var(--accent-blue);"
        >
          <span>{{ loading ? '请稍候…' : mode === 'login' ? '进入 PancakeIM' : '创建账号并进入' }}</span>
          <ArrowRight v-if="!loading" class="h-4 w-4" :stroke-width="2" />
        </button>
      </form>

      <!-- Architectural Highlights -->
      <div class="mt-6 grid grid-cols-3 gap-2 pt-5" style="border-top: 0.5px solid var(--separator);">
        <div class="flex flex-col items-center text-center">
          <ShieldCheck class="mb-1 h-4 w-4 text-[var(--accent-green)]" :stroke-width="1.8" />
          <span class="text-[11px] text-[var(--label-secondary)]">记录仅存本地</span>
        </div>
        <div class="flex flex-col items-center text-center">
          <Zap class="mb-1 h-4 w-4 text-[var(--accent-blue)]" :stroke-width="1.8" />
          <span class="text-[11px] text-[var(--label-secondary)]">Laravel Rust 引擎</span>
        </div>
        <div class="flex flex-col items-center text-center">
          <Bot class="mb-1 h-4 w-4 text-[var(--accent-indigo)]" :stroke-width="1.8" />
          <span class="text-[11px] text-[var(--label-secondary)]">本地 Agent SDK</span>
        </div>
      </div>
    </div>
  </div>
</template>
