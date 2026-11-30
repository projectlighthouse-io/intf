/** Join attempts, as the server sends them. Mirrors `join_attempts.steps` and `last_error`. */
import type { MachineKind } from './models'

export type JoinStep = 'connected' | 'keys' | 'ipam' | 'peers' | 'handshake'
export type StepStatus = 'pending' | 'running' | 'done' | 'failed'

export interface StepState {
  step: JoinStep
  status: StepStatus
  started_at: string | null
  finished_at: string | null
}

/** Facts the step lines mention; each is null until that step has run. */
export interface JoinFacts {
  source_ip: string | null
  agent_version: string | null
  public_key: string | null
  mesh_ip: string | null
  mesh_cidr: string
  peers: string[]
  hub_name: string
  hub_latency_ms: number | null
}

export interface LogLine {
  time: string
  text: string
  tone?: 'current' | 'error'
}

export interface JoinAttempt {
  uuid: string
  /** Set once the machine row exists (after the keys step). */
  machine_uuid: string | null
  machine_name: string
  kind: MachineKind
  steps: StepState[]
  facts: JoinFacts
  log: LogLine[]
}
