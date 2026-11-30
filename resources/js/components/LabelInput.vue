<script setup lang="ts">
/** Chips input for machine labels. Enter or comma adds a label, Backspace on empty removes the last. */
import { ref } from 'vue'

defineProps<{
  id: string
  placeholder?: string
  /** Show a × on each chip, for editing existing labels. */
  removable?: boolean
  size?: 'md' | 'lg'
}>()
const labels = defineModel<string[]>({ default: () => [] })
const draft = ref('')

function add() {
  const label = draft.value.trim().toLowerCase().replace(/[^a-z0-9-]/g, '')
  if (label && !labels.value.includes(label)) labels.value = [...labels.value, label]
  draft.value = ''
}

function remove(label: string) {
  labels.value = labels.value.filter((l) => l !== label)
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Enter' || e.key === ',') {
    e.preventDefault()
    add()
  } else if (e.key === 'Backspace' && !draft.value && labels.value.length) {
    labels.value = labels.value.slice(0, -1)
  }
}
</script>

<template>
  <div class="box" :class="size ?? 'md'">
    <span v-for="label in labels" :key="label" class="chip mono" :class="{ removable }">
      {{ label }}<button v-if="removable" type="button" :aria-label="`Remove label ${label}`" class="x" @click="remove(label)">×</button>
    </span>
    <input :id="id" v-model="draft" :placeholder="placeholder ?? 'Add label'" @keydown="onKey" @blur="add" />
  </div>
</template>

<style scoped>
.box {
  box-sizing: border-box;
  padding: 6px 8px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  align-items: center;
}

.md {
  min-height: 40px;
}

.lg {
  min-height: 42px;
}

.box:focus-within {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
}

.chip {
  font-size: 12px;
  padding: 2px 8px;
  border-radius: 999px;
  border: 1px solid var(--line);
  background: var(--tint);
}

.chip.removable {
  padding: 2px 4px 2px 8px;
  display: flex;
  align-items: center;
  gap: 4px;
}

.x {
  border: 0;
  background: transparent;
  padding: 0 2px;
  color: var(--muted);
  font-size: 13px;
  line-height: 1;
}

.lg input {
  height: 26px;
}

input {
  flex: 1;
  min-width: 80px;
  border: 0;
  outline: none;
  font: inherit;
  font-size: 13px;
  height: 24px;
}
</style>
