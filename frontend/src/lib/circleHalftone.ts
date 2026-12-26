/**
 * A Circle and its people as a halftone: the Circle's own mark at the centre
 * and one star per member in orbit. Tone is carried by the size and weight of
 * round dots, five steps deep, so shading stays smooth at a small size.
 */
import { circleDensity, circleFamily } from './circleIdentity'
import { bayer8, cssVar, prefersCalm, speck } from './halftone'

const TAU = Math.PI * 2
const CELL = 3.5
const SIZE = [0, .34, .46, .58, .7, .8], WEIGHT = [0, .42, .56, .72, .88, 1]
const INK = 0, ACCENT = 1, NODE = 2, GREY = 3

export interface CircleHalftoneOptions {
  /** The Circle; without one the middle is an empty ring, a Circle still to be made. */
  id?: string | null
  /** One entry per member: whether they are online. */
  members: boolean[]
  running?: boolean
  /** Draw the people in red: the act shown cannot be undone. */
  danger?: boolean
}

export function circleHalftone(canvas: HTMLCanvasElement, o: CircleHalftoneOptions): () => void {
  const root = document.documentElement
  const family = o.id ? circleFamily(o.id) : 'halo'
  let raf = 0, last = -1e9, started = 0, kept = '', sprites: HTMLCanvasElement[] = [], g = 0
  const dye = (dark: boolean) => {
    const colors = ['--globe', '--acc', o.danger ? '--accent-danger' : '--ok', '--faint'].map(name => cssVar(name))
    sprites = colors.flatMap(color => SIZE.map((size, l) => {
      const c = document.createElement('canvas'); c.width = c.height = g
      const x = c.getContext('2d')
      if (x && l) { x.globalAlpha = Math.min(1, WEIGHT[l] * (dark ? .95 : 1)); x.fillStyle = color; x.beginPath(); x.arc(g / 2, g / 2, size * g / 2, 0, TAU); x.fill() }
      return c
    }))
  }
  const draw = (now: number) => {
    if (started && !canvas.isConnected) return
    raf = requestAnimationFrame(draw)
    const w = canvas.clientWidth, h = canvas.clientHeight
    if (now - last < 100 || document.hidden || !w || !h) return
    const calm = prefersCalm()
    last = now
    started ||= now
    const dark = root.dataset.theme === 'dark', s = Math.min(3, window.devicePixelRatio || 1), key = [w, h, s, dark, root.dataset.tone].join()
    if (calm && key === kept) return
    if (key !== kept) { kept = key; canvas.width = Math.round(w * s); canvas.height = Math.round(h * s); g = Math.max(3, Math.round(CELL * s)); dye(dark) }
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const cols = Math.ceil(canvas.width / g), rows = Math.floor(canvas.height / g), t = calm ? 0 : now / 1000
    const dots = new Uint8Array(cols * rows), grow = calm ? 1 : Math.min(1, (now - started) / 700)
    const put = (i: number, j: number, color: number, level: number) => { if (i >= 0 && j >= 0 && i < cols && j < rows) dots[j * cols + i] = level ? color * 6 + level : 0 }
    const cx = Math.round(cols / 2), cy = Math.round(rows * .52), R = rows * .43
    const level = (k: number, i: number, j: number) => Math.max(0, Math.min(5, Math.floor(k * 4.6 * grow + bayer8(i, j))))

    // A thin scatter around the mark that dies away outwards.
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) {
      const d = Math.hypot((i - cx) * .62, j - cy) / R
      if (speck(i, j) < .1 * Math.max(0, 1.75 - d)) put(i, j, GREY, 1)
    }
    // Members share one tilted orbit; past nine they split over a second, wider one.
    const n = o.members.length, inner = n > 9 ? Math.ceil(n * .42) : n, lean = -.2
    const orbits = (n > 9 ? [[1.4, inner], [2, n - inner]] : [[1.62, inner]]).map(([k, count]) => ({ rx: Math.min(R * k, cols * .46), ry: R * k * .34, count }))
    const at = (or: { rx: number; ry: number }, a: number) => {
      const x = Math.cos(a) * or.rx, y = Math.sin(a) * or.ry
      return { x: Math.round(cx + x * Math.cos(lean) - y * Math.sin(lean)), y: Math.round(cy + x * Math.sin(lean) + y * Math.cos(lean)), front: Math.sin(a) > 0 }
    }
    const track = (front: boolean) => { for (const or of orbits) {
      const steps = Math.round(TAU * or.rx * 1.1), path = Array.from({ length: steps }, (_, i) => ({ ...at(or, i / steps * TAU), u: i / steps })).filter(p => p.front === front)
      if (front) for (const p of path) for (let b = -1; b < 2; b++) put(p.x, p.y + b, 0, 0)
      for (const p of path) {
        const run = o.running ? ((p.u * 3 - t * .22) % 1 + 1) % 1 : 1
        if (run < .55) put(p.x, p.y, ACCENT, 2 + Math.round((1 - run / .55) * 3))
        else put(p.x, p.y, GREY, front ? 3 : 2)
      }
    } }
    const people = o.members.map((on, i) => {
      const k = i < inner ? 0 : 1, or = orbits[k], m = k ? i - inner : i
      return { on, ...at(or, .5 + m / Math.max(1, or.count) * TAU + k * .5 + t * (k ? .035 : .05)) }
    })
    const star = (p: typeof people[number]) => {
      for (let b = -3; b < 4; b++) for (let a = -3; a < 4; a++) if (Math.hypot(a + .5, b + .5) < 3.6) put(p.x + a, p.y + b, 0, 0)
      for (let b = -2; b < 2; b++) for (let a = -2; a < 2; a++) {
        const edge = a === -2 || a === 1 || b === -2 || b === 1, corner = (a === -2 || a === 1) && (b === -2 || b === 1)
        if (!corner && (p.on || edge)) put(p.x + a, p.y + b, p.on ? NODE : GREY, p.on ? edge ? 3 : 5 : 4)
      }
    }
    track(false)
    people.filter(p => !p.front).forEach(star)
    const N = Math.ceil(R), turn = t * .12
    for (let j = -N; j <= N; j++) for (let i = -N; i <= N; i++) {
      const u = i / R, v = j / R, rr = Math.hypot(u, v)
      if (rr > 1) continue
      const raw = o.id ? circleDensity(o.id, family, u * (family === 'orb' ? .8 : 1), v * (family === 'orb' ? .8 : 1), turn) : Math.abs(rr - .66) < .5 / R ? ((Math.atan2(v, u) + TAU + t * .1) * 9 / TAU % 1 < .55 ? .9 : .2) : 0
      // On dark paper the ink is light, so a lit body prints its bright side.
      const k = o.id && family === 'orb' && dark ? Math.max(1.02 - raw, .16) : raw, l = level(k, i + 512, j + 512)
      if (l) put(cx + i, cy + j, INK, l)
      else if (rr < (family === 'orb' ? 1 : .55)) put(cx + i, cy + j, 0, 0)
    }
    track(true)
    people.filter(p => p.front).forEach(star)
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    const ox = Math.round((canvas.width - cols * g) / 2)
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) { const d = dots[j * cols + i]; if (d) ctx.drawImage(sprites[d], ox + i * g, j * g) }
  }
  raf = requestAnimationFrame(draw)
  return () => cancelAnimationFrame(raf)
}
