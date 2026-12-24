<script setup lang="ts">
import { computed } from 'vue'
import { labels, status, note } from '@/utils/accounts'
import type { Platform } from '@/types/accounts'
const props = defineProps<{ platform: Platform }>()
const state = computed(() => status(props.platform))
const detail = computed(() => note(props.platform))
</script>
<template>
  <span class="account-status" :class="state">{{ labels[state] }}</span>
  <small v-if="detail" class="detail-note">{{ detail }}</small>
</template>
