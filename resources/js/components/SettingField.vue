<script setup lang="ts">
/** A settings input: label, one line of help, then the field. `suffix` adds a unit like "seconds". */
import { useId } from 'vue'

withDefaults(
  defineProps<{ label: string; help?: string; mono?: boolean; readonly?: boolean; suffix?: string; error?: string; inputmode?: 'numeric' | 'text' }>(),
  { help: undefined, mono: false, readonly: false, suffix: undefined, error: undefined, inputmode: 'text' },
)

const model = defineModel<string | number>({ default: '' })
const id = useId()
</script>

<template>
  <div>
    <label :for="id">{{ label }}</label>
    <p v-if="help" :id="`${id}-help`" class="help">{{ help }}</p>
    <div v-if="suffix" class="group" :class="{ invalid: error }">
      <input :id="id" v-model="model" :class="{ mono }" :inputmode="inputmode" :aria-describedby="help ? `${id}-help` : undefined" />
      <span class="suffix">{{ suffix }}</span>
    </div>
    <input
      v-else
      :id="id"
      v-model="model"
      class="field"
      :class="{ mono, invalid: error }"
      :readonly="readonly"
      :inputmode="inputmode"
      :aria-describedby="help ? `${id}-help` : undefined"
      :aria-invalid="error ? true : undefined"
    />
    <p v-if="error" class="error">{{ error }}</p>
  </div>
</template>

<style scoped>
label {
  display: block;
  font-weight: 500;
}

.help {
  margin: 2px 0 8px;
  color: var(--muted);
  font-size: 13px;
}

.field {
  box-sizing: border-box;
  width: 100%;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font: inherit;
  background: var(--white);
  color: var(--ink);
}

.mono {
  font-family: var(--mono);
  font-size: 13px;
}

.field[readonly] {
  border-color: var(--line);
  background: var(--tint);
  color: var(--muted);
}

.field:focus,
.group:focus-within {
  border-color: var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.field[readonly]:focus {
  border-color: var(--line);
  box-shadow: none;
}

.group {
  display: flex;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.group input {
  flex: 1;
  min-width: 0;
  height: 38px;
  padding: 0 12px;
  border: 0;
  outline: none;
  background: var(--white);
  color: var(--ink);
}

.suffix {
  padding: 0 12px;
  display: flex;
  align-items: center;
  background: var(--tint);
  border-left: 1px solid var(--line);
  color: var(--muted);
  font-size: 13px;
}

.invalid {
  border-color: var(--danger);
}

.error {
  margin: 6px 0 0;
  font-size: 12px;
  color: var(--danger-text);
}
</style>
