import { request, ApiError, errorText } from '@/api/http'
import { ref, shallowRef } from 'vue'
import type { Summary } from '@/types/accounts'

const summary = shallowRef<Summary>()
const syncedAt = ref(0)
const loginError = ref('')
const lockedUntil = ref(0)
const busy = ref('')
const offline = ref(false)
const toast = ref<{ text: string; error: boolean }>()
let closeToast: number
let key = ''
let session = 0

function notify(text: string, error = false) {
  window.clearTimeout(closeToast)
  toast.value = { text, error }
  closeToast = window.setTimeout(
    () => {
      toast.value = undefined
    },
    error ? 6000 : 3000,
  )
}

function signOut(error = '', seconds = 0) {
  ++session
  key = ''
  summary.value = undefined
  loginError.value = error
  lockedUntil.value = seconds ? Date.now() + seconds * 1000 : 0
  busy.value = ''
  offline.value = false
  toast.value = undefined
}

async function api<T>(path: string, body?: object, signal?: AbortSignal): Promise<T> {
  const current = session
  try {
    const result = await request<T>(key, path, body, signal)
    if (current !== session) throw new ApiError('登录已结束', 403)
    return result
  } catch (err) {
    if (err instanceof ApiError && err.wait !== undefined && current === session)
      signOut(err.message, err.wait)
    throw err
  }
}

// Invalidate any account poll sent before this snapshot was applied.
let revision = 0
function sync(data: Summary) {
  ++revision
  summary.value = data
  syncedAt.value = Math.floor(Date.now() / 1000)
  offline.value = false
}

async function signIn(value: string) {
  if (busy.value || !value || lockedUntil.value > Date.now()) return
  const current = ++session
  key = value
  busy.value = 'login'
  loginError.value = ''
  try {
    sync(await api<Summary>('accounts'))
  } catch (err) {
    if (current === session) signOut(errorText(err))
  } finally {
    if (current === session) busy.value = ''
  }
}

// Discard a late background response if an operation or a newer session took over.
let polling = false
async function refresh(path = 'accounts', message = '', silent = false, body?: object) {
  if (!key || busy.value || (silent && polling)) return
  const version = ++revision
  const current = session
  if (silent) polling = true
  else busy.value = path
  try {
    const result = await api<Summary & { changed?: boolean }>(path, body)
    if (path === 'reload') message = result.changed ? '平台配置已更新' : '配置没有变化'
    const data = result.platforms ? result : await api<Summary>('accounts')
    if (current !== session || version !== revision) return
    sync(data)
    if (message) notify(message)
  } catch (err) {
    if (current !== session || version !== revision) return
    if (silent) offline.value = true
    else notify(errorText(err), true)
  } finally {
    if (silent) polling = false
    else if (current === session) busy.value = ''
  }
}

export function useAdmin() {
  return {
    summary,
    syncedAt,
    busy,
    offline,
    toast,
    loginError,
    lockedUntil,
    api,
    sync,
    signOut,
    signIn,
    refresh,
    notify,
  }
}
