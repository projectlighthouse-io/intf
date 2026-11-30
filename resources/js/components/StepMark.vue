<script setup lang="ts">
/** Round marker for a step in a list: done (ink tick), running (pulsing ring), pending, failed (red cross). */
import Icon from './Icon.vue'
import type { StepStatus } from '../types/join'

withDefaults(defineProps<{ status: StepStatus; size?: 18 | 20 }>(), { size: 20 })
</script>

<template>
  <span class="mark" :class="[status, { live: status === 'running' }]" :style="{ width: `${size}px`, height: `${size}px` }">
    <Icon v-if="status === 'done'" name="checkTiny" :size="size === 18 ? 9 : 10" :stroke="1.8" />
    <Icon v-else-if="status === 'failed'" name="crossTiny" :size="size === 18 ? 9 : 10" :stroke="1.8" />
    <span v-else-if="status === 'running'" class="core" />
  </span>
</template>

<style scoped>
.mark {
  flex: none;
  border-radius: 50%;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: center;
  color: var(--white);
}

.done {
  background: var(--ink);
}

.failed {
  background: var(--danger);
}

.running {
  border: 1.5px solid var(--accent);
}

.pending {
  border: 1.5px solid var(--line-strong);
}

.core {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
}
</style>
