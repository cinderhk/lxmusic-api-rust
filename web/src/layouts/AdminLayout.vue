<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, watch } from 'vue'
import { useRoute } from 'vue-router'
import {
  PanelLeftClose,
  PanelLeftOpen,
  Menu,
  Moon,
  Sun,
  LogOut,
  ChevronRight,
  RefreshCw,
  X,
  UserRound,
  TriangleAlert,
} from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import { pages } from '@/router'
import RouteTabs from './components/RouteTabs.vue'
import AppBrand from '@/components/AppBrand.vue'

const dark = defineModel<boolean>('dark', { required: true })
const route = useRoute()
const { summary, busy, signOut, refresh, offline } = useAdmin()
const mini = ref(false)
const open = ref(false)
let timer: number

function sync() {
  if (!document.hidden && !document.querySelector('dialog[open]')) refresh('accounts', '', true)
}
function closeMenu(e: KeyboardEvent) {
  if (e.key === 'Escape') open.value = false
}
watch(
  () => route.name,
  () => {
    open.value = false
  },
)
onMounted(() => {
  timer = window.setInterval(sync, 15000)
  document.addEventListener('visibilitychange', sync)
  document.addEventListener('keydown', closeMenu)
})
onBeforeUnmount(() => {
  clearInterval(timer)
  document.removeEventListener('visibilitychange', sync)
  document.removeEventListener('keydown', closeMenu)
})
</script>

<template>
  <div id="dashboard" class="shell" :class="{ mini, open }">
    <button
      v-if="open"
      class="menu-overlay"
      aria-label="关闭导航菜单"
      @click="open = false"
    ></button>
    <aside class="sidebar">
      <div class="sidebar-brand">
        <AppBrand /><button class="icon-button mobile" aria-label="关闭导航" @click="open = false">
          <X />
        </button>
      </div>
      <nav aria-label="主导航">
        <RouterLink
          v-for="page in pages"
          :key="page.name"
          :to="page.path"
          :title="page.meta.title"
          :aria-label="page.meta.title"
          @click="open = false"
        >
          <component :is="page.meta.icon" /><span>{{ page.meta.title }}</span>
        </RouterLink>
      </nav>
    </aside>
    <div class="workspace">
      <header class="topbar">
        <button
          class="icon-button desktop"
          :aria-label="mini ? '展开侧栏' : '收起侧栏'"
          :title="mini ? '展开侧栏' : '收起侧栏'"
          @click="mini = !mini"
        >
          <PanelLeftOpen v-if="mini" /><PanelLeftClose v-else />
        </button>
        <button class="icon-button mobile" aria-label="打开导航" @click="open = true">
          <Menu />
        </button>
        <div class="crumb"><span>控制台</span><ChevronRight />{{ route.meta.title }}</div>
        <div class="toolbar">
          <button
            id="refresh"
            class="icon-button"
            aria-label="刷新状态"
            title="刷新状态"
            :disabled="!!busy"
            @click="refresh('accounts', '已更新账号状态')"
          >
            <RefreshCw :class="{ spin: busy === 'accounts' }" />
          </button>
          <button
            class="icon-button"
            :aria-label="dark ? '浅色模式' : '深色模式'"
            :title="dark ? '浅色模式' : '深色模式'"
            @click="dark = !dark"
          >
            <Sun v-if="dark" /><Moon v-else />
          </button>
          <span class="divider"></span>
          <span class="avatar"><UserRound /></span><span class="admin-name">管理员</span>
          <button
            id="logout"
            class="icon-button"
            aria-label="退出后台"
            title="退出后台"
            @click="signOut()"
          >
            <LogOut />
          </button>
        </div>
      </header>
      <RouteTabs />
      <main class="content">
        <p v-if="offline || summary?.reload_failed" role="alert" class="warning">
          <TriangleAlert />{{
            offline ? '状态同步失败，当前显示上次结果。' : '配置重载失败，请检查 data.db 中的设置。'
          }}
        </p>
        <RouterView />
      </main>
    </div>
  </div>
</template>
