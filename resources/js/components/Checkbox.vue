<script setup lang="ts">
/** Checkbox with its label as the default slot. */
const checked = defineModel<boolean>({ default: false })
</script>

<template>
  <label class="check">
    <input v-model="checked" type="checkbox" />
    <span><slot /></span>
  </label>
</template>

<style scoped>
.check {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  color: var(--muted);
}

input {
  margin: 0;
  accent-color: var(--ink);
}

.check :deep(a) {
  color: var(--ink);
}
</style>
