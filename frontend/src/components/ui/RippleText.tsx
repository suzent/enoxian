import { useEffect, useRef, useState } from 'react'
import { prefersCalm } from '../../lib/halftone'

const GLYPHS = ['·', ':', '+']
/** One letter's turn, and how far the next one trails it; long names speed up to finish on time. */
const TURN_MS = 130, STEP_MS = 24, LONGEST_MS = 320

interface Props {
  text: string
  /** The row this names is the one picked. */
  active: boolean
  /** Also run when it appears already picked, as a channel does in an opening list. */
  arriving?: boolean
}

/**
 * Text that passes through dots when it is picked: a mark runs along it, and each
 * letter prints as `·`, `:` or `+` before it sets. Letters keep their own width,
 * so nothing around them moves. At rest it is plain text.
 */
export default function RippleText({ text, active, arriving }: Props) {
  const [running, setRunning] = useState(false)
  const was = useRef(active && !arriving)
  if (!active && running) setRunning(false)
  useEffect(() => {
    const picked = active && !was.current
    was.current = active
    if (picked && !prefersCalm()) setRunning(true)
  }, [active])
  const letters = Array.from(text), step = Math.min(STEP_MS, LONGEST_MS / letters.length)
  const total = TURN_MS + step * letters.length
  useEffect(() => {
    if (!running) return
    const timer = window.setTimeout(() => setRunning(false), total + 40)
    return () => window.clearTimeout(timer)
  }, [running, total])
  if (!running) return <>{text}</>
  return (
    <>
      <span className="sr-only">{text}</span>
      <span aria-hidden="true">
        {letters.map((letter, i) => (
          <span key={i} className="ripple-letter" data-glyph={letter.trim() ? GLYPHS[i % 3] : ''} style={{ animationDelay: `${i * step}ms`, '--turn': `${i * step}ms` } as React.CSSProperties}>{letter}</span>
        ))}
      </span>
    </>
  )
}
