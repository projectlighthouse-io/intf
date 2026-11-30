<script setup lang="ts">
/**
 * A join stopped. Explains what got done, what didn't, and what to try, in order.
 * The advice depends on the error code from `last_error`.
 */
import { router } from '@inertiajs/vue3'
import { computed } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import AgentLog from '../../components/AgentLog.vue'
import Breadcrumbs from '../../components/Breadcrumbs.vue'
import Button from '../../components/Button.vue'
import CopyField from '../../components/CopyField.vue'
import Icon from '../../components/Icon.vue'
import StatusDot from '../../components/StatusDot.vue'
import StepMark from '../../components/StepMark.vue'
import { doneTitle, kindNoun } from '../../lib/join'
import type { JoinAttempt } from '../../types/join'

type JoinErrorCode =
  | 'token_invalid' | 'token_expired' | 'token_used_up' | 'token_revoked' | 'pool_full' | 'handshake_timeout'
  | 'agent_unsupported' | 'timed_out' | 'no_hub' | 'name_taken' | 'key_in_use'

const props = defineProps<{
  pool: { uuid: string; name: string }
  attempt: JoinAttempt & {
    machine_uuid: string | null
    error: { code: JoinErrorCode; step: string; after_secs: number | null }
  }
  wg_port: number
}>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const noun = computed(() => kindNoun(props.attempt.kind))
const hub = computed(() => props.attempt.facts.hub_name)

const summary = computed(() => {
  const e = props.attempt.error
  if (e.code === 'handshake_timeout') {
    return `UDP to the hub is blocked. The ${noun.value} reached the control plane and got its mesh IP, but no WireGuard handshake arrived from it in ${e.after_secs} seconds. It comes online by itself once it’s on a network that lets UDP through.`
  }
  if (e.code.startsWith('token_')) return 'The join token wasn’t accepted. Create a new install command and run it again.'
  if (e.code === 'pool_full') return 'There are no free addresses left in this pool’s range.'
  if (e.code === 'agent_unsupported') return 'The agent on the machine is too old for this panel.'
  if (e.code === 'no_hub') return 'This pool has no hub yet, and this machine is behind NAT. Add a machine with a public IP first.'
  if (e.code === 'name_taken') return 'Another machine in this pool already has that name.'
  if (e.code === 'key_in_use') return 'Another machine already uses this WireGuard key. Remove the agent’s state file and join again.'
  return `The ${noun.value} stopped answering while joining.`
})

const doctor = computed(() => `sudo intf-agent doctor --hub ${hub.value}`)

function retry() {
  router.post(`${base.value}/join-attempts/${props.attempt.uuid}/retry`)
}

function cancel() {
  router.delete(`${base.value}/join-attempts/${props.attempt.uuid}`)
}
</script>

<template>
  <AppLayout :title="`${attempt.machine_name} couldn’t join`" :pool="pool.uuid" tab="machines">
    <Breadcrumbs :items="[{ label: pool.name, href: base }, { label: 'Add machine' }]" />
    <div class="columns">
      <section class="card main">
        <div class="head">
          <span class="alert"><Icon name="alert" :size="16" :stroke="2" /></span>
          <div>
            <h1>{{ attempt.machine_name }} couldn’t finish joining</h1>
            <p class="muted">{{ summary }}</p>
          </div>
        </div>

        <div class="part">
          <h2>Try these, in order</h2>
          <ol class="fixes">
            <li>
              <span class="mono num">1</span>
              <div>
                <div class="fix-title">Run the checker on the {{ noun }}</div>
                <div class="fix-text">It tests DNS, the control plane and UDP to the hub, and says which one fails.</div>
                <CopyField :text="doctor" class="doctor" />
              </div>
            </li>
            <li>
              <span class="mono num">2</span>
              <div>
                <div class="fix-title">Allow outbound UDP {{ wg_port }}</div>
                <div class="fix-text">Some routers and guest Wi-Fi block it. Nothing needs to be opened inbound.</div>
              </div>
            </li>
            <li>
              <span class="mono num">3</span>
              <div>
                <div class="fix-title">Check the hub’s firewall</div>
                <div class="fix-text">{{ hub }} must accept UDP {{ wg_port }}. intf opens it, unless a cloud firewall sits in front.</div>
              </div>
            </li>
          </ol>
        </div>

        <div class="actions">
          <Button @click="retry">Retry handshake</Button>
          <Button variant="secondary" :href="`${base}/machines/create`">New install command</Button>
          <Button variant="ghost" @click="cancel">Cancel and remove {{ attempt.machine_name }}</Button>
        </div>
      </section>

      <aside class="card side">
        <div class="side-head">
          <h2>Join steps</h2>
          <span class="stopped"><StatusDot tone="danger" />Stopped</span>
        </div>
        <ol class="steps">
          <li v-for="s in attempt.steps" :key="s.step">
            <StepMark :status="s.status" />
            <span v-if="s.status === 'failed'">
              <span class="failed-title">{{ doneTitle(s.step, attempt.kind) }}</span>
              <span class="mono failed-detail">no reply after {{ attempt.error.after_secs }}s</span>
            </span>
            <span v-else-if="s.step === 'ipam' && attempt.facts.mesh_ip">
              {{ doneTitle(s.step, attempt.kind) }} · <span class="mono meta">{{ attempt.facts.mesh_ip }}</span>
            </span>
            <span v-else>{{ doneTitle(s.step, attempt.kind) }}</span>
          </li>
        </ol>
        <AgentLog :lines="attempt.log" />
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

.head {
  padding: 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  gap: 14px;
  align-items: flex-start;
}

.alert {
  flex: none;
  width: 32px;
  height: 32px;
  border-radius: 50%;
  background: #fef3f2;
  border: 1px solid #fecdca;
  color: var(--danger-text);
  display: flex;
  align-items: center;
  justify-content: center;
}

.alert :deep(svg) {
  stroke-linecap: round;
}

h1 {
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.head p {
  margin-top: 4px;
  max-width: 58ch;
}

.part {
  padding: 24px;
  border-bottom: 1px solid var(--line);
}

h2 {
  font-size: 15px;
  font-weight: 500;
}

.fixes {
  margin: 12px 0 0;
  padding: 0;
  list-style: none;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.fixes li {
  display: flex;
  gap: 12px;
}

.num {
  flex: none;
  width: 20px;
  color: var(--muted);
}

.fix-title {
  font-weight: 500;
}

.fix-text {
  color: var(--muted);
  font-size: 13px;
  margin-top: 2px;
}

.doctor {
  margin-top: 8px;
  max-width: 520px;
}

.actions {
  padding: 20px 24px;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.side-head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  justify-content: space-between;
  align-items: center;
}

.stopped {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  color: var(--danger-text);
}

.steps {
  list-style: none;
  margin: 0;
  padding: 20px 24px;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.steps li {
  display: flex;
  gap: 12px;
}

.meta {
  font-size: 12px;
  color: var(--muted);
}

.failed-title {
  display: block;
  font-weight: 500;
}

.failed-detail {
  display: block;
  font-size: 12px;
  color: var(--danger-text);
}
</style>
