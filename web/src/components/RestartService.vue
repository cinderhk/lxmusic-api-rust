<script setup lang="ts">
import { computed, onBeforeUnmount, ref, shallowRef } from 'vue'
import { onBeforeRouteLeave } from 'vue-router'
import { CirclePower, LoaderCircle } from '@lucide/vue'
import { ApiError, errorText } from '@/api/http'
import { useAdmin } from '@/composables/useAdmin'
import type { Settings } from '@/types/settings'
import AppModal from './AppModal.vue'

const props = defineProps<{ settings?: Settings; disabled?: boolean; dirty?: boolean }>()
const emit = defineEmits<{ restarted: [settings: Settings] }>()
const { api, busy, notify, refresh } = useAdmin()
const snapshot = shallowRef<Settings>()
const loading = ref(false)
const restarting = computed(() => busy.value === 'restart')
const error = ref('')
let disposed = false
onBeforeRouteLeave(() => !restarting.value)
onBeforeUnmount(() => {
  disposed = true
})

async function open() {
  if (props.dirty) {
    notify('有未保存的修改，请先保存或重新加载设置', true)
    return
  }
  loading.value = true
  error.value = ''
  try {
    snapshot.value =
      props.settings ?? (await api<Settings>('settings', undefined, AbortSignal.timeout(8000)))
  } catch (err) {
    if (!disposed) notify(errorText(err), true)
  } finally {
    loading.value = false
  }
}

async function waitForRestart(previous: Settings) {
  try {
    await api('restart', { revision: previous.revision }, AbortSignal.timeout(8000))
  } catch (err) {
    // A disconnect can hide the acknowledgement. Never repeat the POST.
    if (err instanceof ApiError) throw err
  }
  const deadline = performance.now() + 25000
  while (!disposed && performance.now() < deadline) {
    await new Promise((resolve) => window.setTimeout(resolve, 1000))
    if (disposed) return
    try {
      const next = await api<Settings>('settings', undefined, AbortSignal.timeout(3000))
      if (next.instance_id && next.instance_id !== previous.instance_id) return next
    } catch (err) {
      // A reverse proxy may return a temporary 502 while the service starts.
      if (err instanceof ApiError && err.status < 500) throw err
    }
  }
}

async function restart() {
  if (!snapshot.value || busy.value) return
  busy.value = 'restart'
  try {
    const next = await waitForRestart(snapshot.value)
    if (disposed) return
    if (!next) {
      error.value = '当前地址未能确认服务已恢复，请检查服务日志和反向代理配置。'
      return
    }
    snapshot.value = undefined
    emit('restarted', next)
    notify('服务已重启，当前监听 ' + next.active_listen)
  } catch (err) {
    error.value = errorText(err)
  } finally {
    if (restarting.value) busy.value = ''
    if (!disposed && !snapshot.value) void refresh('accounts', '', true)
  }
}
</script>

<template>
  <button
    type="button"
    class="secondary-button"
    :aria-busy="loading || restarting"
    aria-haspopup="dialog"
    :disabled="disabled || loading || !!busy"
    @click="open"
  >
    <LoaderCircle v-if="loading || restarting" class="spin" /><CirclePower v-else />重启服务
  </button>
  <Teleport to="body">
    <AppModal v-if="snapshot" title="重启服务" :saving="restarting" @close="snapshot = undefined">
      <template #icon><CirclePower /></template>
      <div class="modal-copy">
        <p v-if="error" class="danger" role="alert">{{ error }}</p>
        <p v-else-if="restarting" role="status">正在等待 Rust API 重新启动并恢复连接…</p>
        <template v-else>
          <p>重启期间 API 会短暂中断，已有的媒体代理链接将失效。已保存的账号会保留。</p>
          <p v-if="snapshot.pending.length">
            本次将应用 {{ snapshot.pending.length }} 项待生效设置。
          </p>
        </template>
      </div>
      <div class="tip">
        当前监听 <code>{{ snapshot.active_listen }}</code>
        <template v-if="snapshot.active_listen !== snapshot.values['server.listen']">
          <br />重启后监听 <code>{{ snapshot.values['server.listen'] }}</code>
          <p>请同步修改反向代理的转发目标，直连时请用新地址打开 /admin。</p>
        </template>
      </div>
      <footer>
        <button v-if="!restarting" type="button" @click="snapshot = undefined">
          {{ error ? '关闭' : '取消' }}
        </button>
        <button
          v-if="!error"
          type="button"
          class="destructive"
          :disabled="restarting"
          @click="restart"
        >
          <LoaderCircle v-if="restarting" class="spin" /><CirclePower v-else />{{
            restarting ? '等待恢复' : '确认重启'
          }}
        </button>
      </footer>
    </AppModal>
  </Teleport>
</template>
