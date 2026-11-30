import { beforeEach, describe, expect, it } from 'vitest'
import { pinClock } from '../clock'
import { ago, bytes, gb, monthYear, pct, percent, since, wordsAgo } from '../format'

const NOW = '2026-11-28T16:52:00Z'
const before = (s: number) => new Date(Date.parse(NOW) - s * 1000).toISOString()

beforeEach(() => pinClock(NOW))

describe('format', () => {
  it('ago picks the largest whole unit', () => {
    expect(ago(before(12))).toBe('12s ago')
    expect(ago(before(125))).toBe('2m ago')
    expect(ago(before(3 * 3600))).toBe('3h ago')
    expect(ago(before(2 * 86400))).toBe('2d ago')
  })

  it('ago never goes negative', () => {
    expect(ago(before(-30))).toBe('0s ago')
  })

  it('wordsAgo reads like a sentence', () => {
    expect(wordsAgo(before(5))).toBe('just now')
    expect(wordsAgo(before(60))).toBe('1 minute ago')
    expect(wordsAgo(before(9 * 3600 + 60))).toBe('9 hours ago')
    expect(wordsAgo(before(22 * 86400))).toBe('3 weeks ago')
  })

  it('since has short and long forms', () => {
    expect(since(before(252))).toBe('4m 12s')
    expect(since(before(252), 'long')).toBe('4 min 12 s')
    expect(since(before(9), 'long')).toBe('9 s')
  })

  it('sizes and percentages', () => {
    expect(bytes(4.2e6)).toBe('4.2 MB')
    expect(bytes(812)).toBe('812 B')
    expect(gb(656e9)).toBe('656')
    expect(gb(2.08e9)).toBe('2.1')
    expect(percent(1, 0)).toBe(0)
    expect(percent(2.7, 14)).toBe(19)
  })

  it('monthYear', () => {
    expect(monthYear('2027-02-14T00:00:00Z')).toBe('Feb 2027')
  })
})

describe('pct', () => {
  it('keeps an idle machine readable and a busy one short', () => {
    expect(pct(0.0712)).toBe('0.07%')
    expect(pct(8.34)).toBe('8.3%')
    expect(pct(31.4)).toBe('31%')
    expect(pct(null)).toBe('—')
  })
})
