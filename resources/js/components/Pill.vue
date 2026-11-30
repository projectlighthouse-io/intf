<script setup lang="ts">
/** Small rounded tag in mono: labels like "home", roles like "hub". `accent` marks a role. */
withDefaults(defineProps<{ tone?: 'neutral' | 'accent' | 'warn' | 'danger' }>(), { tone: 'neutral' })
</script>

<template>
  <span class="pill" :class="tone"><slot /></span>
</template>

<style scoped>
.pill {
  font-family: var(--mono);
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  border: 1px solid var(--line);
  color: var(--muted);
  white-space: nowrap;
}

.accent {
  border-color: var(--accent-line);
  color: var(--accent-text);
  background: rgba(77, 182, 160, 0.1);
}

.warn {
  border-color: #fedf89;
  color: var(--warn-text);
  background: #fffaeb;
}

.danger {
  border-color: #fecdca;
  color: var(--danger-text);
  background: #fef3f2;
}
</style>
