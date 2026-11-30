<script setup lang="ts">
/** Thin usage bar. `value` is 0–100. */
withDefaults(defineProps<{ value: number; height?: number }>(), { height: 4 })
</script>

<template>
  <div class="track" :style="{ height: `${height}px` }" aria-hidden="true">
    <div class="fill" :style="{ width: `${Math.min(100, Math.max(0, value))}%`, height: `${height}px` }" />
  </div>
</template>

<style scoped>
.track {
  border-radius: 2px;
  background: var(--line);
}

.fill {
  border-radius: 2px;
  background: var(--ink);
}
</style>
