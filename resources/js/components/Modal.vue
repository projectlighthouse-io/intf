<script setup lang="ts">
/**
 * Centred dialog over a dimmed page. Escape or a click on the backdrop closes it;
 * focus moves into the dialog when it opens and back when it closes.
 */
import { nextTick, onMounted, onUnmounted, ref, useId } from 'vue'

withDefaults(defineProps<{ title: string; width?: number }>(), { width: 480 })
const emit = defineEmits<{ close: [] }>()

const titleId = useId()
const dialog = ref<HTMLElement>()
let previous: HTMLElement | null = null

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
}

onMounted(async () => {
  previous = document.activeElement as HTMLElement | null
  document.addEventListener('keydown', onKey)
  await nextTick()
  if (!dialog.value?.contains(document.activeElement)) {
    dialog.value?.querySelector<HTMLElement>('input, textarea, select, button')?.focus({ preventScroll: true })
  }
})

onUnmounted(() => {
  document.removeEventListener('keydown', onKey)
  previous?.focus?.({ preventScroll: true })
})
</script>

<template>
  <div class="backdrop" @click.self="emit('close')">
    <div ref="dialog" role="dialog" aria-modal="true" :aria-labelledby="titleId" class="dialog" :style="{ maxWidth: `${width}px` }">
      <slot :title-id="titleId" />
    </div>
  </div>
</template>

<style scoped>
.backdrop {
  position: fixed;
  inset: 0;
  z-index: 10;
  overflow: auto;
  background: rgba(21, 23, 21, 0.32);
  display: flex;
  justify-content: center;
  align-items: flex-start;
  padding: 96px 16px 24px;
}

.dialog {
  width: 100%;
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: 12px;
  box-shadow: 0 24px 48px -12px rgba(21, 23, 21, 0.22);
  overflow: hidden;
}

.dialog :deep(h2) {
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.dialog :deep(.dialog-actions) {
  padding: 16px 24px;
  border-top: 1px solid var(--line);
  display: flex;
  justify-content: flex-end;
  gap: 8px;
  flex-wrap: wrap;
}
</style>
