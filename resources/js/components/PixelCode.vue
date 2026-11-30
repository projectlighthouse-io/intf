<script setup lang="ts">
/** A status code drawn in pixels between pixel brackets, e.g. [404]. Decorative. */
import { computed } from 'vue'

const props = withDefaults(defineProps<{ code: string; tone?: 'ok' | 'danger'; width?: number }>(), {
  tone: 'ok',
  width: 350,
})

// 5 x 7 digits; '#' is a filled pixel.
const digits: Record<string, string[]> = {
  '0': ['.###.', '#...#', '#..##', '#.#.#', '##..#', '#...#', '.###.'],
  '1': ['..#..', '.##..', '..#..', '..#..', '..#..', '..#..', '.###.'],
  '2': ['.###.', '#...#', '....#', '...#.', '..#..', '.#...', '#####'],
  '3': ['####.', '....#', '....#', '.###.', '....#', '....#', '####.'],
  '4': ['...#.', '..##.', '.#.#.', '#..#.', '#####', '...#.', '...#.'],
  '5': ['#####', '#....', '####.', '....#', '....#', '#...#', '.###.'],
  '6': ['..##.', '.#...', '#....', '####.', '#...#', '#...#', '.###.'],
  '7': ['#####', '....#', '...#.', '..#..', '.#...', '.#...', '.#...'],
  '8': ['.###.', '#...#', '#...#', '.###.', '#...#', '#...#', '.###.'],
  '9': ['.###.', '#...#', '#...#', '.####', '....#', '...#.', '.##..'],
}
const open = ['###', '#..', '#..', '#..', '#..', '#..', '###']
const close = ['###', '..#', '..#', '..#', '..#', '..#', '###']

/** Place each glyph left to right with one empty column between them. */
const layout = computed(() => {
  const glyphs = [open, ...[...props.code].map((d) => digits[d] ?? digits['0']!), close]
  const cells: Array<{ x: number; y: number; bracket: boolean }> = []
  let x = 0
  glyphs.forEach((g, gi) => {
    const bracket = gi === 0 || gi === glyphs.length - 1
    g.forEach((row, y) => [...row].forEach((c, dx) => c === '#' && cells.push({ x: x + dx, y, bracket })))
    x += g[0]!.length + 1
  })
  return { cells, columns: x - 1 }
})
</script>

<template>
  <svg
    role="img"
    :aria-label="code"
    :viewBox="`0 0 ${layout.columns} 7`"
    :width="width"
    :height="Math.round((width / layout.columns) * 7)"
    shape-rendering="crispEdges"
    :class="tone"
  >
    <rect
      v-for="c in layout.cells"
      :key="`${c.x}-${c.y}`"
      :x="c.x"
      :y="c.y"
      width=".8"
      height=".8"
      :class="{ bracket: c.bracket }"
    />
  </svg>
</template>

<style scoped>
svg {
  display: block;
  max-width: 100%;
  height: auto;
  fill: var(--ink);
}

.ok .bracket {
  fill: var(--logo-teal);
}

.danger .bracket {
  fill: var(--danger);
}
</style>
