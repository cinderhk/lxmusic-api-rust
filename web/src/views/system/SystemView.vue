<script setup lang="ts">
import { onMounted, ref } from 'vue'
import { Server, SlidersHorizontal, Database, FileCog, Info, LoaderCircle } from '@lucide/vue'
import { useAdmin } from '@/composables/useAdmin'
import RestartService from '@/components/RestartService.vue'
import { date, interval } from '@/utils/accounts'

const { summary, busy, refresh } = useAdmin()
const service = ref('-')
const version = ref('读取中')
onMounted(async () => {
  try {
    const result = await fetch('/health', { cache: 'no-store', redirect: 'error' })
    const data = await result.json()
    service.value = data.service || '-'
    version.value = data.version ? 'v' + data.version : '未知'
  } catch {
    version.value = '读取失败'
  }
})
</script>
<template>
  <section v-if="summary">
    <div class="page-title">
      <h1>系统信息</h1>
      <div class="commands">
        <RestartService />
        <button id="reload" :disabled="!!busy" class="primary" @click="refresh('reload')">
          <LoaderCircle v-if="busy === 'reload'" class="spin" /><FileCog v-else />重载配置
        </button>
      </div>
    </div>
    <div class="system">
      <article class="panel">
        <h2><Server />服务信息</h2>
        <dl>
          <div>
            <dt>服务名称</dt>
            <dd>{{ service }}</dd>
          </div>
          <div v-if="summary.systemd_managed">
            <dt>启动方式</dt>
            <dd>systemd 系统服务</dd>
          </div>
          <div>
            <dt>服务版本</dt>
            <dd>{{ version }}</dd>
          </div>
          <div>
            <dt>数据存储</dt>
            <dd><Database />SQLite · data.db</dd>
          </div>
          <div>
            <dt>事件通知</dt>
            <dd>{{ summary.webhook ? '已启用' : '未启用' }}</dd>
          </div>
        </dl>
      </article>
      <article class="panel">
        <h2><SlidersHorizontal />后台任务</h2>
        <dl>
          <div>
            <dt>登录状态检查</dt>
            <dd>{{ interval(summary.check_secs) }}</dd>
          </div>
          <div>
            <dt>扫码账号续期</dt>
            <dd>{{ interval(summary.web_refresh_secs) }}</dd>
          </div>
          <div>
            <dt>平台配置重载</dt>
            <dd>{{ interval(summary.reload_secs) }}</dd>
          </div>
          <div>
            <dt>最近重载时间</dt>
            <dd>{{ date(summary.last_reload) }}</dd>
          </div>
          <div>
            <dt>页面状态同步</dt>
            <dd>每 15 秒</dd>
          </div>
        </dl>
      </article>
    </div>
    <p class="info-foot"><Info />重载配置只更新平台设置。重启服务会应用已保存的系统设置。</p>
  </section>
</template>
