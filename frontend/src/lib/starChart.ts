/**
 * A person's star chart: a full-screen sky drawn from their identity digest,
 * with their identity mark at the centre. Shown once, as the landing hands
 * over to the app: the chart opens out from the obelisk's core, as if the
 * person had just been given this sky.
 *
 * Everything is seeded from the digest, so one key always gets the same sky.
 * Drawn in one ink colour on Canvas 2D: square dots like the Bayer marks,
 * hairline rings and constellation lines.
 */
import { drawIdentityMark } from './identityMark'

const TAU = Math.PI * 2

interface Star { a: number; r: number; size: number; twinkle: number; bright: boolean }
interface Dust { a: number; r: number }
export interface StarChart {
  stars: Star[]
  /** Constellations: runs of star indexes, joined in order. */
  figures: number[][]
  /** The faint band of the galaxy across the sky */
  dust: Dust[]
  tilt: number
  digest: Uint8Array | null
}

/** Small seeded generator, so the same digest always draws the same sky. */
function seeded(digest: Uint8Array | null) {
  let s = digest ? (digest[0] << 24 | digest[1] << 16 | digest[2] << 8 | digest[3]) >>> 0 : 0x9e3779b9
  return () => {
    s = (s + 0x6d2b79f5) >>> 0
    let t = s
    t = Math.imul(t ^ t >>> 15, t | 1)
    t ^= t + Math.imul(t ^ t >>> 7, t | 61)
    return ((t ^ t >>> 14) >>> 0) / 4294967296
  }
}

export function makeStarChart(digest: Uint8Array | null): StarChart {
  const rnd = seeded(digest)
  const stars: Star[] = []
  for (let i = 0; i < 560; i++) {
    const bright = rnd() < 0.07
    // r in units of the chart radius; past 1 they fill the corners
    stars.push({ a: rnd() * TAU, r: 0.2 + Math.sqrt(rnd()) * 1.35, size: bright ? 2.4 + rnd() * 1.6 : 0.8 + rnd() * 1.1, twinkle: rnd() * TAU, bright })
  }
  const pos = (s: Star) => [Math.cos(s.a) * s.r, Math.sin(s.a) * s.r]
  const figures: number[][] = []
  const used = new Set<number>()
  const brights = stars.map((s, i) => [s, i] as const).filter(([s]) => s.bright && s.r > 0.38 && s.r < 1.1)
  for (const [, start] of brights.slice(0, 6)) {
    if (used.has(start)) continue
    const run = [start]; used.add(start)
    const length = 4 + Math.floor(rnd() * 4)
    while (run.length < length) {
      const [x, y] = pos(stars[run[run.length - 1]])
      let best = -1, bestD = Infinity
      stars.forEach((s, i) => {
        if (used.has(i) || s.r < 0.3) return
        const [u, v] = pos(s), dd = Math.hypot(u - x, v - y)
        if (dd > 0.06 && dd < 0.26 && dd < bestD) { best = i; bestD = dd }
      })
      if (best < 0) break
      run.push(best); used.add(best)
    }
    if (run.length > 2) figures.push(run)
  }
  // Every star on a figure is drawn as a named, bright one
  for (const run of figures) for (const i of run) { stars[i].bright = true; stars[i].size = Math.max(stars[i].size, 2.2) }
  // A band of dust across the chart, densest along its middle
  const tilt = (rnd() - 0.5) * 0.6, band = tilt + 0.5 + rnd() * 0.6
  const dust: Dust[] = []
  for (let i = 0; i < 2600; i++) {
    const along = (rnd() * 2 - 1) * 1.5
    const across = (rnd() + rnd() + rnd() - 1.5) * 0.16 * (1 - Math.abs(along) * 0.3)
    const x = Math.cos(band) * along - Math.sin(band) * across
    const y = Math.sin(band) * along + Math.cos(band) * across
    dust.push({ a: Math.atan2(y, x), r: Math.hypot(x, y) })
  }
  return { stars, figures, dust, tilt, digest }
}

const clamp01 = (v: number) => Math.max(0, Math.min(1, v))
const outCubic = (v: number) => 1 - Math.pow(1 - clamp01(v), 3)
const outBack = (v: number) => { const t = clamp01(v), c = 1.4; return 1 + (c + 1) * Math.pow(t - 1, 3) + c * Math.pow(t - 1, 2) }

/**
 * One frame. `open` (0→1) is how far the sky has spread out from (cx, cy);
 * `t` is seconds since it began, for the slow turn and the twinkle.
 */
export function drawStarChart(ctx: CanvasRenderingContext2D, w: number, h: number, cx: number, cy: number, chart: StarChart, open: number, t: number, name: string, ink = '#000', paper = '#fff') {
  const R = Math.min(w, h) * 0.44
  const reach = Math.hypot(Math.max(cx, w - cx), Math.max(cy, h - cy))
  const front = reach * outCubic(open)
  const turn = t * 0.025
  ctx.save()
  // The sky spreads out from the core as a disc of paper with a hairline edge
  ctx.beginPath(); ctx.arc(cx, cy, Math.max(0.1, front), 0, TAU)
  ctx.fillStyle = paper; ctx.fill()
  ctx.clip()
  ctx.translate(w / 2, h / 2)
  // The chart starts on the core and settles in the middle of the screen
  const settle = outCubic((open - 0.05) / 0.6)
  const ox = (cx - w / 2) * (1 - settle), oy = (cy - h / 2) * (1 - settle)
  ctx.fillStyle = ink; ctx.strokeStyle = ink; ctx.lineWidth = 1

  // Coordinate rings and ticks
  ctx.globalAlpha = 0.35
  ctx.setLineDash([1, 4])
  for (const k of [0.32, 0.58, 0.82]) { ctx.beginPath(); ctx.arc(ox, oy, R * k, 0, TAU); ctx.stroke() }
  ctx.setLineDash([])
  ctx.globalAlpha = 0.6
  ctx.beginPath(); ctx.arc(ox, oy, R, 0, TAU); ctx.stroke()
  ctx.beginPath(); ctx.arc(ox, oy, R * 1.04, 0, TAU); ctx.stroke()
  for (let i = 0; i < 120; i++) {
    const a = i / 120 * TAU + turn, long = i % 10 === 0
    const r1 = R * 1.0, r2 = R * (long ? 1.07 : 1.025)
    ctx.beginPath(); ctx.moveTo(ox + Math.cos(a) * r1, oy + Math.sin(a) * r1); ctx.lineTo(ox + Math.cos(a) * r2, oy + Math.sin(a) * r2); ctx.stroke()
  }
  ctx.font = '10px ui-monospace, SFMono-Regular, Menlo, monospace'; ctx.textAlign = 'center'; ctx.textBaseline = 'middle'
  for (let i = 0; i < 12; i++) {
    const a = i / 12 * TAU + turn
    ctx.fillText(`${i * 30}°`, ox + Math.cos(a) * R * 1.12, oy + Math.sin(a) * R * 1.12)
  }
  // Ecliptic, and the two axes
  ctx.globalAlpha = 0.4; ctx.setLineDash([6, 6])
  ctx.beginPath(); ctx.ellipse(ox, oy, R * 0.95, R * 0.3, chart.tilt + turn, 0, TAU); ctx.stroke()
  ctx.setLineDash([])
  ctx.globalAlpha = 0.18
  ctx.beginPath(); ctx.moveTo(ox - reach, oy); ctx.lineTo(ox + reach, oy); ctx.moveTo(ox, oy - reach); ctx.lineTo(ox, oy + reach); ctx.stroke()

  // Galaxy dust
  ctx.globalAlpha = 0.55
  const turnDust = turn
  for (const d of chart.dust) {
    const x = ox + Math.cos(d.a + turnDust) * d.r * R, y = oy + Math.sin(d.a + turnDust) * d.r * R
    if (Math.hypot(x - ox, y - oy) > front) continue
    ctx.fillRect(x, y, 1, 1)
  }

  // Stars
  const at = (s: Star) => [ox + Math.cos(s.a + turn) * s.r * R, oy + Math.sin(s.a + turn) * s.r * R]
  for (const s of chart.stars) {
    const [x, y] = at(s)
    const lit = clamp01((front - Math.hypot(x - ox, y - oy)) / 60)
    if (lit <= 0) continue
    ctx.globalAlpha = lit * (s.bright ? 1 : 0.45 + 0.4 * (0.5 + 0.5 * Math.sin(t * 1.6 + s.twinkle)))
    const z = s.size * (s.bright ? outBack(lit) : 1)
    ctx.fillRect(x - z / 2, y - z / 2, z, z)
    if (s.bright && lit >= 1) {
      ctx.globalAlpha = 0.5
      ctx.beginPath(); ctx.moveTo(x - z * 2.2, y); ctx.lineTo(x + z * 2.2, y); ctx.moveTo(x, y - z * 2.2); ctx.lineTo(x, y + z * 2.2); ctx.stroke()
    }
  }
  // Constellations trace in once the front has passed them
  ctx.globalAlpha = 0.7
  chart.figures.forEach((run, f) => {
    const draw = clamp01((open - 0.35 - f * 0.06) / 0.35) * (run.length - 1)
    ctx.beginPath()
    for (let i = 0; i < run.length - 1 && i < draw; i++) {
      const [x1, y1] = at(chart.stars[run[i]]), [x2, y2] = at(chart.stars[run[i + 1]])
      const k = Math.min(1, draw - i)
      ctx.moveTo(x1, y1); ctx.lineTo(x1 + (x2 - x1) * k, y1 + (y2 - y1) * k)
    }
    ctx.stroke()
  })

  // The person's own body at the centre, and their name
  const body = outBack((open - 0.15) / 0.4)
  ctx.globalAlpha = 1
  ctx.fillStyle = paper
  ctx.beginPath(); ctx.arc(ox, oy, R * 0.27 * body, 0, TAU); ctx.fill()
  ctx.fillStyle = ink
  if (chart.digest && body > 0.02) drawIdentityMark(ctx, ox, oy, R * 0.24 * body, chart.digest, ink, { phase: (t * 0.9) % TAU })
  else if (body > 0.02) { ctx.beginPath(); ctx.arc(ox, oy, 8 * body, 0, TAU); ctx.fill() }
  const label = name.trim()
  if (label) {
    ctx.globalAlpha = outCubic((open - 0.55) / 0.3)
    ctx.font = '600 15px ui-monospace, SFMono-Regular, Menlo, monospace'
    ctx.fillText(label.toUpperCase().split('').join(' '), ox, oy + R * 0.34)
  }
  ctx.restore()
  // The front of the sky as it spreads: a hard ring, fading as it reaches the edges
  if (open > 0 && open < 1) {
    ctx.save()
    ctx.strokeStyle = ink; ctx.globalAlpha = 1 - outCubic(open); ctx.lineWidth = 2
    ctx.beginPath(); ctx.arc(cx, cy, front, 0, TAU); ctx.stroke()
    ctx.restore()
  }
}
