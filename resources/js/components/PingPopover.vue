<script setup lang="ts">
/**
 * Ping a machine over the mesh from another machine (or the control plane) and show each reply.
 * The server streams replies into `run`; this component only renders and restarts.
 */
import { router, usePoll } from '@inertiajs/vue3'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import Button from './Button.vue'
import StatusDot from './StatusDot.vue'

export interface PingRun {
  /** A `sources` value; null when sent from the control plane. */
  from: string | null
  replies: Array<{ seq: number; ms: number | null }>
  count: number
  running: boolean
}

const props = defineProps<{
  target: { name: string; mesh_ip: string }
  sources: Array<{ value: string; label: string }>
  run: PingRun | null
  action: string
}>()
const emit = defineEmits<{ close: [] }>()

// The last run's source if it's still a choice, else the first machine: never an empty select.
const values = props.sources.map((s) => s.value)
const from = ref(props.run?.from && values.includes(props.run.from) ? props.run.from : (props.sources[0]?.value ?? ''))

// While a ping runs, fetch only `ping` once a second (a partial reload): replies appear as
// they come, and nothing else on the page reloads.
const poll = usePoll(1000, { only: ['ping'] }, { autoStart: false })
watch(
  () => props.run?.running,
  (running) => (running ? poll.start() : poll.stop()),
  { immediate: true },
)
const replies = computed(() => props.run?.replies ?? [])
const received = computed(() => replies.value.filter((r) => r.ms !== null))
const loss = computed(() => (replies.value.length ? Math.round((1 - received.value.length / replies.value.length) * 100) : 0))
const average = computed(() =>
  received.value.length ? (received.value.reduce((a, r) => a + (r.ms ?? 0), 0) / received.value.length).toFixed(1) : '—',
)

function start() {
  router.post(props.action, { from: from.value }, { preserveScroll: true, preserveState: true, only: ['ping'] })
}

function onKey(e: KeyboardEvent) {
  if (e.key === 'Escape') emit('close')
}
onMounted(() => document.addEventListener('keydown', onKey))
onUnmounted(() => document.removeEventListener('keydown', onKey))
</script>

<template>
  <div class="layer" @click.self="emit('close')">
    <div role="dialog" :aria-label="`Ping ${target.name}`" class="pop">
      <div class="head">
        <span class="title">Ping {{ target.name }}</span>
        <span class="state"><StatusDot :live="run?.running" :tone="run ? 'ok' : 'idle'" />{{ run?.running ? 'Running' : run ? 'Done' : 'Ready' }}</span>
      </div>
      <div class="from">
        <label for="ping-from" class="muted">From</label>
        <select id="ping-from" v-model="from">
          <option v-for="s in sources" :key="s.value" :value="s.value">{{ s.label }}</option>
        </select>
        <span class="muted">over the mesh to</span><span class="mono">{{ target.mesh_ip }}</span>
      </div>
      <div class="replies mono" aria-live="polite">
        <div v-for="(r, i) in replies" :key="r.seq" :class="{ latest: i === replies.length - 1 }">
          <template v-if="r.ms !== null">
            reply from {{ target.mesh_ip }} · seq={{ r.seq }} · <span class="ms">{{ r.ms.toFixed(1) }} ms</span>
          </template>
          <template v-else>no reply · seq={{ r.seq }}</template>
        </div>
        <div v-if="!replies.length">Press “Ping” to send {{ run?.count ?? 4 }} packets.</div>
      </div>
      <div class="stats">
        <div class="stat"><div class="lbl">Sent</div><div class="mono">{{ replies.length }} / {{ run?.count ?? 4 }}</div></div>
        <div class="stat"><div class="lbl">Loss</div><div class="mono">{{ loss }}%</div></div>
        <div class="stat"><div class="lbl">Average</div><div class="mono">{{ average }}<template v-if="received.length"> ms</template></div></div>
      </div>
      <div class="actions">
        <Button variant="ghost" size="md" @click="emit('close')">Close</Button>
        <Button size="md" class="again" @click="start">{{ run ? 'Ping again' : 'Ping' }}</Button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.layer {
  position: fixed;
  inset: 0;
  z-index: 10;
  background: rgba(21, 23, 21, 0.06);
}

.pop {
  position: absolute;
  width: 440px;
  max-width: calc(100vw - 32px);
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: 12px;
  box-shadow: 0 24px 48px -12px rgba(21, 23, 21, 0.22);
  overflow: hidden;
  /* Under the Ping button, aligned to the right edge of the content column. */
  top: 262px;
  right: max(24px, calc((100vw - var(--content)) / 2 + 24px));
}

.head {
  padding: 16px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.title {
  font-weight: 500;
}

.state {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--muted);
}

.from {
  padding: 14px 16px;
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  font-size: 13px;
}

select {
  height: 32px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  padding: 0 8px;
  font: inherit;
  font-size: 13px;
  background: var(--white);
}

.replies {
  margin: 0 16px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--tint);
  padding: 10px 12px;
  font-size: 12px;
  line-height: 1.8;
  color: var(--muted);
}

.ms,
.latest {
  color: var(--ink);
}

.stats {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  margin-top: 14px;
  border-top: 1px solid var(--line);
}

.stat {
  padding: 12px 16px;
  box-shadow: 1px 0 0 var(--line);
}

.stat:last-child {
  box-shadow: none;
}

.stat .mono {
  margin-top: 4px;
}

.actions {
  padding: 12px 16px;
  border-top: 1px solid var(--line);
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}

.actions .again {
  padding: 0 14px;
}

@media (max-width: 640px) {
  .pop {
    left: 16px;
    right: 16px;
    width: auto;
  }
}
</style>
