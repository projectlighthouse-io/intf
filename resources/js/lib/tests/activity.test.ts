import { describe, expect, it } from 'vitest'
import { describe as line } from '../activity'
import type { ActivityEvent } from '../../types/activity'

const pi = { uuid: 'm-1', name: 'pi-4' }
const base = '/pools/p-1'
const text = (parts: Array<string | { mono: string }>) => parts.map((p) => (typeof p === 'string' ? p : p.mono)).join('')

describe('activity lines', () => {
  const offline: ActivityEvent = {
    uuid: 'e-1',
    at: '2026-11-28T16:54:00Z',
    actor: null,
    kind: 'machine_offline',
    machine: pi,
    data: { silent_s: 180, last_endpoint: '81.2.3.4:41641', alerted: ['email', 'Discord'] },
  }

  it('links machines inside their pool', () => {
    const l = line(offline, base, true)
    expect(l.link).toEqual({ text: 'pi-4', href: '/pools/p-1/machines/m-1' })
    expect(l.dot).toBe('warn')
  })

  it('mentions alerts only when alerts are on', () => {
    expect(text(line(offline, base, true).detail)).toBe(
      'No handshake for 3 min · last seen from 81.2.3.4:41641 · alert sent to email and Discord',
    )
    expect(text(line(offline, base, false).detail)).toBe('No handshake for 3 min · last seen from 81.2.3.4:41641')
  })

  it('handles a terminal that is still open', () => {
    const l = line(
      { uuid: 'e-2', at: '2026-11-28T17:10:00Z', actor: 'Sam', kind: 'terminal_opened', machine: pi, data: { unix_user: 'sam', duration_s: null } },
      base,
      true,
    )
    expect(l.before + l.link?.text + l.after).toBe('Sam opened a terminal on pi-4')
    expect(l.link?.href).toBe('/pools/p-1/machines/m-1/terminal')
    expect(text(l.detail)).toBe('As sam · open now · over the mesh')
  })
})
