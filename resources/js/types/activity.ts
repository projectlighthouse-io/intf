/** Activity feed events. Each kind carries its own data, so the UI never parses strings. */
import type { Uuid } from './shared'

export type ActivityFilter = 'all' | 'machines' | 'mesh' | 'security'

export interface MachineRef {
  uuid: Uuid
  name: string
}

/** Where an alert went; phase 2. Empty when alerts are off. */
export type AlertChannel = 'email' | 'Discord'

interface Base {
  uuid: Uuid
  at: string
  /** Display name of who did it, when a person did. */
  actor: string | null
}

export type ActivityEvent = Base &
  (
    | { kind: 'terminal_opened'; machine: MachineRef; data: { unix_user: string; duration_s: number | null } }
    | { kind: 'machine_online'; machine: MachineRef; data: { offline_s: number; via: string | null; reason: string | null; alerted: AlertChannel[] } }
    | { kind: 'machine_offline'; machine: MachineRef; data: { silent_s: number; last_endpoint: string | null; alerted: AlertChannel[] } }
    | { kind: 'machine_joined'; machine: MachineRef; data: { token_name: string; mesh_ip: string; peers_updated: number } }
    | { kind: 'join_token_created'; machine: null; data: { token_name: string; single_use: boolean; ttl_s: number } }
    | { kind: 'keys_rotated'; machine: null; data: { machines: number; recovered_ms: number } }
    | { kind: 'signed_in_new_device'; machine: null; data: { device: string; place: string; method: 'password' | 'passkey' | 'github' | 'google' } }
    /** Everything else (renames, hub changes, removals, …): the server words it. */
    | { kind: 'other'; machine: MachineRef | null; data: { text: string; tone: 'ok' | 'warn' | 'ink' | 'idle' } }
  )
