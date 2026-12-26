import type { CSSProperties } from 'react'

/** A meter of dots, `value` from 0 to 1. */
export function DotBar({ value, live, thick }: { value: number; live?: boolean; thick?: boolean }) {
  return <span className={`dot-bar${thick ? ' dot-bar--thick' : ''}${live ? ' is-live' : ''}`} style={{ '--p': `${Math.round(value * 100)}%` } as CSSProperties}><i /></span>
}

/** Round status badge on an 8×8 dot grid: open, spinning, done. */
const IN = Array.from({ length: 64 }, (_, i) => [i % 8, i >> 3]).filter(([x, y]) => (x - 3.5) ** 2 + (y - 3.5) ** 2 < 17)
const CHECK = new Set(['2,4', '3,5', '4,4', '5,3', '5,2'])
export function DotStatus({ status, live }: { status: string; live: boolean }) {
  const s = live ? 'live' : status === 'done' ? 'done' : status === 'claimed' ? 'claimed' : 'open'
  return <svg className={`dot-status dot-status--${s}`} width="16" height="16" viewBox="0 0 8 8" aria-hidden="true">
    {IN.map(([x, y]) => {
      const edge = (x - 3.5) ** 2 + (y - 3.5) ** 2 > 9
      if (s !== 'done' && !edge) return null
      if (s === 'done' && CHECK.has(`${x},${y}`)) return null
      const a = (Math.atan2(y - 3.5, x - 3.5) / Math.PI / 2 + 1.25) % 1
      return <rect key={`${x}${y}`} x={x + .14} y={y + .14} width=".72" height=".72" style={s === 'live' ? { opacity: .15 + .85 * a } : undefined} />
    })}
  </svg>
}
