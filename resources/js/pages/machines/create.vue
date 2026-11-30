<script setup lang="ts">
/**
 * Add a machine: pick its kind, name and labels, copy one command, and watch it join live.
 * The page polls the attempt; once it succeeds or fails, polling stops and the result page opens.
 */
import { router, usePoll } from '@inertiajs/vue3'
import { computed, onMounted, onUnmounted, ref, watch } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import AgentLog from '../../components/AgentLog.vue'
import Breadcrumbs from '../../components/Breadcrumbs.vue'
import Button from '../../components/Button.vue'
import CopyField from '../../components/CopyField.vue'
import LabelInput from '../../components/LabelInput.vue'
import StatusDot from '../../components/StatusDot.vue'
import StepMark from '../../components/StepMark.vue'
import { now } from '../../lib/clock'
import { kindNoun, stepDetail, stepTitle } from '../../lib/join'
import type { JoinAttempt } from '../../types/join'
import type { MachineKind } from '../../types/models'

const props = defineProps<{
  pool: { uuid: string; name: string; slug: string }
  /** One-time join token; shown in full only on this page. */
  token: { value: string; preview: string; expires_at: string; single_use: boolean }
  install_url: string
  name: string
  kind: MachineKind
  labels: string[]
  attempt: JoinAttempt | null
}>()

const kinds: Array<{ value: MachineKind; title: string; detail: string; tag?: string }> = [
  { value: 'linux', title: 'Linux server', detail: 'VPS or bare metal · x86_64 or arm64' },
  { value: 'mac', title: 'Mac', detail: 'Runs apps in a small Linux VM' },
  { value: 'raspberry_pi', title: 'Raspberry Pi', detail: 'Pi 4 or 5 · Raspberry Pi OS or Debian', tag: 'arm64' },
]

const kind = ref<MachineKind>(props.kind)
const name = ref(props.name)
const labels = ref<string[]>(props.labels)
const base = computed(() => `/pools/${props.pool.uuid}`)

// `$(whoami)` expands in the pasting user's shell, before sudo: terminals run as that user.
const command = computed(() => `curl -fsSL ${props.install_url} | sudo INTF_TERMINAL_USERS=$(whoami) sh -s -- --join ${props.token.value} --name ${name.value}`)
const hostname = computed(() => `${name.value || 'name'}.${props.pool.slug}.intf`)

// Keep the server's draft in step so the join uses the chosen kind, name and labels.
// Debounced: one request after the user stops typing, not one per key.
let saveTimer: ReturnType<typeof setTimeout> | undefined
watch([kind, name, labels], () => {
  clearTimeout(saveTimer)
  saveTimer = setTimeout(() => {
    router.patch(
      `${base.value}/join-tokens/current`,
      { kind: kind.value, name: name.value, labels: labels.value },
      { preserveState: true, preserveScroll: true, only: [] },
    )
  }, 400)
})

// Live progress while the machine joins; stops when the join ends either way.
const poll = usePoll(2000, { only: ['attempt'] })
watch(
  () => props.attempt,
  (a) => {
    if (!a) return
    const failed = a.error !== undefined || a.steps.some((s) => s.status === 'failed')
    const joined = a.steps.every((s) => s.status === 'done')
    if (failed || joined) {
      poll.stop()
      // Replace: Back from the result must not land here and bounce forward again.
      router.visit(`${base.value}/join-attempts/${a.uuid}`, { replace: true })
    }
  },
  { immediate: true },
)

const remaining = ref(0)
let tick: ReturnType<typeof setInterval> | undefined
function updateRemaining() {
  remaining.value = Math.max(0, Math.round((Date.parse(props.token.expires_at) - now()) / 1000))
}
onMounted(() => {
  updateRemaining()
  tick = setInterval(updateRemaining, 1000)
})
onUnmounted(() => {
  clearInterval(tick)
  clearTimeout(saveTimer)
})
const expiresIn = computed(() => `${Math.floor(remaining.value / 60)}:${String(remaining.value % 60).padStart(2, '0')}`)
</script>

<template>
  <AppLayout title="Add machine" :pool="pool.uuid" tab="machines">
    <Breadcrumbs :items="[{ label: pool.name, href: base }, { label: 'Add machine' }]" />
    <div class="columns">
      <section class="card main">
        <div class="part">
          <h1>Add a machine to {{ pool.name }}</h1>
          <p class="muted intro">Run one command on the machine. It joins the mesh, gets a private IP and shows up here. No ports to open.</p>
        </div>

        <div role="radiogroup" aria-labelledby="kind-h" class="part">
          <div id="kind-h" class="step">1 · What kind of machine?</div>
          <p class="help">This picks the right agent build. You can change labels later.</p>
          <div class="kinds">
            <label v-for="k in kinds" :key="k.value" class="kind hover-tint" :class="{ chosen: kind === k.value }">
              <input v-model="kind" type="radio" name="kind" :value="k.value" />
              <span>
                <span class="kind-title">{{ k.title }} <span v-if="k.tag" class="mono tag">{{ k.tag }}</span></span>
                <span class="kind-detail">{{ k.detail }}</span>
              </span>
            </label>
          </div>
        </div>

        <div class="part name-row">
          <div>
            <label for="m-name" class="step">2 · Name</label>
            <p class="help">Used for the mesh hostname.</p>
            <input id="m-name" v-model="name" class="mono text-input" autocomplete="off" />
            <p class="mono hostname">{{ hostname }}</p>
          </div>
          <div>
            <label for="m-labels" class="step">Labels</label>
            <p class="help">Placement uses these. Optional.</p>
            <LabelInput id="m-labels" v-model="labels" />
          </div>
        </div>

        <div class="part last">
          <div class="run-head">
            <span class="step">3 · Run this on the {{ kindNoun(kind) }}</span>
            <span class="muted small">
              Token expires in <span class="mono">{{ expiresIn }}</span> · {{ token.single_use ? 'single use' : 'reusable' }}
            </span>
          </div>
          <p class="muted small terminal-note">
            Web terminals will run as the user who pastes this (<span class="mono">$(whoami)</span>). To allow others, list them,
            e.g. <span class="mono">INTF_TERMINAL_USERS=sam,deploy</span>; leave it empty to turn terminals off.
          </p>
          <CopyField :text="command" framed prompt class="command">
            curl -fsSL {{ install_url }} | sudo INTF_TERMINAL_USERS=$(whoami) sh -s -- --join <span class="token">{{ token.preview }}</span> --name {{ name }}
          </CopyField>
          <p class="muted small keys">
            The agent creates its own WireGuard keys on the machine. The private key never leaves it. Only the public key is sent here.
          </p>
        </div>
      </section>

      <aside class="card side">
        <div class="side-head">
          <div>
            <div class="lbl accent">Live</div>
            <h2>{{ attempt ? `${attempt.machine_name} is joining` : `Waiting for ${name}` }}</h2>
          </div>
          <span class="state"><StatusDot live />{{ attempt ? 'In progress' : 'Waiting' }}</span>
        </div>
        <ol v-if="attempt" class="steps">
          <li v-for="s in attempt.steps" :key="s.step" :class="{ pending: s.status === 'pending' }">
            <StepMark :status="s.status" />
            <span>
              <span class="step-title">{{ stepTitle(s.step, attempt.kind) }}</span>
              <span class="mono step-detail">{{ stepDetail(s, attempt.facts) }}</span>
            </span>
          </li>
        </ol>
        <p v-else class="muted waiting">Run the command on the {{ kindNoun(kind) }}. Steps appear here as soon as it connects.</p>
        <AgentLog v-if="attempt?.log.length" :lines="attempt.log" fade />
        <div class="side-actions">
          <Button variant="secondary" :href="base">Back to pool</Button>
          <Button v-if="attempt?.machine_uuid" variant="ghost" :href="`${base}/machines/${attempt.machine_uuid}`">
            Open {{ attempt.machine_name }} when ready
          </Button>
        </div>
      </aside>
    </div>
  </AppLayout>
</template>

<style scoped>
.columns {
  display: flex;
  flex-wrap: wrap;
  gap: 24px;
  align-items: flex-start;
}

.card {
  min-width: 0;
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.main {
  flex: 999 1 560px;
}

.side {
  flex: 1 1 320px;
}

.part {
  padding: 24px;
  border-bottom: 1px solid var(--line);
}

.part.last {
  border-bottom: 0;
}

h1 {
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.intro {
  margin-top: 4px;
  max-width: 52ch;
}

.step {
  display: block;
  font-weight: 500;
}

.help {
  margin: 2px 0 14px;
  color: var(--muted);
  font-size: 13px;
}

.name-row .help {
  margin-bottom: 8px;
}

.kinds {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
  gap: 8px;
}

.kind {
  display: flex;
  gap: 12px;
  align-items: flex-start;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  cursor: pointer;
}

.kind.chosen {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  background: transparent;
}

.kind input {
  margin: 3px 0 0;
  accent-color: var(--ink);
}

.kind-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 500;
}

.tag {
  font-size: 11px;
  font-weight: 400;
  padding: 0 6px;
  border-radius: 999px;
  border: 1px solid var(--accent-line);
  color: var(--accent-text);
}

.kind-detail {
  display: block;
  color: var(--muted);
  font-size: 13px;
}

.name-row {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
  gap: 16px;
}

.text-input {
  box-sizing: border-box;
  width: 100%;
  height: 40px;
  padding: 0 12px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  font-size: 13px;
  color: var(--ink);
}

.text-input:focus {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.hostname {
  margin-top: 6px;
  color: var(--muted);
  font-size: 12px;
}

.run-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

.small {
  font-size: 13px;
}

.terminal-note {
  margin: 12px 0 0;
  max-width: 72ch;
}

.command {
  margin-top: 12px;
}

.token {
  color: var(--accent-text);
}

.keys {
  margin-top: 12px;
  max-width: 60ch;
}

.side-head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.accent {
  color: var(--accent-text);
}

h2 {
  margin-top: 4px;
  font-size: 15px;
  font-weight: 500;
}

.state {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--muted);
}

.steps {
  list-style: none;
  margin: 0;
  padding: 20px 24px;
  display: flex;
  flex-direction: column;
}

.steps li {
  display: flex;
  gap: 12px;
  padding-bottom: 16px;
}

.steps li:last-child {
  padding-bottom: 0;
}

.steps li.pending {
  color: var(--faint);
}

.step-title {
  display: block;
  font-weight: 500;
}

.step-detail {
  display: block;
  color: var(--muted);
  font-size: 12px;
}

.pending .step-detail {
  color: inherit;
}

.waiting {
  padding: 20px 24px;
  font-size: 13px;
}

.side-actions {
  padding: 16px 24px;
  border-top: 1px solid var(--line);
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
</style>
