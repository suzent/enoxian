/**
 * The moment one Circle gives way to another: paper covers the transcript and
 * dissolves cell by cell, from the Circle list outwards. It is a small canvas
 * scaled up over the messages, so the messages themselves are never repainted.
 */
import { bayer8, cssVar } from './halftone'

const CELL = 4, MS = 260
/** Already under way in the first frame, so there is no blank one. */
const HEAD = 0.18
/** How far the far edge trails the near one, as a share of the whole. */
const TRAIL = 0.7

/** The share of cells still covered at column `x` of 0..1, `t` of 0..1 into the change. */
export const cover = (x: number, t: number) => 1 - (t * (1 + TRAIL) - x * TRAIL)

export function circleDissolve(over: HTMLElement): () => void {
  const host = over.parentElement, width = over.clientWidth, height = over.clientHeight
  const canvas = document.createElement('canvas')
  canvas.width = Math.ceil(width / CELL)
  canvas.height = Math.ceil(height / CELL)
  const ctx = host && width && height ? canvas.getContext('2d') : null
  if (!ctx || !host) return () => {}
  canvas.className = 'circle-dissolve'
  canvas.setAttribute('aria-hidden', 'true')
  Object.assign(canvas.style, { top: `${over.offsetTop}px`, left: `${over.offsetLeft}px`, width: `${canvas.width * CELL}px`, height: `${canvas.height * CELL}px` })
  const w = canvas.width, h = canvas.height
  ctx.fillStyle = cssVar('--surface-panel')
  ctx.fillRect(0, 0, w, h)
  // Written as pixels in one go: thousands of small clears cost more than the frame has.
  const paper = ctx.getImageData(0, 0, w, h), alpha = paper.data
  host.append(canvas)

  let raf = 0, started = 0
  const step = (now: number) => {
    // Counted from the first painted frame: a slow one before it costs none of the motion.
    started ||= now
    const t = Math.min(1, HEAD + (now - started) / MS)
    if (t === 1) { canvas.remove(); return }
    for (let i = 0; i < w; i++) {
      const left = cover(i / w, t)
      for (let j = 0; j < 8 && j < h; j++) if (bayer8(i, j) > left) for (let y = j; y < h; y += 8) alpha[(y * w + i) * 4 + 3] = 0
    }
    ctx.putImageData(paper, 0, 0)
    raf = requestAnimationFrame(step)
  }
  raf = requestAnimationFrame(step)
  return () => { cancelAnimationFrame(raf); canvas.remove() }
}
