export type Source = 'tx' | 'kg' | 'wy' | 'mg' | 'qishui' | 'kw'
export type KuwoSettings = {
  revision: string
  config: {
    enabled: boolean
    request_mode: 'signed' | 'web'
    user: string
    source_list: string[]
  }
}
export type Account = {
  mode: 'anonymous' | 'lx' | 'web' | 'direct' | 'manual'
  status: 'valid' | 'unknown' | 'expired' | 'temporary_failure' | 'verification_required'
  paused: boolean
  expiring: boolean
  expires_at: number
  last_check: number
  last_success: number
  next_check: number
  failures: number
  next_renew: number
  last_renew: number
  renew_attempts: number
}
export type Platform = {
  source: Source
  enabled: boolean
  online: boolean
  supports_qr: boolean
  supports_sim: boolean
  supports_refresh: boolean
  account: Account
}
export type Summary = {
  systemd_managed: boolean
  platforms: Platform[]
  check_secs: number
  web_refresh_secs: number
  renew_enabled: boolean
  renew_secs: number
  login_url: string | null
  webhook: boolean
  reload_failed: boolean
  last_reload: number
  reload_secs: number
}
export type Action = 'check' | 'pause' | 'resume' | 'renew' | 'logout' | 'login' | 'config'
