<script setup lang="ts">
/** An on/off switch. `label` names it for screen readers. */
const on = defineModel<boolean>({ default: false })
defineProps<{ label: string; disabled?: boolean }>()
</script>

<template>
  <button
    type="button"
    role="switch"
    class="toggle"
    :aria-checked="on"
    :aria-label="label"
    :disabled="disabled"
    @click="on = !on"
  >
    <span class="knob" />
  </button>
</template>

<style scoped>
.toggle {
  flex: none;
  width: 36px;
  height: 20px;
  padding: 2px;
  border: 1px solid var(--line-strong);
  border-radius: 999px;
  background: var(--tint);
  display: flex;
  align-items: center;
}

.toggle[aria-checked='true'] {
  background: var(--ink);
  border-color: var(--ink);
}

.toggle:disabled {
  opacity: 0.5;
}

.knob {
  width: 14px;
  height: 14px;
  border-radius: 50%;
  background: var(--white);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.15);
  transition: transform 120ms;
}

.toggle[aria-checked='true'] .knob {
  transform: translateX(16px);
}

@media (prefers-reduced-motion: reduce) {
  .knob {
    transition: none;
  }
}
</style>
