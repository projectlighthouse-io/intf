/** Turns activity events into the words and dot shown in the feed. */
import type { ActivityEvent, AlertChannel } from '../types/activity'

export type DotTone = 'ok' | 'warn' | 'ink' | 'idle'

/** One piece of the detail line; mono pieces are addresses and IPs. */
export type Part = string | { mono: string }

export interface ActivityLine {
  dot: DotTone
  /** Title as text, with an optional link in the middle. */
  before: string
  link: { text: string; href: string } | null
  after: string
  detail: Part[]
}

function minutes(s: number): string {
  return `${Math.max(1, Math.round(s / 60))} min`
}

function alertedTo(channels: AlertChannel[], alerts: boolean): string | null {
  return alerts && channels.length ? `alert sent to ${channels.join(' and ')}` : null
}

/** Joins parts with " · ", dropping empty ones. */
function dots(...parts: Array<Part | null>): Part[] {
  return parts.filter((p): p is Part => p !== null).flatMap((p, i) => (i ? [' · ', p] : [p]))
}

/** `base` is the pool path, e.g. /pools/{uuid}. */
export function describe(e: ActivityEvent, base: string, alerts: boolean): ActivityLine {
  const machineLink = (m: { uuid: string; name: string } | null) => (m ? { text: m.name, href: `${base}/machines/${m.uuid}` } : null)
  switch (e.kind) {
    case 'terminal_opened':
      return {
        dot: 'idle',
        before: `${e.actor} opened a `,
        link: e.machine ? { text: 'terminal', href: `${base}/machines/${e.machine.uuid}/terminal` } : { text: 'terminal', href: base },
        after: e.machine ? ` on ${e.machine.name}` : '',
        detail: dots(`As ${e.data.unix_user}`, e.data.duration_s === null ? 'open now' : minutes(e.data.duration_s), 'over the mesh'),
      }
    case 'machine_online':
      return {
        dot: 'ok',
        before: '',
        link: machineLink(e.machine),
        after: ' is back online',
        detail: dots(
          e.data.offline_s === null ? null : `Offline for ${minutes(e.data.offline_s)}`,
          e.data.via ? `handshake via ${e.data.via}` : null,
          e.data.reason,
          alertedTo(e.data.alerted, alerts),
        ),
      }
    case 'machine_offline':
      return {
        dot: 'warn',
        before: '',
        link: machineLink(e.machine),
        after: ' went offline',
        detail: [
          ...dots(`No handshake for ${minutes(e.data.silent_s)}`, e.data.last_endpoint ? 'last seen from ' : null),
          ...(e.data.last_endpoint ? [{ mono: e.data.last_endpoint }] : []),
          ...(alertedTo(e.data.alerted, alerts) ? [` · ${alertedTo(e.data.alerted, alerts)}`] : []),
        ],
      }
    case 'machine_joined':
      return {
        dot: 'ink',
        before: '',
        link: machineLink(e.machine),
        after: ' joined the pool',
        detail: [
          `By ${e.actor} with token “${e.data.token_name}” · mesh IP `,
          { mono: e.data.mesh_ip },
          ` · peers updated on ${e.data.peers_updated} machines`,
        ],
      }
    case 'join_token_created':
      return {
        dot: 'idle',
        before: `${e.actor} created join token “${e.data.token_name}”`,
        link: null,
        after: '',
        detail: dots(e.data.single_use ? 'Single use' : 'Reusable', `expires in ${minutes(e.data.ttl_s)}`),
      }
    case 'keys_rotated':
      return {
        dot: 'ink',
        before: 'Mesh keys rotated',
        link: null,
        after: '',
        detail: dots(`By ${e.actor}`, `${e.data.machines} machines`, `links back in ${(e.data.recovered_ms / 1000).toFixed(1)} s`),
      }
    case 'signed_in_new_device':
      return {
        dot: 'idle',
        before: `${e.actor} signed in from a new device`,
        link: null,
        after: '',
        detail: dots(e.data.device, e.data.place, e.data.method === 'github' ? 'GitHub' : e.data.method === 'google' ? 'Google' : e.data.method),
      }
    case 'other':
      return {
        dot: e.data.tone,
        before: `${e.actor ?? 'intf'} ${e.data.text}`,
        link: null,
        after: '',
        detail: e.machine ? ['On ', { mono: e.machine.name }] : [],
      }
  }
}
