<script setup lang="ts">
import { computed, onMounted, onBeforeUnmount, ref, shallowRef } from 'vue'
import { onBeforeRouteLeave } from 'vue-router'
import { AlertCircle, LoaderCircle, Save, FileCog } from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import { errorText } from '@/api/http'
import type { Settings, SettingsValues } from '@/types/settings'
import RestartService from '@/components/RestartService.vue'
import SigningKeys from './SigningKeys.vue'
import { groups } from './fields'

const { api, notify } = useAdmin()
const saved = shallowRef<Settings>()
const form = ref<Record<string, string | number>>({})
const add = ref<string[]>([])
const remove = ref<number[]>([])
const loading = ref(false)
const error = ref('')
const insecure = !window.isSecureContext
const changes = computed(() => {
  const result: SettingsValues = {}
  if (!saved.value) return result
  for (const [key, original] of Object.entries(saved.value.values)) {
    const field = form.value[key]
    const value = Array.isArray(original)
      ? String(field)
          .split(/[\s,，]+/)
          .filter(Boolean)
      : field
    if (JSON.stringify(value) !== JSON.stringify(original)) result[key] = value
  }
  return result
})
const dirty = computed(() =>
  Boolean(add.value.length || remove.value.length || Object.keys(changes.value).length),
)
function reset(data: Settings) {
  error.value = ''
  saved.value = data
  form.value = Object.fromEntries(
    Object.entries(data.values).map(([key, value]) => [
      key,
      Array.isArray(value) ? value.join(', ') : value,
    ]),
  )
  add.value = []
  remove.value = []
}
function discard() {
  return !dirty.value || window.confirm('离开将丢弃未保存的设置，确定继续？')
}
function unload(event: BeforeUnloadEvent) {
  if (dirty.value) event.preventDefault()
}
onBeforeRouteLeave(() => !loading.value && discard())
onBeforeUnmount(() => window.removeEventListener('beforeunload', unload))
onMounted(() => {
  window.addEventListener('beforeunload', unload)
  load()
})

async function load() {
  if (loading.value || !discard()) return
  loading.value = true
  error.value = ''
  try {
    reset(await api<Settings>('settings'))
  } catch (err) {
    error.value = errorText(err)
  } finally {
    loading.value = false
  }
}
async function save() {
  const current = saved.value
  if (!current || loading.value || (!dirty.value && !current.keys_pending)) return
  const data = changes.value
  if (Number(form.value['media.cache_bytes']) < Number(form.value['media.max_file_bytes'])) {
    notify('媒体缓存容量不能小于单个文件上限', true)
    return
  }
  const refresh = Number(form.value['accounts.web_refresh_secs'])
  if (refresh > 0 && refresh < 60) {
    notify('自动续期间隔必须为 0 或至少 60 秒', true)
    return
  }
  if (remove.value.length) {
    const all = remove.value.length === current.key_hints.length && !add.value.length
    if (
      !window.confirm(
        all
          ? '撤销全部密钥后，所有客户端将无法调用播放 API。确定继续？'
          : '撤销后，使用这些密钥的客户端将立即失去访问权限。确定继续？',
      )
    )
      return
  }
  loading.value = true
  error.value = ''
  try {
    const next = await api<Settings>('settings', {
      revision: current.revision,
      changes: data,
      add: add.value,
      remove: remove.value,
    })
    reset(next)
    notify(next.pending.length ? '已保存，部分设置需重启生效' : '设置已生效')
  } catch (err) {
    error.value = errorText(err)
    notify(error.value, true)
  } finally {
    loading.value = false
  }
}
</script>

<template>
  <form class="settings" @submit.prevent="save">
    <div class="page-title">
      <h1>系统设置</h1>
      <div class="commands">
        <RestartService
          :settings="saved"
          :disabled="loading || !saved"
          :dirty="dirty"
          @restarted="reset"
        />
        <button
          type="button"
          aria-label="重新加载设置"
          title="重新加载设置"
          class="secondary-button"
          :disabled="loading"
          @click="load"
        >
          <FileCog />重新加载
        </button>
        <button class="primary" :disabled="loading || (!dirty && !saved?.keys_pending)">
          <LoaderCircle v-if="loading" class="spin" /><Save v-else />保存设置
        </button>
      </div>
    </div>
    <p v-if="error" class="warning" role="alert"><AlertCircle />{{ error }}</p>
    <p v-if="insecure" class="warning">
      <AlertCircle />当前页面使用 HTTP，远程管理请通过 HTTPS 访问。
    </p>
    <template v-if="saved">
      <p v-if="saved.pending.length" class="warning" role="status">
        <AlertCircle />{{ saved.pending.length }} 项设置已保存，重启服务后生效。当前监听
        {{ saved.active_listen }}
      </p>
      <p v-if="saved.keys_pending" class="warning">
        <AlertCircle />数据库中的签名密钥与运行状态不同，点击保存设置应用。
      </p>
      <fieldset :disabled="loading">
        <div class="settings-grid">
          <SigningKeys v-model:add="add" v-model:remove="remove" :hints="saved.key_hints" />
          <section
            v-for="(group, index) in groups"
            :key="group.title"
            class="panel"
            :class="{ address: index === 0, wide: index === 3 }"
          >
            <div class="panel-head">
              <h2><component :is="group.icon" />{{ group.title }}</h2>
              <small>重启后生效</small>
            </div>
            <div class="fields">
              <label v-for="item in group.fields" :key="item.key">
                <span
                  >{{ item.title
                  }}<small v-if="saved.pending.includes(item.key)">待重启</small></span
                >
                <select
                  v-if="item.key === 'server.log_level'"
                  v-model="form[item.key]"
                  :name="item.key"
                >
                  <option value="error">ERROR</option>
                  <option value="warn">WARN</option>
                  <option value="info">INFO</option>
                  <option value="debug">DEBUG</option>
                </select>
                <input
                  v-else-if="typeof saved.values[item.key] === 'number'"
                  v-model.number="form[item.key]"
                  :name="item.key"
                  type="number"
                  :min="item.min ?? 0"
                  :max="item.max ?? Number.MAX_SAFE_INTEGER"
                  step="1"
                  required
                />
                <input
                  v-else
                  v-model.trim="form[item.key]"
                  :name="item.key"
                  :type="item.key === 'server.public_url' ? 'url' : 'text'"
                  :required="!Array.isArray(saved.values[item.key])"
                  autocomplete="off"
                  spellcheck="false"
                />
                <small v-if="item.hint">{{ item.hint }}</small>
              </label>
            </div>
          </section>
        </div>
      </fieldset>
    </template>
  </form>
</template>

<style scoped>
fieldset {
  border: none;
  min-width: 0;
  margin: 0;
  padding: 0;
}
.page-title {
  position: sticky;
  top: 0;
  background: var(--background);
  padding-block: 12px;
  margin-top: -12px;
  margin-bottom: calc(var(--gap) - 12px);
  z-index: 1;
}
.settings-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: var(--gap);
}
.settings-grid :deep(.panel-head) {
  border-bottom: 1px solid var(--line);
  min-height: 60px;
  padding-block: 12px;
}
.address {
  grid-area: 1/1;
}
.wide {
  grid-column: 1/-1;
}
.fields {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 16px;
  padding: var(--panel-pad);
}
.address .fields {
  grid-template-columns: 1fr;
}
.wide .fields {
  grid-template-columns: repeat(4, minmax(0, 1fr));
}
label span {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 4px 8px;
  color: var(--ink);
  font-weight: 500;
  margin-bottom: 6px;
}
label span small {
  color: var(--orange);
  background: var(--peach);
  font-size: var(--text-xs);
  border-radius: 4px;
  padding-inline: 6px;
}
label > small {
  margin-top: 6px;
}
input,
select {
  width: 100%;
  min-width: 0;
  padding: 0 12px;
  height: var(--control-height);
  color: var(--ink);
  font-variant-numeric: tabular-nums;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--surface);
}
input:focus,
select:focus {
  outline: none;
  border-color: var(--primary);
  box-shadow: 0 0 0 3px var(--tint);
}
@media (max-width: 1180px) {
  .fields,
  .wide .fields {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (max-width: 900px) {
  .settings-grid {
    grid-template-columns: 1fr;
  }
  .address {
    grid-area: auto;
  }
}
@media (max-width: 570px) {
  .fields,
  .wide .fields {
    grid-template-columns: minmax(0, 1fr);
  }
  .fields input,
  .fields select {
    font-size: 1rem;
  }
}
</style>
