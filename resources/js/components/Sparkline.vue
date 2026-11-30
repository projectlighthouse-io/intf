<script setup lang="ts">
/** Tiny line chart of recent samples. Values are drawn on a fixed 0..max scale, not stretched. */
import { computed } from 'vue'

const props = withDefaults(defineProps<{ values: number[]; max?: number }>(), { max: 100 })

const points = computed(() => {
  const step = props.values.length > 1 ? 120 / (props.values.length - 1) : 0
  return props.values.map((v, i) => `${Math.round(i * step * 100) / 100},${32 - (Math.min(v, props.max) / props.max) * 32}`).join(' ')
})
</script>

<template>
  <svg viewBox="0 0 120 32" width="100%" height="32" preserveAspectRatio="none" aria-hidden="true">
    <polyline :points="points" />
  </svg>
</template>

<style scoped>
polyline {
  fill: none;
  stroke: var(--ink);
  stroke-width: 1.4;
}
</style>
