<script setup lang="ts">
/** Pool overview: totals, machines and mesh links for one pool. */
import { Link, router, usePoll } from '@inertiajs/vue3'
import { computed } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import EmptyPool from '../../components/EmptyPool.vue'
import Icon from '../../components/Icon.vue'
import IconTile from '../../components/IconTile.vue'
import MachineListRow from '../../components/MachineListRow.vue'
import Meter from '../../components/Meter.vue'
import OfflineDiagnosis from '../../components/OfflineDiagnosis.vue'
import StatusDot from '../../components/StatusDot.vue'
import { ago, clockTime, gb, minutesSince, percent, since } from '../../lib/format'
import type { Capacity, MachineRow, MeshLinkRow, OfflineMachine, PoolSummary } from '../../types/models'

// ponytail: live status by polling only this page's live props every 10 s (paused in background
// tabs). Floor 3/5 replaces it with pushes over the Bus (server-sent events).
usePoll(10_000, { only: ['pool', 'cpu', 'memory', 'disk', 'mesh', 'machines', 'links', 'offline'] })

const props = defineProps<{
  pool: PoolSummary
  cpu: { cores: number; in_use: number }
  memory: Capacity
  disk: Capacity
  mesh: { up: number; total: number; last_handshake_at: string | null }
  machines: MachineRow[]
  links: MeshLinkRow[]
  /** Machines with no recent handshake, with what we know about why. */
  offline: OfflineMachine[]
  /** Addresses the next machines will get, for the empty state sketch. */
  next_ips: [string, string, string]
}>()

const firstOffline = computed(() => props.offline[0] ?? null)
const offlineByUuid = computed(() => new Map(props.offline.map((m) => [m.uuid, m])))
const machinesUp = computed(() => props.machines.filter((m) => m.status === 'online').length)

function muteAlerts(machine: OfflineMachine) {
  router.post(`${base.value}/machines/${machine.uuid}/alert-mute`, { minutes: 60 }, { preserveScroll: true })
}

const base = computed(() => `/pools/${props.pool.uuid}`)
const cpuPct = computed(() => percent(props.cpu.in_use, props.cpu.cores))
const memPct = computed(() => percent(props.memory.used, props.memory.total))
const diskPct = computed(() => percent(props.disk.used, props.disk.total))

function linkMeta(link: MeshLinkRow): string {
  if (!link.up) return link.to_hub ? `no handshake · ${since(link.last_handshake_at)}` : 'unreachable'
  return `${pathPrefix(link)}${ago(link.last_handshake_at)}${link.latency_ms === null ? '' : ` · ${link.latency_ms} ms`}`
}

function pathPrefix(link: MeshLinkRow): string {
  if (link.to_hub) return ''
  return link.path === 'direct' ? 'direct · ' : link.path === 'relayed' ? 'relayed · ' : 'via hub · '
}
</script>

<template>
  <AppLayout :title="pool.name" :pool="pool.uuid" tab="machines">
    <div v-if="firstOffline" role="status" class="banner">
      <StatusDot tone="warn" />
      <span>
        <span class="strong">{{ firstOffline.name }} is offline.</span>
        <span v-if="firstOffline.alert" class="muted">
          Alert sent to {{ firstOffline.alert.targets.join(' and ') }} at {{ clockTime(firstOffline.alert.sent_at).slice(0, 5) }}.
        </span>
      </span>
      <Link :href="`${base}/activity`" class="banner-link">View activity</Link>
    </div>
    <section class="card">
      <div class="head">
        <div class="title">
          <IconTile icon="pool" />
          <div>
            <h1>{{ pool.name }}</h1>
            <p class="muted">
              Pool · {{ pool.machine_count ? `${pool.machine_count} machines` : 'no machines yet' }} ·
              <span class="mono addr">{{ pool.mesh_cidr }}</span>
              <template v-if="pool.hub_name"> · hub <span class="mono addr">{{ pool.hub_name }}</span></template>
            </p>
          </div>
        </div>
        <div v-if="machines.length" class="actions">
          <Button :href="`${base}/machines/create`"><Icon name="plus" :size="14" />Add machine</Button>
          <Button variant="secondary" square aria-label="More pool actions"><Icon name="more" /></Button>
        </div>
      </div>

      <EmptyPool
        v-if="!machines.length"
        :add-href="`${base}/machines/create`"
        :first-ip="next_ips[0]"
        :next-ips="[next_ips[1], next_ips[2]]"
      />

      <div v-else class="totals">
        <div class="total">
          <div class="lbl">CPU</div>
          <div class="big">{{ cpu.cores }} <span class="unit">{{ cpu.cores === 1 ? 'core' : 'cores' }}</span></div>
          <Meter :value="cpuPct" class="meter" />
          <div class="note">{{ cpu.in_use }} in use · {{ cpuPct }}%</div>
        </div>
        <div class="total">
          <div class="lbl">Memory</div>
          <div class="big">{{ gb(memory.total) }} <span class="unit">GB</span></div>
          <Meter :value="memPct" class="meter" />
          <div class="note">{{ gb(memory.used) }} GB in use · {{ memPct }}%</div>
        </div>
        <div class="total">
          <div class="lbl">Disk</div>
          <div class="big">{{ gb(disk.total) }} <span class="unit">GB</span></div>
          <Meter :value="diskPct" class="meter" />
          <div class="note">{{ gb(disk.used) }} GB used · {{ diskPct }}%</div>
        </div>
        <div v-if="firstOffline" class="total">
          <div class="lbl">Mesh</div>
          <div class="big">{{ machinesUp }} / {{ machines.length }} <span class="unit">machines up</span></div>
          <div class="segments meter">
            <span v-for="m in machines" :key="m.uuid" :class="m.status === 'online' ? 'up' : 'down'" />
          </div>
          <div class="note">{{ firstOffline.name }} offline for {{ minutesSince(firstOffline.last_handshake_at) }}</div>
        </div>
        <div v-else class="total">
          <div class="lbl">Mesh</div>
          <div class="big">{{ mesh.up }} / {{ mesh.total }} <span class="unit">links up</span></div>
          <div class="segments meter">
            <span v-for="i in mesh.total" :key="i" :class="{ up: i <= mesh.up }" />
          </div>
          <div class="note">
            WireGuard<template v-if="mesh.last_handshake_at"> · last handshake {{ ago(mesh.last_handshake_at) }}</template>
          </div>
        </div>
      </div>

      <div v-if="machines.length" class="list-head">
        <h2>Machines</h2>
        <span class="muted small">Sorted by role</span>
      </div>
      <div v-if="machines.length" class="list">
        <template v-for="m in machines" :key="m.uuid">
          <div v-if="offlineByUuid.get(m.uuid)" class="offline-box">
            <MachineListRow :machine="m" :href="`${base}/machines/${m.uuid}`" flat />
            <OfflineDiagnosis
              :machine="offlineByUuid.get(m.uuid)!"
              :detail-href="`${base}/machines/${m.uuid}`"
              @mute="muteAlerts(offlineByUuid.get(m.uuid)!)"
            />
          </div>
          <MachineListRow v-else :machine="m" :href="`${base}/machines/${m.uuid}`" />
        </template>
      </div>

      <div v-if="links.length" class="links">
        <div class="links-head">
          <span class="lbl">Mesh links</span>
          <Link :href="`${base}/network`" class="muted tiny">Network view</Link>
        </div>
        <div class="link-row">
          <Link v-for="l in links" :key="`${l.from}-${l.to}`" :href="`${base}/network`" class="link hover-tint">
            <StatusDot :tone="l.up ? 'ok' : 'warn'" />
            <span class="link-text">
              <span class="pair" :class="{ down: !l.up }">{{ l.from }} <span class="arrow">→</span> {{ l.to }}</span>
              <span class="mono meta">{{ linkMeta(l) }}</span>
            </span>
          </Link>
        </div>
      </div>
    </section>
  </AppLayout>
</template>

<style scoped>
.banner {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  padding: 12px 16px;
  margin-bottom: 16px;
  border: 1px solid #fedf89;
  background: #fffcf5;
  border-radius: var(--radius);
  font-size: 13px;
}

.strong {
  font-weight: 500;
}

.banner-link {
  margin-left: auto;
  font-weight: 500;
}

.offline-box {
  border: 1.5px solid #f5b54a;
  border-radius: var(--radius);
  overflow: hidden;
}

.segments span.down {
  background: var(--warn);
}

.pair.down {
  color: var(--warn-text);
}

.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
}

.head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  padding: 24px;
  border-bottom: 1px solid var(--line);
}

.title {
  display: flex;
  align-items: center;
  gap: 14px;
}

h1 {
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.title p {
  margin-top: 2px;
}

.addr {
  font-size: 13px;
}

.actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.totals {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(160px, 1fr));
  border-bottom: 1px solid var(--line);
}

.total {
  padding: 20px 24px;
  box-shadow: 1px 0 0 var(--line);
}

.total:last-child {
  box-shadow: none;
}

.big {
  margin-top: 8px;
  font-size: 24px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.unit {
  font-size: 14px;
  color: var(--muted);
  font-weight: 400;
}

.meter {
  margin-top: 10px;
}

.note {
  margin-top: 8px;
  color: var(--muted);
  font-size: 13px;
}

.segments {
  display: flex;
  gap: 4px;
}

.segments span {
  flex: 1;
  height: 4px;
  border-radius: 2px;
  background: var(--line);
}

.segments span.up {
  background: var(--accent);
}

.list-head {
  padding: 20px 24px 12px;
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

h2 {
  font-size: 15px;
  font-weight: 500;
}

.small {
  font-size: 13px;
}

.tiny {
  font-size: 12px;
}

.list {
  padding: 0 24px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.links {
  border-top: 1px solid var(--line);
  background: var(--tint);
}

.links-head {
  display: flex;
  justify-content: space-between;
  align-items: baseline;
  padding: 12px 24px 0;
}

.link-row {
  display: flex;
  flex-wrap: wrap;
}

.link {
  flex: 1 1 220px;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 12px 24px;
  box-shadow: 1px 0 0 var(--line);
}

.link:last-child {
  box-shadow: none;
}

.link-text {
  min-width: 0;
}

.pair {
  display: block;
  font-size: 13px;
  color: var(--ink);
}

.arrow {
  color: var(--faint);
}

.meta {
  display: block;
  font-size: 12px;
  color: var(--muted);
}
</style>
