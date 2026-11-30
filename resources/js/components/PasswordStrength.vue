<script setup lang="ts">
/**
 * Four-segment strength bar plus a line of text. The score is a rough guide for the user;
 * the server enforces the real rule (minimum length, breached-password check).
 */
import { computed } from 'vue'

const props = withDefaults(defineProps<{ password: string; minLength?: number; showMinimum?: boolean }>(), {
  minLength: 12,
  showMinimum: false,
})

const score = computed(() => {
  const p = props.password
  if (!p) return 0
  let s = p.length >= props.minLength ? 2 : 1
  if (p.length >= 16) s++
  if (/[^a-z0-9]/i.test(p) && /\d/.test(p) && /[A-Z]/.test(p)) s++
  return Math.min(4, s)
})

const word = computed(() => ['Too short', 'Weak', 'Fair', 'Strong', 'Very strong'][score.value])
</script>

<template>
  <div v-if="password">
    <div class="bars" aria-hidden="true">
      <span v-for="i in 4" :key="i" :class="{ on: i <= score }" />
    </div>
    <p class="text">
      {{ word }} · {{ password.length }} characters<template v-if="showMinimum">. At least {{ minLength }} needed.</template>
    </p>
  </div>
</template>

<style scoped>
.bars {
  display: flex;
  gap: 4px;
  margin-top: 8px;
}

.bars span {
  flex: 1;
  height: 3px;
  border-radius: 2px;
  background: var(--line);
}

.bars span.on {
  background: var(--ink);
}

.text {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}
</style>
