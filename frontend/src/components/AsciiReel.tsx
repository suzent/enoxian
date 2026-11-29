import type { CSSProperties } from 'react'

export const ASCII_BRAILLE_SPINNER = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'] as const
export const ASCII_LOCK_CHEVRON = ['·', ':', '+', '›'] as const
export const ASCII_LOCK_HASH = ['·', ':', '+', '#'] as const
export const ASCII_CARET_OPEN = ['▸', '·', ':', '▾'] as const
export const ASCII_CARET_CLOSE = ['▾', ':', '·', '▸'] as const
export const ASCII_STEP_DONE = ['·', ':', '+', '•'] as const
export const ASCII_STEP_FAIL = ['·', ':', '+', '×'] as const

interface Props {
  frames: readonly string[]
  mode?: 'once' | 'loop'
  durationMs?: number
  className?: string
}

/**
 * Compositor-only ASCII glyph reel.
 *
 * Renders a 1em-tall viewport over a vertical column of glyphs and steps
 * `transform: translate3d(0, ..., 0)` with literal `steps(N, end)` in CSS:
 * - Zero JS timers or `requestAnimationFrame` loops
 * - Zero CSS `content:` mutations (0ms Layout / 0ms Paint)
 * - `aria-hidden="true"` so screen readers and accessible names stay clean
 */
export default function AsciiReel({ frames, mode = 'once', durationMs, className }: Props) {
  const count = Math.max(1, frames.length)
  const widthCh = Math.max(1, ...frames.map(f => Array.from(f).length))
  const style = {
    '--reel-end-once': `${-((count - 1) / count) * 100}%`,
    '--reel-duration': `${durationMs ?? (mode === 'loop' ? count * 80 : 180)}ms`,
    minWidth: `${widthCh}ch`,
  } as CSSProperties

  return (
    <span
      className={`ascii-reel ascii-reel--${mode}${className ? ` ${className}` : ''}`}
      data-frames={count}
      style={style}
      aria-hidden="true"
    >
      <span className="ascii-reel__track">
        {frames.map((glyph, i) => (
          <span key={i} className="ascii-reel__cell">{glyph}</span>
        ))}
      </span>
    </span>
  )
}
