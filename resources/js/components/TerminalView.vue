<script setup lang="ts">
/**
 * A real terminal (xterm.js) attached to a machine over the panel's WebSocket.
 * Messages are JSON: {type:"input",data} and {type:"resize",cols,rows} out; output in as binary frames (or text).
 * `scrollback` is written first, so reattaching to a session shows what was already there.
 */
import { FitAddon } from '@xterm/addon-fit'
import { Terminal } from '@xterm/xterm'
import '@xterm/xterm/css/xterm.css'
import { onMounted, onUnmounted, ref } from 'vue'

const props = defineProps<{ wsUrl: string | null; scrollback: string; label: string }>()
const emit = defineEmits<{ status: [state: 'connecting' | 'open' | 'closed'] }>()

const el = ref<HTMLDivElement>()
let term: Terminal | undefined
let socket: WebSocket | undefined
let observer: ResizeObserver | undefined

function css(name: string): string {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim()
}

onMounted(() => {
  term = new Terminal({
    fontFamily: "'Geist Mono', ui-monospace, monospace",
    fontSize: 13,
    lineHeight: 1.55,
    cursorBlink: false,
    cursorStyle: 'block',
    theme: {
      background: css('--tint'),
      foreground: css('--ink'),
      cursor: css('--ink'),
      cursorAccent: css('--tint'),
      selectionBackground: 'rgba(77, 182, 160, 0.25)',
      green: css('--accent-text'),
      brightBlack: css('--muted'),
    },
  })
  const fit = new FitAddon()
  term.loadAddon(fit)
  term.open(el.value!)
  fit.fit()
  term.write(props.scrollback)

  observer = new ResizeObserver(() => {
    fit.fit()
    if (socket?.readyState === WebSocket.OPEN && term) {
      socket.send(JSON.stringify({ type: 'resize', cols: term.cols, rows: term.rows }))
    }
  })
  observer.observe(el.value!)

  if (!props.wsUrl) return
  emit('status', 'connecting')
  socket = new WebSocket(props.wsUrl)
  // Output arrives as binary frames. The default (Blob) can't be read synchronously, and
  // `new Uint8Array(blob)` is empty: the terminal would show nothing.
  socket.binaryType = 'arraybuffer'
  socket.onopen = () => {
    emit('status', 'open')
    socket?.send(JSON.stringify({ type: 'resize', cols: term!.cols, rows: term!.rows }))
  }
  socket.onmessage = (e) => term?.write(typeof e.data === 'string' ? e.data : new Uint8Array(e.data))
  socket.onclose = () => emit('status', 'closed')
  term.onData((data) => {
    if (socket?.readyState === WebSocket.OPEN) socket.send(JSON.stringify({ type: 'input', data }))
  })
})

onUnmounted(() => {
  observer?.disconnect()
  socket?.close()
  term?.dispose()
})

defineExpose({ focus: () => term?.focus() })
</script>

<template>
  <div ref="el" role="log" :aria-label="label" class="term" />
</template>

<style scoped>
.term {
  background: var(--tint);
  padding: 16px 20px;
  height: 420px;
}

.term :deep(.xterm-viewport) {
  background: var(--tint) !important;
}
</style>
