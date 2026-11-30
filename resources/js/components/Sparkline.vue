<script setup lang="ts">
/** Tiny line chart of recent samples on a 0..max scale, averaged down to a few points. */
import { computed } from 'vue'

/**
 * `max`: the top of a fixed scale. `fit`: instead, scale to twice the line's peak (at least
 * `fit`) so a quiet series like an idle CPU sits mid-band and its changes show.
 */
const props = withDefaults(defineProps<{ values: number[]; max?: number; fit?: number }>(), { max: 100, fit: undefined })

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

const top = computed(() =>
  props.fit === undefined ? props.max : Math.min(props.max, Math.max(props.fit, Math.max(0, ...smoothed.value) * 2)),
)

const points = computed(() => {
  const v = smoothed.value
  const step = v.length > 1 ? 120 / (v.length - 1) : 0
  return v.map((y, i) => `${Math.round(i * step * 100) / 100},${31 - (Math.min(y, top.value) / top.value) * 30}`).join(' ')
})
</script>

<template>
  <svg viewBox="0 0 120 32" width="100%" height="32" preserveAspectRatio="none" aria-hidden="true">
    <!-- The floor: 2 px at the band's bottom, the same as a Meter's track, so charts and bars line up. -->
    <line class="floor" x1="0" y1="31" x2="120" y2="31" />
    <polyline :points="points" />
  </svg>
</template>

<style scoped>
polyline {
  fill: none;
  stroke: var(--ink);
  stroke-width: 1.5;
  stroke-linejoin: round;
  /* The SVG stretches to its width; keep the line as thick as written. */
  vector-effect: non-scaling-stroke;
}

.floor {
  stroke: var(--line);
  stroke-width: 2;
  vector-effect: non-scaling-stroke;
}
</style>
