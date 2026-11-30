/**
 * The current time, in one place so the preview can pin it and sample data always
 * renders the same ("12s ago" stays "12s ago").
 */
let fixed: number | null = null

export function now(): number {
  return fixed ?? Date.now()
}

/** Pin the clock to an ISO timestamp. Used by the preview and tests only. */
export function pinClock(iso: string): void {
  fixed = Date.parse(iso)
}
