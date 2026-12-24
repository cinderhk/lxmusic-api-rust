export type SettingsValues = Record<string, string | number | string[]>
export interface Settings {
  instance_id: string
  revision: string
  values: SettingsValues
  pending: string[]
  active_listen: string
  key_hints: string[]
  keys_pending: boolean
}
