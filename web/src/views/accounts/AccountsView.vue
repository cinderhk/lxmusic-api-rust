<script setup lang="ts">
import { computed, ref, onMounted, onBeforeUnmount } from 'vue'
import {
  AudioLines,
  CircleCheck,
  TriangleAlert,
  CalendarClock,
  Ellipsis,
  ScanLine,
  Smartphone,
  Play,
  Pause,
  LogOut,
  ShieldCheck,
  Search,
  CircleX,
  ChevronDown,
  Trash2,
  RefreshCw,
  ExternalLink,
  LoaderCircle,
  Clock3,
  Settings2,
} from '@lucide/vue'
import {
  names,
  actions,
  attention,
  mode,
  date,
  clock,
  scheduled,
  configured,
  active,
  interval,
} from '@/utils/accounts'
import type { Action, Platform, Source } from '@/types/accounts'
import { useAdmin } from '@/composables/useAdmin'
import SourceIcon from '@/components/SourceIcon.vue'
import StatusBadge from '@/components/StatusBadge.vue'
import AppModal from '@/components/AppModal.vue'
import PlatformLogin from './PlatformLogin.vue'
import KuwoConfig from './KuwoConfig.vue'

const { summary, syncedAt, refresh, busy } = useAdmin()
const filter = ref('all')
const search = ref('')
const menu = ref<Source>()
const connection = ref<Platform>()
const editingKuwo = ref(false)
const removal = ref<Platform>()
const platforms = computed(() => summary.value?.platforms ?? [])
const filters = [
  { id: 'all', title: '全部状态', test: () => true },
  { id: 'connected', title: '已配置', test: (p: Platform) => p.enabled && configured(p) },
  {
    id: 'anonymous',
    title: '未登录',
    test: (p: Platform) => p.enabled && p.account.mode === 'anonymous',
  },
  { id: 'attention', title: '需关注', test: attention },
  { id: 'renew', title: '自动续期', test: scheduled },
  { id: 'paused', title: '已暂停', test: (p: Platform) => p.account.paused },
  { id: 'disabled', title: '已关闭', test: (p: Platform) => !p.enabled },
]
const metrics = computed(() =>
  [
    { type: 'all', title: '音源平台', icon: AudioLines },
    { type: 'connected', title: '已配置账号', icon: CircleCheck },
    { type: 'renew', title: '自动续期', icon: CalendarClock },
    { type: 'attention', title: '需关注', icon: TriangleAlert },
  ].map((item) => ({
    ...item,
    value: platforms.value.filter(filters.find((f) => f.id === item.type)!.test).length,
  })),
)
const rows = computed(() =>
  platforms.value
    .filter(filters.find((f) => f.id === filter.value)!.test)
    .filter((p) =>
      (names[p.source] + p.source).toLowerCase().includes(search.value.trim().toLowerCase()),
    )
    .map((p) => ({ p, choices: actions(p, summary.value!), expiry: expiryText(p) })),
)

const actionIcons = {
  config: Settings2,
  check: ShieldCheck,
  pause: Pause,
  resume: Play,
  renew: RefreshCw,
  logout: LogOut,
}
function actionIcon(p: Platform, id: Action) {
  if (id === 'login') return p.supports_sim ? Smartphone : ScanLine
  return actionIcons[id]
}

function selectFilter(type: string) {
  filter.value = filter.value === type ? 'all' : type
  search.value = ''
}

function expiryText(p: Platform) {
  if (p.account.expires_at) return date(p.account.expires_at)
  return p.account.mode === 'web' || p.account.mode === 'direct' ? '平台未提供' : ''
}
function renewal(p: Platform) {
  if (p.source === 'kw') return '-'
  if (!active(p)) return '-'
  if (scheduled(p)) return p.account.renew_attempts ? '等待重试' : '已计划'
  if (p.account.mode === 'web' && p.supports_refresh)
    return !summary.value?.web_refresh_secs ? '已关闭' : '已停止'
  if (p.account.mode === 'direct' || p.account.mode === 'lx') return '-'
  if (!p.supports_refresh) return '不支持'
  if (!summary.value?.web_refresh_secs) return '已关闭'
  return p.account.mode === 'anonymous' ? '登录后启用' : '-'
}
function perform(p: Platform, action: Action) {
  menu.value = undefined
  if (busy.value) return
  if (action === 'config') {
    editingKuwo.value = true
    return
  }
  if (action === 'login') {
    connection.value = p
    return
  }
  if (action === 'logout') {
    removal.value = p
    return
  }
  const result = {
    check: '检查完成',
    renew: p.account.mode === 'direct' ? '续期已申请' : '登录已刷新',
    pause: '已暂停',
    resume: '已恢复',
  }
  refresh('accounts/' + p.source + '/' + action, names[p.source] + ' ' + result[action])
}
async function removeAccount() {
  if (!removal.value || busy.value) return
  await refresh('accounts/' + removal.value.source + '/login', '已退出平台登录', false, {
    action: 'logout',
  })
  removal.value = undefined
}
function saved() {
  const p = connection.value!
  connection.value = undefined
  refresh('accounts', names[p.source] + ' 登录已保存')
}
function closeMenu(e: Event) {
  if (e instanceof KeyboardEvent && e.key !== 'Escape') return
  if (e.target instanceof Element && e.type === 'click' && e.target.closest('.more')) return
  menu.value = undefined
}
onMounted(() => {
  document.addEventListener('click', closeMenu)
  document.addEventListener('keydown', closeMenu)
})
onBeforeUnmount(() => {
  document.removeEventListener('click', closeMenu)
  document.removeEventListener('keydown', closeMenu)
})
</script>
<template>
  <div v-if="summary" class="accounts-view">
    <div class="page-title">
      <h1>音源账号</h1>
      <div class="sync"><Clock3 />最近同步 {{ clock(syncedAt) }}</div>
    </div>
    <div class="metrics">
      <button
        v-for="m in metrics"
        :key="m.type"
        :class="['metric', m.type, { chosen: filter === m.type }]"
        :aria-pressed="filter === m.type"
        @click="selectFilter(m.type)"
      >
        <span class="metric-symbol"><component :is="m.icon" /></span>
        <span
          ><small>{{ m.title }}</small
          ><strong>{{ m.value }}</strong></span
        >
      </button>
    </div>
    <section class="panel sources">
      <div class="panel-head">
        <h2>平台列表</h2>
        <div class="filters">
          <label class="input"
            ><Search /><input
              v-model="search"
              aria-label="搜索平台"
              placeholder="搜索平台"
              maxlength="32" /><button
              v-if="search"
              class="icon-button"
              aria-label="清除搜索"
              @click="search = ''"
            >
              <CircleX /></button
          ></label>
          <label class="select"
            ><select v-model="filter" aria-label="筛选状态">
              <option v-for="item in filters" :key="item.id" :value="item.id">
                {{ item.title }}
              </option></select
            ><ChevronDown
          /></label>
          <a
            v-if="summary.login_url"
            :href="summary.login_url"
            target="_blank"
            rel="noopener noreferrer"
            >托管登录<ExternalLink
          /></a>
        </div>
      </div>
      <table>
        <thead>
          <tr>
            <th>音乐平台</th>
            <th>登录状态</th>
            <th>最近检查</th>
            <th>到期时间</th>
            <th>自动续期</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody id="rows">
          <tr v-for="{ p, choices, expiry } in rows" :key="p.source">
            <td class="who">
              <div>
                <SourceIcon :source="p.source" /><span
                  ><strong>{{ names[p.source] }}</strong
                  ><small>{{ mode(p) }}</small></span
                >
              </div>
            </td>
            <td class="state">
              <StatusBadge :platform="p" />
            </td>
            <td data-label="最近检查" :class="{ 'no-value': !p.account.last_check }">
              <span class="stamp">{{ date(p.account.last_check) }}</span>
              <small
                v-if="p.account.last_success && p.account.last_success !== p.account.last_check"
                >上次有效 {{ date(p.account.last_success) }}</small
              >
            </td>
            <td data-label="到期时间" :class="{ 'no-value': !expiry }">
              <span class="stamp">{{ expiry || '-' }}</span>
            </td>
            <td data-label="自动续期">
              <RouterLink v-if="scheduled(p)" to="/schedule" class="plan-link">{{
                renewal(p)
              }}</RouterLink><span v-else class="secondary">{{ renewal(p) }}</span>
            </td>
            <td class="actions">
              <div v-if="choices.length">
                <button class="text-button" :disabled="!!busy" @click="perform(p, choices[0].id)">
                  <LoaderCircle v-if="busy.startsWith('accounts/' + p.source + '/')" class="spin" />
                  <component :is="actionIcon(p, choices[0].id)" v-else />
                  {{ choices[0].label }}
                </button>
                <div v-if="choices.length > 1" class="more">
                  <button
                    class="icon-button"
                    :aria-label="names[p.source] + '更多操作'"
                    :aria-expanded="menu === p.source"
                    title="更多操作"
                    :disabled="!!busy"
                    @click="menu = menu === p.source ? undefined : p.source"
                  >
                    <Ellipsis />
                  </button>
                  <div v-if="menu === p.source" class="dropdown">
                    <button
                      v-for="choice in choices.slice(1)"
                      :key="choice.id"
                      :class="{ danger: choice.id === 'logout' }"
                      @click="perform(p, choice.id)"
                    >
                      <component :is="actionIcon(p, choice.id)" />{{ choice.label }}
                    </button>
                  </div>
                </div>
              </div>
              <span v-else class="muted">-</span>
            </td>
          </tr>
        </tbody>
      </table>
      <div v-if="!rows.length" class="empty">
        <Search />没有匹配的平台<button class="text-button" @click="selectFilter('all')">
          清除筛选
        </button>
      </div>
      <footer class="table-foot">
        <span>共 {{ rows.length }} 个平台</span
        ><span
          >定时检查{{ summary.check_secs ? ' · ' : '' }}{{ interval(summary.check_secs) }}</span
        >
      </footer>
    </section>
    <KuwoConfig v-if="editingKuwo" @close="editingKuwo = false" />
    <PlatformLogin
      v-if="connection"
      :platform="connection"
      @close="connection = undefined"
      @saved="saved"
    />
    <AppModal
      v-if="removal"
      :title="'退出' + names[removal.source] + '登录？'"
      :saving="!!busy"
      @close="removal = undefined"
    >
      <template #icon><SourceIcon :source="removal.source" /></template>
      <p class="modal-copy">此操作会删除已保存的登录信息，恢复平台原有配置。设备标识会保留。</p>
      <footer>
        <button :disabled="!!busy" @click="removal = undefined">取消</button
        ><button class="destructive" :disabled="!!busy" @click="removeAccount">
          <Trash2 />确认退出
        </button>
      </footer>
    </AppModal>
  </div>
</template>
