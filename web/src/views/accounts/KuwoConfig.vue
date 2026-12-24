<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { ChevronDown, LoaderCircle, Save } from '@lucide/vue'
import { ApiError, errorText, kuwoConfigPath } from '@/api/http'
import { useAdmin } from '@/composables/useAdmin'
import type { KuwoSettings, Summary } from '@/types/accounts'
import AppModal from '@/components/AppModal.vue'
import SourceIcon from '@/components/SourceIcon.vue'

const emit = defineEmits<{ close: [] }>()
const { api, sync, notify } = useAdmin()
const form = ref<KuwoSettings>()
const sources = ref('')
const loading = ref(true)
const saving = ref(false)
const error = ref('')
const conflict = ref(false)
const controller = new AbortController()

async function load() {
  loading.value = true
  error.value = ''
  try {
    const data = await api<KuwoSettings>(kuwoConfigPath, undefined, controller.signal)
    form.value = data
    sources.value = data.config.source_list.join('\n')
    conflict.value = false
  } catch (err) {
    error.value = errorText(err)
  } finally {
    loading.value = false
  }
}

async function save() {
  const current = form.value
  if (!current || loading.value || saving.value || conflict.value) return
  saving.value = true
  error.value = ''
  try {
    const config = { ...current.config }
    // Keep existing source order and anonymous entries when editing another field.
    if (sources.value !== config.source_list.join('\n')) {
      const list = sources.value
        .split('\n')
        .map((line) => line.trim())
        .filter(Boolean)
      config.source_list = list.length ? list : ['']
    }
    if (config.enabled && !config.source_list.length) config.source_list = ['']
    sync(await api<Summary>(kuwoConfigPath, { revision: current.revision, config }))
    emit('close')
    notify('酷我音乐配置已生效')
  } catch (err) {
    error.value = errorText(err)
    conflict.value = err instanceof ApiError && err.status === 409
  } finally {
    saving.value = false
  }
}

onMounted(load)
onBeforeUnmount(() => controller.abort())
</script>

<template>
  <AppModal title="酷我音乐配置" :saving="saving" @close="emit('close')">
    <template #icon><SourceIcon source="kw" /></template>
    <div v-if="loading" class="scan" role="status"><LoaderCircle class="spin" />正在读取配置</div>
    <form v-else autocomplete="off" @submit.prevent="save">
      <fieldset v-if="form" :disabled="saving">
        <label class="enable">
          <input v-model="form.config.enabled" type="checkbox" />启用酷我音乐
        </label>
        <label>
          请求模式
          <span class="select">
            <select v-model="form.config.request_mode">
              <option value="signed">签名请求（signed）</option>
              <option value="web">网页请求（web）</option>
            </select>
            <ChevronDown />
          </span>
        </label>
        <label>
          用户标识（user）
          <span class="input">
            <input v-model.trim="form.config.user" spellcheck="false" autocapitalize="off" />
          </span>
        </label>
        <label>
          来源列表（source_list）
          <textarea
            v-model="sources"
            class="input"
            rows="3"
            spellcheck="false"
            autocapitalize="off"
          ></textarea>
          <small>每行一个来源，留空使用匿名模式。</small>
        </label>
      </fieldset>
      <p v-if="error" role="alert" class="danger">{{ error }}</p>
      <footer>
        <button type="button" :disabled="saving" @click="emit('close')">取消</button>
        <button v-if="!form || conflict" type="button" class="primary" @click="load">
          重新加载
        </button>
        <button v-else class="primary" :disabled="saving">
          <LoaderCircle v-if="saving" class="spin" /><Save v-else />保存配置
        </button>
      </footer>
    </form>
  </AppModal>
</template>

<style scoped>
fieldset {
  display: grid;
  gap: 14px;
  min-width: 0;
  border: none;
  padding: var(--panel-pad);
  margin: 0;
}
label {
  display: grid;
  gap: 6px;
  min-width: 0;
}
.enable {
  display: flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
}
.enable input {
  accent-color: var(--blue);
  width: 16px;
  height: 16px;
  margin: 0;
}
select {
  width: 100%;
}
textarea {
  width: 100%;
  height: auto;
  padding-block: 8px;
  font: inherit;
  color: var(--ink);
  outline: none;
  resize: vertical;
}
.danger {
  margin: var(--panel-pad);
}
fieldset + .danger {
  margin-top: 0;
}
</style>
