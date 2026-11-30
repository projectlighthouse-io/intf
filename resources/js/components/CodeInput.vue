<script setup lang="ts">
/**
 * Six one-digit boxes for an authenticator code, split 3 + 3. Typing moves forward, Backspace moves back,
 * and pasting a whole code fills every box.
 */
import { onMounted, ref, watch } from 'vue'

const props = withDefaults(defineProps<{ length?: number; autofocus?: boolean }>(), { length: 6, autofocus: false })
const code = defineModel<string>({ default: '' })
const boxes = ref<HTMLInputElement[]>([])

// One entry per box, so a gap in the middle stays a gap instead of shifting later digits.
const values = ref<string[]>(Array.from({ length: props.length }, (_, i) => code.value[i] ?? ''))

// Keep boxes in step when the parent changes the code (e.g. clears it after a failed attempt).
watch(code, (next) => {
  if (next !== values.value.join('')) values.value = Array.from({ length: props.length }, (_, i) => next[i] ?? '')
})

function setDigit(i: number, value: string) {
  values.value[i] = value.replace(/\D/g, '').slice(-1)
  code.value = values.value.join('')
  if (values.value[i] && i < props.length - 1) boxes.value[i + 1]?.focus()
}

function onKey(i: number, e: KeyboardEvent) {
  if (e.key === 'Backspace' && !values.value[i] && i > 0) boxes.value[i - 1]?.focus()
}

function onPaste(e: ClipboardEvent) {
  const pasted = (e.clipboardData?.getData('text') ?? '').replace(/\D/g, '').slice(0, props.length)
  if (!pasted) return
  e.preventDefault()
  values.value = Array.from({ length: props.length }, (_, i) => pasted[i] ?? '')
  code.value = pasted
  boxes.value[Math.min(pasted.length, props.length - 1)]?.focus()
}

onMounted(() => {
  if (props.autofocus) boxes.value[Math.min(code.value.length, props.length - 1)]?.focus()
})
</script>

<template>
  <fieldset>
    <legend>Code</legend>
    <div class="grid">
      <template v-for="i in length" :key="i">
        <span v-if="i === length / 2 + 1" class="dash" aria-hidden="true" />
        <input
          :ref="(el) => (boxes[i - 1] = el as HTMLInputElement)"
          :value="values[i - 1]"
          :aria-label="`Digit ${i}`"
          maxlength="1"
          inputmode="numeric"
          autocomplete="one-time-code"
          class="mono"
          @input="setDigit(i - 1, ($event.target as HTMLInputElement).value)"
          @keydown="onKey(i - 1, $event)"
          @paste="onPaste"
        />
      </template>
    </div>
  </fieldset>
</template>

<style scoped>
fieldset {
  border: 0;
  margin: 0;
  padding: 0;
}

legend {
  padding: 0;
  font-weight: 500;
  font-size: 13px;
}

.grid {
  margin-top: 8px;
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr)) 10px repeat(3, minmax(0, 1fr));
  gap: 8px;
  align-items: center;
}

.dash {
  height: 2px;
  background: var(--line-strong);
}

input {
  box-sizing: border-box;
  width: 100%;
  min-width: 0;
  padding: 0;
  height: 52px;
  text-align: center;
  font-size: 22px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius);
  color: var(--ink);
  outline: none;
}

input:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
}
</style>
