<script setup lang="ts">
/**
 * One metric over time as a plain SVG line chart: x is time across the window, y runs from
 * 0 to `max` (or the data's own peak). Missing points break the line rather than bridging
 * the gap. A second series (`other`) is drawn fainter, e.g. bytes sent beside received.
 */
import { computed } from 'vue'

const props = withDefaults(
  defineProps<{
    /** [unix seconds, value] pairs, oldest first; `null` values are gaps. */
    values: Array<[number, number | null]>
    other?: Array<[number, number | null]>
    from: number
    to: number
    /** Seconds between points: a longer step between two points is a gap. */
    step: number
    /** Fixed top of the scale, e.g. 100 for percentages. Unset: the data's peak. */
    max?: number
    /** How to write a value on the axis. */
    format: (v: number) => string
    label: string
  }>(),
  { other: () => [], max: undefined },
)

const W = 600
const H = 120

const top = computed(() => {
  if (props.max !== undefined) return props.max
  const peak = Math.max(0, ...[...props.values, ...props.other].map(([, v]) => v ?? 0))
  return peak > 0 ? peak * 1.15 : 1
})

function path(series: Array<[number, number | null]>): string {
  const span = Math.max(1, props.to - props.from)
  let d = ''
  let last: number | null = null
  for (const [at, v] of series) {
    if (v === null) {
      last = null
      continue
    }
    const x = ((at - props.from) / span) * W
    const y = H - (Math.min(v, top.value) / top.value) * (H - 4) - 2
    d += `${last === null || at - last > props.step * 1.5 ? 'M' : 'L'}${x.toFixed(1)},${y.toFixed(1)} `
    last = at
  }
  return d.trim()
}

const main = computed(() => path(props.values))
const second = computed(() => path(props.other))
const latest = computed(() => [...props.values].reverse().find(([, v]) => v !== null)?.[1] ?? null)
</script>

<template>
  <figure class="chart-fig">
    <figcaption>
      <span class="lbl">{{ label }}</span>
      <span class="mono now">{{ latest === null ? '—' : format(latest) }}</span>
    </figcaption>
    <div class="plot">
      <svg :viewBox="`0 0 ${W} ${H}`" preserveAspectRatio="none" role="img" :aria-label="`${label} over time`">
        <line class="grid" x1="0" :x2="W" :y1="H / 2" :y2="H / 2" vector-effect="non-scaling-stroke" />
        <line class="grid" x1="0" :x2="W" :y1="H - 1" :y2="H - 1" vector-effect="non-scaling-stroke" />
        <path v-if="second" class="line other" :d="second" vector-effect="non-scaling-stroke" />
        <path v-if="main" class="line" :d="main" vector-effect="non-scaling-stroke" />
      </svg>
      <span class="mono axis top">{{ format(top) }}</span>
      <span v-if="!main" class="empty muted">No data for this range yet.</span>
    </div>
  </figure>
</template>

<style scoped>
.chart-fig {
  margin: 0;
  min-width: 0;
}

figcaption {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  margin-bottom: 8px;
}

.now {
  font-size: 13px;
}

.plot {
  position: relative;
  height: 120px;
}

svg {
  width: 100%;
  height: 100%;
  display: block;
}

.grid {
  stroke: var(--line);
  stroke-width: 1;
}

.line {
  fill: none;
  stroke: var(--ink);
  stroke-width: 1.6;
  stroke-linejoin: round;
}

.line.other {
  stroke: var(--accent);
}

.axis {
  position: absolute;
  top: 0;
  right: 0;
  font-size: 10px;
  color: var(--faint);
}

.empty {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 13px;
}
</style>
