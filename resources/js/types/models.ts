/**
 * Shapes the server sends for pools, machines and the mesh. Mirrors the Rust model;
 * replace with ts-rs generated types once the backend exists.
 */
import type { Uuid } from './shared'

export type MachineKind = 'linux' | 'mac' | 'raspberry_pi'
export type MachineStatus = 'joining' | 'online' | 'offline' | 'join_failed' | 'removed'
export type LinkPath = 'via_hub' | 'direct' | 'relayed'

export interface PoolSummary {
  uuid: Uuid
  name: string
  slug: string
  mesh_cidr: string
  /** Name of the hub machine; null until the first machine joins. */
  hub_name: string | null
  machine_count: number
}

/** Hardware and OS facts reported by the agent, shown as one metadata line. */
export interface MachineFacts {
  /** e.g. "DigitalOcean droplet", "Mac mini M2", "Raspberry Pi 4". */
  hardware: string
  arch: string
  os: string
  /** Linux VM name on a Mac, e.g. "intf-vm". */
  vm: string | null
}

export interface Usage {
  cpu_pct: number
  mem_used_bytes: number
  mem_total_bytes: number
}

export interface MachineRow {
  uuid: Uuid
  name: string
  kind: MachineKind
  status: MachineStatus
  labels: string[]
  is_hub: boolean
  location: string | null
  public_ip: string | null
  behind_nat: boolean
  mesh_ip: string
  facts: MachineFacts
  usage: Usage
}

export interface MeshLinkRow {
  /** False when no handshake within the offline threshold. */
  up: boolean
  from: string
  to: string
  path: LinkPath
  /** True when one end is the hub, so the path is obvious and not shown. */
  to_hub: boolean
  last_handshake_at: string
  latency_ms: number
}

export interface Capacity {
  used: number
  total: number
}

/** Why we think a machine is offline, worked out on the server from what peers can see. */
export type OfflineCause = 'lost_power_or_network' | 'hub_unreachable' | 'unknown'

export interface OfflineMachine {
  uuid: string
  name: string
  kind: MachineKind
  last_handshake_at: string
  last_endpoint: string | null
  /** Machines on the same network that can't reach it either. */
  unreachable_from: string[]
  cause: OfflineCause
  /** Set when an alert went out (alerts ship after phase 1). */
  alert: { targets: string[]; sent_at: string } | null
}

export type PeerRelation = 'connects_out' | 'same_network' | 'via_hub' | 'relayed'

export interface PeerRow {
  name: string
  mesh_ip: string
  is_hub: boolean
  path: LinkPath
  relation: PeerRelation
  endpoint: string | null
  keepalive_secs: number | null
  tx_bytes: number
  rx_bytes: number
  last_handshake_at: string | null
}

export interface MachineDetail {
  uuid: string
  name: string
  hostname: string
  kind: MachineKind
  status: MachineStatus
  hardware: string
  memory_total_bytes: number
  location: string | null
  mesh_ip: string
  uptime_seconds: number | null
  seen_from: string | null
  behind_nat: boolean
  public_key: string
  arch: string
  os: string
  kernel: string
  agent_version: string
  labels: string[]
  note: string | null
  is_hub: boolean
  /** Hub needs a public IP; false explains why the option is disabled. */
  can_be_hub: boolean
}

export interface Resources {
  cpu: { pct: number; cores: number; load_1m: number; series: number[] }
  memory: { used_bytes: number; total_bytes: number; swap_used_bytes: number; series: number[] }
  disk: { used_bytes: number; total_bytes: number; smart_ok: boolean | null }
  temperature: { celsius: number; throttled: boolean; series: number[] } | null
}
