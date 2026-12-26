/**
 * A Circle and its people as a halftone: the Circle's own mark at the centre
 * and one star per member in orbit. Tone is carried by the size and weight of
 * round dots, five steps deep, so shading stays smooth at a small size. The
 * mark sits on a grid; the orbit and its people do not, because a thin curve
 * snapped to a grid turns into stairs.
 */
import { circleDensity, circleFamily } from './circleIdentity'
import { bayer8, cssVar, prefersCalm, speck } from './halftone'

const TAU = Math.PI * 2
const CELL = 3.5
const SIZE = [0, .34, .46, .58, .7, .8], WEIGHT = [0, .42, .56, .72, .88, 1]
const INK = 0, ACCENT = 1, NODE = 2, GREY = 3
/** Distance between orbit dots, and the clear space kept around the orbit and around a person, in cells. */
const PITCH = 1.15, CLEAR = 1.15, STAR_CLEAR = 3.1

/** Points the same distance apart along a closed curve, so dots neither bunch up at the ends nor thin out along the sides. */
export function evenly<P extends { x: number; y: number }>(curve: (angle: number) => P, pitch: number): (P & { u: number })[] {
  const fine = 720, length = [0]
  for (let i = 1, from = curve(0); i <= fine; i++) { const to = curve(i / fine * TAU); length.push(length[i - 1] + Math.hypot(to.x - from.x, to.y - from.y)); from = to }
  const count = Math.max(1, Math.round(length[fine] / pitch))
  return Array.from({ length: count }, (_, n) => {
    const goal = n / count * length[fine]
    let i = 1
    while (i < fine && length[i] < goal) i++
    const part = (goal - length[i - 1]) / (length[i] - length[i - 1] || 1)
    return { ...curve((i - 1 + part) / fine * TAU), u: n / count }
  })
}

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
  let raf = 0, last = -1e9, started = 0, kept = '', sprites: HTMLCanvasElement[] = [], colors: string[] = [], g = 0
  const dye = (dark: boolean) => {
    colors = ['--globe', '--acc', o.danger ? '--accent-danger' : '--ok', '--faint'].map(name => cssVar(name))
    sprites = colors.flatMap(color => SIZE.map((size, l) => {
      const c = document.createElement('canvas'); c.width = c.height = g
      const x = c.getContext('2d')
      if (x && l) { x.globalAlpha = Math.min(1, WEIGHT[l] * (dark ? .95 : 1)); x.fillStyle = color; x.beginPath(); x.arc(g / 2, g / 2, size * g / 2, 0, TAU); x.fill() }
      return c
    }))
  }
  const draw = (now: number) => {
    if (started && !canvas.isConnected) return
    // Out of sight, as in a closed side panel: stop until it comes back.
    if (!seen) { raf = 0; return }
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
    /** A point on an orbit, in cells from the middle of the mark. `z` runs from -1 at the back to 1 in front. */
    const at = (or: { rx: number; ry: number }, a: number) => {
      const x = Math.cos(a) * or.rx, y = Math.sin(a) * or.ry
      return { x: x * Math.cos(lean) - y * Math.sin(lean), y: x * Math.sin(lean) + y * Math.cos(lean), z: Math.sin(a) }
    }
    const people = o.members.map((on, i) => {
      const k = i < inner ? 0 : 1, or = orbits[k], m = k ? i - inner : i
      return { on, ...at(or, .5 + m / Math.max(1, or.count) * TAU + k * .5 + t * (k ? .035 : .05)) }
    })
    const track = orbits.flatMap(or => evenly(a => at(or, a), PITCH)).filter(p => people.every(q => Math.hypot(p.x - q.x, p.y - q.y) > STAR_CLEAR))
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
    // Whole dots give way to the orbit and to people: in front of the mark always, behind it only the scatter.
    const inked = (i: number, j: number) => i >= 0 && j >= 0 && i < cols && j < rows && dots[j * cols + i] > 0 && dots[j * cols + i] < 6
    const clear = (p: { x: number; y: number; z: number }, space: number) => {
      const reach = Math.ceil(space), i0 = Math.round(cx + p.x), j0 = Math.round(cy + p.y)
      for (let j = j0 - reach; j <= j0 + reach; j++) for (let i = i0 - reach; i <= i0 + reach; i++) {
        if (Math.hypot(i - cx - p.x, j - cy - p.y) < space && (p.z > 0 || !inked(i, j))) put(i, j, 0, 0)
      }
    }
    for (const p of track) clear(p, CLEAR)
    for (const p of people) clear(p, STAR_CLEAR)
    const solid = family === 'orb' ? 1 : .55
    /** Behind the mark: inside its body, or touching one of its dots. */
    const hidden = (x: number, y: number) => {
      if (Math.hypot(x, y) / R < solid) return true
      const i0 = Math.floor(cx + x), j0 = Math.floor(cy + y)
      for (let j = j0; j < j0 + 2; j++) for (let i = i0; i < i0 + 2; i++) if (inked(i, j) && Math.hypot(i - cx - x, j - cy - y) < .8) return true
      return false
    }
    ctx.clearRect(0, 0, canvas.width, canvas.height)
    const ox = Math.round((canvas.width - cols * g) / 2)
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) { const d = dots[j * cols + i]; if (d) ctx.drawImage(sprites[d], ox + i * g, j * g) }
    const dot = (x: number, y: number, color: number, radius: number, alpha: number) => {
      ctx.globalAlpha = alpha; ctx.fillStyle = colors[color]
      ctx.beginPath(); ctx.arc(ox + (cx + x + .5) * g, (cy + y + .5) * g, radius * g, 0, TAU); ctx.fill()
    }
    for (const p of track) {
      if (p.z <= 0 && hidden(p.x, p.y)) continue
      const near = (p.z + 1) / 2, run = o.running ? ((p.u * 3 - t * .22) % 1 + 1) % 1 : 1, pulse = Math.max(0, 1 - run / .55)
      if (pulse) dot(p.x, p.y, ACCENT, .2 + .18 * pulse, .5 + .5 * pulse)
      else dot(p.x, p.y, GREY, .19 + .1 * near, (.45 + .45 * near) * grow)
    }
    for (const p of people) for (let b = -2; b < 2; b++) for (let a = -2; a < 2; a++) {
      const edge = a === -2 || a === 1 || b === -2 || b === 1, corner = (a === -2 || a === 1) && (b === -2 || b === 1)
      const x = p.x + a + .5, y = p.y + b + .5
      if (corner || (!p.on && !edge) || (p.z <= 0 && hidden(x, y))) continue
      const l = p.on ? edge ? 3 : 5 : 4
      dot(x, y, p.on ? NODE : GREY, SIZE[l] / 2, WEIGHT[l] * (dark ? .95 : 1))
    }
    ctx.globalAlpha = 1
  }
  let seen = true
  const sight = typeof IntersectionObserver === 'function' ? new IntersectionObserver(entries => {
    seen = entries[entries.length - 1].isIntersecting
    if (seen && !raf) raf = requestAnimationFrame(draw)
  }) : null
  sight?.observe(canvas)
  raf = requestAnimationFrame(draw)
  return () => { cancelAnimationFrame(raf); sight?.disconnect() }
}
