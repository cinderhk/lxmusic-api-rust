import type { Action, Platform, Summary } from '@/types/accounts'
export const names = {
  tx: 'QQ 音乐',
  kg: '酷狗音乐',
  wy: '网易云音乐',
  mg: '咪咕音乐',
  qishui: '汽水音乐',
  kw: '酷我音乐',
}
export const labels = {
  valid: '登录有效',
  unknown: '待检查',
  expired: '登录失效',
  temporary_failure: '检查异常',
  verification_required: '需要验证',
  expiring: '即将到期',
  paused: '已暂停',
  disabled: '已关闭',
  anonymous: '未登录',
  manual: '已配置',
  guest: '匿名访问',
  lx: '服务托管',
  offline: '仅监测到期',
  retry: '续期重试',
  failed: '续期失败',
}

export function status(p: Platform): keyof typeof labels {
  const a = p.account
  if (!p.enabled) return 'disabled'
  if (p.source === 'kw') return a.mode === 'manual' ? 'manual' : 'guest'
  if (a.paused) return 'paused'
  if (a.status === 'verification_required' || a.status === 'expired') return a.status
  if (a.renew_attempts && a.mode === 'web') return a.next_renew ? 'retry' : 'failed'
  if (a.status === 'temporary_failure') return a.status
  if (a.expiring) return 'expiring'
  if (a.mode === 'anonymous' || a.mode === 'lx') return a.mode
  if (!p.online) return 'offline'
  return a.status
}

export function attention(p: Platform) {
  return [
    'expired',
    'temporary_failure',
    'verification_required',
    'expiring',
    'retry',
    'failed',
  ].includes(status(p))
}
export function configured(p: Platform) {
  return p.account.mode === 'web' || p.account.mode === 'direct' || p.account.mode === 'manual'
}
export function mode(p: Platform) {
  return {
    web: p.supports_sim ? 'SIM 登录' : '扫码登录',
    direct: '数据库配置',
    manual: '数据库配置',
    lx: 'LX 托管',
    anonymous: p.source === 'kw' ? '数据库配置' : '匿名访问',
  }[p.account.mode]
}
export function active(p: Platform) {
  return p.enabled && !p.account.paused && p.account.status !== 'verification_required'
}
export function canRenew(p: Platform, summary: Summary) {
  if (!active(p)) return false
  const a = p.account
  if (a.mode === 'web') return p.supports_refresh
  return (
    a.mode === 'direct' &&
    a.status !== 'expired' &&
    summary.renew_enabled &&
    a.next_renew <= Date.now() / 1000
  )
}
export function scheduled(p: Platform) {
  return (
    active(p) &&
    p.account.next_renew > 0 &&
    (p.account.mode === 'web' || p.account.status !== 'expired')
  )
}
export function checkTime(p: Platform) {
  return active(p) && p.online && p.account.status !== 'expired' ? p.account.next_check : 0
}
export function note(p: Platform): string {
  const a = p.account
  if (!p.enabled || a.paused) return ''
  if (a.status === 'verification_required') return '请在官方客户端完成验证'
  if (a.renew_attempts && a.mode === 'web')
    return a.next_renew ? '续期失败 ' + a.renew_attempts + ' 次，等待重试' : '请手动刷新或重新扫码'
  if (a.status === 'expired' && !a.next_renew && a.mode === 'web')
    return p.supports_sim ? '请重新登录' : '请重新扫码'
  if (a.failures) return '连续检查失败 ' + a.failures + ' 次'
  if (a.status === 'unknown' && a.last_check) return '上次检查未能确认'
  return ''
}
export function actions(p: Platform, summary: Summary): { id: Action; label: string }[] {
  if (p.source === 'kw') return [{ id: 'config', label: '配置' }]
  if (!p.enabled) return []
  const items: { id: Action; label: string }[] = []
  const a = p.account
  const logged = configured(p)
  const canLogin = (p.supports_sim || p.supports_qr) && a.mode !== 'lx'
  const loginLabel = p.supports_sim
    ? logged
      ? '重新登录'
      : 'SIM 登录'
    : logged
      ? '重新扫码'
      : '扫码登录'
  const add = (id: Action, label: string) => items.push({ id, label })
  if (a.paused) add('resume', '恢复使用')
  if (canLogin && (!logged || a.status === 'expired')) add('login', loginLabel)
  if (
    !a.paused &&
    a.status !== 'expired' &&
    logged &&
    p.online &&
    (!a.expires_at || a.expires_at * 1000 > Date.now())
  )
    add('check', '立即检查')
  if (canLogin && logged && a.status !== 'expired') add('login', loginLabel)
  if (canRenew(p, summary)) add('renew', a.mode === 'web' ? '刷新登录' : '申请续期')
  if (!a.paused && a.status !== 'expired') add('pause', '暂停使用')
  if (a.mode === 'web') add('logout', '退出登录')
  return items
}
export function pad(n: number) {
  return String(n).padStart(2, '0')
}
export function clock(n: number) {
  const d = new Date(n * 1000)
  return [d.getHours(), d.getMinutes(), d.getSeconds()].map(pad).join(':')
}
export function date(n: number) {
  if (!n) return '-'
  const d = new Date(n * 1000)
  return [d.getFullYear(), pad(d.getMonth() + 1), pad(d.getDate())].join('-') + ' ' + clock(n)
}
export function interval(n: number) {
  if (!n) return '已关闭'
  if (n % 86400 === 0) return '每 ' + n / 86400 + ' 天'
  if (n % 3600 === 0) return '每 ' + n / 3600 + ' 小时'
  if (n % 60 === 0) return '每 ' + n / 60 + ' 分钟'
  return '每 ' + n + ' 秒'
}
