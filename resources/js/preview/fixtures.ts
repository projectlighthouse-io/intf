/**
 * Sample data matching the design canvas: Sam's lab, pool "sam-home" with a droplet, a Mac mini and a Pi.
 * Times are relative to NOW, which the preview pins so text like "12s ago" never changes.
 */
import type { MachineRow, PoolSummary } from '../types/models'
import type { SharedProps } from '../types/shared'

export const NOW = '2026-11-28T16:52:00Z'

/** ISO timestamp `s` seconds before NOW. */
export function secondsAgo(s: number): string {
  return new Date(Date.parse(NOW) - s * 1000).toISOString()
}

export const shared: SharedProps = {
  commit: '9f67167c',
  panel_host: 'panel.sam.dev',
  user: { uuid: '0193a6f0-0000-7000-8000-000000000001', name: 'Sam', email: 'sam@example.com', initials: 'SA' },
  team: { uuid: '0193a6f0-0000-7000-8000-0000000000a1', name: 'Sam’s lab', can_open_terminals: true },
  unread_notifications: 1,
  // The canvas shows later features too; the real phase 1 server sends these as false.
  features: { alerts: true, updates: true, apps: true },
  pools: [
    { uuid: '0193a6f0-0000-7000-8000-0000000000b1', name: 'sam-home', mesh_cidr: '10.80.0.0/24', machine_count: 3, offline_count: 0 },
    { uuid: '0193a6f0-0000-7000-8000-0000000000b2', name: 'clients-prod', mesh_cidr: '10.81.0.0/24', machine_count: 2, offline_count: 0 },
  ],
  palette: [
    { uuid: '0193a6f0-0000-7000-8000-0000000000c1', pool_uuid: '0193a6f0-0000-7000-8000-0000000000b1', name: 'do-lon1-01', mesh_ip: '10.80.0.1', online: true, hub_name: null },
    { uuid: '0193a6f0-0000-7000-8000-0000000000c2', pool_uuid: '0193a6f0-0000-7000-8000-0000000000b1', name: 'mac-mini', mesh_ip: '10.80.0.2', online: true, hub_name: 'do-lon1-01' },
    { uuid: '0193a6f0-0000-7000-8000-0000000000c3', pool_uuid: '0193a6f0-0000-7000-8000-0000000000b1', name: 'pi-4', mesh_ip: '10.80.0.3', online: true, hub_name: 'do-lon1-01' },
  ],
}

export const guest: SharedProps = { ...shared, user: null, team: null, unread_notifications: 0, pools: [], palette: [] }

export const pool: PoolSummary = {
  uuid: '0193a6f0-0000-7000-8000-0000000000b1',
  name: 'sam-home',
  slug: 'sam-home',
  mesh_cidr: '10.80.0.0/24',
  hub_name: 'do-lon1-01',
  machine_count: 3,
}

export const droplet: MachineRow = {
  uuid: '0193a6f0-0000-7000-8000-0000000000c1',
  name: 'do-lon1-01',
  kind: 'linux',
  status: 'online',
  labels: [],
  is_hub: true,
  location: 'London',
  public_ip: '203.0.113.24',
  behind_nat: false,
  mesh_ip: '10.80.0.1',
  facts: { hardware: 'DigitalOcean droplet', arch: 'x86_64', os: 'Ubuntu 24.04', vm: null },
  usage: { cpu_pct: 18, mem_used_bytes: 2.08e9, mem_total_bytes: 4e9 },
  maintenance: null,
}

export const macMini: MachineRow = {
  uuid: '0193a6f0-0000-7000-8000-0000000000c2',
  name: 'mac-mini',
  kind: 'mac',
  status: 'online',
  labels: ['home', 'storage'],
  is_hub: false,
  location: 'Home',
  public_ip: null,
  behind_nat: true,
  mesh_ip: '10.80.0.2',
  facts: { hardware: 'Mac mini M2', arch: 'arm64', os: 'macOS 15', vm: 'intf-vm' },
  usage: { cpu_pct: 9, mem_used_bytes: 6.4e9, mem_total_bytes: 16e9 },
  maintenance: null,
}

export const pi: MachineRow = {
  uuid: '0193a6f0-0000-7000-8000-0000000000c3',
  name: 'pi-4',
  kind: 'raspberry_pi',
  status: 'online',
  labels: ['home', 'light'],
  is_hub: false,
  location: 'Home',
  public_ip: null,
  behind_nat: true,
  mesh_ip: '10.80.0.3',
  facts: { hardware: 'Raspberry Pi 4', arch: 'arm64', os: 'Debian 12', vm: null },
  usage: { cpu_pct: 31, mem_used_bytes: 3.3e9, mem_total_bytes: 8e9 },
  maintenance: null,
}

export const machines = [droplet, macMini, pi]

const links = {
  piHub: { up: true, from: 'pi-4', to: 'do-lon1-01', path: 'direct' as const, to_hub: true, last_handshake_at: secondsAgo(12), latency_ms: 14 },
  macHub: { up: true, from: 'mac-mini', to: 'do-lon1-01', path: 'direct' as const, to_hub: true, last_handshake_at: secondsAgo(3), latency_ms: 13 },
  macPi: { up: true, from: 'mac-mini', to: 'pi-4', path: 'direct' as const, to_hub: false, last_handshake_at: secondsAgo(41), latency_ms: 1 },
}

export const poolOverview = {
  pool,
  cpu: { cores: 14, in_use: 2.7 },
  memory: { used: 11.8e9, total: 28e9 },
  disk: { used: 203e9, total: 656e9 },
  mesh: { up: 3, total: 3, last_handshake_at: secondsAgo(3) },
  machines,
  links: [links.piHub, links.macHub, links.macPi],
  offline: [],
  next_ips: ['10.80.0.4', '10.80.0.5', '10.80.0.6'],
}

/** The same pool with pi-4 offline for 4 min 12 s. */
export const poolWithPiOffline = {
  ...poolOverview,
  machines: [droplet, macMini, { ...pi, status: 'offline' as const }],
  links: [
    { ...links.piHub, up: false, last_handshake_at: secondsAgo(252) },
    links.macHub,
    { ...links.macPi, up: false },
  ],
  offline: [
    {
      uuid: pi.uuid,
      name: 'pi-4',
      kind: 'raspberry_pi' as const,
      last_handshake_at: secondsAgo(252),
      last_endpoint: '81.2.3.4:41641',
      unreachable_from: ['mac-mini'],
      cause: 'lost_power_or_network' as const,
      alert: { targets: ['sam@example.com', 'Discord #homelab'], sent_at: at('16:54:00') },
    },
  ],
}

/** ISO timestamp for a time of day on NOW's date, e.g. at('16:42:07'). */
export function at(time: string): string {
  return `${NOW.slice(0, 10)}T${time}Z`
}

const joinFacts = {
  source_ip: '81.2.3.4',
  agent_version: '0.4.1',
  public_key: 'hR4t…Qw=',
  mesh_ip: '10.80.0.3',
  mesh_cidr: '10.80.0.0/24',
  peers: ['do-lon1-01', 'mac-mini'],
  hub_name: 'do-lon1-01',
  hub_latency_ms: 14,
}

/** pi-4 halfway through joining: IP being assigned. */
export const joining = {
  uuid: '0193a6f0-0000-7000-8000-0000000000d1',
  machine_uuid: pi.uuid,
  machine_name: 'pi-4',
  kind: 'raspberry_pi' as const,
  steps: [
    { step: 'connected' as const, status: 'done' as const, started_at: at('16:42:05'), finished_at: at('16:42:07') },
    { step: 'keys' as const, status: 'done' as const, started_at: at('16:42:07'), finished_at: at('16:42:08') },
    { step: 'ipam' as const, status: 'running' as const, started_at: at('16:42:08'), finished_at: null },
    { step: 'peers' as const, status: 'pending' as const, started_at: null, finished_at: null },
    { step: 'handshake' as const, status: 'pending' as const, started_at: null, finished_at: null },
  ],
  facts: joinFacts,
  log: [
    { time: '16:42:07', text: 'agent: registered machine m_01HX…pi4' },
    { time: '16:42:08', text: 'wg: created interface intf0' },
    { time: '16:42:08', text: 'ipam: reserving 10.80.0.3/32', tone: 'current' as const },
    { time: '16:42:08', text: 'waiting for peer list…' },
  ],
}

/** pi-4 fully joined in 9 seconds. */
export const joined = {
  ...joining,
  steps: [
    { step: 'connected' as const, status: 'done' as const, started_at: at('16:42:07'), finished_at: at('16:42:07') },
    { step: 'keys' as const, status: 'done' as const, started_at: at('16:42:07'), finished_at: at('16:42:08') },
    { step: 'ipam' as const, status: 'done' as const, started_at: at('16:42:08'), finished_at: at('16:42:08') },
    { step: 'peers' as const, status: 'done' as const, started_at: at('16:42:08'), finished_at: at('16:42:10') },
    { step: 'handshake' as const, status: 'done' as const, started_at: at('16:42:10'), finished_at: at('16:42:16') },
  ],
  log: [],
}

/** pi-4 stopped at the first handshake: outbound UDP blocked. */
export const joinFailed = {
  ...joining,
  steps: [
    ...joined.steps.slice(0, 4),
    { step: 'handshake' as const, status: 'failed' as const, started_at: at('16:42:10'), finished_at: at('16:43:11') },
  ],
  error: { code: 'handshake_timeout' as const, step: 'handshake', after_secs: 25 },
  log: [
    { time: '16:42:10', text: 'wg: peer do-lon1-01 added' },
    { time: '16:42:11', text: 'wg: sending handshake initiation' },
    { time: '16:42:16', text: 'wg: handshake did not complete, retrying' },
    { time: '16:43:11', text: 'join: timed out waiting for handshake', tone: 'error' as const },
  ],
}

/** Sparkline samples on a 0–100 scale, as the server sends them. */
function series(ys: number[]): number[] {
  return ys.map((y) => ((32 - y) / 32) * 100)
}

/** 24 hours of 15-minute points: a daily CPU hump, steady memory, a backup's burst of traffic, and a gap. */
function dayHistory() {
  const to = Math.floor(Date.parse(NOW) / 1000 / 900) * 900 + 900
  const from = to - 86_400
  const points = Array.from({ length: 96 }, (_, i) => {
    const at = from + i * 900
    const cpu = 18 + 14 * Math.sin((i / 96) * Math.PI * 2) + (i % 7) * 1.3
    const burst = i >= 8 && i <= 11
    return {
      at,
      cpu: Math.round(cpu * 10) / 10,
      mem_pct: 40 + (i % 5),
      rx_bps: burst ? 2.4e6 : 18_000 + (i % 9) * 3_000,
      tx_bps: burst ? 9.5e6 : 6_000 + (i % 4) * 1_500,
    }
  }).filter((_, i) => i < 60 || i > 63)
  return { range: '24h' as const, step_s: 900, from, to, points }
}

export const piDetail = {
  pool,
  machine: {
    maintenance: null,
    uuid: pi.uuid,
    name: 'pi-4',
    hostname: 'pi-4.sam-home.intf',
    kind: 'raspberry_pi' as const,
    status: 'online' as const,
    hardware: 'Raspberry Pi 4',
    memory_total_bytes: 8e9,
    location: 'Home',
    mesh_ip: '10.80.0.3',
    uptime_seconds: 6 * 86400 + 3600,
    seen_from: '81.2.3.4',
    behind_nat: true,
    public_key: 'hR4tk11mGUZhvExKvniZpCPhXdYdPwq8sLm3nB2vQw=',
    arch: 'arm64',
    os: 'Debian 12',
    kernel: '6.6.51',
    agent_version: '0.4.1',
    labels: ['home', 'light'],
    note: 'Hallway shelf. Runs the camera alert service.',
    is_hub: false,
    can_be_hub: false,
  },
  resources: {
    cpu: { pct: 31, cores: 4, load_1m: 1.24, series: series([24, 22, 25, 18, 20, 12, 16, 19, 14, 17, 11, 15, 13]) },
    memory: { used_bytes: 3.3e9, total_bytes: 8e9, swap_used_bytes: 0, series: series([18, 18, 17, 17, 18, 16, 16, 15, 16, 16, 15, 15, 15]) },
    disk: { used_bytes: 22e9, total_bytes: 64e9, smart_ok: true },
    temperature: { celsius: 52, throttled: false, series: series([16, 15, 16, 14, 13, 12, 13, 14, 12, 13, 12, 13, 12]) },
  },
  peers: [
    {
      name: 'do-lon1-01',
      mesh_ip: '10.80.0.1',
      is_hub: true,
      path: 'direct' as const,
      relation: 'connects_out' as const,
      endpoint: '203.0.113.24:51820',
      keepalive_secs: 25,
      tx_bytes: 4.2e6,
      rx_bytes: 1.1e6,
      last_handshake_at: secondsAgo(12),
    },
    {
      name: 'mac-mini',
      mesh_ip: '10.80.0.2',
      is_hub: false,
      path: 'direct' as const,
      relation: 'same_network' as const,
      endpoint: '192.168.1.10:51820',
      keepalive_secs: null,
      tx_bytes: 812e3,
      rx_bytes: 2.4e6,
      last_handshake_at: secondsAgo(41),
    },
  ],
  log: {
    first_line: 41,
    lines: [
      { time: '16:40:55', text: 'health: cpu 31% mem 41% disk 34% temp 52°C' },
      { time: '16:41:20', text: 'wg: handshake with mac-mini (direct 192.168.1.10)' },
      { time: '16:41:55', text: 'health: ok' },
      { time: '16:42:10', text: 'apt: 3 security updates available (openssl, libc6, tzdata)' },
      { time: '16:42:29', text: 'wg: handshake with do-lon1-01 · endpoint seen as 81.2.3.4:41641', tone: 'current' as const },
    ],
  },
  updates: { security: 3, window: 'Sun 03:00' },
  ping: null,
  ping_sources: [
    { value: 'do-lon1-01', label: 'do-lon1-01 (hub)' },
    { value: 'mac-mini', label: 'mac-mini' },
    { value: 'control-plane', label: 'control plane' },
  ],
  open: null,
  history: dayHistory(),
  logs: {
    sources: [
      { uuid: '0193a6f0-0000-7000-8000-000000000f11', kind: 'journald_unit' as const, target: 'nginx.service', dropped: 0, error: null },
      { uuid: '0193a6f0-0000-7000-8000-000000000f12', kind: 'file' as const, target: '/var/log/app/worker.log', dropped: 1240, error: "can't read /var/log/app/worker.log: permission denied" },
    ],
    lines: [
      { id: 9, at: at('16:52:41'), level: 'error' as const, source: 'nginx.service', message: '2026/11/28 16:52:41 [error] 812#812: *4031 upstream timed out (110: Connection timed out) while reading response header from upstream, client: 10.80.0.2, server: pi-4.sam-home.intf' },
      { id: 8, at: at('16:52:40'), level: 'info' as const, source: 'nginx.service', message: '10.80.0.2 - - "GET /api/status HTTP/1.1" 200 412' },
      { id: 7, at: at('16:52:31'), level: 'warning' as const, source: 'nginx.service', message: '768 worker_connections are not enough, reusing connections' },
      { id: 6, at: at('16:52:12'), level: 'info' as const, source: 'nginx.service', message: '10.80.0.3 - - "GET /metrics HTTP/1.1" 200 8812' },
      { id: 5, at: at('16:51:58'), level: 'notice' as const, source: 'nginx.service', message: 'signal process started' },
    ],
    filters: { log_q: null, log_level: null, log_since: '1h' as const, log_source: null },
    retention_days: 7,
  },
}

// 24-bit colour escapes for the sample terminal session.
const green = '\x1b[38;2;31;107;91m'
const grey = '\x1b[38;2;107;111;107m'
const reset = '\x1b[0m'
const prompt = `${green}sam@pi-4${reset}${grey}:~$${reset} `

export const terminalScrollback = [
  `${grey}intf terminal · pi-4 (10.80.0.3) · Debian 12 · session recorded to Activity${reset}`,
  `${prompt}uptime`,
  ' 16:58:41 up 6 days,  3:12,  1 user,  load average: 1.24, 1.08, 0.97',
  `${prompt}ping -c 2 do-lon1-01.sam-home.intf`,
  'PING do-lon1-01.sam-home.intf (10.80.0.1) 56(84) bytes of data.',
  '64 bytes from 10.80.0.1: icmp_seq=1 ttl=64 time=14.2 ms',
  '64 bytes from 10.80.0.1: icmp_seq=2 ttl=64 time=13.8 ms',
  `${prompt}sudo wg show intf0 latest-handshakes`,
  `hz…pub=   1764262709   ${grey}# do-lon1-01, 12s ago${reset}`,
  `mc…pub=   1764262680   ${grey}# mac-mini, 41s ago${reset}`,
  `${prompt}df -h /`,
  'Filesystem      Size  Used Avail Use% Mounted on',
  '/dev/mmcblk0p2   64G   22G   40G  34% /',
  prompt,
].join('\r\n')

/** The mesh map and link stats for the network page. */
export const network = {
  pool,
  sites: [{ key: 'home', name: 'Home', public_ip: '81.2.3.4', nat: true }],
  nodes: [droplet, macMini, pi].map((m) => ({
    uuid: m.uuid,
    name: m.name,
    kind: m.kind,
    mesh_ip: m.mesh_ip,
    public_ip: m.public_ip,
    is_hub: m.is_hub,
    up: true,
    site: m.behind_nat ? 'home' : null,
    dropped: 0,
    maintenance: null,
  })),
  links: [
    { a: pi.uuid, b: droplet.uuid, a_name: 'pi-4', b_name: 'do-lon1-01', up: true, path: 'direct' as const, busy: true, allowed: true, endpoints: ['81.2.3.4:41641'], latency_ms: 14, tx_bytes: 4.2e6, rx_bytes: 1.1e6, last_handshake_at: secondsAgo(12) },
    { a: macMini.uuid, b: droplet.uuid, a_name: 'mac-mini', b_name: 'do-lon1-01', up: true, path: 'direct' as const, busy: false, allowed: true, endpoints: ['81.2.3.4:51932'], latency_ms: 13, tx_bytes: 2.8e6, rx_bytes: 0.9e6, last_handshake_at: secondsAgo(3) },
    { a: macMini.uuid, b: pi.uuid, a_name: 'mac-mini', b_name: 'pi-4', up: true, path: 'direct' as const, busy: false, allowed: true, endpoints: ['192.168.1.10', '192.168.1.23'], latency_ms: 1, tx_bytes: 0.8e6, rx_bytes: 2.4e6, last_handshake_at: secondsAgo(41) },
  ],
  handshake_every_s: 120,
  keepalive_s: 25,
}

/** Network under default-deny: the mac's link carries nothing a rule allows, and the pi drops packets. */
export const networkDenied = {
  ...network,
  nodes: network.nodes.map((n) => (n.uuid === pi.uuid ? { ...n, dropped: 1284 } : n)),
  links: network.links.map((l) => (l.a === macMini.uuid ? { ...l, allowed: false, busy: false } : l)),
}

const ruleSelectors = {
  any: { value: 'any', label: 'Any machine' },
  mac: { value: `machine:${macMini.uuid}`, label: 'mac-mini' },
  db: { value: 'label:db', label: 'label db' },
}

/** The Rules page under default-deny, with the checker's answer showing. */
export const rules = {
  pool,
  mode: 'default_deny' as const,
  can_manage: true,
  rules: [
    { uuid: '01938f2a-0000-7000-8000-000000000101', name: 'ssh from mac', from: ruleSelectors.mac, to: ruleSelectors.any, protocol: 'tcp' as const, ports: '22', enabled: true },
    { uuid: '01938f2a-0000-7000-8000-000000000102', name: 'postgres', from: ruleSelectors.any, to: ruleSelectors.db, protocol: 'tcp' as const, ports: '5432', enabled: true },
    { uuid: '01938f2a-0000-7000-8000-000000000103', name: 'ping everything', from: ruleSelectors.any, to: ruleSelectors.any, protocol: 'icmp' as const, ports: '', enabled: false },
  ],
  machines: [droplet, macMini, pi].map((m) => ({ uuid: m.uuid, name: m.name, labels: m.labels })),
  labels: ['db'],
  firewalls: [
    { uuid: droplet.uuid, name: droplet.name, tone: 'applied' as const, error: null, dropped: 312 },
    { uuid: macMini.uuid, name: macMini.name, tone: 'failed' as const, error: 'pf is disabled, so access rules can’t be enforced: enable it with `sudo pfctl -E`', dropped: 0 },
    { uuid: pi.uuid, name: pi.name, tone: 'pending' as const, error: null, dropped: 1284 },
  ],
  cut_off: [],
  check: { allowed: false, text: 'mac-mini can’t reach pi-4 over TCP 80: no rule allows it', rules: [] },
}

/** The Rules page of an allow-all pool with nothing yet, as a member sees it. */
export const rulesEmpty = {
  ...rules,
  mode: 'allow_all' as const,
  can_manage: false,
  rules: [],
  firewalls: rules.firewalls.map((f) => ({ ...f, tone: 'allow_all' as const, error: null, dropped: 0 })),
  cut_off: [['do-lon1-01', 'mac-mini'], ['do-lon1-01', 'pi-4'], ['mac-mini', 'pi-4']],
  check: null,
}

/** ISO timestamp for a time of day `days` before NOW's date. */
export function dayAt(days: number, time: string): string {
  return new Date(Date.parse(at(time)) - days * 86_400_000).toISOString()
}

const piRef = { uuid: pi.uuid, name: pi.name }
const macRef = { uuid: macMini.uuid, name: macMini.name }

export const activity = {
  pool,
  filter: 'all' as const,
  has_older: true,
  events: [
    { uuid: '0193a6f0-0000-7000-8000-0000000000e8', at: at('17:10:00'), actor: 'Sam', kind: 'terminal_opened' as const, machine: piRef, data: { unix_user: 'sam', duration_s: 720 } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e7', at: at('16:58:00'), actor: null, kind: 'machine_online' as const, machine: piRef, data: { offline_s: 420, via: 'do-lon1-01', reason: null, alerted: ['discord' as const] } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e6', at: at('16:54:00'), actor: null, kind: 'machine_offline' as const, machine: piRef, data: { silent_s: 180, last_endpoint: '81.2.3.4:41641', alerted: ['email' as const, 'discord' as const] } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e5', at: at('16:42:00'), actor: 'Sam', kind: 'machine_joined' as const, machine: piRef, data: { token_name: 'pi-4 one-off', mesh_ip: '10.80.0.3', peers_updated: 2 } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e4', at: at('16:39:00'), actor: 'Sam', kind: 'join_token_created' as const, machine: null, data: { token_name: 'pi-4 one-off', single_use: true, ttl_s: 900 } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e3', at: dayAt(1, '21:10:00'), actor: 'Sam', kind: 'keys_rotated' as const, machine: null, data: { machines: 2, recovered_ms: 2100 } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e2', at: dayAt(1, '09:16:00'), actor: null, kind: 'machine_online' as const, machine: macRef, data: { offline_s: 240, via: null, reason: 'macOS update restart', alerted: [] } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000e1', at: dayAt(1, '08:02:00'), actor: 'Sam', kind: 'signed_in_new_device' as const, machine: null, data: { device: 'Safari on iPhone', place: 'Newport, UK', method: 'passkey' as const } },
  ],
}

export const poolSettings = {
  pool: {
    uuid: pool.uuid,
    name: pool.name,
    description: 'Home lab and side projects',
    mesh_cidr: pool.mesh_cidr,
    listen_port: 51820,
    keepalive_s: 25,
    hub_uuid: droplet.uuid,
    keys_rotated_at: dayAt(2, '21:10:00'),
    log_retention_days: 7,
  },
  machines: machines.map((m) => ({ uuid: m.uuid, name: m.name, public_ip: m.public_ip, behind_nat: m.behind_nat, online: true })),
  open: null,
}

export const joinTokens = {
  pool,
  created: { name: 'home lab bulk', secret: 'join_r8VnQ2kLx7Tf3mWp9cZa1HbY' },
  tokens: [
    { uuid: '0193a6f0-0000-7000-8000-0000000000f3', name: 'home lab bulk', prefix: 'join_r8Vn', max_uses: 10, uses: 0, labels: ['home'], state: 'active' as const, created_at: secondsAgo(5), expires_at: secondsAgo(-7 * 86_400 + 5), used_by: null },
    { uuid: '0193a6f0-0000-7000-8000-0000000000f2', name: 'pi-4 one-off', prefix: 'join_7Kq2', max_uses: 1, uses: 1, labels: [], state: 'used' as const, created_at: at('16:39:00'), expires_at: at('16:54:00'), used_by: { uuid: pi.uuid, name: 'pi-4', at: at('16:42:00') } },
    { uuid: '0193a6f0-0000-7000-8000-0000000000f1', name: 'old laptop', prefix: 'join_Wd4m', max_uses: 1, uses: 0, labels: [], state: 'expired' as const, created_at: dayAt(9, '10:00:00'), expires_at: dayAt(8, '10:00:00'), used_by: null },
  ],
}

const discordChannel = { uuid: '0193a6f0-0000-7000-8000-0000000000d2', kind: 'discord' as const, name: '#homelab · webhook', last_sent_at: at('16:54:00'), last_failed_at: null, last_error: null }
const emailChannel = { uuid: '0193a6f0-0000-7000-8000-0000000000d1', kind: 'email' as const, name: 'sam@example.com', last_sent_at: null, last_failed_at: null, last_error: null }

/** The Alerts settings page, as the canvas board shows it (plus the kinds the board leaves out). */
export const alerts = {
  pool,
  can_manage: true,
  rules: [
    { kind: 'machine_offline' as const, title: 'Machine goes offline', help: 'No heartbeat for', enabled: true, threshold_pct: null, for_secs: 180, channels: [emailChannel.uuid, discordChannel.uuid] },
    { kind: 'machine_online' as const, title: 'Machine back online', help: 'Only after an offline alert', enabled: true, threshold_pct: null, for_secs: null, channels: [discordChannel.uuid] },
    { kind: 'hub_unreachable' as const, title: 'Hub unreachable', help: 'Home machines lose their way in. Sent at once.', enabled: true, threshold_pct: null, for_secs: null, channels: [emailChannel.uuid, discordChannel.uuid] },
    { kind: 'firewall_failed' as const, title: 'Firewall failed', help: 'A machine couldn’t apply its access rules and took its mesh down.', enabled: true, threshold_pct: null, for_secs: null, channels: [] },
    { kind: 'disk_high' as const, title: 'Disk filling up', help: 'Over the threshold for', enabled: true, threshold_pct: 90, for_secs: 600, channels: [emailChannel.uuid] },
    { kind: 'machine_joined' as const, title: 'New machine joined', help: 'Useful if others hold join tokens', enabled: false, threshold_pct: null, for_secs: null, channels: [] },
  ],
  channels: [emailChannel, discordChannel],
  failures: [],
  created: null,
  status: null,
}

/** Alerts with a failing channel, a delivery that gave up, a test result and a new webhook's secret. */
export const alertsTrouble = {
  ...alerts,
  channels: [emailChannel, { ...discordChannel, last_failed_at: at('16:58:00'), last_error: 'HTTP 404 Not Found: Unknown Webhook' }],
  failures: [{ title: 'pi-4 went offline', channel: '#homelab · webhook', error: 'HTTP 404 Not Found: Unknown Webhook', attempts: 6, at: at('16:58:00') }],
  created: { name: 'hooks.example.com', secret: 'whsec_Zx8Qm2Lk9Tf4Wp7Ra1Hb3Yc5Nd6Ve0Gs' },
  status: 'The test to #homelab · webhook failed: HTTP 404 Not Found: Unknown Webhook',
}

/** The bell's notifications, as the canvas board shows them. */
export const notifications = [
  { uuid: '0193a6f0-0000-7000-8000-000000000e01', title: 'pi-4 went offline', body: 'No handshake for 3 min', link: `/pools/${pool.uuid}/machines/${pi.uuid}`, tone: 'warn' as const, read: false, at: secondsAgo(240) },
  { uuid: '0193a6f0-0000-7000-8000-000000000e02', title: 'pi-4 joined sam-home', body: 'Mesh IP 10.80.0.3', link: `/pools/${pool.uuid}/machines/${pi.uuid}`, tone: 'ink' as const, read: false, at: secondsAgo(960) },
  { uuid: '0193a6f0-0000-7000-8000-000000000e03', title: 'Mesh keys rotated', body: '2 machines · 2.1 s', link: null, tone: 'ink' as const, read: true, at: secondsAgo(86_400) },
]

export const account = {
  pool: { uuid: pool.uuid, name: pool.name },
  created_token: null,
  status: null,
  profile: { name: 'Sam', email: 'sam@example.com' },
  password_changed_at: secondsAgo(22 * 86_400),
  two_factor: { enabled: true, backup_codes_left: 8 },
  passkeys: [
    { uuid: '0193a6f0-0000-7000-8000-000000000101', name: 'MacBook Touch ID' },
    { uuid: '0193a6f0-0000-7000-8000-000000000102', name: 'iPhone' },
  ],
  sessions: [
    { uuid: '0193a6f0-0000-7000-8000-000000000111', device: 'Firefox on macOS', place: 'Newport, UK', last_active_at: NOW, current: true },
    { uuid: '0193a6f0-0000-7000-8000-000000000112', device: 'Safari on iPhone', place: 'Newport, UK', last_active_at: secondsAgo(9 * 3600 + 60), current: false },
  ],
  api_tokens: [
    { uuid: '0193a6f0-0000-7000-8000-000000000121', name: 'cli-macbook', scopes: ['machines:read', 'machines:write'], last_used_at: secondsAgo(2 * 3600 + 60), expires_at: '2027-02-14T00:00:00Z' },
  ],
}
