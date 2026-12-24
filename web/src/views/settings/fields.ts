import { Activity, Clock3, HardDrive, Radio } from '@lucide/vue'

type Field = { key: string; title: string; min?: number; max?: number; hint?: string }
export const groups: { title: string; icon: typeof Radio; fields: Field[] }[] = [
  {
    title: '服务地址',
    icon: Radio,
    fields: [
      {
        key: 'server.listen',
        title: '监听地址',
        hint: '默认监听 127.0.0.1:10000，仅允许本机直接访问。',
      },
      {
        key: 'server.public_url',
        title: '公开地址',
        hint: '客户端访问媒体链接时使用的地址。公网访问请填写 HTTPS 地址。',
      },
    ],
  },
  {
    title: '请求与日志',
    icon: Activity,
    fields: [
      { key: 'server.log_level', title: '日志级别' },
      { key: 'server.log_queue_capacity', title: '日志队列容量', min: 1, max: 65536 },
      { key: 'server.timeout_secs', title: '请求超时（秒）', min: 1, max: 60 },
      { key: 'server.max_concurrent_requests', title: '最大并发请求数', min: 1 },
      { key: 'server.max_response_bytes', title: '上游响应上限（字节）', min: 1024 },
      {
        key: 'accounts.trusted_proxies',
        title: '可信代理 IP',
        hint: '多个地址用逗号分隔。直连时留空。',
      },
    ],
  },
  {
    title: '账号任务',
    icon: Clock3,
    fields: [
      {
        key: 'accounts.check_secs',
        title: '登录状态检查（秒）',
        max: 31536000,
        hint: '设为 0 关闭定时检查。',
      },
      {
        key: 'accounts.reload_secs',
        title: '平台配置重载（秒）',
        max: 86400,
        hint: '设为 0 仅手动重载。',
      },
      { key: 'accounts.warning_secs', title: '到期提前提醒（秒）', max: 31536000 },
      {
        key: 'accounts.web_refresh_secs',
        title: '自动续期间隔（秒）',
        max: 31536000,
        hint: '未知到期时间时使用。至少 60 秒，设为 0 关闭自动续期。',
      },
    ],
  },
  {
    title: '缓存与媒体',
    icon: HardDrive,
    fields: [
      { key: 'cache.max_entries', title: '缓存条目上限' },
      {
        key: 'cache.url_ttl_secs',
        title: '播放链接缓存（秒）',
        hint: '实际有效期最多 600 秒，且不超过媒体链接有效期。',
      },
      { key: 'cache.metadata_ttl_secs', title: '歌曲信息缓存（秒）', max: 31536000000 },
      { key: 'media.ttl_secs', title: '媒体链接有效期（秒）', min: 1, max: 31536000000 },
      { key: 'media.max_downloads', title: '媒体并发下载数', min: 1 },
      { key: 'media.max_file_bytes', title: '单个文件上限（字节）', min: 1 },
      {
        key: 'media.cache_bytes',
        title: '媒体缓存容量（字节）',
        min: 1,
        hint: '至少能容纳一个最大文件。',
      },
    ],
  },
]
