<script setup lang="ts">
/** A few log lines with line numbers; the last line can be marked as the newest. */
import type { LogLine } from '../types/join'

defineProps<{ lines: LogLine[]; firstNumber: number }>()
</script>

<template>
  <div class="panel mono">
    <div class="numbers" aria-hidden="true">
      <div v-for="(_, i) in lines" :key="i">{{ firstNumber + i }}</div>
    </div>
    <div class="lines">
      <div v-for="(line, i) in lines" :key="i" :class="line.tone">
        <span class="time">{{ line.time }}</span> {{ line.text }}
      </div>
    </div>
  </div>
</template>

<style scoped>
.panel {
  display: flex;
  font-size: 12px;
  line-height: 1.8;
}

.numbers {
  padding: 12px 10px;
  background: var(--tint);
  border-right: 1px solid var(--line);
  color: var(--faint);
  text-align: right;
}

.lines {
  flex: 1;
  min-width: 0;
  padding: 12px 14px;
  overflow-x: auto;
  white-space: nowrap;
  color: var(--muted);
}

.time {
  color: var(--faint);
}

.current {
  color: var(--ink);
  background: var(--tint);
  margin: 0 -14px;
  padding: 0 14px;
}

.error {
  color: var(--danger-text);
}
</style>
