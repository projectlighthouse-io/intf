<script setup lang="ts">
/** Labelled text input with optional help text, error and a trailing label link (e.g. "Forgot?"). */
import { onMounted, ref, useId } from 'vue'

withDefaults(
  defineProps<{
    label: string
    type?: string
    autocomplete?: string
    help?: string
    error?: string
    mono?: boolean
    /** Focus on mount: use for the first field the user should fill. */
    autofocus?: boolean
    size?: 'md' | 'lg'
  }>(),
  { type: 'text', autocomplete: undefined, help: undefined, error: undefined, mono: false, autofocus: false, size: 'lg' },
)

const model = defineModel<string>({ default: '' })
const id = useId()
const input = ref<HTMLInputElement>()

onMounted(() => {
  if (input.value?.autofocus) input.value.focus()
})
</script>

<template>
  <div>
    <div class="label-line">
      <label :for="id">{{ label }}</label>
      <slot name="aside" />
    </div>
    <input
      :id="id"
      ref="input"
      v-model="model"
      :type="type"
      :autocomplete="autocomplete"
      :autofocus="autofocus"
      :aria-describedby="help || error ? `${id}-help` : undefined"
      :aria-invalid="error ? true : undefined"
      :class="[size, { mono, invalid: error }]"
    />
    <slot name="below" />
    <p v-if="error" :id="`${id}-help`" class="help error">{{ error }}</p>
    <p v-else-if="help" :id="`${id}-help`" class="help">{{ help }}</p>
  </div>
</template>

<style scoped>
.label-line {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
}

label {
  display: block;
  font-weight: 500;
  font-size: 13px;
}

input {
  box-sizing: border-box;
  margin-top: 6px;
  width: 100%;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font: inherit;
  color: var(--ink);
  background: var(--white);
}

input.lg {
  height: 42px;
}

input.md {
  height: 40px;
}

input.mono {
  font-family: var(--mono);
}

input:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

input.invalid {
  border-color: var(--danger);
}

.help {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--muted);
}

.help.error {
  color: var(--danger-text);
}
</style>
