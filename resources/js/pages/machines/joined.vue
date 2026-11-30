<script setup lang="ts">
/** A machine just joined: its address, how long it took and every step with its time. */
import { computed } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Breadcrumbs from '../../components/Breadcrumbs.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import StepMark from '../../components/StepMark.vue'
import { clockTime } from '../../lib/format'
import { doneTitle, totalSeconds } from '../../lib/join'
import type { JoinAttempt } from '../../types/join'

const props = defineProps<{
  pool: { uuid: string; name: string; slug: string }
  attempt: JoinAttempt & { machine_uuid: string }
}>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const facts = computed(() => props.attempt.facts)
const others = computed(() => {
  const n = facts.value.peers.length
  return n === 1 ? 'the other machine' : n === 2 ? 'both other machines' : `all ${n} other machines`
})
</script>

<template>
  <AppLayout :title="`${attempt.machine_name} joined`" :pool="pool.uuid" tab="machines">
    <Breadcrumbs :items="[{ label: pool.name, href: base }, { label: 'Add machine' }]" />
    <section class="card">
      <div class="head">
        <span class="done"><Icon name="checkLarge" :size="18" :stroke="2" /></span>
        <h1>{{ attempt.machine_name }} joined {{ pool.name }}</h1>
        <p class="muted">
          It has a private address on the mesh<template v-if="facts.peers.length"> and can reach {{ others }}</template>.
          Took {{ totalSeconds(attempt.steps) }} seconds.
        </p>
      </div>

      <div class="facts">
        <div class="fact">
          <div class="lbl">Mesh IP</div>
          <div class="mono value">{{ facts.mesh_ip }}</div>
        </div>
        <div class="fact">
          <div class="lbl">Hostname</div>
          <div class="mono value small">{{ attempt.machine_name }}.{{ pool.slug }}.intf</div>
        </div>
        <div class="fact">
          <div class="lbl">Ping to hub</div>
          <div class="mono value">{{ facts.hub_latency_ms === null ? '—' : `${facts.hub_latency_ms} ms` }}</div>
        </div>
      </div>

      <ol class="steps">
        <li v-for="s in attempt.steps" :key="s.step">
          <StepMark :status="s.status" :size="18" />
          <span class="title">
            <template v-if="s.step === 'ipam'">{{ doneTitle(s.step, attempt.kind) }} <span class="mono meta">{{ facts.mesh_ip }}</span></template>
            <template v-else-if="s.step === 'peers'">{{ doneTitle(s.step, attempt.kind) }} on {{ facts.peers.join(', ') }}</template>
            <template v-else-if="s.step === 'handshake'">{{ doneTitle(s.step, attempt.kind) }} via {{ facts.hub_name }} · health OK</template>
            <template v-else>{{ doneTitle(s.step, attempt.kind) }}</template>
          </span>
          <span v-if="s.finished_at" class="mono meta">{{ clockTime(s.finished_at) }}</span>
        </li>
      </ol>

      <div class="actions">
        <Button variant="secondary" :href="`${base}/machines/create?fresh=1`">Add another machine</Button>
        <Button :href="`${base}/machines/${attempt.machine_uuid}`">Open {{ attempt.machine_name }}<Icon name="arrowRight" :size="14" :stroke="1.6" /></Button>
      </div>
    </section>
  </AppLayout>
</template>

<style scoped>
.card {
  max-width: 720px;
  margin: 0 auto;
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.head {
  padding: 32px 32px 24px;
  border-bottom: 1px solid var(--line);
}

.done {
  width: 40px;
  height: 40px;
  border-radius: 50%;
  background: var(--ink);
  color: var(--white);
  display: flex;
  align-items: center;
  justify-content: center;
}

h1 {
  margin-top: 16px;
  font-size: 24px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.head p {
  margin-top: 6px;
  max-width: 52ch;
}

.facts {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
  border-bottom: 1px solid var(--line);
}

.fact {
  padding: 18px 32px;
  box-shadow: 1px 0 0 var(--line);
}

.fact:last-child {
  box-shadow: none;
}

.value {
  margin-top: 6px;
  font-size: 16px;
}

.value.small {
  font-size: 14px;
}

.steps {
  list-style: none;
  margin: 0;
  padding: 20px 32px;
  display: flex;
  flex-direction: column;
  gap: 12px;
  border-bottom: 1px solid var(--line);
}

.steps li {
  display: flex;
  gap: 12px;
  align-items: center;
}

.title {
  flex: 1;
}

.meta {
  font-size: 12px;
  color: var(--muted);
}

.actions {
  padding: 20px 32px;
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
  justify-content: space-between;
  align-items: center;
}
</style>
