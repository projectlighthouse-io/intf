/** Shapes for the account page. */
import type { Uuid } from './shared'

export interface AccountSession {
  uuid: Uuid
  /** "Firefox on macOS". */
  device: string
  place: string
  last_active_at: string
  current: boolean
}

export interface ApiToken {
  uuid: Uuid
  name: string
  scopes: string[]
  last_used_at: string | null
  expires_at: string | null
}

export interface Passkey {
  uuid: Uuid
  name: string
}

export interface TwoFactorState {
  enabled: boolean
  backup_codes_left: number
}
