import { createRouter, createWebHashHistory } from 'vue-router'
import { AudioLines, CalendarClock, Server, Settings } from '@lucide/vue'
import { name as appName } from '../../package.json'
import AccountsView from '@/views/accounts/AccountsView.vue'
import ScheduleView from '@/views/schedule/ScheduleView.vue'
import SettingsView from '@/views/settings/SettingsView.vue'
import SystemView from '@/views/system/SystemView.vue'

export const pages = [
  {
    name: 'accounts',
    path: '/accounts',
    component: AccountsView,
    meta: { title: '音源账号', icon: AudioLines },
  },
  {
    name: 'schedule',
    path: '/schedule',
    component: ScheduleView,
    meta: { title: '续期计划', icon: CalendarClock },
  },
  {
    name: 'settings',
    path: '/settings',
    component: SettingsView,
    meta: { title: '系统设置', icon: Settings },
  },
  {
    name: 'system',
    path: '/system',
    component: SystemView,
    meta: { title: '系统信息', icon: Server },
  },
]

export const router = createRouter({
  history: createWebHashHistory(),
  routes: [...pages, { path: '/:pathMatch(.*)*', redirect: '/accounts' }],
  scrollBehavior: () => ({ top: 0 }),
})
router.afterEach((to) => {
  document.title = String(to.meta.title) + ' · ' + appName
})
