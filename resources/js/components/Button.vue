<script setup lang="ts">
/**
 * A button, or a link styled as one when `href` is set.
 * Primary is ink-filled (never accent); secondary is white with a border; danger is for destructive actions.
 */
import { Link } from '@inertiajs/vue3'

withDefaults(
  defineProps<{
    href?: string
    variant?: 'primary' | 'secondary' | 'ghost'
    /** sm 32px, md 36px (13px text), lg 40px, xl 42px (auth forms). */
    size?: 'sm' | 'md' | 'lg' | 'xl'
    type?: 'button' | 'submit'
    block?: boolean
    /** Square, for icon-only buttons. Needs an aria-label. */
    square?: boolean
    disabled?: boolean
    loading?: boolean
    /** Destructive: red fill on primary, red text on secondary. */
    danger?: boolean
    /**
     * With `href`: a plain link whose click the page handles (e.g. opening a dialog), while the URL
     * still works when opened in a new tab or reloaded.
     */
    inPlace?: boolean
  }>(),
  {
    href: undefined,
    variant: 'primary',
    size: 'lg',
    type: 'button',
    block: false,
    square: false,
    disabled: false,
    loading: false,
    danger: false,
    inPlace: false,
  },
)

const emit = defineEmits<{ click: [event: MouseEvent] }>()

function inPlaceClick(event: MouseEvent) {
  // Let modified clicks (new tab, new window) behave like a normal link.
  if (event.metaKey || event.ctrlKey || event.shiftKey || event.button !== 0) return
  event.preventDefault()
  emit('click', event)
}
</script>

<template>
  <a
    v-if="href && inPlace && !disabled"
    :href="href"
    class="btn"
    :class="[variant, size, { block, square, danger }]"
    @click="inPlaceClick"
  >
    <slot />
  </a>
  <Link
    v-else-if="href && !disabled"
    :href="href"
    class="btn"
    :class="[variant, size, { block, square, danger }]"
  >
    <slot />
  </Link>
  <button
    v-else
    :type="type"
    class="btn"
    :class="[variant, size, { block, square, danger }]"
    :disabled="disabled || loading"
    :aria-busy="loading || undefined"
    @click="emit('click', $event)"
  >
    <slot />
  </button>
</template>

<style scoped>
button.btn {
  box-sizing: border-box;
}

.btn {
  /* Links size their height without the border, buttons include it, as in the design. */
  box-sizing: content-box;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  padding: 0 16px;
  border-radius: var(--radius-sm);
  border: 0;
  font-weight: 500;
  white-space: nowrap;
  transition:
    transform 120ms,
    background 120ms;
}

.btn:active:not(:disabled) {
  transform: scale(0.98);
}

.btn:disabled {
  opacity: 0.5;
  cursor: default;
}

.primary {
  background: var(--ink);
  color: var(--white);
}

.primary:hover:not(:disabled) {
  background: var(--ink-hover);
}

.secondary {
  padding: 0 14px;
  background: var(--white);
  border: 1px solid var(--line-strong);
  color: var(--ink);
}

.secondary:hover:not(:disabled),
.ghost:hover:not(:disabled) {
  background: var(--tint);
}

.ghost {
  padding: 0 14px;
  background: transparent;
  color: var(--muted);
  font-weight: 400;
}

.primary.danger {
  background: var(--danger-text);
}

.primary.danger:hover:not(:disabled) {
  background: #912018;
}

.secondary.danger {
  color: var(--danger-text);
}

.sm {
  height: 32px;
  padding: 0 10px;
  font-size: 13px;
  font-weight: 400;
}

.md {
  height: 36px;
  padding: 0 12px;
  font-size: 13px;
}

.lg {
  height: 40px;
}

.xl {
  height: 42px;
}

.block {
  display: flex;
}

button.block {
  width: 100%;
}

.square {
  padding: 0;
}

.square.sm {
  width: 32px;
}

.square.md {
  width: 36px;
}

.square.lg {
  width: 40px;
}
</style>
