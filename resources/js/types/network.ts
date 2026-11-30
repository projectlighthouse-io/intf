/** Shapes for the pool network page: the mesh map and its links. */
import type { LinkPath, MachineKind } from './models'
import type { Uuid } from './shared'

/** A network several machines share, such as a home router. */
export interface MeshSite {
  key: string
  name: string
  public_ip: string
  nat: boolean
}

export interface MeshNode {
  uuid: Uuid
  name: string
  kind: MachineKind
  mesh_ip: string
  public_ip: string | null
  is_hub: boolean
  up: boolean
  /** MeshSite key, or null for a machine on its own public address. */
  site: string | null
}

export interface NetworkLink {
  a: Uuid
  b: Uuid
  a_name: string
  b_name: string
  up: boolean
  path: LinkPath
  /** Traffic in the last minute. */
  busy: boolean
  /** Where packets go: one "ip:port", or both LAN addresses for a direct local link. */
  endpoints: string[]
  latency_ms: number
  tx_bytes: number
  rx_bytes: number
  last_handshake_at: string
}
