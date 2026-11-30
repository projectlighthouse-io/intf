/** Join tokens as the settings page lists them. The secret is only ever sent once, on create. */
import type { Uuid } from './shared'

export type TokenState = 'active' | 'used' | 'expired' | 'revoked'

export interface JoinTokenRow {
  uuid: Uuid
  name: string
  /** First characters of the token, enough to recognise it. */
  prefix: string
  max_uses: number
  uses: number
  labels: string[]
  state: TokenState
  created_at: string
  expires_at: string
  /** For single-use tokens that were used. */
  used_by: { uuid: Uuid; name: string; at: string } | null
}

/** Flashed once after create. */
export interface CreatedToken {
  name: string
  secret: string
}
