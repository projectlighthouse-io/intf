<script setup lang="ts">
/**
 * The `[intf]` wordmark: pixel brackets in teal, "int" near-black and "f" grey in Geist Mono.
 * `px` is the size of one bracket pixel; the text scales with it.
 */
import { computed } from 'vue'

const props = withDefaults(defineProps<{ px?: number }>(), { px: 3 })

// 3 x 7 grids for the brackets; true = filled.
const open = ['###', '#..', '#..', '#..', '#..', '#..', '###']
const close = ['###', '..#', '..#', '..#', '..#', '..#', '###']

function cells(grid: string[]) {
  return grid.flatMap((row, y) => [...row].flatMap((c, x) => (c === '#' ? [{ x, y }] : [])))
}

const left = cells(open)
const right = cells(close)
const fontSize = computed(() => Math.round(props.px * 5.6))
const gap = computed(() => Math.max(2, props.px))
</script>

<template>
  <span class="logo" role="img" aria-label="intf" :style="{ gap: `${gap}px` }">
    <svg aria-hidden="true" viewBox="0 0 3 7" :width="px * 3" :height="px * 7" shape-rendering="crispEdges">
      <rect v-for="c in left" :key="`${c.x}-${c.y}`" :x="c.x" :y="c.y" width=".8" height=".8" />
    </svg>
    <span class="word" aria-hidden="true" :style="{ fontSize: `${fontSize}px` }"><span class="int">int</span><span class="f">f</span></span>
    <svg aria-hidden="true" viewBox="0 0 3 7" :width="px * 3" :height="px * 7" shape-rendering="crispEdges">
      <rect v-for="c in right" :key="`${c.x}-${c.y}`" :x="c.x" :y="c.y" width=".8" height=".8" />
    </svg>
  </span>
</template>

<style scoped>
.logo {
  display: inline-flex;
  align-items: center;
  line-height: 1;
}

svg {
  display: block;
  flex: none;
  fill: var(--logo-teal);
}

.word {
  font-family: var(--mono);
  font-weight: 500;
  letter-spacing: -0.02em;
}

.int {
  color: var(--logo-ink);
}

.f {
  color: var(--logo-f);
}
</style>
