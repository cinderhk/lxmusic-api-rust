<script setup lang="ts">
import { name as appName } from '../../package.json'
</script>

<template>
  <div class="brand">
    <svg viewBox="0 0 40 40" aria-hidden="true">
      <rect width="40" height="40" rx="12" fill="currentColor" />
      <path
        d="M8 18v5m6-11v15m6-20v26m6-20v14m6-10v5"
        stroke="white"
        stroke-width="3.4"
        stroke-linecap="round"
      />
    </svg>
    <span>{{ appName }}</span>
  </div>
</template>
