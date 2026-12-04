import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'
import tailwindcss from '@tailwindcss/vite'
import { fileURLToPath, URL } from 'node:url'

const apiTarget = process.env.VITE_API_TARGET || 'http://127.0.0.1:9000'
const wsTarget = process.env.VITE_WS_TARGET || 'ws://127.0.0.1:9000'

export default defineConfig({
  plugins: [vue(), tailwindcss()],
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/api': {
        target: apiTarget,
        changeOrigin: true,
      },
      '/bot': {
        target: apiTarget,
        changeOrigin: true,
        ws: true,
      },
      '/sdk': {
        target: apiTarget,
        changeOrigin: true,
      },
      '/agent-guide.md': {
        target: apiTarget,
        changeOrigin: true,
      },
      '/llms.txt': {
        target: apiTarget,
        changeOrigin: true,
      },
      '/ws': {
        target: wsTarget,
        ws: true,
      },
    },
  },
  build: {
    target: 'es2022',
    minify: 'esbuild',
    rollupOptions: {
      output: {
        manualChunks: {
          vue: ['vue', 'pinia'],
          storage: ['dexie'],
          markdown: ['marked', 'dompurify'],
        },
      },
    },
  },
})
