/** Words for the join flow, shared by the live progress, the summary and the failure page. */
import type { JoinFacts, JoinStep, StepState } from '../types/join'
import type { MachineKind } from '../types/models'

/** "Pi", "Mac", "server": how sentences refer to the machine. */
export function kindNoun(kind: MachineKind): string {
  return kind === 'raspberry_pi' ? 'Pi' : kind === 'mac' ? 'Mac' : 'server'
}

export function stepTitle(step: JoinStep, kind: MachineKind): string {
  switch (step) {
    case 'connected':
      return 'Connected to control plane'
    case 'keys':
      return `Keys generated on the ${kindNoun(kind)}`
    case 'ipam':
      return 'Assigning mesh IP'
    case 'peers':
      return 'Updating peers'
    case 'handshake':
      return 'First handshake and health check'
  }
}

/** Seconds a finished step took, e.g. "2s". */
export function took(s: StepState): string | null {
  if (!s.started_at || !s.finished_at) return null
  return `${Math.max(1, Math.round((Date.parse(s.finished_at) - Date.parse(s.started_at)) / 1000))}s`
}

/** The mono detail line under a step while joining. */
export function stepDetail(s: StepState, f: JoinFacts): string {
  const time = took(s)
  switch (s.step) {
    case 'connected':
      return [f.source_ip && `from ${f.source_ip}`, f.agent_version && `agent ${f.agent_version}`, time].filter(Boolean).join(' · ')
    case 'keys':
      return [f.public_key && `public key ${f.public_key}`, time].filter(Boolean).join(' · ')
    case 'ipam':
      return f.mesh_ip ? `${f.mesh_ip} from ${f.mesh_cidr}` : `from ${f.mesh_cidr}`
    case 'peers':
      return f.peers.join(', ')
    case 'handshake':
      return `via ${f.hub_name}`
  }
}

/** Step titles once a join has finished, as the summary lists them. */
export function doneTitle(step: JoinStep, kind: MachineKind): string {
  switch (step) {
    case 'connected':
      return 'Connected to control plane'
    case 'keys':
      return `Keys generated on the ${kindNoun(kind)}`
    case 'ipam':
      return 'Mesh IP assigned'
    case 'peers':
      return 'Peers updated'
    case 'handshake':
      return 'First handshake'
  }
}

/** Seconds from the first step starting to the last one finishing. */
export function totalSeconds(steps: StepState[]): number {
  const start = Math.min(...steps.map((s) => (s.started_at ? Date.parse(s.started_at) : Infinity)))
  const end = Math.max(...steps.map((s) => (s.finished_at ? Date.parse(s.finished_at) : -Infinity)))
  return Number.isFinite(start) && Number.isFinite(end) ? Math.round((end - start) / 1000) : 0
}
