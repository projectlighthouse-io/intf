/** Small, pure formatters shared by pages. */
import { now } from './clock'

/** "3s ago", "12m ago", "4h ago", "2d ago"; "never" for null. */
export function ago(iso: string | null): string {
  if (iso === null) return 'never'
  const s = Math.max(0, Math.round((now() - Date.parse(iso)) / 1000))
  if (s < 60) return `${s}s ago`
  if (s < 3600) return `${Math.floor(s / 60)}m ago`
  if (s < 86400) return `${Math.floor(s / 3600)}h ago`
  return `${Math.floor(s / 86400)}d ago`
}

/** Whole percentage of `part` in `total`, 0 when total is 0. */
export function percent(part: number, total: number): number {
  return total > 0 ? Math.round((part / total) * 100) : 0
}

/** `percent`, or null when either side isn't known. */
export function percentOf(part: number | null, total: number | null): number | null {
  return part === null || total === null ? null : percent(part, total)
}

/** A CPU-style percentage people can read at any size: 0.07%, 8.3%, 31%. "—" when unknown. */
export function pct(v: number | null): string {
  if (v === null) return '—'
  const shown = v < 1 ? v.toFixed(2) : v < 10 ? v.toFixed(1) : String(Math.round(v))
  return `${shown}%`
}

/** A number with its unit, or "—" when the machine doesn't report it. */
export function orDash(v: number | string | null, unit = ''): string {
  return v === null ? '—' : `${v}${unit}`
}

/** Bytes as GB with at most one decimal and no trailing ".0": 4, 2.1, 656. */
export function gb(bytes: number | null): string {
  if (bytes === null) return '—'
  const v = bytes / 1e9
  return v >= 100 ? String(Math.round(v)) : String(Math.round(v * 10) / 10)
}

/** Join non-empty parts with a middle dot, as the UI writes metadata lines. */
export function dotJoin(parts: Array<string | null | undefined | false>): string {
  return parts.filter(Boolean).join(' · ')
}

/** Wall-clock time of day, 24h, e.g. "16:42:07". */
export function clockTime(iso: string): string {
  return new Date(iso).toLocaleTimeString('en-GB', { hour12: false })
}

/** Time since `iso` as "4m 12s" (short) or "4 min 12 s" (long); "never" for null. */
export function since(iso: string | null, style: 'short' | 'long' = 'short'): string {
  if (iso === null) return 'never'
  const s = Math.max(0, Math.round((now() - Date.parse(iso)) / 1000))
  const m = Math.floor(s / 60)
  const r = s % 60
  if (style === 'long') return m ? `${m} min ${r} s` : `${r} s`
  return m ? `${m}m ${r}s` : `${r}s`
}

/** Whole minutes since `iso`, as "4 min". */
export function minutesSince(iso: string): string {
  return `${Math.floor(Math.max(0, now() - Date.parse(iso)) / 60000)} min`
}

/** Byte count with a unit: "812 KB", "4.2 MB", "1.3 GB". */
export function bytes(n: number): string {
  const units = ['B', 'KB', 'MB', 'GB', 'TB']
  let v = n
  let i = 0
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000
    i++
  }
  const shown = v >= 100 || i === 0 ? Math.round(v) : Math.round(v * 10) / 10
  return `${shown} ${units[i]}`
}

/** Uptime as "6 days", "3 hours", "12 minutes". */
export function uptime(seconds: number): string {
  const d = Math.floor(seconds / 86400)
  if (d >= 1) return `${d} day${d === 1 ? '' : 's'}`
  const h = Math.floor(seconds / 3600)
  if (h >= 1) return `${h} hour${h === 1 ? '' : 's'}`
  const m = Math.max(1, Math.floor(seconds / 60))
  return `${m} minute${m === 1 ? '' : 's'}`
}

/** Time since `iso` in words: "just now", "9 hours ago", "3 weeks ago". */
export function wordsAgo(iso: string): string {
  const s = Math.max(0, (now() - Date.parse(iso)) / 1000)
  const steps: Array<[number, string]> = [
    [31_536_000, 'year'],
    [2_592_000, 'month'],
    [604_800, 'week'],
    [86_400, 'day'],
    [3_600, 'hour'],
    [60, 'minute'],
  ]
  for (const [size, unit] of steps) {
    const n = Math.floor(s / size)
    if (n >= 1) return `${n} ${unit}${n === 1 ? '' : 's'} ago`
  }
  return 'just now'
}

/** Month and year, e.g. "Feb 2027". */
export function monthYear(iso: string): string {
  return new Date(iso).toLocaleDateString('en-GB', { month: 'short', year: 'numeric', timeZone: 'UTC' })
}
