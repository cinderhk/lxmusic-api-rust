<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import {
  CircleCheck,
  LoaderCircle,
  CircleAlert,
  RefreshCw,
  Smartphone,
  ScanLine,
} from '@lucide/vue'
import { names } from '@/utils/accounts'
import type { Platform } from '@/types/accounts'
import { ApiError, errorText } from '@/api/http'
import { useAdmin } from '@/composables/useAdmin'
import AppModal from '@/components/AppModal.vue'
import SourceIcon from '@/components/SourceIcon.vue'

const { api, summary } = useAdmin()

type Reply = {
  status: string
  remaining?: number
  ticket?: string
  image?: string
  retry_ms?: number
}
const props = defineProps<{ platform: Platform }>()
const emit = defineEmits<{ close: []; saved: [] }>()
const isSecureContext = window.isSecureContext
const sim = props.platform.supports_sim
const provider = names[props.platform.source]
const path = 'accounts/' + props.platform.source + '/login'
const step = ref<'input' | 'loading' | 'waiting' | 'confirmed' | 'saving' | 'error'>(
  sim ? 'input' : 'loading',
)
const phone = ref('')
const consent = ref(false)
const image = ref('')
const remaining = ref(0)
const text = ref('')
let ticket = ''
let scanned = false
let stopped = false
let deadline = 0
let pollTimer: number
let countdown: number

function cancel(id: string) {
  if (summary.value && id) api(path, { action: 'cancel', ticket: id }).catch(() => {})
}
function fail(reason: string) {
  step.value = 'error'
  text.value = reason
  image.value = ''
  clearTimeout(pollTimer)
}
function tick() {
  remaining.value = Math.max(0, Math.ceil((deadline - Date.now()) / 1000))
  if (step.value === 'confirmed' && !remaining.value) fail('确认已超时，请重新登录')
}

const errors: Record<string, string> = {
  login_expired: '本次登录已过期或已取消',
  login_ended: '登录会话已结束，请重新登录',
  login_canceled: '已在手机上取消登录',
  qr_expired: '二维码已过期，请刷新二维码',
}

async function request(action: 'begin' | 'begin_sim' | 'poll' | 'confirm', extra = {}) {
  if (stopped) return
  if (action === 'confirm') step.value = 'saving'
  try {
    const result = await api<Reply>(path, { action, ticket, ...extra })
    if (stopped) {
      if (result.ticket) cancel(result.ticket)
      return
    }
    if (result.status === 'bound') {
      ticket = ''
      emit('saved')
      return
    }
    if (errors[result.status]) return fail(errors[result.status])
    if (result.ticket) ticket = result.ticket
    if (result.image) image.value = result.image
    if (!ticket) return fail('未收到登录请求编号')
    deadline = Date.now() + (result.remaining ?? 60) * 1000
    if (result.status === 'confirmed') {
      step.value = 'confirmed'
      image.value = ''
      tick()
      return
    }
    step.value = 'waiting'
    tick()
    scanned ||= result.status === 'scanned'
    text.value =
      result.status === 'slow_down'
        ? '平台限流，稍后自动重试'
        : sim
          ? '请在手机上确认 SIM 登录'
          : scanned
            ? '已扫码，请在手机上确认'
            : '等待扫码'
    const delay =
      action === 'begin' && result.retry_ms === 0 ? 0 : Math.max(2300, result.retry_ms ?? 0)
    pollTimer = window.setTimeout(() => request('poll'), delay)
  } catch (err) {
    if (stopped) return
    if (action === 'poll' && err instanceof ApiError && err.status === 409) {
      pollTimer = window.setTimeout(() => request('poll'), 2500)
    } else fail(errorText(err))
  }
}
function sendSim() {
  if (!consent.value || !/^1[0-9]{10}$/.test(phone.value) || step.value !== 'input') return
  step.value = 'loading'
  request('begin_sim', { phone: phone.value, consent: true })
  phone.value = ''
  consent.value = false
}
function begin() {
  clearTimeout(pollTimer)
  ticket = ''
  scanned = false
  image.value = ''
  step.value = 'loading'
  request('begin')
}
onMounted(() => {
  countdown = window.setInterval(tick, 1000)
  if (!sim) begin()
})
onBeforeUnmount(() => {
  stopped = true
  clearTimeout(pollTimer)
  clearInterval(countdown)
  cancel(ticket)
})
</script>

<template>
  <AppModal
    :title="provider + (sim ? ' SIM 登录' : '扫码登录')"
    :saving="step === 'saving'"
    @close="emit('close')"
  >
    <template #icon><SourceIcon :source="platform.source" /></template>
    <form v-if="step === 'input'" class="sim-form" @submit.prevent="sendSim">
      <label for="phone">中国移动手机号</label>
      <div class="input">
        <Smartphone /><input
          id="phone"
          v-model.trim="phone"
          type="tel"
          inputmode="numeric"
          maxlength="11"
          autocomplete="off"
          placeholder="请输入本人 11 位手机号"
          pattern="1[0-9]{10}"
          required
        />
      </div>
      <label class="consent"
        ><input id="consent" v-model="consent" type="checkbox" required />
        <span
          >我已阅读<a
            href="https://passport.migu.cn/login"
            target="_blank"
            rel="noopener noreferrer"
            >咪咕通行证登录说明</a
          >，同意发送 SIM 登录请求。</span
        >
      </label>
      <p class="tip">
        无需短信验证码。每 2 分钟可发起一次请求。{{
          !isSecureContext ? '远程管理请使用 HTTPS。' : ''
        }}
      </p>
      <footer>
        <button type="button" @click="emit('close')">取消</button
        ><button class="primary" :disabled="!consent || phone.length !== 11">发送登录请求</button>
      </footer>
    </form>
    <template v-else>
      <div class="scan" role="status">
        <template v-if="step === 'loading' || step === 'saving'">
          <LoaderCircle class="spin large-icon" />
          <h3>
            {{ step === 'saving' ? '正在保存' : sim ? '正在发送登录请求' : '正在获取二维码' }}
          </h3>
        </template>
        <template v-else-if="step === 'confirmed'">
          <CircleCheck class="large-icon success" />
          <h3>手机已确认</h3>
          <p>请在 {{ remaining }} 秒内保存登录信息</p>
        </template>
        <template v-else-if="step === 'error'">
          <CircleAlert class="large-icon danger" />
          <h3>{{ text }}</h3>
        </template>
        <template v-else>
          <Smartphone v-if="sim" class="large-icon" />
          <template v-else>
            <p class="scan-hint">
              <ScanLine />请使用{{ platform.source === 'kg' ? '酷狗音乐正版' : provider }} App 扫码
            </p>
            <div class="qr"><img id="image" :src="image" alt="登录二维码" /></div>
          </template>
          <h3>{{ text }}</h3>
          <p>剩余 {{ remaining }} 秒</p>
        </template>
      </div>
      <p class="tip">仅确认本人发起的登录。点击“保存并使用”后将替换该平台的原账号。</p>
      <footer>
        <button id="cancel" :disabled="step === 'saving'" @click="emit('close')">取消</button>
        <button
          v-if="step === 'confirmed' || step === 'saving'"
          id="save"
          class="primary"
          :disabled="step === 'saving'"
          @click="request('confirm')"
        >
          保存并使用
        </button>
        <button v-else-if="step === 'error' && !sim" class="primary" @click="begin">
          <RefreshCw />刷新二维码
        </button>
      </footer>
    </template>
  </AppModal>
</template>
