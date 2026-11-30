<script setup lang="ts">
/**
 * A command or value with a Copy button. `framed` adds the outer tinted frame and a "$" prompt,
 * used for install commands. The highlighted slot lets a token stand out inside the text.
 */
import { ref } from 'vue'
import Icon from './Icon.vue'
import { copyText } from '../lib/clipboard'

const props = withDefaults(defineProps<{ text: string; framed?: boolean; prompt?: boolean }>(), {
  framed: false,
  prompt: false,
})

const copied = ref(false)
const code = ref<HTMLElement>()
async function copy() {
  if (!(await copyText(props.text, code.value))) return
  copied.value = true
  setTimeout(() => (copied.value = false), 1200)
}
</script>

<template>
  <div :class="{ frame: framed }">
    <div class="field" :class="{ framed }">
      <div v-if="prompt" class="prompt mono" aria-hidden="true">$</div>
      <code ref="code" class="mono"><slot>{{ text }}</slot></code>
      <button type="button" class="copy hover-tint" :aria-label="copied ? 'Copied' : 'Copy to clipboard'" @click="copy">
        <Icon v-if="framed" :name="copied ? 'checkSmall' : 'copy'" :size="14" />{{ copied ? 'Copied' : 'Copy' }}
      </button>
    </div>
  </div>
</template>

<style scoped>
.frame {
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  padding: 6px;
  background: var(--tint);
}

.field {
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--white);
  display: flex;
  align-items: stretch;
  overflow: hidden;
}

.prompt {
  padding: 12px 10px;
  background: var(--tint);
  border-right: 1px solid var(--line);
  font-size: 12px;
  color: var(--faint);
}

code {
  flex: 1;
  min-width: 0;
  padding: 10px 12px;
  font-size: 13px;
  color: var(--ink);
  overflow-x: auto;
  white-space: nowrap;
}

.framed code {
  padding: 12px 14px;
}

.copy {
  flex: none;
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 0 12px;
  border: 0;
  border-left: 1px solid var(--line);
  background: var(--white);
  font-size: 13px;
  font-weight: 500;
}

.framed .copy {
  padding: 0 14px;
}
</style>
