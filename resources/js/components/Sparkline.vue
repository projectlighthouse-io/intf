<script setup lang="ts">
/**
 * Tiny line chart of recent samples, averaged down to a few points. The line's lowest point
 * rests on the band's floor (the level a Meter sits on), and it rises only as far as it
 * varies: `span` is the change that fills the band, so small wobbles stay small.
 */
import { computed } from 'vue'

const props = withDefaults(defineProps<{ values: number[]; span?: number }>(), { span: 20 })

/** At most this many points: an hour of 15 s samples (240) averaged into a calm line. */
const POINTS = 24

const smoothed = computed(() => {
  const v = props.values
  if (v.length <= POINTS) return v
  const size = v.length / POINTS
  return Array.from({ length: POINTS }, (_, i) => {
    const bucket = v.slice(Math.floor(i * size), Math.floor((i + 1) * size))
    return bucket.reduce((a, b) => a + b, 0) / bucket.length
  })
})

const points = computed(() => {
  const v = smoothed.value
  const low = Math.min(...v)
  const range = Math.max(props.span, Math.max(...v) - low)
  const step = v.length > 1 ? 120 / (v.length - 1) : 0
  return v.map((y, i) => `${Math.round(i * step * 100) / 100},${31 - ((y - low) / range) * 30}`).join(' ')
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
  stroke-width: 2;
  stroke-linejoin: round;
  /* The SVG stretches to its width; keep the line as thick as written, and as the Meter. */
  vector-effect: non-scaling-stroke;
}
</style>
