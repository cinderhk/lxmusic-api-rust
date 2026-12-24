<script setup lang="ts">
import { computed, onBeforeUnmount, ref } from 'vue'
import {
  ArrowRight,
  Eye,
  EyeOff,
  KeyRound,
  LoaderCircle,
  LockKeyhole,
  TriangleAlert,
} from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import { pad } from '@/utils/accounts'
import art from '@/assets/record.svg'

const { busy, lockedUntil, loginError, signIn } = useAdmin()

const insecure = !window.isSecureContext
const value = ref('')
const reveal = ref(false)
const now = ref(Date.now())
const left = computed(() => Math.max(0, Math.ceil((lockedUntil.value - now.value) / 1000)))
const time = computed(() =>
  [Math.floor(left.value / 3600), Math.floor(left.value / 60) % 60, left.value % 60]
    .map(pad)
    .join(':'),
)
const timer = window.setInterval(() => {
  now.value = Date.now()
  if (lockedUntil.value && !left.value) {
    lockedUntil.value = 0
    loginError.value = ''
  }
}, 1000)
onBeforeUnmount(() => clearInterval(timer))
async function submit() {
  if (!value.value || busy.value || left.value) return
  const submitted = value.value
  value.value = ''
  reveal.value = false
  await signIn(submitted)
  now.value = Date.now()
}
</script>

<template>
  <main class="sign-in">
    <div class="illustration"><img :src="art" alt="" /></div>
    <form id="login" @submit.prevent="submit">
      <h1>登录管理后台</h1>
      <p class="muted">请使用管理密钥登录</p>
      <p v-if="insecure" class="warning"><TriangleAlert />当前连接未加密，远程登录请使用 HTTPS。</p>
      <label for="key">管理密钥</label>
      <div class="input" :class="{ invalid: loginError || left }">
        <KeyRound />
        <input
          id="key"
          v-model="value"
          :type="reveal ? 'text' : 'password'"
          required
          placeholder="请输入管理密钥"
          autocomplete="off"
          :disabled="!!busy || !!left"
          autocapitalize="off"
          spellcheck="false"
          @input="loginError = ''"
        />
        <button
          type="button"
          class="icon-button"
          :aria-label="reveal ? '隐藏密钥' : '显示密钥'"
          :disabled="!!left"
          @click="reveal = !reveal"
        >
          <EyeOff v-if="reveal" /><Eye v-else />
        </button>
      </div>
      <div v-if="loginError || left" class="form-error">
        <LockKeyhole v-if="left" /><TriangleAlert v-else />
        <div>
          <div id="error" role="alert">{{ loginError || '此 IP 的后台登录已锁定' }}</div>
          <span v-if="left" id="wait" role="timer">{{ time }} 后可重新登录</span>
        </div>
      </div>
      <button id="enter" class="primary" :disabled="!!left || !!busy">
        <LoaderCircle v-if="busy" class="spin" />{{ busy ? '正在登录' : '登录'
        }}<ArrowRight v-if="!busy" />
      </button>
    </form>
  </main>
</template>
