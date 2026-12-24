<script setup lang="ts">
import tx from '@/assets/icons/qq-music.png'
import kg from '@/assets/icons/kugou.png'
import wy from '@/assets/icons/netease.png'
import mg from '@/assets/icons/migu.png'
import qishui from '@/assets/icons/qishui.png'
import kw from '@/assets/icons/kuwo.png'
import type { Source } from '@/types/accounts'

defineProps<{ source: Source }>()
const icons: Record<Source, string> = { tx, kg, wy, mg, qishui, kw }
</script>

<template>
  <img class="source-icon" :src="icons[source]" alt="" />
</template>
