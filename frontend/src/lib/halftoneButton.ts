/**
 * The halftone inside the one main action of a dialog: fine dots at its rim that
 * gather under the pointer and stay clear of the words. Pressing floods the
 * button from the point of contact, and it stays filled, with a band of light
 * passing through, while the action runs. `frame` draws a quieter dotted frame
 * that never floods, for a control that shows work in progress.
 */
import { bayer4, clamp01, cssVar, onPaletteChange, prefersCalm } from './halftone'

const CELL = 2, FLOOD_MS = 380, EBB_MS = 300, EDGE = 80
const ease = (from: number, to: number, k: number) => Math.abs(to - from) < 0.004 ? to : from + (to - from) * k

export interface HalftoneButton {
  /** The action is running: stay filled. */
  setBusy(busy: boolean): void
  dispose(): void
}

export function halftoneButton(button: HTMLButtonElement, canvas: HTMLCanvasElement, { frame = false } = {}): HalftoneButton {
  let raf = 0, last = 0, size = '', busy = false
  let over = false, down = false, near = 0, flood = 0
  let x = 0, y = 0, toX = 0, toY = 0, fromX: number | null = null, fromY = 0
  let ink = '', lit = '#fff'
  /** The words' centre and half extent, in canvas pixels. */
  let word = [0, 0, 0, 0]

  const wake = () => { if (!raf) { last = performance.now(); raf = requestAnimationFrame(step) } }
  const point = (event: PointerEvent) => {
    const box = button.getBoundingClientRect()
    return [event.clientX - box.left, event.clientY - box.top]
  }

  const measure = (w: number, h: number, scale: number) => {
    canvas.width = w
    canvas.height = h
    ink = cssVar('--acc', button)
    lit = cssVar('--on-acc', button) || '#fff'
    if (frame) { word = [w / 2, h / 2, w / 2 - 20 * scale, 5 * scale]; return }
    const range = document.createRange(), box = button.getBoundingClientRect()
    range.setStartAfter(canvas)
    range.setEndAfter(button.lastChild ?? canvas)
    const text = range.getBoundingClientRect()
    word = [(text.left + text.width / 2 - box.left) * scale, (text.top + text.height / 2 - box.top) * scale, text.width / 2 * scale, Math.min(text.height / 2, 8) * scale]
  }

  const step = (now: number) => {
    raf = 0
    const ctx = canvas.getContext('2d'), width = button.clientWidth, height = button.clientHeight
    if (!ctx || !width || !button.isConnected) return
    const dt = Math.min(50, now - last), calm = prefersCalm(), goal = over || button.matches(':focus-visible') ? 1 : 0
    const filling = !frame && (down || busy)
    last = now
    near = ease(near, goal, calm ? 1 : 1 - Math.exp(-dt / 110))
    x = ease(x, toX, calm ? 1 : 1 - Math.exp(-dt / 70))
    y = ease(y, toY, calm ? 1 : 1 - Math.exp(-dt / 70))
    flood = calm ? Number(filling) : clamp01(flood + (filling ? dt / FLOOD_MS : -dt / EBB_MS))

    const scale = Math.min(3, window.devicePixelRatio || 1), cell = Math.max(3, Math.round(CELL * scale))
    const w = Math.round(width * scale), h = Math.round(height * scale)
    const key = [w, h, button.textContent].join()
    if (size !== key) { size = key; measure(w, h, scale) }
    const cols = Math.floor(w / cell), rows = Math.floor(h / cell)
    const left = (w - cols * cell) / 2 + cell / 2, top = (h - rows * cell) / 2 + cell / 2
    const [wordX, wordY, wordW, wordH] = word
    const edge = EDGE * scale, startX = (fromX ?? width / 2) * scale, startY = (fromX === null ? height / 2 : fromY) * scale
    const front = (1 - (1 - flood) ** 2) * (Math.hypot(w, h) * 1.1 + edge) - edge
    // The words turn over when the flood reaches them, not before.
    button.classList.toggle('is-flooded', flood > 0 && front > Math.hypot(wordX - startX, wordY - startY) - 12 * scale)

    ctx.clearRect(0, 0, w, h)
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) {
      const cx = left + i * cell, cy = top + j * cell
      // Solid inside the flood, a melting edge of growing dots outside it.
      const reach = flood ? clamp01(1 - (Math.hypot(cx - startX, cy - startY) - front) / edge) : 0
      if (reach >= 1) {
        ctx.globalAlpha = 1
        ctx.fillStyle = ink
        ctx.fillRect(cx - cell / 2, cy - cell / 2, cell + 0.5, cell + 0.5)
        continue
      }
      const clear = clamp01(Math.max((Math.abs(cx - wordX) - wordW) / (34 * scale), (Math.abs(cy - wordY) - wordH) / (14 * scale)))
      const deep = Math.min(i, j, cols - 1 - i, rows - 1 - j) * cell / scale
      const rim = frame ? 0.62 * Math.exp(-deep / 2.6) : Math.exp(-deep / 4.5) * (0.1 + 0.3 * near) + (j / rows) ** 3 * 0.12
      const hand = Math.exp(-((Math.hypot(cx - x * scale, cy - y * scale) / scale / (frame ? 24 : 52)) ** 2)) * near * (frame ? 0.3 : 0.5)
      const drift = calm ? 0 : 0.05 * near * Math.sin(i * 0.55 + now * 0.0022) * Math.sin(j * 0.8 - now * 0.0017)
      const tone = Math.max(frame ? rim + (hand + drift) * clear : (rim + hand + drift) * clear, reach ** 1.4)
      const v = Math.min(1, tone * 1.02 + (bayer4(i, j) - 0.5) * 0.16)
      if (v < 0.09) continue
      ctx.globalAlpha = 0.34 + 0.66 * v
      ctx.fillStyle = ink
      ctx.beginPath()
      ctx.arc(cx, cy, cell * (0.15 + 0.27 * v + 0.34 * reach ** 4), 0, 7)
      ctx.fill()
    }
    if (busy && flood === 1) {
      ctx.globalAlpha = 0.5
      ctx.fillStyle = lit
      for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) {
        const cx = left + i * cell, along = ((cx / scale - now * 0.09) % 190 + 190) % 190
        if (clamp01(1 - Math.abs(along - 60) / 46) * 0.63 <= bayer4(i, j)) continue
        ctx.beginPath()
        ctx.arc(cx, top + j * cell, cell * 0.3, 0, 7)
        ctx.fill()
      }
    }
    ctx.globalAlpha = 1
    // With reduced motion each change is one frame.
    if (!calm && (near !== goal || goal || filling || flood)) raf = requestAnimationFrame(step)
  }

  const on: [string, (event: PointerEvent) => void][] = [
    ['pointerenter', event => { [toX, toY] = point(event); x = toX; y = toY; over = true }],
    ['pointermove', event => { [toX, toY] = point(event) }],
    ['pointerleave', () => { over = down = false }],
    ['pointerdown', event => { if (!button.disabled && !event.button) { [fromX, fromY] = point(event); down = true } }],
    ['pointerup', () => { down = false }],
    ['pointercancel', () => { over = down = false }],
    ['focus', () => {}],
    ['blur', () => {}],
  ]
  const bound = on.map(([type, act]) => [type, (event: Event) => { act(event as PointerEvent); wake() }] as const)
  bound.forEach(([type, listener]) => button.addEventListener(type, listener))
  const repaint = () => { size = ''; wake() }
  const unwatch = onPaletteChange(repaint)
  const resize = typeof ResizeObserver === 'function' ? new ResizeObserver(repaint) : null
  resize?.observe(button)
  wake()

  return {
    setBusy(next) { busy = next; repaint() },
    dispose() {
      cancelAnimationFrame(raf)
      bound.forEach(([type, listener]) => button.removeEventListener(type, listener))
      unwatch()
      resize?.disconnect()
      button.classList.remove('is-flooded')
    },
  }
}
