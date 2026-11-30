/** Display helpers for machines, shared by lists and detail pages. */
import type { IconName } from '../components/icons'
import type { MachineKind, MachineRow, MachineStatus } from '../types/models'

export function kindIcon(kind: MachineKind): IconName {
  switch (kind) {
    case 'linux':
      return 'droplet'
    case 'mac':
      return 'mac'
    case 'raspberry_pi':
      return 'pi'
  }
}

export function statusTone(status: MachineStatus): 'ok' | 'warn' | 'danger' | 'idle' {
  switch (status) {
    case 'online':
      return 'ok'
    case 'offline':
      return 'warn'
    case 'join_failed':
      return 'danger'
    case 'joining':
    case 'removed':
      return 'idle'
  }
}

export function statusLabel(status: MachineStatus): string {
  switch (status) {
    case 'online':
      return 'Healthy'
    case 'offline':
      return 'Offline'
    case 'join_failed':
      return 'Join failed'
    case 'joining':
      return 'Joining'
    case 'removed':
      return 'Removed'
  }
}

/** Metadata line parts before the trailing address, e.g. "Mac mini M2 · Home · arm64 · macOS 15". */
export function factsLine(m: Pick<MachineRow, 'facts' | 'location'>): string[] {
  return [m.facts.hardware, m.location ?? '', m.facts.arch, m.facts.os].filter(Boolean)
}
