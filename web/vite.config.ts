import { fileURLToPath, URL } from 'node:url'
import { defineConfig } from 'vite'
import vue from '@vitejs/plugin-vue'

export default defineConfig({
  plugins: [vue()],
  resolve: { alias: { '@': fileURLToPath(new URL('./src', import.meta.url)) } },
  base: '/admin/',
  build: { target: 'es2020', assetsInlineLimit: 0 },
  server: {
    proxy: { '/admin/api': 'http://127.0.0.1:10000', '/health': 'http://127.0.0.1:10000' },
  },
})
