<script setup lang="ts">
import { computed } from 'vue'
import { Clock3, CalendarClock, RefreshCw, Info, UserRoundCog } from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import { names, canRenew, scheduled, checkTime, date, interval } from '@/utils/accounts'
import type { Platform } from '@/types/accounts'
import SourceIcon from '@/components/SourceIcon.vue'
import StatusBadge from '@/components/StatusBadge.vue'

const { summary, busy, refresh } = useAdmin()
const platforms = computed(() => summary.value?.platforms.filter((p) => p.source !== 'kw') ?? [])
function renewTime(p: Platform) {
  if (!p.enabled) return '已关闭'
  if (p.account.paused) return '已暂停'
  if (p.account.status === 'verification_required') return '等待验证'
  if (scheduled(p))
    return p.account.next_renew <= Date.now() / 1000 ? '待执行' : date(p.account.next_renew)
  if (p.account.mode === 'direct') return summary.value?.renew_enabled ? '按服务配置' : '未配置'
  if (!p.supports_refresh) return '不支持'
  if (!summary.value?.web_refresh_secs) return '已关闭'
  if (p.account.mode !== 'web') return '-'
  return '需手动处理'
}
</script>

<template>
  <div v-if="summary">
    <div class="page-title"><h1>续期计划</h1></div>
    <div class="plan-cards">
      <div class="panel plan">
        <span class="metric-symbol"><Clock3 /></span>
        <div>
          <small>账号有效性检查</small><strong>{{ interval(summary.check_secs) }}</strong>
        </div>
      </div>
      <div class="panel plan renew">
        <span class="metric-symbol"><CalendarClock /></span>
        <div>
          <small>未知到期时间时自动续期</small
          ><strong>{{ interval(summary.web_refresh_secs) }}</strong>
        </div>
      </div>
    </div>
    <section class="panel">
      <div class="panel-head">
        <h2>计划明细</h2>
        <span class="secondary"><Clock3 />本地时间</span>
      </div>
      <table>
        <thead>
          <tr>
            <th>音乐平台</th>
            <th>登录状态</th>
            <th>下次检查</th>
            <th>最近续期</th>
            <th>下次续期</th>
            <th>操作</th>
          </tr>
        </thead>
        <tbody>
          <tr v-for="p in platforms" :key="p.source">
            <td class="who">
              <div>
                <SourceIcon :source="p.source" /><strong>{{ names[p.source] }}</strong>
              </div>
            </td>
            <td class="state">
              <StatusBadge :platform="p" />
            </td>
            <td data-label="下次检查">{{ summary.check_secs ? date(checkTime(p)) : '-' }}</td>
            <td data-label="最近续期">{{ date(p.account.last_renew) }}</td>
            <td data-label="下次续期">
              {{ renewTime(p)
              }}<small v-if="p.account.renew_attempts && scheduled(p)">续期重试</small>
            </td>
            <td class="actions">
              <button
                v-if="canRenew(p, summary)"
                :disabled="!!busy"
                class="text-button"
                @click="
                  refresh(
                    'accounts/' + p.source + '/renew',
                    p.account.mode === 'direct' ? '已申请续期' : '登录已刷新',
                  )
                "
              >
                <RefreshCw :class="{ spin: busy === 'accounts/' + p.source + '/renew' }" />{{
                  p.account.mode === 'direct' ? '申请续期' : '刷新登录'
                }}
              </button>
              <RouterLink v-else to="/accounts" class="text-button">
                <UserRoundCog />管理账号
              </RouterLink>
            </td>
          </tr>
        </tbody>
      </table>
      <p class="info-foot">
        <Info />自动续期在服务端运行，关闭页面后仍然生效。最近续期仅显示本次运行期间的记录。
      </p>
    </section>
  </div>
</template>
