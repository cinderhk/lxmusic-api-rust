<script setup lang="ts">
import { ref, watch } from 'vue'
import { Moon, Sun, CircleCheck, CircleAlert } from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import LoginView from '@/views/login/LoginView.vue'
import AdminLayout from '@/layouts/AdminLayout.vue'
import AppBrand from '@/components/AppBrand.vue'

const { summary, lockedUntil, toast } = useAdmin()

const props = defineProps<{ wait: number }>()
if (props.wait) lockedUntil.value = Date.now() + props.wait * 1000
const dark = ref(false)
try {
  dark.value = localStorage.getItem('lx:theme') === 'dark'
} catch {
  /* blocked storage */
}
watch(
  dark,
  (value) => {
    const theme = value ? 'dark' : 'light'
    document.documentElement.dataset.theme = theme
    try {
      localStorage.setItem('lx:theme', theme)
    } catch {
      /* optional preference */
    }
  },
  { immediate: true },
)
</script>

<template>
  <div v-if="!summary" class="landing">
    <header>
      <AppBrand /><button
        class="icon-button"
        :aria-label="dark ? '浅色模式' : '深色模式'"
        @click="dark = !dark"
      >
        <Sun v-if="dark" /><Moon v-else />
      </button>
    </header>
    <LoginView />
  </div>
  <AdminLayout v-else v-model:dark="dark" />
  <Transition name="fade">
    <div v-if="toast" class="toast" :class="{ bad: toast.error }" role="status">
      <CircleAlert v-if="toast.error" /><CircleCheck v-else />{{ toast.text }}
    </div>
  </Transition>
</template>
