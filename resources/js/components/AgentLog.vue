<script setup lang="ts">
/** Recent agent log lines in mono. `fade` dissolves the bottom, for a live tail. */
import type { LogLine } from '../types/join'

defineProps<{ lines: LogLine[]; fade?: boolean }>()
</script>

<template>
  <div class="log mono" :class="{ fade }">
    <div v-for="(line, i) in lines" :key="i" :class="line.tone">
      <span class="time">{{ line.time }}</span> {{ line.text }}
    </div>
  </div>
</template>

<style scoped>
.log {
  border-top: 1px solid var(--line);
  background: var(--tint);
  padding: 14px 24px;
  font-size: 12px;
  line-height: 1.7;
  color: var(--muted);
}

.fade {
  mask-image: linear-gradient(180deg, #000 55%, transparent);
}

.time {
  color: var(--faint);
}

.current {
  color: var(--ink);
}

.error {
  color: var(--danger-text);
}
</style>
