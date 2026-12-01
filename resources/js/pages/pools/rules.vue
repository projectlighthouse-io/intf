<script setup lang="ts">
/**
 * A pool's access rules. In an allow-all pool every machine reaches every other; with
 * default-deny only what a rule allows crosses the mesh. Owners and admins edit rules and
 * switch the mode (in sudo mode, after seeing what would be cut off); everyone can ask
 * "can A reach B on P?".
 */
import { router, useForm } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import Modal from '../../components/Modal.vue'
import Pill from '../../components/Pill.vue'
import RuleDialog from '../../components/RuleDialog.vue'
import StatusDot from '../../components/StatusDot.vue'
import type { FirewallTone, Protocol, RuleView, RulesPage } from '../../types/access'

const props = defineProps<RulesPage>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const editing = ref<RuleView | 'new' | null>(null)
const switching = ref(false)
const deny = computed(() => props.mode === 'default_deny')

const protocolLabel: Record<Protocol, string> = { tcp: 'TCP', udp: 'UDP', icmp: 'ICMP', any: 'Any protocol' }

function what(r: RuleView): string {
  if (r.protocol === 'tcp' || r.protocol === 'udp') return `${protocolLabel[r.protocol]} ${r.ports || 'all ports'}`
  return protocolLabel[r.protocol]
}

function remove(r: RuleView) {
  router.delete(`${base.value}/rules/${r.uuid}`, { preserveScroll: true })
}

const modeForm = useForm({ mode: props.mode })

function switchMode() {
  modeForm.mode = deny.value ? 'allow_all' : 'default_deny'
  modeForm.patch(`${base.value}/access-mode`, { preserveScroll: true, onSuccess: () => (switching.value = false) })
}

const question = useForm({
  from: props.machines[0]?.uuid ?? '',
  to: props.machines[1]?.uuid ?? props.machines[0]?.uuid ?? '',
  protocol: 'tcp' as Protocol,
  port: '22',
})
const questionHasPort = computed(() => question.protocol === 'tcp' || question.protocol === 'udp')

function ask() {
  const data: Record<string, string> = { from: question.from, to: question.to, protocol: question.protocol }
  if (questionHasPort.value && question.port) data.port = question.port
  router.reload({ data, only: ['check'] })
}

const toneText: Record<FirewallTone, string> = {
  allow_all: 'No rules: allows all',
  applied: 'Rules in force',
  pending: 'Waiting for the agent',
  failed: 'Failed: mesh down',
}
const toneDot: Record<FirewallTone, 'ok' | 'warn' | 'danger' | 'idle'> = {
  allow_all: 'idle',
  applied: 'ok',
  pending: 'warn',
  failed: 'danger',
}
</script>

<template>
  <AppLayout :title="`Rules · ${pool.name}`" :pool="pool.uuid" tab="rules">
    <div class="stack">
      <section class="card">
        <div class="head">
          <div>
            <div class="title">
              <h1>Access rules</h1>
              <Pill :tone="deny ? 'accent' : 'neutral'">{{ deny ? 'Default-deny' : 'Allow all' }}</Pill>
            </div>
            <p v-if="deny" class="muted">Only traffic a rule allows crosses the mesh. Everything else is dropped and counted.</p>
            <p v-else class="muted">Every machine in {{ pool.name }} reaches every other. Rules take effect once default-deny is on.</p>
          </div>
          <div v-if="can_manage" class="actions">
            <Button variant="secondary" @click="switching = true">{{ deny ? 'Turn off default-deny' : 'Turn on default-deny' }}</Button>
            <Button @click="editing = 'new'"><Icon name="plus" :size="14" />Add rule</Button>
          </div>
        </div>

        <p v-if="!rules.length" class="empty muted">No rules yet. With default-deny on and no rules, machines can’t reach each other.</p>
        <div v-else class="list">
          <div v-for="r in rules" :key="r.uuid" class="row" :class="{ off: !r.enabled }">
            <div class="who">
              <div class="name">
                <span class="strong">{{ r.name }}</span>
                <span v-if="!r.enabled" class="tag">off</span>
              </div>
              <div class="flow">
                <span>{{ r.from.label }}</span>
                <Icon name="arrowRight" :size="12" class="arrow" />
                <span>{{ r.to.label }}</span>
              </div>
            </div>
            <div class="mono what">{{ what(r) }}</div>
            <div v-if="can_manage" class="row-actions">
              <Button variant="secondary" size="sm" @click="editing = r">Edit</Button>
              <Button variant="secondary" size="sm" danger @click="remove(r)">Delete</Button>
            </div>
          </div>
        </div>
      </section>

      <section class="card">
        <div class="head">
          <div>
            <h2>Can it reach?</h2>
            <p class="muted">Ask whether one machine may reach another, and which rules allow it.</p>
          </div>
        </div>
        <form class="checker" @submit.prevent="ask">
          <label>
            <span class="lbl">From</span>
            <select v-model="question.from">
              <option v-for="m in machines" :key="m.uuid" :value="m.uuid">{{ m.name }}</option>
            </select>
          </label>
          <label>
            <span class="lbl">To</span>
            <select v-model="question.to">
              <option v-for="m in machines" :key="m.uuid" :value="m.uuid">{{ m.name }}</option>
            </select>
          </label>
          <label>
            <span class="lbl">Protocol</span>
            <select v-model="question.protocol">
              <option value="tcp">TCP</option>
              <option value="udp">UDP</option>
              <option value="icmp">ICMP</option>
            </select>
          </label>
          <label v-if="questionHasPort" class="port">
            <span class="lbl">Port</span>
            <input v-model="question.port" class="mono" inputmode="numeric" />
          </label>
          <Button type="submit" variant="secondary" :disabled="!machines.length">Check</Button>
        </form>
        <div v-if="check" role="status" class="verdict" :class="check.allowed ? 'yes' : 'no'">
          <Icon :name="check.allowed ? 'check' : 'alert'" :size="16" />
          <div>
            <div>{{ check.text }}</div>
            <div v-if="check.rules.length" class="muted small">Allowed by {{ check.rules.join(', ') }}</div>
          </div>
        </div>
      </section>

      <section class="card">
        <div class="head">
          <div>
            <h2>Firewalls</h2>
            <p class="muted">What each machine’s agent last reported.</p>
          </div>
        </div>
        <p v-if="!firewalls.length" class="empty muted">No machines yet.</p>
        <div v-else class="list">
          <div v-for="f in firewalls" :key="f.uuid" class="row">
            <div class="who">
              <span class="strong">{{ f.name }}</span>
              <div v-if="f.error" class="err small">{{ f.error }}</div>
            </div>
            <div class="state"><StatusDot :tone="toneDot[f.tone]" />{{ toneText[f.tone] }}</div>
            <div v-if="f.tone !== 'allow_all'" class="mono dropped">{{ f.dropped.toLocaleString('en') }} dropped</div>
          </div>
        </div>
      </section>
    </div>

    <template #overlay>
      <RuleDialog
        v-if="editing"
        :action="editing === 'new' ? `${base}/rules` : `${base}/rules/${editing.uuid}`"
        :rule="editing === 'new' ? undefined : editing"
        :machines="machines"
        :labels="labels"
        @close="editing = null"
      />
      <Modal v-if="switching" :title="deny ? 'Turn off default-deny' : 'Turn on default-deny'" :width="480" @close="switching = false">
        <template #default="{ titleId }">
          <div class="head-d">
            <h2 :id="titleId">{{ deny ? 'Turn off default-deny?' : 'Turn on default-deny?' }}</h2>
            <p v-if="deny" class="muted">Every machine will reach every other again, on every port.</p>
            <template v-else>
              <p class="muted">Only traffic your rules allow will cross the mesh.</p>
              <div v-if="cut_off.length" class="cut">
                <div class="strong small">These machines won’t reach each other at all:</div>
                <ul>
                  <li v-for="[a, b] in cut_off" :key="`${a}-${b}`" class="mono">{{ a }} ↔ {{ b }}</li>
                </ul>
              </div>
              <p v-else class="muted small">Every pair of machines keeps some way to reach each other.</p>
            </template>
            <p class="muted small">You may be asked for your password first.</p>
          </div>
          <div class="dialog-actions">
            <Button variant="secondary" type="button" @click="switching = false">Cancel</Button>
            <Button :danger="!deny" :loading="modeForm.processing" @click="switchMode">
              {{ deny ? 'Turn off' : 'Turn on default-deny' }}
            </Button>
          </div>
        </template>
      </Modal>
    </template>
  </AppLayout>
</template>

<style scoped>
.stack {
  display: flex;
  flex-direction: column;
  gap: 16px;
}

.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

.title {
  display: flex;
  align-items: center;
  gap: 10px;
}

h1,
h2 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

h2 {
  font-size: 16px;
}

.head p {
  margin: 2px 0 0;
}

.actions,
.row-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.empty {
  padding: 24px;
  margin: 0;
}

.list {
  padding: 20px 24px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.row {
  display: flex;
  align-items: center;
  gap: 16px;
  flex-wrap: wrap;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
}

.row.off {
  color: var(--muted);
}

.who {
  flex: 1 1 220px;
  min-width: 0;
}

.name {
  display: flex;
  gap: 8px;
  align-items: center;
}

.tag {
  font-size: 11px;
  padding: 1px 6px;
  border-radius: 999px;
  border: 1px solid var(--line);
  color: var(--muted);
}

.flow {
  display: flex;
  align-items: center;
  gap: 6px;
  color: var(--muted);
  font-size: 13px;
  margin-top: 2px;
}

.arrow {
  color: var(--faint);
}

.what {
  font-size: 12px;
  color: var(--muted);
  min-width: 140px;
}

.checker {
  padding: 20px 24px;
  display: flex;
  gap: 12px;
  align-items: flex-end;
  flex-wrap: wrap;
}

.checker label {
  display: flex;
  flex-direction: column;
  gap: 4px;
  flex: 1 1 140px;
}

.checker .port {
  flex: 0 1 90px;
}

.lbl {
  font-size: 13px;
  color: var(--muted);
}

select,
input {
  box-sizing: border-box;
  width: 100%;
  height: 36px;
  padding: 0 10px;
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-sm);
  background: var(--white);
  font: inherit;
  font-size: 13px;
  color: var(--ink);
}

select:focus,
input:focus {
  border-color: var(--accent);
  box-shadow: 0 0 0 4px var(--accent-soft);
  outline: none;
}

.verdict {
  margin: 0 24px 20px;
  padding: 12px 14px;
  border-radius: var(--radius);
  display: flex;
  gap: 10px;
  align-items: flex-start;
  border: 1px solid var(--line);
}

.verdict.yes {
  border-color: var(--accent-line);
  color: var(--accent-text);
}

.verdict.no {
  color: var(--danger-text);
}

.verdict .muted {
  color: var(--muted);
}

.state {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  min-width: 170px;
}

.dropped {
  font-size: 12px;
  color: var(--muted);
  min-width: 100px;
  text-align: right;
}

@media (max-width: 480px) {
  .dropped {
    text-align: left;
  }
}

.err {
  color: var(--danger-text);
  margin-top: 2px;
}

.head-d {
  padding: 24px 24px 16px;
}

.head-d p {
  margin: 6px 0 0;
}

.cut {
  margin-top: 12px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
  background: var(--tint);
}

.cut ul {
  margin: 6px 0 0;
  padding-left: 18px;
  font-size: 12px;
}
</style>
