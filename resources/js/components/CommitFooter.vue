<script setup lang="ts">
/** The footer on every page: just the running commit, centred. `compact` is for auth pages. */
defineProps<{ commit: string; compact?: boolean }>()
</script>

<template>
  <footer :class="{ compact }">
    <span class="mono" title="Commit">{{ commit }}</span>
  </footer>
</template>

<style scoped>
footer {
  margin-top: auto;
  padding: 80px 24px 56px;
  display: flex;
  justify-content: center;
}

footer.compact {
  margin-top: 0;
  padding: 16px 0 8px;
}

span {
  font-size: 12px;
  color: var(--faint);
}
</style>
