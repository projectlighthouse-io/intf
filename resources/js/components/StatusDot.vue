<script setup lang="ts">
/** 7px status dot. Always pair it with a word: colour alone never carries meaning. */
withDefaults(defineProps<{ tone?: 'ok' | 'warn' | 'danger' | 'idle'; live?: boolean }>(), {
  tone: 'ok',
  live: false,
})
</script>

<template>
  <span class="dot" :class="[tone, { live }]" aria-hidden="true" />
</template>

<style scoped>
.dot {
  width: 7px;
  height: 7px;
  flex: none;
  border-radius: 50%;
  display: inline-block;
}

.ok {
  background: var(--accent);
}

.warn {
  background: var(--warn);
}

.danger {
  background: var(--danger);
}

.idle {
  background: var(--line-strong);
}
</style>
