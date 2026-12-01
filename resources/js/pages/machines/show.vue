<script setup lang="ts">
/**
 * One machine: health, resources, mesh peers, recent agent log and details.
 * `open` lets the server deep-link a dialog: /machines/{uuid}/edit renders this page with the edit dialog open.
 */
import { router, usePoll } from '@inertiajs/vue3'
import { computed, ref } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Breadcrumbs from '../../components/Breadcrumbs.vue'
import Button from '../../components/Button.vue'
import ConfirmByNameDialog from '../../components/ConfirmByNameDialog.vue'
import EditMachineDialog from '../../components/EditMachineDialog.vue'
import MaintenanceDialog from '../../components/MaintenanceDialog.vue'
import HistoryChart from '../../components/HistoryChart.vue'
import Icon from '../../components/Icon.vue'
import IconTile from '../../components/IconTile.vue'
import LogPanel from '../../components/LogPanel.vue'
import LogsCard from '../../components/LogsCard.vue'
import Meter from '../../components/Meter.vue'
import Pill from '../../components/Pill.vue'
import PingPopover, { type PingRun } from '../../components/PingPopover.vue'
import RemoveMachineDialog from '../../components/RemoveMachineDialog.vue'
import Sparkline from '../../components/Sparkline.vue'
import StatusDot from '../../components/StatusDot.vue'
import { ago, bytes, clockTime, gb, orDash, pct, percentOf, uptime } from '../../lib/format'
import { kindNoun } from '../../lib/join'
import { kindIcon, statusLabel, statusTone } from '../../lib/machines'
import { useFeatures, useShared } from '../../lib/shared'
import type { LogLine } from '../../types/join'
import type { History, HistoryRange, MachineDetail, PeerRow, Resources } from '../../types/models'
import type { LogsView } from '../../types/logs'

type Dialog = 'edit' | 'remove' | 'ping' | 'maintenance' | 'restart' | 'reboot'

const props = defineProps<{
  pool: { uuid: string; name: string; slug: string }
  machine: MachineDetail
  resources: Resources
  peers: PeerRow[]
  log: { first_line: number; lines: LogLine[] }
  updates: { security: number; window: string } | null
  ping: PingRun | null
  ping_sources: Array<{ value: string; label: string }>
  open: Dialog | null
  history: History
  logs: LogsView
}>()

const features = useFeatures()

// ponytail: live status by polling only this page's live props every 10 s (paused in background
// tabs). Floor 3/5 replaces it with pushes over the Bus (server-sent events).
usePoll(10_000, { only: ['machine', 'resources', 'peers', 'ping_sources'] })

const shared = useShared()
const dialog = ref<Dialog | null>(props.open)
const base = computed(() => `/pools/${props.pool.uuid}`)
const url = computed(() => `${base.value}/machines/${props.machine.uuid}`)
const m = computed(() => props.machine)
const r = computed(() => props.resources)
const moreOpen = ref(false)

function openDialog(d: Dialog) {
  moreOpen.value = false
  dialog.value = d
}

const ranges: HistoryRange[] = ['1h', '24h', '7d', '30d']
const rangeLabel: Record<HistoryRange, string> = { '1h': '1 hour', '24h': '24 hours', '7d': '7 days', '30d': '30 days' }
const loadingRange = ref(false)

function setRange(range: HistoryRange) {
  loadingRange.value = true
  router.reload({ data: { range }, only: ['history'], onFinish: () => (loadingRange.value = false) })
}

const h = computed(() => props.history)
const series = (pick: (p: History['points'][number]) => number | null) =>
  h.value.points.map((p) => [p.at, pick(p)] as [number, number | null])

function rate(bps: number): string {
  if (bps >= 1e6) return `${(bps / 1e6).toFixed(1)} MB/s`
  if (bps >= 1e3) return `${(bps / 1e3).toFixed(1)} KB/s`
  return `${Math.round(bps)} B/s`
}

function close() {
  dialog.value = null
  // Drop /edit, /remove or /ping from the address so a reload doesn't reopen it.
  if (props.open) router.replace({ url: url.value, preserveState: true, preserveScroll: true })
}

/** A WireGuard key the way the design writes it: `hR4t…Qw=`. The full key is in the title. */
function shortKey(key: string): string {
  return key.length > 12 ? `${key.slice(0, 4)}…${key.slice(-3)}` : key
}

function peerNote(p: PeerRow): string {
  switch (p.relation) {
    case 'connects_out':
      return `${kindNoun(m.value.kind)} connects out${p.keepalive_secs ? ` · keepalive ${p.keepalive_secs}s` : ''}`
    case 'connects_in':
      return 'Connects in to this hub'
    case 'same_network':
      return 'Same home network'
    case 'via_hub':
      return 'Through the hub'
    case 'relayed':
      return 'Through a relay'
  }
}
</script>

<template>
  <AppLayout :title="m.name" :pool="pool.uuid" tab="machines">
    <Breadcrumbs :items="[{ label: pool.name, href: base }, { label: m.name }]" />

    <section class="card head">
      <div class="who">
        <IconTile :icon="kindIcon(m.kind)" />
        <div class="who-text">
          <div class="title-line">
            <h1>{{ m.name }}</h1>
            <span class="status"><StatusDot :tone="statusTone(m.status)" />{{ statusLabel(m.status) }}</span>
            <Pill v-if="m.maintenance" tone="warn">maintenance{{ m.maintenance.isolated ? ' · isolated' : '' }}</Pill>
          </div>
          <p v-if="m.maintenance" class="muted small maint">
            No alerts {{ m.maintenance.until ? `until ${clockTime(m.maintenance.until).slice(0, 5)}` : 'until it’s ended' }}<template v-if="m.maintenance.note"> · {{ m.maintenance.note }}</template>
          </p>
          <p class="muted">
            {{ m.hardware }}<template v-if="m.memory_total_bytes !== null"> · {{ gb(m.memory_total_bytes) }} GB</template><template v-if="m.location"> · {{ m.location }}</template> ·
            <span class="mono addr">{{ m.mesh_ip }}</span><template v-if="m.uptime_seconds !== null"> · up {{ uptime(m.uptime_seconds) }}</template>
          </p>
        </div>
      </div>
      <div class="actions">
        <Button v-if="shared.team?.can_open_terminals" variant="secondary" :href="`${url}/terminal`"><Icon name="terminal" :size="14" />Terminal</Button>
        <Button variant="secondary" :href="`${url}/ping`" in-place @click="dialog = 'ping'"><Icon name="ping" :size="14" />Ping</Button>
        <Button v-if="features.updates && updates">Run updates</Button>
        <div v-if="shared.team?.can_open_terminals" ref="more" class="more">
          <Button variant="secondary" square aria-label="More machine actions" :aria-expanded="moreOpen" @click="moreOpen = !moreOpen"><Icon name="more" /></Button>
          <div v-if="moreOpen" role="menu" class="menu">
            <button type="button" role="menuitem" @click="openDialog('maintenance')">{{ m.maintenance ? 'Maintenance…' : 'Start maintenance…' }}</button>
            <button type="button" role="menuitem" @click="openDialog('restart')">Restart agent…</button>
            <button type="button" role="menuitem" class="danger" @click="openDialog('reboot')">Reboot…</button>
          </div>
        </div>
      </div>
    </section>

    <div class="columns">
      <div class="main">
        <section class="card">
          <div class="section-head">
            <h2>Resources</h2>
            <span class="muted small">Last 1 hour</span>
          </div>
          <div class="resources">
            <div class="res">
              <div class="lbl">CPU</div>
              <div class="big">{{ pct(r.cpu.pct) }}</div>
              <div class="chart"><Sparkline :values="r.cpu.series" :span="0.5" /></div>
              <div class="note">{{ r.cpu.cores }} {{ r.cpu.cores === 1 ? 'core' : 'cores' }} · load {{ r.cpu.load_1m === null ? '—' : r.cpu.load_1m.toFixed(2) }}</div>
            </div>
            <div class="res">
              <div class="lbl">Memory</div>
              <div class="big">{{ gb(r.memory.used_bytes) }} <span v-if="r.memory.total_bytes !== null" class="unit">/ {{ gb(r.memory.total_bytes) }} GB</span></div>
              <div class="chart"><Sparkline :values="r.memory.series" /></div>
              <div class="note">
                {{ orDash(percentOf(r.memory.used_bytes, r.memory.total_bytes), '%') }}<template v-if="r.memory.swap_used_bytes !== null"> · swap {{ Math.round(r.memory.swap_used_bytes / 1e6) }} MB</template>
              </div>
            </div>
            <div class="res">
              <div class="lbl">Disk</div>
              <div class="big">{{ gb(r.disk.used_bytes) }} <span v-if="r.disk.total_bytes !== null" class="unit">/ {{ gb(r.disk.total_bytes) }} GB</span></div>
              <div class="chart"><Meter :value="percentOf(r.disk.used_bytes, r.disk.total_bytes) ?? 0" :height="2" /></div>
              <div class="note">
                <template v-if="r.disk.smart_ok !== null">SMART {{ r.disk.smart_ok ? 'OK' : 'warning' }} · </template>{{ orDash(percentOf(r.disk.used_bytes, r.disk.total_bytes), '%') }}
              </div>
            </div>
            <div v-if="r.temperature" class="res">
              <div class="lbl">Temperature</div>
              <div class="big">{{ r.temperature.celsius }} °C</div>
              <div class="chart"><Sparkline :values="r.temperature.series" /></div>
              <div class="note">{{ r.temperature.throttled ? 'Throttling' : 'No throttling' }}</div>
            </div>
          </div>
        </section>

        <section class="card">
          <div class="section-head">
            <h2>History</h2>
            <div role="tablist" aria-label="Range" class="segments" :class="{ loading: loadingRange }">
              <button
                v-for="key in ranges"
                :key="key"
                role="tab"
                type="button"
                :aria-selected="h.range === key"
                :aria-label="rangeLabel[key]"
                :class="{ current: h.range === key }"
                @click="setRange(key)"
              >
                {{ key }}
              </button>
            </div>
          </div>
          <div class="history">
            <HistoryChart label="CPU" :values="series((p) => p.cpu)" :from="h.from" :to="h.to" :step="h.step_s" :max="100" :format="(v) => `${Math.round(v)}%`" />
            <HistoryChart label="Memory" :values="series((p) => p.mem_pct)" :from="h.from" :to="h.to" :step="h.step_s" :max="100" :format="(v) => `${Math.round(v)}%`" />
            <HistoryChart
              label="Network in · out"
              :values="series((p) => p.rx_bps)"
              :other="series((p) => p.tx_bps)"
              :from="h.from"
              :to="h.to"
              :step="h.step_s"
              :format="rate"
            />
          </div>
        </section>

        <section class="card">
          <div class="section-head">
            <h2>Mesh peers</h2>
            <span class="muted small">WireGuard · interface <span class="mono">intf0</span></span>
          </div>
          <div class="peers">
            <div v-for="p in peers" :key="p.name" class="peer hover-tint" :class="{ hub: p.is_hub }">
              <div class="peer-who">
                <div class="peer-name">
                  <span class="strong">{{ p.name }}</span>
                  <span class="mono peer-ip">{{ p.mesh_ip }}</span>
                  <Pill v-if="p.is_hub" tone="accent" class="plain">hub</Pill>
                  <Pill v-else>{{ p.path === 'via_hub' ? 'via hub' : p.path }}</Pill>
                </div>
                <div class="muted small peer-note">
                  {{ peerNote(p) }}<template v-if="p.endpoint"> · endpoint <span class="mono endpoint">{{ p.endpoint }}</span></template>
                </div>
              </div>
              <div class="peer-stats">
                <span class="mono muted">↑ {{ bytes(p.tx_bytes) }} ↓ {{ bytes(p.rx_bytes) }}</span>
                <span v-if="p.last_handshake_at" class="handshake">
                  <StatusDot :live="p.is_hub" />handshake {{ ago(p.last_handshake_at) }}
                </span>
              </div>
            </div>
          </div>
        </section>

        <LogsCard
          :logs="logs"
          :url="url"
          :can-manage="!!shared.team?.can_open_terminals"
          :default-kind="m.kind === 'mac' ? 'file' : 'journald_unit'"
        />

        <section v-if="log.lines.length" class="card">
          <div class="section-head">
            <h2>Agent log</h2>
            <a :href="`${url}/log`" class="muted small">Open full log</a>
          </div>
          <LogPanel :lines="log.lines" :first-number="log.first_line" />
        </section>
      </div>

      <aside class="card side">
        <div class="section-head">
          <h2>Details</h2>
          <a :href="`${url}/edit`" class="muted small" @click.prevent="dialog = 'edit'">Edit</a>
        </div>
        <dl>
          <dt>Mesh IP</dt><dd class="mono">{{ m.mesh_ip }}</dd>
          <dt>Hostname</dt><dd class="mono">{{ m.hostname }}</dd>
          <template v-if="m.seen_from"><dt>Seen from</dt><dd class="mono">{{ m.seen_from }}<template v-if="m.behind_nat"> · NAT</template></dd></template>
          <dt>Public key</dt><dd class="mono" :title="m.public_key">{{ shortKey(m.public_key) }}</dd>
          <dt>Arch</dt><dd>{{ m.arch }}</dd>
          <dt>OS</dt><dd>{{ m.os }} · <span class="mono">{{ m.kernel }}</span></dd>
          <template v-if="features.updates && updates"><dt>Updates</dt><dd>{{ updates.security }} security · {{ updates.window }}</dd></template>
          <dt>Agent</dt><dd class="mono">{{ m.agent_version }}</dd>
          <dt class="last">Labels</dt>
          <dd class="last labels"><Pill v-for="l in m.labels" :key="l">{{ l }}</Pill></dd>
        </dl>
        <div class="retire">
          <div class="muted small">Retire this machine</div>
          <div class="retire-actions">
            <Button v-if="features.apps" variant="secondary" size="md">Drain apps</Button>
            <Button variant="secondary" size="md" danger @click="dialog = 'remove'">Remove from pool…</Button>
          </div>
        </div>
      </aside>
    </div>

    <template #overlay>
      <EditMachineDialog v-if="dialog === 'edit'" :machine="m" :pool-slug="pool.slug" :action="url" @close="close" />
      <RemoveMachineDialog
        v-if="dialog === 'remove'"
        :machine="m"
        :pool-name="pool.name"
        :peers="peers.map((p) => p.name)"
        :action="url"
        @close="close"
      />
      <MaintenanceDialog
        v-if="dialog === 'maintenance'"
        :url="url"
        :name="m.name"
        :is-hub="m.is_hub"
        :current="m.maintenance"
        @close="close"
      />
      <ConfirmByNameDialog
        v-if="dialog === 'restart'"
        :action="`${url}/restart-agent`"
        :name="m.name"
        title="Restart the agent?"
        body="The agent restarts and reconnects in a few seconds. WireGuard stays up, so the mesh doesn’t drop."
        button="Restart agent"
        @close="close"
      />
      <ConfirmByNameDialog
        v-if="dialog === 'reboot'"
        :action="`${url}/reboot`"
        :name="m.name"
        title="Reboot the machine?"
        body="It goes offline until it’s back up. Everything running on it stops."
        button="Reboot"
        @close="close"
      />
      <PingPopover
        v-if="dialog === 'ping'"
        :target="m"
        :sources="ping_sources"
        :run="ping"
        :action="`${url}/pings`"
        @close="close"
      />
    </template>
  </AppLayout>
</template>

<style scoped>
.card {
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius-lg);
  overflow: hidden;
  min-width: 0;
}

.head {
  padding: 24px;
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  margin-bottom: 24px;
}

.who {
  display: flex;
  align-items: center;
  gap: 14px;
  min-width: 0;
}

.who-text {
  min-width: 0;
}

.title-line {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
}

h1 {
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.status {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
}

.who p {
  margin-top: 2px;
}

.addr {
  font-size: 13px;
}

.actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.columns {
  display: flex;
  flex-wrap: wrap;
  gap: 24px;
  align-items: flex-start;
}

.main {
  flex: 999 1 560px;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 24px;
}

.side {
  flex: 1 1 300px;
  /* Long keys, hostnames and OS names wrap inside the card instead of widening it. */
  min-width: 0;
}

.section-head {
  padding: 16px 24px;
  border-bottom: 1px solid var(--line);
  display: flex;
  justify-content: space-between;
  align-items: baseline;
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

.resources {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
}

.res {
  padding: 18px 24px;
  box-shadow: 1px 0 0 var(--line);
  display: flex;
  flex-direction: column;
}

.res:last-child {
  box-shadow: none;
}

.big {
  margin-top: 6px;
  font-size: 22px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.unit {
  font-size: 13px;
  font-weight: 400;
  color: var(--muted);
}

/* Every column draws in the same band with the same floor: a line at 0 and a meter sit on
   one baseline, and the notes under them line up across the card. */
.chart {
  height: 32px;
  margin-top: 10px;
  display: flex;
  align-items: flex-end;
}

.chart > * {
  width: 100%;
}

.note {
  margin-top: auto;
  padding-top: 10px;
  color: var(--muted);
  font-size: 12px;
}

.peers {
  padding: 16px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.peer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
}

.peer.hub {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px rgba(77, 182, 160, 0.1);
}

.peer-who {
  flex: 1 1 240px;
  min-width: 0;
}

.peer-name {
  display: flex;
  align-items: center;
  gap: 8px;
}

.strong {
  font-weight: 500;
}

.peer-ip {
  font-size: 13px;
  color: var(--muted);
}

.plain {
  background: none;
}

.peer-note {
  margin-top: 2px;
}

.endpoint {
  font-size: 12px;
}

.peer-stats {
  display: flex;
  align-items: center;
  gap: 20px;
  font-size: 13px;
  flex-wrap: wrap;
}

.handshake {
  display: flex;
  align-items: center;
  gap: 6px;
}

dl {
  margin: 0;
  padding: 8px 24px 16px;
  display: grid;
  grid-template-columns: auto 1fr;
  font-size: 13px;
}

dt {
  padding: 8px 0;
  white-space: nowrap;
  color: var(--muted);
  border-bottom: 1px solid var(--line);
}

dd {
  margin: 0;
  min-width: 0;
  overflow-wrap: anywhere;
  padding: 8px 0 8px 16px;
  border-bottom: 1px solid var(--line);
  text-align: right;
}

.last {
  border-bottom: 0;
}

.labels {
  display: flex;
  gap: 6px;
  justify-content: flex-end;
  flex-wrap: wrap;
}

.retire {
  border-top: 1px solid var(--line);
  padding: 16px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.retire-actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}
.history {
  padding: 16px 24px 24px;
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 24px;
}

@media (max-width: 900px) {
  .history {
    grid-template-columns: 1fr;
  }
}

.segments {
  display: flex;
  border: 1px solid var(--line);
  border-radius: var(--radius-sm);
  overflow: hidden;
}

.segments button {
  border: 0;
  background: var(--white);
  padding: 4px 10px;
  font: inherit;
  font-size: 12px;
  color: var(--muted);
}

.segments button + button {
  border-left: 1px solid var(--line);
}

.segments button.current {
  background: var(--tint);
  color: var(--ink);
  font-weight: 500;
}

.segments.loading {
  opacity: 0.6;
}
.more {
  position: relative;
}

.menu {
  position: absolute;
  right: 0;
  top: calc(100% + 6px);
  min-width: 200px;
  background: var(--white);
  border: 1px solid var(--line);
  border-radius: var(--radius);
  box-shadow: 0 12px 32px rgba(21, 23, 21, 0.12);
  padding: 6px;
  z-index: 20;
  display: flex;
  flex-direction: column;
}

.menu button {
  border: 0;
  background: none;
  text-align: left;
  padding: 8px 10px;
  border-radius: var(--radius-sm);
  font: inherit;
  font-size: 14px;
  color: var(--ink);
}

.menu button:hover {
  background: var(--tint);
}

.menu button.danger {
  color: var(--danger-text);
}

.maint {
  margin: 2px 0 0;
}

/* The actions menu opens out of the head card. */
.card.head {
  overflow: visible;
}

@media (max-width: 600px) {
  .menu {
    right: auto;
    left: 0;
  }
}
</style>
