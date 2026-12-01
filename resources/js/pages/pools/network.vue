<script setup lang="ts">
/** Pool network: a map of the WireGuard mesh and one row per link. */
import { router, usePoll } from '@inertiajs/vue3'
import { computed } from 'vue'
import AppLayout from '../../layouts/AppLayout.vue'
import Button from '../../components/Button.vue'
import Icon from '../../components/Icon.vue'
import StatusDot from '../../components/StatusDot.vue'
import { ago, bytes } from '../../lib/format'
import { kindNoun } from '../../lib/join'
import type { PoolSummary } from '../../types/models'
import type { MeshNode, MeshSite, NetworkLink } from '../../types/network'

// ponytail: live status by polling only this page's live props every 10 s (paused in background
// tabs). Floor 3/5 replaces it with pushes over the Bus (server-sent events).
usePoll(10_000, { only: ['pool', 'nodes', 'sites', 'links'] })

const props = defineProps<{
  pool: PoolSummary
  nodes: MeshNode[]
  sites: MeshSite[]
  links: NetworkLink[]
  handshake_every_s: number
  keepalive_s: number
}>()

const base = computed(() => `/pools/${props.pool.uuid}`)
const linksUp = computed(() => props.links.filter((l) => l.up).length)
const byUuid = computed(() => new Map(props.nodes.map((n) => [n.uuid, n])))
const siteByKey = computed(() => new Map(props.sites.map((s) => [s.key, s])))

/**
 * Map layout in percent of the map box: the hub sits up top on the internet,
 * everything else in one row below, grouped by the site it shares.
 */
const HUB = { x: 50, y: 22 }
const ROW_Y = 73
const HALF_SITE = 19

const placed = computed(() => {
  const hub = props.nodes.find((n) => n.is_hub)
  const rest = props.nodes.filter((n) => !n.is_hub).sort((a, b) => (a.site ?? '~').localeCompare(b.site ?? '~'))
  const edge = rest.length > 3 ? 15 : 27
  const x = (i: number) => (rest.length === 1 ? 50 : edge + ((100 - 2 * edge) * i) / (rest.length - 1))
  const at = new Map<string, { x: number; y: number }>()
  if (hub) at.set(hub.uuid, HUB)
  rest.forEach((n, i) => at.set(n.uuid, { x: x(i), y: hub ? ROW_Y : 50 }))
  return at
})

const siteBoxes = computed(() =>
  props.sites.flatMap((site) => {
    const xs = props.nodes.filter((n) => n.site === site.key).map((n) => placed.value.get(n.uuid)!.x)
    if (!xs.length) return []
    const left = Math.max(4, Math.min(...xs) - HALF_SITE)
    const right = Math.max(4, 100 - Math.max(...xs) - HALF_SITE)
    return [{ site, left, right }]
  }),
)

function pos(uuid: string) {
  return placed.value.get(uuid) ?? HUB
}

/** True for a direct link between two machines on the same local network. */
function onLan(link: NetworkLink): boolean {
  const a = byUuid.value.get(link.a)
  const b = byUuid.value.get(link.b)
  return link.path === 'direct' && !!a?.site && a.site === b?.site
}

function involvesHub(link: NetworkLink): boolean {
  return !!(byUuid.value.get(link.a)?.is_hub || byUuid.value.get(link.b)?.is_hub)
}

function siteLabel(site: MeshSite): string {
  return [site.name, site.public_ip, site.nat ? 'NAT' : null].filter(Boolean).join(' · ')
}

function describe(link: NetworkLink): string {
  const a = byUuid.value.get(link.a)
  const site = a?.site ? siteByKey.value.get(a.site) : undefined
  if (onLan(link)) return `Direct on the ${site?.name.toLowerCase() ?? 'local'} network`
  if (link.path === 'relayed') return 'Relayed through the hub'
  if (site?.nat && a) return `${kindNoun(a.kind)} connects out through ${site.name.toLowerCase()} NAT`
  return 'Direct over the internet'
}

const mapLabel = computed(() =>
  props.nodes
    .map((n) => `${n.name}${n.is_hub ? ' (hub)' : ''}${n.site ? ` at ${siteByKey.value.get(n.site)?.name}` : ''}`)
    .join(', '),
)
</script>

<template>
  <AppLayout :title="`Network · ${pool.name}`" :pool="pool.uuid" tab="network">
    <section class="card">
      <div class="head">
        <div>
          <h1>Mesh network</h1>
          <p class="muted">
            WireGuard · <span class="mono addr">{{ pool.mesh_cidr }}</span> · {{ nodes.length }} machines ·
            {{ linksUp }} {{ linksUp === 1 ? 'link' : 'links' }} up
          </p>
        </div>
        <div class="actions">
          <Button variant="secondary" @click="router.visit(`${base}/settings/rotate-keys`)">Rotate keys</Button>
          <Button :href="`${base}/machines/create`"><Icon name="plus" :size="14" />Add machine</Button>
        </div>
      </div>

      <div class="map" role="img" :aria-label="`Mesh map: ${mapLabel}.`">
        <svg viewBox="0 0 100 100" preserveAspectRatio="none" width="100%" height="100%" aria-hidden="true">
          <template v-for="link in links" :key="`${link.a}-${link.b}`">
            <line
              :x1="pos(link.a).x" :y1="pos(link.a).y" :x2="pos(link.b).x" :y2="pos(link.b).y"
              :class="!link.allowed ? 'blocked' : !link.up ? 'down' : involvesHub(link) ? 'hub' : 'peer'"
              vector-effect="non-scaling-stroke"
            />
            <line
              v-if="link.up && link.busy && link.allowed"
              class="flow"
              :x1="pos(link.b).x" :y1="pos(link.b).y" :x2="pos(link.a).x" :y2="pos(link.a).y"
              vector-effect="non-scaling-stroke"
            />
          </template>
        </svg>
        <template v-for="box in siteBoxes" :key="box.site.key">
          <div class="site" :style="{ left: `${box.left}%`, right: `${box.right}%` }" />
          <div class="lbl site-label" :style="{ left: `calc(${box.left}% + 12px)` }">{{ siteLabel(box.site) }}</div>
        </template>
        <div class="lbl internet">Internet</div>

        <div
          v-for="node in nodes"
          :key="node.uuid"
          class="node"
          :class="{ hub: node.is_hub }"
          :style="{ left: `${pos(node.uuid).x}%`, top: `${pos(node.uuid).y}%` }"
        >
          <div class="node-name">
            <StatusDot :tone="node.up ? 'ok' : 'warn'" :live="node.is_hub && node.up" />
            <span class="strong">{{ node.name }}</span>
            <span v-if="node.is_hub" class="mono tag">hub</span>
            <span v-if="node.maintenance" class="mono tag maint">{{ node.maintenance.isolated ? 'isolated' : 'maintenance' }}</span>
          </div>
          <div v-if="node.dropped" class="mono addr dropped">{{ node.dropped.toLocaleString('en') }} dropped</div>
          <div class="mono addr muted">
            {{ node.mesh_ip }}<span v-if="node.is_hub && node.public_ip" class="hide-sm"> · {{ node.public_ip }}</span>
          </div>
        </div>

        <div
          v-for="link in links.filter(onLan)"
          :key="`lan-${link.a}-${link.b}`"
          class="mono lan hide-sm"
          :style="{ left: `${(pos(link.a).x + pos(link.b).x) / 2}%`, top: `${ROW_Y}%` }"
        >
          direct · LAN
        </div>
      </div>

      <div class="links-head">
        <h2>Links</h2>
        <span class="muted small">Handshakes every {{ handshake_every_s / 60 }} min, keepalive {{ keepalive_s }}s</span>
      </div>
      <div class="links">
        <div v-for="link in links" :key="`row-${link.a}-${link.b}`" class="row">
          <div class="who">
            <div class="strong">{{ link.a_name }} ⇄ {{ link.b_name }}</div>
            <div class="muted small"><template v-if="!link.allowed">No rule allows traffic · </template>{{ describe(link) }} · <span class="mono endpoint">{{ link.endpoints.join(' ⇄ ') }}</span></div>
          </div>
          <div class="stats">
            <span class="latency">
              <span class="mono">{{ link.up && link.latency_ms !== null ? `${link.latency_ms} ms` : '—' }}</span><br />
              <span class="muted tiny">latency</span>
            </span>
            <span class="mono muted traffic">↑{{ bytes(link.tx_bytes) }} ↓{{ bytes(link.rx_bytes) }}</span>
            <span class="seen">
              <StatusDot :tone="link.up ? 'ok' : 'warn'" :live="link.up && link.busy" />{{ ago(link.last_handshake_at) }}
            </span>
          </div>
        </div>
      </div>
    </section>
  </AppLayout>
</template>

<style scoped>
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

h1 {
  margin: 0;
  font-size: 20px;
  font-weight: 500;
  letter-spacing: -0.02em;
}

.head p {
  margin: 2px 0 0;
}

.addr {
  font-size: 13px;
}

.actions {
  display: flex;
  gap: 8px;
  flex-wrap: wrap;
}

.map {
  position: relative;
  height: 420px;
  background: var(--tint);
  border-bottom: 1px solid var(--line);
  background-image: radial-gradient(#e2e3e0 1px, transparent 1px);
  background-size: 16px 16px;
}

.map svg {
  position: absolute;
  inset: 0;
}

line.hub {
  stroke: var(--accent);
  stroke-width: 1.6;
}

line.peer,
line.down {
  stroke: var(--faint);
  stroke-width: 1.2;
  stroke-dasharray: 4 4;
}

line.down {
  stroke: var(--warn);
}

line.blocked {
  stroke: var(--line-strong);
  stroke-width: 1.2;
  stroke-dasharray: 1 5;
}

.dropped {
  color: var(--warn-text);
}

line.flow {
  stroke: var(--accent-text);
  stroke-width: 2;
  stroke-dasharray: 2 18;
  animation: flow 1.6s linear infinite;
}

@keyframes flow {
  to {
    stroke-dashoffset: -40;
  }
}

@media (prefers-reduced-motion: reduce) {
  line.flow {
    animation: none;
  }
}

.site {
  position: absolute;
  top: 56%;
  bottom: 7%;
  border: 1px dashed var(--line-strong);
  border-radius: 12px;
}

.site-label {
  position: absolute;
  top: calc(56% + 10px);
}

.internet {
  position: absolute;
  left: 50%;
  top: 6%;
  transform: translateX(-50%);
  white-space: nowrap;
}

.node {
  position: absolute;
  transform: translate(-50%, -50%);
  background: var(--white);
  border: 1px solid var(--line-strong);
  border-radius: var(--radius-lg);
  padding: 10px 14px;
  min-width: 150px;
}

.node.hub {
  border: 1.5px solid var(--accent);
  box-shadow: 0 0 0 4px rgba(77, 182, 160, 0.12);
  min-width: 170px;
}

.node-name {
  display: flex;
  align-items: center;
  gap: 8px;
}

.node .addr {
  font-size: 12px;
  margin-top: 2px;
}

.tag {
  font-size: 11px;
  padding: 0 6px;
  border-radius: 999px;
  border: 1px solid var(--accent-line);
  color: var(--accent-text);
}

.lan {
  position: absolute;
  transform: translate(-50%, -140%);
  font-size: 11px;
  color: var(--muted);
  background: var(--tint);
  padding: 0 6px;
}

.strong {
  font-weight: 500;
}

.links-head {
  padding: 20px 24px 12px;
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  gap: 12px;
  flex-wrap: wrap;
}

h2 {
  margin: 0;
  font-size: 15px;
  font-weight: 500;
}

.small {
  font-size: 13px;
}

.tiny {
  font-size: 12px;
}

.links {
  padding: 0 24px 24px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 16px;
  padding: 12px 14px;
  border: 1px solid var(--line);
  border-radius: var(--radius);
}

.who {
  flex: 1 1 260px;
  min-width: 0;
}

.endpoint {
  font-size: 12px;
}

.stats {
  display: flex;
  gap: 24px;
  align-items: center;
  flex-wrap: wrap;
  font-size: 13px;
}

.latency {
  width: 72px;
}

.traffic {
  width: 120px;
}

.seen {
  display: flex;
  align-items: center;
  gap: 6px;
  width: 130px;
}

@media (max-width: 640px) {
  .node {
    min-width: 0;
    padding: 8px 10px;
  }

  .node.hub {
    min-width: 0;
  }
}
.tag.maint {
  color: var(--warn-text);
}
</style>
