<script setup lang="ts">
import { shallowRef, watch } from 'vue'
import { useRoute, useRouter } from 'vue-router'
import { X } from '@lucide/vue'
import { pages } from '@/router'

const route = useRoute()
const router = useRouter()
const home = pages[0]
const tabs = shallowRef([home])

watch(
  () => route.name,
  (name) => {
    const page = pages.find((p) => p.name === name)
    if (page && !tabs.value.includes(page)) tabs.value = [...tabs.value, page]
  },
  { immediate: true },
)

function close(path: string) {
  const index = tabs.value.findIndex((tab) => tab.path === path)
  if (index <= 0) return
  if (route.path === path) router.replace(tabs.value[index - 1].path)
  tabs.value = tabs.value.filter((tab) => tab.path !== path)
}
</script>

<template>
  <nav v-if="tabs.length > 1" class="route-tabs" aria-label="已打开的页面">
    <div v-for="tab in tabs" :key="tab.name" :class="{ current: route.path === tab.path }">
      <RouterLink :to="tab.path">{{ tab.meta.title }}</RouterLink>
      <button v-if="tab !== home" :aria-label="'关闭' + tab.meta.title" @click="close(tab.path)">
        <X />
      </button>
    </div>
  </nav>
</template>

<style scoped>
.route-tabs {
  display: flex;
  gap: 8px;
  padding: 6px var(--gutter);
  overflow-x: auto;
  background: var(--surface);
  border-bottom: 1px solid var(--line);
}
.route-tabs div {
  display: flex;
  align-items: center;
  border-radius: 7px;
  flex-shrink: 0;
  font-size: var(--text-sm);
  color: var(--muted);
}
.route-tabs div:hover {
  background: var(--soft);
}
.route-tabs div.current {
  background: var(--tint);
  color: var(--primary);
}
.route-tabs a {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 32px;
  padding: 0 12px;
  color: inherit;
  text-decoration: none;
}
.current a::before {
  content: '';
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: currentColor;
}
.route-tabs button {
  border-radius: 50%;
  width: 24px;
  height: 24px;
  margin: 0 4px 0 -6px;
}
.route-tabs button:hover {
  background: var(--border);
  color: var(--ink);
}
.route-tabs svg {
  width: 14px;
  height: 14px;
}
@media (max-width: 740px) {
  .route-tabs {
    display: none;
  }
}
</style>
