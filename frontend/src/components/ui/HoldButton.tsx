import { useEffect, useRef, useState } from 'react'
import { bayer4, clamp01, cssVar } from '../../lib/halftone'

const HOLD_MS = 900, RELEASE_MS = 260, CELL = 4, EDGE = 70

/** The fill comes in from the left behind a melting edge of dots. */
function drawFill(canvas: HTMLCanvasElement, progress: number) {
  const ctx = canvas.getContext('2d'), w = canvas.clientWidth, h = canvas.clientHeight
  if (!ctx || !w) return
  if (canvas.width !== w * 2 || canvas.height !== h * 2) { canvas.width = w * 2; canvas.height = h * 2 }
  ctx.setTransform(2, 0, 0, 2, 0, 0)
  ctx.clearRect(0, 0, w, h)
  ctx.fillStyle = cssVar('--danger-deep')
  const front = progress * (w + EDGE) - EDGE
  ctx.fillRect(0, 0, Math.max(0, front), h)
  for (let i = Math.max(0, Math.ceil(front / CELL)); i * CELL < Math.min(w, front + EDGE + CELL); i++) for (let j = 0; j * CELL < h; j++) {
    const v = 1 - (i * CELL - front) / EDGE + (bayer4(i, j) - 0.5) * 0.25
    if (v <= 0.08) continue
    ctx.beginPath()
    ctx.arc(i * CELL + 2, j * CELL + 2, Math.min(2.4, 0.5 + 2 * v), 0, 7)
    ctx.fill()
  }
}

/**
 * Press and hold to confirm something that cannot be undone. Only for the last
 * step, inside a dialog. A tap does nothing; the keyboard and assistive tech
 * activate it as a normal button.
 */
export default function HoldButton({ label, onConfirm, disabled, className = '' }: { label: string; onConfirm: () => void; disabled?: boolean; className?: string }) {
  const canvas = useRef<HTMLCanvasElement>(null), raf = useRef(0), state = useRef({ down: false, progress: 0, last: 0 })
  const confirm = useRef(onConfirm)
  confirm.current = onConfirm
  const [holding, setHolding] = useState(false)

  const step = (now: number) => {
    const s = state.current, dt = Math.min(250, now - s.last)
    raf.current = 0
    s.last = now
    s.progress = clamp01(s.progress + (s.down ? dt / HOLD_MS : -dt / RELEASE_MS))
    if (canvas.current) drawFill(canvas.current, s.progress)
    const done = s.progress >= 1
    if (done || (!s.down && !s.progress)) {
      s.down = false
      s.progress = 0
      setHolding(false)
      if (done) confirm.current()
      return
    }
    raf.current = requestAnimationFrame(step)
  }
  const release = () => { state.current.down = false }

  useEffect(() => {
    window.addEventListener('blur', release)
    return () => { window.removeEventListener('blur', release); cancelAnimationFrame(raf.current) }
  }, [])

  return (
    <button
      type="button"
      disabled={disabled}
      className={`hold${holding ? ' is-holding' : ''} ${className}`}
      onPointerDown={event => {
        if (event.button) return
        try { event.currentTarget.setPointerCapture(event.pointerId) } catch { /* the pointer is already gone */ }
        state.current.down = true
        setHolding(true)
        if (!raf.current) { state.current.last = performance.now(); raf.current = requestAnimationFrame(step) }
      }}
      onPointerUp={release}
      onPointerCancel={release}
      onContextMenu={event => event.preventDefault()}
      // A click with no pointer behind it comes from the keyboard or a screen reader.
      onClick={event => { if (event.detail === 0) onConfirm() }}
    >
      <canvas ref={canvas} aria-hidden="true" />
      <span>{label}</span>
    </button>
  )
}
