import { randomHex, sign } from '@/utils/signature'

export const kuwoConfigPath = 'accounts/kw/config'

export class ApiError extends Error {
  constructor(
    message: string,
    readonly status: number,
    readonly wait?: number,
  ) {
    super(message)
  }
}

export async function request<T>(
  key: string,
  path: string,
  body?: object,
  signal?: AbortSignal,
): Promise<T> {
  if (!key) throw new ApiError('请先登录', 403)
  const target = '/admin/api/' + path
  const method = !body && ['accounts', 'settings', kuwoConfigPath].includes(path) ? 'GET' : 'POST'
  const payload = body && JSON.stringify(body)
  const headers = new Headers(sign(key, method, target, randomHex(16), payload))
  if (body) headers.set('Content-Type', 'application/json')
  const res = await fetch(target, {
    method,
    signal,
    headers,
    body: payload,
    cache: 'no-store',
    redirect: 'error',
  })
  const data = await res.json()
  if (res.headers.get('X-Admin-Auth') === 'denied') {
    throw new ApiError(data.message, res.status, Number(res.headers.get('Retry-After')) || 0)
  }
  if (!res.ok) throw new ApiError(data.message || '请求失败', res.status)
  return data
}

export function errorText(err: unknown) {
  return err instanceof ApiError ? err.message : '无法连接服务，请稍后重试'
}
