/**
 * Props every page receives from the server (Inertia shared data).
 * Later these come from Rust via ts-rs; until then they're written by hand.
 */

/** Public id of a row (uuid v7). Internal ids never reach the browser. */
export type Uuid = string

export interface SharedUser {
  uuid: Uuid
  name: string
  email: string
  /** Shown in the avatar, e.g. "SA". */
  initials: string
}

export interface SharedTeam {
  uuid: Uuid
  name: string
}

/** A pool in the switcher. */
export interface SharedPoolLink {
  uuid: Uuid
  name: string
  mesh_cidr: string
  machine_count: number
  offline_count: number
}

/** A machine the command palette can find. Sent only when the palette asks (optional prop). */
export interface PaletteMachine {
  uuid: Uuid
  pool_uuid: Uuid
  name: string
  mesh_ip: string
  online: boolean
  /** Name of the pool's hub, used for "Ping x from hub". Null on the hub itself. */
  hub_name: string | null
}

/** Features that exist in the UI but ship after phase 1. Off hides their buttons and rows. */
export interface Features {
  alerts: boolean
  updates: boolean
  apps: boolean
}

export interface SharedProps {
  /** Inertia requires page props to be indexable; page-specific props sit alongside these. */
  [key: string]: unknown
  /** Short git commit hash of the running build, shown in the footer. */
  commit: string
  /** Host the panel is served on, e.g. "panel.sam.dev". */
  panel_host: string
  user: SharedUser | null
  team: SharedTeam | null
  unread_notifications: number
  features: Features
  /** Pools in the current team, for the switcher. */
  pools: SharedPoolLink[]
  palette?: PaletteMachine[]
}
