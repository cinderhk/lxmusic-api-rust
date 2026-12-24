<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref } from 'vue'
import { X } from '@lucide/vue'
defineProps<{ title: string; saving?: boolean }>()
defineEmits<{ close: [] }>()
const dialog = ref<HTMLDialogElement>()
onMounted(() => dialog.value?.showModal())
onBeforeUnmount(() => dialog.value?.close())
</script>

<template>
  <dialog ref="dialog" aria-labelledby="modal-title" @cancel.prevent="!saving && $emit('close')">
    <header class="modal-head">
      <h2 id="modal-title"><slot name="icon" />{{ title }}</h2>
      <button class="icon-button" aria-label="关闭" :disabled="saving" @click="$emit('close')">
        <X />
      </button>
    </header>
    <slot />
  </dialog>
</template>
