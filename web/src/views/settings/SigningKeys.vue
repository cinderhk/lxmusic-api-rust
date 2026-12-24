<script setup lang="ts">
import { ref } from 'vue'
import { KeyRound, Plus, Copy, Trash2, Undo2, ShieldCheck, RefreshCw } from '@lucide/vue'
import AppModal from '@/components/AppModal.vue'
import { randomHex } from '@/utils/signature'

defineProps<{ hints: string[] }>()
const remove = defineModel<number[]>('remove', { required: true })
const add = defineModel<string[]>('add', { required: true })
const secret = ref('')
const input = ref<HTMLInputElement>()
const copied = ref('')
const error = ref('')
const open = ref(false)
function clearHint() {
  copied.value = ''
  error.value = ''
}
function generate() {
  secret.value = randomHex(32)
  copied.value = ''
  error.value = ''
  open.value = true
}
async function copy() {
  input.value?.select()
  try {
    await navigator.clipboard.writeText(secret.value)
    copied.value = '已复制'
  } catch {
    copied.value = '已选中，请手动复制'
  }
}
function close() {
  secret.value = ''
  open.value = false
}
function append() {
  if (!/^[0-9a-f]{64}$/.test(secret.value)) {
    error.value = '请输入 64 位小写十六进制签名密钥'
    return
  }
  if (add.value.includes(secret.value)) {
    error.value = '密钥重复'
    return
  }
  add.value = [...add.value, secret.value]
  close()
}
function toggle(index: number) {
  remove.value = remove.value.includes(index)
    ? remove.value.filter((i) => i !== index)
    : [...remove.value, index]
}
</script>
<template>
  <section class="panel keys">
    <div class="panel-head">
      <h2><ShieldCheck />API 签名</h2>
      <button type="button" class="text-button" @click="generate"><Plus />新增密钥</button>
    </div>
    <div class="keys-body">
      <p class="algorithm"><span>HMAC-SHA256</span>仅签名 · 60 秒防重放</p>
      <p class="tip">
        每个客户端使用独立密钥。填入 LX 脚本的 <code>CONFIG.signingKey</code>，保存后立即生效。
      </p>
      <p v-if="!hints.length && !add.length" class="no-keys">
        <KeyRound />尚未配置密钥，播放 API 已关闭
      </p>
      <div
        v-for="(hint, i) in hints"
        :key="i"
        class="secret-row"
        :class="{ removed: remove.includes(i) }"
      >
        <KeyRound /><code>••••••{{ hint }}</code>
        <small>{{ remove.includes(i) ? '待撤销' : '已保存' }}</small>
        <button
          type="button"
          class="icon-button"
          :aria-label="(remove.includes(i) ? '取消撤销 ' : '撤销密钥 ') + hint"
          @click="toggle(i)"
        >
          <Undo2 v-if="remove.includes(i)" /><Trash2 v-else />
        </button>
      </div>
      <div v-for="(value, i) in add" :key="i" class="secret-row">
        <KeyRound /><code>••••••{{ value.slice(-6) }}</code
        ><small>待保存</small>
        <button
          type="button"
          class="icon-button"
          aria-label="移除新密钥"
          @click="add = add.filter((_, j) => j !== i)"
        >
          <Trash2 />
        </button>
      </div>
    </div>
    <AppModal v-if="open" title="新增签名密钥" @close="close">
      <div class="generate">
        <label for="new-signing-key">签名密钥</label>
        <input
          id="new-signing-key"
          ref="input"
          v-model.trim="secret"
          autocomplete="off"
          spellcheck="false"
          @keydown.enter.prevent="append"
          @input="clearHint"
        />
        <div class="copy-actions">
          <button type="button" class="text-button" @click="generate"><RefreshCw />重新生成</button>
          <button type="button" class="text-button" @click="copy">
            <Copy />{{ copied || '复制密钥' }}
          </button>
        </div>
        <p v-if="error" class="danger" role="alert">{{ error }}</p>
      </div>
      <p class="tip">请先复制并妥善保存，关闭后仅显示末 6 位。加入列表后点击“保存设置”启用。</p>
      <footer>
        <button type="button" @click="close">取消</button
        ><button type="button" class="primary" @click="append">加入列表</button>
      </footer>
    </AppModal>
  </section>
</template>

<style scoped>
.keys-body {
  padding: var(--panel-pad);
}
.algorithm,
.secret-row,
.no-keys,
.copy-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}
.algorithm span {
  color: var(--primary);
}
.algorithm {
  font-size: var(--text-sm);
  flex-wrap: wrap;
  margin-bottom: 12px;
}
.algorithm span {
  font-weight: 600;
  background: var(--tint);
  padding: 4px 9px;
  border-radius: 7px;
}
.no-keys {
  justify-content: center;
  margin-top: 16px;
  background: var(--peach);
  color: var(--orange);
  font-size: var(--text-sm);
  padding: 12px;
  border-radius: 9px;
}
.secret-row {
  border-top: 1px solid var(--line);
  padding: 8px 0;
}
.secret-row .lucide {
  width: var(--icon-sm);
  height: var(--icon-sm);
}
.secret-row code {
  color: var(--ink);
}
.tip + .secret-row {
  margin-top: 16px;
}
.secret-row small {
  margin-left: auto;
  color: var(--green);
}
.removed small,
.secret-row .icon-button:hover {
  color: var(--red);
}
.removed code {
  text-decoration: line-through;
}
.generate {
  padding: var(--panel-pad);
}
.generate input {
  display: block;
  margin: 8px 0;
  width: 100%;
  height: var(--control-height);
  padding: 0 12px;
  font-family: ui-monospace, Consolas, monospace;
  border: 1px solid var(--border);
  border-radius: 8px;
}
.copy-actions {
  justify-content: space-between;
  flex-wrap: wrap;
}
@media (max-width: 740px) {
  .generate input {
    font-size: 1rem;
  }
}
</style>
