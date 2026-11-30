<script setup lang="ts">
/** Inline message box: a title line and optional detail. `ok` for confirmations, `warn`/`danger` for problems. */
import Icon from './Icon.vue'

withDefaults(defineProps<{ tone?: 'ok' | 'warn' | 'danger'; title: string }>(), { tone: 'ok' })
</script>

<template>
  <div class="notice" :class="tone" :role="tone === 'ok' ? 'status' : 'alert'">
    <Icon :name="tone === 'ok' ? 'check' : 'alert'" :size="16" class="icon" />
    <span class="body">
      <span class="title">{{ title }}</span>
      <span v-if="$slots.default" class="detail"><slot /></span>
    </span>
  </div>
</template>

<style scoped>
.notice {
  padding: 14px;
  border: 1px solid var(--accent-line);
  background: rgba(77, 182, 160, 0.06);
  border-radius: var(--radius);
  display: flex;
  gap: 10px;
  font-size: 13px;
}

.icon {
  flex: none;
  margin-top: 1px;
  color: var(--accent-text);
}

.warn {
  border-color: #fedf89;
  background: #fffaeb;
}

.warn .icon {
  color: var(--warn-text);
}

.danger {
  border-color: #fecdca;
  background: #fef3f2;
}

.danger .icon {
  color: var(--danger-text);
}

.body {
  /* Long content (a code, a command) wraps or scrolls inside the box instead of widening it. */
  flex: 1;
  min-width: 0;
}

.title {
  font-weight: 500;
}

.detail {
  display: block;
  color: var(--muted);
}

.detail :deep(a) {
  color: var(--ink);
}
</style>
