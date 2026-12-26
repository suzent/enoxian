/**
 * The dot field behind dialogs. It opens from the middle of the screen when the
 * first dialog appears, gathers at the edges, moves to whichever dialog is on
 * top, and closes back once the last one has gone.
 */
import { bayer8, clamp01, cssVar, onPaletteChange, prefersCalm } from './halftone'

const OPEN_MS = 560, CLOSE_MS = 380
const backdrops: HTMLElement[] = []
let field: HTMLCanvasElement | null = null
let open = 0, raf = 0, last = 0

function draw() {
  const ctx = field?.getContext('2d')
  if (!field || !ctx || !field.clientWidth) return
  const scale = Math.min(2, window.devicePixelRatio || 1)
  const w = Math.round(field.clientWidth * scale), h = Math.round(field.clientHeight * scale)
  if (field.width !== w || field.height !== h) { field.width = w; field.height = h }
  const cell = Math.round(4 * scale), dot = Math.max(1, Math.round(2.5 * scale)), edge = 240 * scale
  ctx.clearRect(0, 0, w, h)
  ctx.globalAlpha = Math.min(1, open * 2.2)
  ctx.fillStyle = cssVar('--bg-alabaster')
  ctx.fillRect(0, 0, w, h)
  ctx.globalAlpha = 1
  ctx.fillStyle = cssVar('--dot-scrim')
  const reach = (1 - (1 - open) ** 3) * (Math.hypot(w, h) / 2 + edge)
  ctx.beginPath()
  for (let j = 0; j * cell < h; j++) for (let i = 0; i * cell < w; i++) {
    const dx = i * cell - w / 2, dy = j * cell - h / 2, r = Math.hypot(dx, dy)
    if (r > reach) continue
    const out = clamp01(Math.hypot(dx, dy * 1.15) / (w * 0.56))
    const density = (0.12 + 0.42 * out * out * (3 - 2 * out)) * clamp01((reach - r) / edge)
    if (density > bayer8(i, j)) ctx.rect(i * cell, j * cell, dot, dot)
  }
  ctx.fill()
}

function step(now: number) {
  raf = 0
  const goal = backdrops.length ? 1 : 0, dt = Math.min(60, now - last)
  last = now
  open = prefersCalm() ? goal : clamp01(open + (goal ? dt / OPEN_MS : -dt / CLOSE_MS))
  draw()
  if (open !== goal) raf = requestAnimationFrame(step)
  else if (!goal) field?.remove()
}

/** Put the field where it belongs, then animate towards open or closed. */
function settle() {
  if (!field) {
    field = document.createElement('canvas')
    field.className = 'dialog-field'
    field.setAttribute('aria-hidden', 'true')
    onPaletteChange(() => { if (open) draw() })
    window.addEventListener('resize', () => { if (open) draw() })
  }
  const top = backdrops[backdrops.length - 1]
  if (top) top.prepend(field)
  else if (open) document.body.append(field)
  if (!raf) { last = performance.now(); raf = requestAnimationFrame(step) }
}

/** Lay the field behind a dialog; call the result when the dialog goes. */
export function layDialogField(backdrop: HTMLElement): () => void {
  backdrops.push(backdrop)
  settle()
  return () => {
    backdrops.splice(backdrops.indexOf(backdrop), 1)
    settle()
  }
}
