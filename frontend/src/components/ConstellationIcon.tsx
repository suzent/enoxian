import { useEffect, useRef, useState } from 'react'
import { bayer4, clamp01, prefersCalm, speck } from '../lib/halftone'

/** Each star of the icon: left, top, size, strength. The first is the one in the middle. */
const STARS = [
  [8, 8, 2, 1], [8, 5, 2, .45], [8, 11, 2, .45], [5, 8, 2, .45], [11, 8, 2, .45],
  [2, 12, 2, .8], [14, 4, 2, .8], [4, 3, 1, .45], [13, 13, 1, .45], [5, 11, 1, .3], [12, 6, 1, .3],
] as const
const WAVE_MS = 760, CELL = 4, BAND = 26

/** A front of dots leaving (cx, cy) and thinning as it crosses the row, with a few stars left behind it. */
function drawWave(ctx: CanvasRenderingContext2D, width: number, height: number, cx: number, cy: number, t: number) {
  const front = (1 - (1 - t) ** 2) * (width - cx + BAND)
  for (let y = 0, gy = 0; y < height; y += CELL, gy++) {
    for (let x = 0, gx = 0; x < width; x += CELL, gx++) {
      const behind = front - Math.hypot(x - cx, y - cy)
      if (behind < 0) continue
      const wave = clamp01(1 - behind / BAND) * (1 - .55 * t)
      const star = speck(gx, gy) > .95 ? clamp01(1 - behind / 110) * (1 - t) : 0
      if (wave > bayer4(gx, gy)) ctx.globalAlpha = .5 * (1 - t * .5)
      else if (star > .05) ctx.globalAlpha = .7 * star
      else continue
      ctx.fillRect(x, y, 2, 2)
    }
  }
}

/**
 * My constellation's icon in the sidebar. When its row is picked, the icon's stars
 * fly out of the middle one and a wave of dots crosses the row behind its text.
 */
export default function ConstellationIcon({ active }: { active: boolean }) {
  const [running, setRunning] = useState(false)
  const was = useRef(active)
  const canvasRef = useRef<HTMLCanvasElement>(null)
  if (!active && running) setRunning(false)
  useEffect(() => {
    const picked = active && !was.current
    was.current = active
    if (picked && !prefersCalm()) setRunning(true)
  }, [active])

  useEffect(() => {
    const canvas = canvasRef.current, ctx = running ? canvas?.getContext('2d') : null
    if (!running) return
    if (!canvas || !ctx) { setRunning(false); return }
    const width = canvas.clientWidth, height = canvas.clientHeight, dpr = window.devicePixelRatio || 1
    const mark = canvas.previousElementSibling as HTMLElement
    const cx = mark.offsetLeft + mark.offsetWidth / 2, cy = mark.offsetTop + mark.offsetHeight / 2
    canvas.width = Math.round(width * dpr)
    canvas.height = Math.round(height * dpr)
    ctx.scale(dpr, dpr)
    ctx.fillStyle = getComputedStyle(canvas).color
    // Counted from the first frame shown, since opening the page can hold that one up.
    let start = 0
    let raf = requestAnimationFrame(function frame(now) {
      start ||= now
      const t = (now - start) / WAVE_MS
      if (t >= 1) { setRunning(false); return }
      ctx.clearRect(0, 0, width, height)
      drawWave(ctx, width, height, cx, cy, t)
      raf = requestAnimationFrame(frame)
    })
    return () => cancelAnimationFrame(raf)
  }, [running])

  return (
    <>
      <span className={`circle-row__mark${running ? ' is-opening' : ''}`} aria-hidden="true">
        <svg className="circle-row__constellation-icon" viewBox="0 0 18 18" width="18" height="18" fill="none" shapeRendering="crispEdges">
          {STARS.map(([x, y, size, strength], i) => (
            <rect
              key={i} x={x} y={y} width={size} height={size} fill="currentColor" opacity={strength}
              style={{ '--from-x': `${9 - x - size / 2}px`, '--from-y': `${9 - y - size / 2}px`, animationDelay: `${i * 22}ms` } as React.CSSProperties}
            />
          ))}
        </svg>
      </span>
      {running && <canvas ref={canvasRef} className="circle-row__wave" aria-hidden="true" />}
    </>
  )
}
