/**
 * A Circle and its people as a halftone: the Circle's own mark at the centre
 * and one star per member in orbit. Tone is carried by the size and weight of
 * round dots. No dot sits on a square grid, which turns every curve into
 * stairs: a mark made of circles is laid out in rings, a planet or a cloud like
 * the seeds of a sunflower, and the orbit runs evenly along its ellipse.
 */
import { circleDensity, circleFamily, parameters } from './circleIdentity'
import { clamp01, cssVar, prefersCalm, speck } from './halftone'

const TAU = Math.PI * 2
/** One cell in CSS pixels. Everything below is measured in cells. */
const CELL = 3.5
const PITCH = 1.15
/** Clear space kept around the orbit and around a person. */
const CLEAR = 1.35, STAR_CLEAR = 3.3

interface Point { x: number; y: number }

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

/** Rings of evenly spaced dots filling a disc. `through` names radii that must get a ring of their own, so thin lines stay whole. */
export function rings(radius: number, through: readonly number[] = []): Point[] {
  const at = [...through]
  const from = through[0] ?? radius
  for (let k = Math.ceil(from - radius); from - k > .4; k++) {
    const r = from - k
    if (at.every(other => Math.abs(other - r) > .8)) at.push(r)
  }
  return at.filter(r => r <= radius + .01).sort((a, b) => a - b).flatMap((r, n) => {
    const count = Math.max(1, Math.round(TAU * r))
    return Array.from({ length: count }, (_, i) => { const a = (i + n % 2 / 2) / count * TAU; return { x: Math.cos(a) * r, y: Math.sin(a) * r } })
  })
}

/** Dots spread like the seeds of a sunflower: even all over, with no rows and no bullseye. */
export function seeds(radius: number): Point[] {
  const turn = Math.PI * (3 - Math.sqrt(5)), step = .565
  return Array.from({ length: Math.floor((radius / step) ** 2) }, (_, i) => { const d = step * Math.sqrt(i + .5); return { x: Math.cos(i * turn) * d, y: Math.sin(i * turn) * d } })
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
  const { id } = o, family = id ? circleFamily(id) : 'halo', orb = !!id && family === 'orb'
  const n = o.members.length, inner = n > 9 ? Math.ceil(n * .42) : n, lean = -.2
  /** A point on an orbit about the mark. `z` runs from -1 at the back to 1 in front. */
  const at = (or: { rx: number; ry: number }, a: number) => {
    const x = Math.cos(a) * or.rx, y = Math.sin(a) * or.ry
    return { x: x * Math.cos(lean) - y * Math.sin(lean), y: x * Math.sin(lean) + y * Math.cos(lean), z: Math.sin(a) }
  }
  /** Ink of the mark at a point, 0 to 1. */
  const ink = (x: number, y: number, R: number, t: number) => {
    const u = x / R, v = y / R
    if (id) return circleDensity(id, family, orb ? u * .8 : u, orb ? v * .8 : v, t * .12)
    return Math.abs(Math.hypot(u, v) - .66) * R < .5 ? ((Math.atan2(v, u) + TAU + t * .1) * 9 / TAU % 1 < .55 ? .9 : .2) : 0
  }
  /** Where nothing moves, so it is worked out once per size. */
  const layout = (cols: number, rows: number) => {
    const R = rows * .43
    // Members share one tilted orbit; past nine they split over a second, wider one.
    const orbits = (n > 9 ? [[1.4, inner], [2, n - inner]] : [[1.62, inner]]).map(([k, count]) => ({ rx: Math.min(R * k, cols * .46), ry: R * k * .34, count }))
    const track = orbits.flatMap(or => evenly(a => at(or, a), PITCH))
    const front = track.filter(p => p.z > 0)
    const room = (p: Point, among: readonly Point[]) => {
      let near = CLEAR
      for (const q of among) if (Math.abs(q.x - p.x) < near && Math.abs(q.y - p.y) < near) near = Math.min(near, Math.hypot(q.x - p.x, q.y - p.y))
      return clamp01((near - .75) / (CLEAR - .75))
    }
    let through: number[] = []
    if (!id) through = [.66]
    else if (family === 'halo') { const p = parameters(id); through = [.64 + (p.core - 1) * .05, .23, ...(p.frame === 1 ? [.88] : p.frame === 2 ? [.35] : [])] }
    // A planet keeps two rings at its edge, for a clean outline.
    const dots = family === 'halo' ? rings(R, through.map(r => r * R)) : orb ? [...seeds(R - 1.55), ...rings(R).filter(p => Math.hypot(p.x, p.y) > R - 1.5)] : seeds(R)
    const body = dots.map(p => ({ ...p, room: room(p, front) }))
    // A thin scatter around the mark that dies away outwards.
    const scatter: Point[] = []
    for (let j = 0; j < rows; j++) for (let i = 0; i < cols; i++) {
      const x = i - cols / 2 + speck(j, i) - .5, y = j - rows * .52 + speck(i + 7, j) - .5, d = Math.hypot(x, y) / R
      if (d > (orb ? 1.04 : .95) && speck(i, j) < .1 * Math.max(0, 1.75 - Math.hypot(x * .62, y) / R) && room({ x, y }, track) === 1) scatter.push({ x, y })
    }
    return { R, orbits, track, body, scatter }
  }

  let raf = 0, last = -1e9, started = 0, kept = '', colors = { ink: '', accent: '', node: '', grey: '' }, plan: ReturnType<typeof layout> | null = null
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
    if (key !== kept || !plan) {
      kept = key
      canvas.width = Math.round(w * s); canvas.height = Math.round(h * s)
      colors = { ink: cssVar('--globe'), accent: cssVar('--acc'), node: cssVar(o.danger ? '--accent-danger' : '--ok'), grey: cssVar('--faint') }
      plan = layout(w / CELL, h / CELL)
    }
    const ctx = canvas.getContext('2d')
    if (!ctx) return
    const { R, orbits, track, body, scatter } = plan, t = calm ? 0 : now / 1000, grow = calm ? 1 : Math.min(1, (now - started) / 700)
    const g = CELL * s, cx = canvas.width / 2, cy = canvas.height * .52
    const dot = (p: Point, radius: number, alpha: number) => {
      if (radius < .09 || alpha <= .02) return
      ctx.globalAlpha = Math.min(1, alpha)
      ctx.beginPath(); ctx.arc(cx + p.x * g, cy + p.y * g, radius * g, 0, TAU); ctx.fill()
    }
    const people = o.members.map((on, i) => {
      const k = i < inner ? 0 : 1, or = orbits[k], m = k ? i - inner : i
      return { on, ...at(or, .5 + m / Math.max(1, or.count) * TAU + k * .5 + t * (k ? .035 : .05)) }
    })
    /** How much of a dot is left beside the people; `behind` leaves out those the mark hides. */
    const beside = (p: Point, behind = true) => {
      let left = 1
      for (const q of people) if (behind || q.z > 0) left = Math.min(left, clamp01((Math.hypot(p.x - q.x, p.y - q.y) - STAR_CLEAR + .7) / .7))
      return left
    }
    /** How much of the far side shows at a point: none through the body, some at its soft edges. */
    const seen = (p: Point) => {
      const d = Math.hypot(p.x, p.y)
      if (orb) return clamp01((d - R - .3) / .6)
      return d < R * .55 ? 0 : d > R ? 1 : 1 - clamp01(ink(p.x, p.y, R, t) * 4)
    }

    ctx.clearRect(0, 0, canvas.width, canvas.height)
    ctx.fillStyle = colors.grey
    for (const p of scatter) dot(p, .17, .42 * beside(p))
    ctx.fillStyle = colors.ink
    const moon = id && family === 'halo' ? parameters(id).phase + t * .12 : null
    const satellite = moon === null ? null : { x: Math.cos(moon) * .88 * R, y: Math.sin(moon) * .88 * R }
    for (const p of body) {
      if (satellite && Math.hypot(p.x - satellite.x, p.y - satellite.y) < 2) continue
      const raw = ink(p.x, p.y, R, t)
      // On dark paper the ink is light, so a lit body prints its bright side.
      const k = clamp01(orb && dark ? Math.max(1.02 - raw, .16) : raw) * grow
      if (k > .03) dot(p, .42 * Math.sqrt(k) * p.room * beside(p, false), (.36 + .64 * k) * (dark ? .95 : 1))
    }
    if (satellite) {
      const left = grow * beside(satellite, false)
      dot(satellite, .4, left)
      for (let i = 0; i < 6; i++) dot({ x: satellite.x + Math.cos(i * TAU / 6), y: satellite.y + Math.sin(i * TAU / 6) }, .36, left)
    }
    for (const p of track) {
      const near = (p.z + 1) / 2, run = o.running ? ((p.u * 3 - t * .22) % 1 + 1) % 1 : 1, pulse = Math.max(0, 1 - run / .55)
      const left = beside(p) * (p.z > 0 ? 1 : seen(p))
      ctx.fillStyle = pulse ? colors.accent : colors.grey
      if (pulse) dot(p, .2 + .18 * pulse, (.5 + .5 * pulse) * left)
      else dot(p, .19 + .1 * near, (.45 + .45 * near) * grow * left)
    }
    for (const p of people) {
      const petal = (count: number, reach: number, radius: number, alpha: number) => {
        for (let i = 0; i < count; i++) {
          const a = i / count * TAU, q = { x: p.x + Math.cos(a) * reach, y: p.y + Math.sin(a) * reach }
          dot(q, radius, alpha * (p.z > 0 ? 1 : seen(q)))
        }
      }
      ctx.fillStyle = p.on ? colors.node : colors.grey
      if (p.on) { petal(1, 0, .42, 1); petal(6, 1, .4, 1); petal(12, 1.95, .27, .7) }
      else petal(9, 1.6, .33, .9)
    }
    ctx.globalAlpha = 1
  }
  raf = requestAnimationFrame(draw)
  return () => cancelAnimationFrame(raf)
}
