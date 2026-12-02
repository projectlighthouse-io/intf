<script setup lang="ts">
/**
 * Agent updates for a pool: which version each machine runs, and a staged rollout of the
 * version this panel ships (one machine at a time, the hub last). Reloads while one runs.
 */
import { router, useForm } from '@inertiajs/vue3'
import { computed, onBeforeUnmount, watch } from 'vue'
import SettingsLayout from '../../layouts/SettingsLayout.vue'
import Button from '../../components/Button.vue'
import Notice from '../../components/Notice.vue'
import Pill from '../../components/Pill.vue'
import StatusDot from '../../components/StatusDot.vue'
import type { RolloutStatus, UpdateRow, UpdatesPage } from '../../types/updates'

const props = defineProps<UpdatesPage>()

// The version rides along only so `form.errors.version` (the server's refusal) is typed.
const form = useForm({ version: props.version })
const outdated = computed(() => props.machines.filter((m) => !m.up_to_date).length)
const signed = computed(() => props.artifacts.some((a) => a.signed))

function start() {
  form.post(`/pools/${props.pool.uuid}/agent-rollouts`, { preserveScroll: true })
}

// While a rollout runs, refresh the rows every few seconds.
let timer: ReturnType<typeof setInterval> | undefined
watch(
  () => props.rolling,
  (rolling) => {
    clearInterval(timer)
    timer = rolling ? setInterval(() => router.reload({ only: ['machines', 'rolling'] }), 5000) : undefined
  },
  { immediate: true },
)
onBeforeUnmount(() => clearInterval(timer))

const statusLabel: Record<RolloutStatus, string> = {
  pending: 'Waiting',
  updating: 'Updating',
  done: 'Updated',
  rolled_back: 'Rolled back',
  failed: 'Failed',
}

function tone(m: UpdateRow): 'ok' | 'warn' | 'danger' | 'idle' {
  if (m.status === 'failed' || m.status === 'rolled_back') return 'danger'
  if (m.status === 'pending' || m.status === 'updating') return 'warn'
  if (m.up_to_date) return 'ok'
  return 'idle'
}

function state(m: UpdateRow): string {
  if (m.status) return statusLabel[m.status]
  if (m.up_to_date) return 'Up to date'
  if (!m.target) return 'No build for this machine'
  return 'Outdated'
}
</script>

<template>
  <SettingsLayout :title="`Agent updates · ${pool.name}`" :pool="pool.uuid" page="updates">
    <section class="card">
      <div class="card-head">
        <div>
          <h1>Agent updates</h1>
          <p class="muted small">
            This panel ships agent <span class="mono">{{ version }}</span>. A rollout updates one machine at a time, the hub last.
          </p>
        </div>
        <Button
          v-if="can_manage"
          :disabled="rolling || !outdated || !signed"
          :loading="form.processing"
          @click="start"
        >
          {{ rolling ? 'Rollout running' : `Update ${outdated} machine${outdated === 1 ? '' : 's'}` }}
        </Button>
      </div>

      <div v-if="form.errors.version || !signed" class="notices">
        <Notice v-if="form.errors.version" tone="danger" title="Rollout not started">{{ form.errors.version }}</Notice>
        <Notice v-else-if="!signed" tone="warn" title="No signed agent builds">
          Sign the builds with <span class="mono">scripts/sign-agents.sh</span> before rolling out.
        </Notice>
      </div>

      <div class="builds">
        <span class="muted small">Builds</span>
        <Pill v-for="a in artifacts" :key="a.target" :tone="a.signed ? 'accent' : a.present ? 'warn' : 'neutral'">
          <span class="mono">{{ a.target }}</span> · {{ a.signed ? 'signed' : a.present ? 'unsigned' : 'missing' }}
        </Pill>
      </div>

      <p v-if="!machines.length" class="empty muted">No machines in this pool yet.</p>
      <div v-else class="list">
        <div v-for="m in machines" :key="m.uuid" class="row">
          <div class="who">
            <div class="name">
              <span class="strong">{{ m.name }}</span>
              <span v-if="m.is_hub" class="mono tag">hub</span>
              <span v-if="!m.online" class="mono tag">offline</span>
            </div>
            <div class="meta">
              <span class="mono addr">{{ m.version ?? 'unknown version' }}</span>
              <template v-if="m.target"> · <span class="mono addr">{{ m.target }}</span></template>
            </div>
            <div v-if="m.error" class="error small">{{ m.error }}</div>
          </div>
          <div class="state"><StatusDot :tone="tone(m)" :live="m.status === 'updating'" />{{ state(m) }}</div>
        </div>
      </div>
    </section>
  </SettingsLayout>
</template>

<style scoped>
.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.card-head {
  padding: 20px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  flex-wrap: wrap;
}

h1 {
  margin: 0;
  font-size: 18px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.card-head p {
  margin: 2px 0 0;
}

.small {
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.notices {
  padding: 16px 24px 0;
}

.builds {
  padding: 16px 24px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  border-bottom: 1px solid var(--line);
}

.empty {
  padding: 24px;
  margin: 0;
}

.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 14px 24px;
  border-bottom: 1px solid var(--line);
}

.row:last-child {
  border-bottom: 0;
}

.who {
  min-width: 0;
}

.name {
  display: flex;
  align-items: center;
  gap: 8px;
}

.tag {
  font-size: 11px;
  color: var(--muted);
  border: 1px solid var(--line);
  border-radius: var(--radius-sm);
  padding: 0 5px;
}

.meta {
  margin-top: 2px;
  color: var(--muted);
  font-size: 13px;
}

.addr {
  font-size: 12px;
}

.error {
  margin-top: 4px;
  color: var(--danger-text);
}

.state {
  display: flex;
  align-items: center;
  gap: 8px;
  flex: none;
  font-size: 13px;
}
</style>
