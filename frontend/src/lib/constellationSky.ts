/**
 * My constellation's sky: the user's mark at the centre and each of their
 * other devices as a star around it, rendered in enoxian's unified 1-bit
 * Bayer halftone + crisp square-dot astronomical language.
 *
 * No rigid static dartboard circles: every celestial body owns the open sky
 * with geometry true to its own nature, and orbiting devices carve long,
 * gradually fading pixel-dot trails instead of permanent 360° loops:
 * - planet: ringed giant with co-planar moons carving 3D trails (occluded behind)
 * - moon: phased cratered lunar disc in open space with wide sweeping trails
 * - sun: radiant breathing star with multi-tier sweeping planetary trails
 * - galaxy: mathematically phase-locked Bayer spiral arms flowing seamlessly from core
 * - comet: angle-matched head with straight ion ray, curved Bayer dust tail & stations
 * - constellation: full-sky engraved asterism extending directly from the central figure
 * - eclipse: totality with delicate radial Bayer coronal streamers & trailing beads
 * - binary: dancing twin stars with their own trailing wakes + co-planar circumbinary trails
 *
 * `time` is in seconds.
 */
import { drawIdentityMark, identityBody, type IdentityBody, type MarkFrameCache } from './identityMark'

const TAU = Math.PI * 2
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
const EYE = 2.4
const CELL = 2

const gauss = (x: number, w: number) => Math.exp(-(x * x) / (w * w))
const clamp = (x: number) => Math.max(0, Math.min(1, x))

export interface SkyDevice {
  key: string
  online: boolean
  selected?: boolean
  hovered?: boolean
}

export interface SkyStar {
  key: string
  x: number
  y: number
  /** Radius of the star's body. */
  r: number
  /** Behind the centre body, so not drawn or labelled. */
  hidden: boolean
}

export interface SkySafeInset {
  left?: number
  right?: number
  top?: number
  bottom?: number
}

/** Steps in the centre mark's 9-second loop when cached: 30 per second. */
const MARK_STEPS = 270

export interface SkyOptions {
  digest: Uint8Array
  devices: SkyDevice[]
  /** Canvas size in CSS pixels, and where the mark sits. */
  width: number
  height: number
  cx: number
  cy: number
  markR: number
  /** Seconds; 0 is the sky at rest. */
  time: number
  dark: boolean
  color: string
  /** Kept for API compatibility; sky renders in pure monochrome `color`. */
  onlineColor?: string
  /** Whether the centre (this device) is the selected star. */
  centreSelected?: boolean
  /** Whether the centre (this device) is hovered. */
  centreHovered?: boolean
  /** Safe margins (CSS px) keeping stars clear of HUD overlays and drawer. */
  safeInset?: SkySafeInset
  /** Subtle normalized pointer offset in [-1, 1] for depth parallax. */
  parallax?: { x: number; y: number }
  /** Keeps the centre mark's frames between draws; pass the same one each frame. */
  markCache?: MarkFrameCache
  /** Mechanical bracket lock-on progress in [0, 1], or null when settled. */
  selectFlash?: { key: string; progress: number } | null
  /** Opening of the sky in [0, 1]: the mark gathers from loose dots and the sky spreads out from it. */
  reveal?: number
  /** How far each device star has lit up, in [0, 1], in the order of `devices`. */
  lit?: (index: number) => number
  /** A ring of dots leaving a picked star, in [0, 1]. The centre's key is `centreKey`. */
  ripple?: { key: string; progress: number } | null
  centreKey?: string
}

/** Ink densities on a grid of cells, painted as crisp Bayer dots at the end. */
class Field {
  readonly cols: number
  readonly rows: number
  readonly buf: Float32Array
  constructor(width: number, height: number) {
    this.cols = Math.max(1, Math.ceil(width / CELL) + 1)
    this.rows = Math.max(1, Math.ceil(height / CELL) + 1)
    this.buf = new Float32Array(this.cols * this.rows)
  }
  put(x: number, y: number, k: number) {
    const i = Math.round(x / CELL), j = Math.round(y / CELL)
    if (i < 0 || j < 0 || i >= this.cols || j >= this.rows) return
    const n = j * this.cols + i
    if (k > this.buf[n]) this.buf[n] = k
  }
  /** Ink inside a disc, from `fn(dx, dy, rr)` in the disc's own units. */
  disc(x: number, y: number, r: number, fn: (dx: number, dy: number, rr: number) => number) {
    for (let j = Math.floor((y - r) / CELL); j <= Math.ceil((y + r) / CELL); j++) {
      if (j < 0 || j >= this.rows) continue
      for (let i = Math.floor((x - r) / CELL); i <= Math.ceil((x + r) / CELL); i++) {
        if (i < 0 || i >= this.cols) continue
        const dx = i * CELL - x, dy = j * CELL - y, rr = Math.hypot(dx, dy) / r
        if (rr > 1) continue
        const k = fn(dx / r, dy / r, rr), n = j * this.cols + i
        if (k > this.buf[n]) this.buf[n] = k
      }
    }
  }
  clear(x: number, y: number, r: number) {
    for (let j = Math.floor((y - r) / CELL); j <= Math.ceil((y + r) / CELL); j++) {
      if (j < 0 || j >= this.rows) continue
      for (let i = Math.floor((x - r) / CELL); i <= Math.ceil((x + r) / CELL); i++) {
        if (i < 0 || i >= this.cols) continue
        if (Math.hypot(i * CELL - x, j * CELL - y) < r) this.buf[j * this.cols + i] = 0
      }
    }
  }
  /** A polyline, dashed when `dash` is set; `offset` slides the dashes along it. */
  path(points: [number, number][], k: number, dash = 0, gap = 0, offset = 0) {
    let run = offset
    for (let s = 1; s < points.length; s++) {
      const [ax, ay] = points[s - 1], [bx, by] = points[s]
      const len = Math.hypot(bx - ax, by - ay), steps = Math.max(1, Math.ceil(len / (CELL * .5)))
      for (let t = 0; t < steps; t++) {
        const period = dash + gap
        if (!dash || ((run % period) + period) % period < dash) this.put(ax + (bx - ax) * t / steps, ay + (by - ay) * t / steps, k)
        run += len / steps
      }
    }
  }
  paint(ctx: CanvasRenderingContext2D, color: string, within?: (x: number, y: number) => number) {
    const dot = CELL * .74
    ctx.fillStyle = color
    for (let j = 0; j < this.rows; j++) for (let i = 0; i < this.cols; i++) {
      const ink = this.buf[j * this.cols + i]
      const k = ink > 0 && within ? ink * within(i * CELL, j * CELL) : ink
      if (k > 0 && k > (BAYER[(j % 4) * 4 + i % 4] + .5) / 16) ctx.fillRect(i * CELL - dot / 2, j * CELL - dot / 2, dot, dot)
    }
  }
}

/** A point on a disc tilted `lean` away from the viewer and turned by `tilt`, seen in mild perspective.
 *  Matches `identityMark.ts`'s tilt sign (`u = tu * cos(tilt) - tv * sin(tilt)`, `v = tu * sin(tilt) + tv * cos(tilt)`). */
function project(cx: number, cy: number, x: number, y: number, lean: number, tilt: number, depth: number) {
  const z = (y / depth) * Math.sin(lean) * .9
  const s = EYE / Math.max(0.55, EYE - z)
  const px = x * s, py = y * Math.cos(lean) * s
  return { x: cx + px * Math.cos(tilt) - py * Math.sin(tilt), y: cy + px * Math.sin(tilt) + py * Math.cos(tilt), z, s }
}

interface OrbitTrail {
  points: { x: number; y: number; s: number; hidden: boolean }[]
  online: boolean
  active: boolean
  /** Optional custom peak alpha / spacing scale for subtle inner trails (e.g. binary pair). */
  subtle?: boolean
}

/** Draw an evenly spaced ring of crisp pixel-snapped square ink dots. */
function drawDotRing(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  r: number,
  spacing: number,
  dotSize: number,
  color: string,
  alpha: number,
  phaseOffset = 0,
) {
  const count = Math.max(14, Math.round((TAU * r) / spacing))
  ctx.save()
  ctx.fillStyle = color
  ctx.globalAlpha = alpha
  for (let i = 0; i < count; i++) {
    const a = (i / count) * TAU + phaseOffset
    const x = Math.round(cx + Math.cos(a) * r) - dotSize / 2
    const y = Math.round(cy + Math.sin(a) * r) - dotSize / 2
    ctx.fillRect(x, y, dotSize, dotSize)
  }
  ctx.restore()
}

/** Draw an evenly spaced line of crisp pixel-snapped square ink dots. */
function drawDotLine(
  ctx: CanvasRenderingContext2D,
  ax: number,
  ay: number,
  bx: number,
  by: number,
  spacing: number,
  dotSize: number,
  color: string,
  alpha: number,
) {
  const len = Math.hypot(bx - ax, by - ay)
  if (len < spacing) return
  const count = Math.floor(len / spacing)
  ctx.save()
  ctx.fillStyle = color
  ctx.globalAlpha = alpha
  for (let i = 0; i <= count; i++) {
    const u = count === 0 ? 0 : i / count
    const x = Math.round(ax + (bx - ax) * u) - dotSize / 2
    const y = Math.round(ay + (by - ay) * u) - dotSize / 2
    ctx.fillRect(x, y, dotSize, dotSize)
  }
  ctx.restore()
}

/** Draw a quiet, crisp pixel-engraved 4-point star cross (steady, zero clutter). */
function drawPixelStarCross(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  radius: number,
  color: string,
  alpha: number,
) {
  const rx = Math.round(x), ry = Math.round(y), r = Math.round(radius)
  ctx.save()
  ctx.fillStyle = color
  ctx.globalAlpha = Math.min(1, alpha * 1.15)
  ctx.fillRect(rx - 1, ry - 1, 2, 2)
  for (let d = 2; d <= r; d += 2) {
    const falloff = 1 - (d / (r + 2)) * 0.65
    ctx.globalAlpha = alpha * falloff
    ctx.fillRect(rx - d, ry, 1, 1)
    ctx.fillRect(rx + d, ry, 1, 1)
    ctx.fillRect(rx, ry - d, 1, 1)
    ctx.fillRect(rx, ry + d, 1, 1)
  }
  ctx.restore()
}

/** Clean zero-radius architectural corner L-brackets (no extra circles or noisy ticks).
 *  Snaps crisply inward on selection lock-on. */
function drawBrackets(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  r: number,
  color: string,
  active: boolean,
  snapOffset = 0,
) {
  const box = Math.round(r + 6 + snapOffset)
  const leg = Math.max(5, Math.min(10, Math.round(r * 0.34)))
  ctx.save()
  ctx.strokeStyle = color
  ctx.globalAlpha = active ? (snapOffset > 0.2 ? 0.95 : 0.8) : 0.38
  ctx.lineWidth = 1
  ctx.beginPath()
  for (const sx of [-1, 1]) {
    for (const sy of [-1, 1]) {
      const cx0 = Math.round(x + sx * box) + 0.5, cy0 = Math.round(y + sy * box) + 0.5
      ctx.moveTo(cx0 - sx * leg, cy0)
      ctx.lineTo(cx0, cy0)
      ctx.lineTo(cx0, cy0 - sy * leg)
    }
  }
  ctx.stroke()
  ctx.restore()
}

/** Draw a long, gradually fading pixel-dot trail along an ordered list of points
 *  (index 0 = right behind the star, last index = far tail dissolved into space). */
function drawFadingTrail(
  ctx: CanvasRenderingContext2D,
  trail: OrbitTrail,
  stars: SkyStar[],
  color: string,
  dark: boolean,
) {
  const pts = trail.points
  if (pts.length < 2) return
  ctx.save()
  ctx.fillStyle = color

  const segLens: number[] = []
  let totalLen = 0
  for (let i = 1; i < pts.length; i++) {
    const l = Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y)
    segLens.push(l)
    totalLen += l
  }
  if (totalLen < 4) { ctx.restore(); return }

  let walked = 0
  let nextDotAt = trail.subtle ? 3 : 4
  for (let i = 1; i < pts.length; i++) {
    const a = pts[i - 1], b = pts[i]
    const segLen = segLens[i - 1]
    if (segLen < 1e-4) continue
    if (!a.hidden && !b.hidden) {
      while (nextDotAt <= walked + segLen) {
        const local = nextDotAt - walked
        const u = local / segLen
        const qx = a.x + (b.x - a.x) * u
        const qy = a.y + (b.y - a.y) * u
        const progress = clamp(nextDotAt / totalLen)
        const fade = (1 - progress) ** 1.75
        const nearStar = !trail.subtle && stars.some(st => !st.hidden && Math.hypot(qx - st.x, qy - st.y) < st.r + 9)
        if (!nearStar && fade > 0.025) {
          const s = a.s + (b.s - a.s) * u
          const depthBoost = 0.65 + 0.5 * clamp((s - 0.7) / 0.6)
          const baseSize = trail.subtle ? 1.3 : (trail.online ? 1.6 : 1.35)
          const dot = Math.max(0.85, baseSize * (0.42 + 0.58 * fade) * (0.85 + 0.2 * depthBoost))
          const peak = trail.subtle
            ? (dark ? 0.5 : 0.48)
            : trail.online
              ? (trail.active ? 0.85 : (dark ? 0.62 : 0.6))
              : (trail.active ? 0.58 : (dark ? 0.44 : 0.44))
          ctx.globalAlpha = Math.min(0.92, fade * peak * depthBoost)
          ctx.fillRect(Math.round(qx) - dot / 2, Math.round(qy) - dot / 2, dot, dot)
        }
        nextDotAt += (trail.subtle ? 3.4 : (trail.online ? 4.0 : 5.0)) + progress * (trail.subtle ? 4.5 : 6.8)
      }
    }
    walked += segLen
  }
  ctx.restore()
}

/** Draw the sky and return where each device's star is, for labels and clicks. */
export function drawSky(ctx: CanvasRenderingContext2D, o: SkyOptions): SkyStar[] {
  const { digest: d, devices, width: W, height: H, cx, cy, markR: R, time, dark, color } = o
  const hasVector = typeof ctx.beginPath === 'function' && typeof ctx.stroke === 'function' && typeof ctx.arc === 'function'
  const body: IdentityBody = identityBody(d)
  const byte = (i: number) => d[i % d.length] / 255
  const light = byte(1) * TAU, tilt = (byte(2) - .5) * 1.1
  const px = (o.parallax?.x ?? 0) * 8
  const py = (o.parallax?.y ?? 0) * 8
  const unit = R / 84, devR = 11.5 * Math.max(.82, Math.min(1.2, unit))
  const T = time * .6
  const markPhase = (time * TAU / 9) % TAU
  const f = new Field(W, H)
  const stars: SkyStar[] = []
  const trails: OrbitTrail[] = []
  const vectorLinks: { ax: number; ay: number; bx: number; by: number; online: boolean; active: boolean; phase: number; strong?: boolean }[] = []
  const extraCrosses: { x: number; y: number; r: number; alpha: number }[] = []
  let linked = false

  // Hero mark scale tailored per body so each celestial body has balanced visual presence
  // in open space without needing static circular frames around it.
  const heroScale =
    body === 'moon' || body === 'binary' ? 1.16 :
    body === 'planet' || body === 'sun' || body === 'eclipse' ? 1.1 :
    1.0
  const drawR = R * heroScale

  // Safe sky boundaries keep stars clear of edges, HUD header/footer, and drawer.
  const leftPad = Math.min(o.safeInset?.left ?? 60, Math.max(24, cx - R - 14))
  const rightPad = Math.min(o.safeInset?.right ?? 60, Math.max(24, W - cx - R - 14))
  const topPad = Math.min(o.safeInset?.top ?? 24, Math.max(18, cy - R - 14))
  const bottomPad = Math.min(o.safeInset?.bottom ?? 48, Math.max(24, H - cy - R - 14))
  const room = {
    x: Math.max(R * 1.4, Math.min(cx - leftPad, W - rightPad - cx)),
    y: Math.max(R * 1.4, Math.min(cy - topPad, H - bottomPad - cy)),
  }
  const minClear = R + Math.max(36, devR * 3.0)

  // Calm, sparse, steady background starfield — ZERO flickering.
  let seed = d[0] * 256 + d[1] + 1
  const rnd = () => { seed = (seed * 9301 + 49297) % 233280; return seed / 233280 }
  const skyLimitRight = o.safeInset?.right && o.safeInset.right > 160 ? W - o.safeInset.right + 72 : W
  const bgDots: { x: number; y: number; size: number; alpha: number; cross: boolean }[] = []
  const starCount = Math.round(W * H / 9000)
  for (let i = 0; i < starCount; i++) {
    const baseX = rnd() * W, baseY = rnd() * H
    const tier = rnd()
    const depth = tier < 0.12 ? 0.85 : tier < 0.45 ? 0.5 : 0.25
    const x = baseX + px * depth
    const y = baseY + py * depth
    if (x < 6 || x > skyLimitRight - 6 || y < 6 || y > H - 6) continue
    if (x < 350 && y < 96) continue
    if (x < 220 && y > H - 54) continue
    if (Math.hypot(x - cx, y - cy) < drawR * 1.15) continue
    const baseAlpha = (dark ? 0.14 : 0.16) + rnd() * (dark ? 0.2 : 0.18)
    const cross = tier < 0.07
    const size = tier < 0.22 ? 1.5 : 1.05
    bgDots.push({ x, y, size, alpha: cross ? baseAlpha * 1.15 : baseAlpha, cross })
    if (!hasVector) f.put(x, y, 0.55)
  }

  const n = devices.length
  const place = (i: number, rawX: number, rawY: number, s = 1, hidden = false) => {
    let x = Math.max(leftPad, Math.min(W - rightPad, rawX))
    let y = Math.max(topPad, Math.min(H - bottomPad, rawY))
    if (!hidden) {
      const dx = x - cx, dy = y - cy, dist = Math.hypot(dx, dy)
      if (dist < minClear) {
        const ang = dist > 1e-3 ? Math.atan2(dy, dx) : (i / Math.max(1, n)) * TAU - Math.PI / 2
        x = Math.max(leftPad, Math.min(W - rightPad, cx + Math.cos(ang) * minClear))
        y = Math.max(topPad, Math.min(H - bottomPad, cy + Math.sin(ang) * minClear))
      }
    }
    stars.push({ key: devices[i].key, x, y, r: devR * s, hidden })
  }

  /** Devices sweeping along 3D-perspective orbits, leaving long gradually fading trails
   *  with NO permanent static 360° loops. */
  const orbits = (radii: number[], lean: number, turn: number, speed: number, occlude = 0, trailArc = Math.PI * 1.18) => {
    const activeCount = Math.max(1, Math.min(n, radii.length))
    const baseMax = Math.max(...radii.slice(0, activeCount))
    const desiredScale = Math.min(room.x / (baseMax * 1.05), Math.max(unit * 1.16, (minClear * 1.18) / Math.max(1, radii[0] * Math.cos(lean))))
    const maxVertical = room.y / Math.max(0.25, baseMax * Math.cos(lean) * 1.1)
    const scale = Math.min(desiredScale, Math.max(unit * 0.9, maxVertical))
    const rs = radii.map(r => Math.max(minClear * 1.06, r * scale))
    const far = Math.max(...rs.slice(0, activeCount))
    const fitX = far > room.x * 0.96 ? (room.x * 0.96) / far : 1
    const fitted = rs.map(r => r * fitX)
    const minCos = Math.min(0.8, (minClear * 1.08) / Math.max(fitted[0], minClear))
    const maxCos = Math.min(0.84, (room.y * 0.94) / Math.max(Math.max(...fitted.slice(0, activeCount)), 1))
    const effCos = Math.min(maxCos, Math.max(Math.cos(lean), minCos))
    const effLean = Math.acos(clamp(effCos))
    const depth = Math.max(...fitted) * 1.25

    devices.forEach((dev, i) => {
      const a = fitted[i % fitted.length], w = speed * (fitted[0] / a) ** 1.5
      const ang = byte(10) * TAU + i * TAU / Math.max(1, n) + .5 + T * w * .22
      const p = project(cx, cy, Math.cos(ang) * a, Math.sin(ang) * a, effLean, turn, depth)
      place(i, p.x, p.y, p.s, !!occlude && p.z < 0 && Math.hypot(p.x - cx, p.y - cy) < occlude)

      const span = dev.online ? trailArc : trailArc * 0.88
      const steps = 88
      const pts: OrbitTrail['points'] = []
      for (let k = 0; k <= steps; k++) {
        const wa = ang - (k / steps) * span
        const wp = project(cx, cy, Math.cos(wa) * a, Math.sin(wa) * a, effLean, turn, depth)
        const behind = !!occlude && wp.z < 0 && Math.hypot(wp.x - cx, wp.y - cy) < occlude
        pts.push({ x: wp.x, y: wp.y, s: wp.s, hidden: behind })
        if (!hasVector && !behind && k % 3 === 0) f.put(wp.x, wp.y, (1 - k / steps) * 0.45)
      }
      trails.push({ points: pts, online: dev.online, active: !!(dev.selected || dev.hovered) })
    })
  }

  let clearCoreR = R * 0.85

  if (body === 'sun') {
    // Bold radiant sun in open space; planets sweep multi-tier fading trails around it.
    orbits([215, 285, 355], 1.0, -.08, .88, 0, Math.PI * 1.15)
    clearCoreR = drawR * 0.85
  } else if (body === 'planet') {
    // Co-planar moons aligned to the ringed planet's exact `tilt`, occluded behind its globe.
    orbits([190, 265, 340], 1.24, tilt, 1.15, drawR * 0.44, Math.PI * 1.18)
    clearCoreR = drawR * 0.82
  } else if (body === 'moon') {
    // Clean phased cratered moon floating in open space with wide sweeping companion trails.
    orbits([280], 1.08, -.08, .48, 0, Math.PI * 1.22)
    clearCoreR = drawR * 0.56
  } else if (body === 'binary') {
    // Synchronized dancing twin-star system: Star A & Star B each leave their own crisp
    // fading inner trails around their barycenter (`+`), connected by a subtle tidal Bayer
    // dust bridge, while circumbinary device stars sweep long trails in the exact same plane.
    const binLean = Math.acos(.35 + byte(5) * .25)
    const reach = drawR * 0.5
    const q = (d[7] % 2) * Math.PI + markPhase
    const binAt = (ang: number, share: number) =>
      project(cx, cy, Math.cos(ang) * reach * share, Math.sin(ang) * reach * share, binLean, tilt, drawR)

    // Delicate Bayer tidal dust bridge curving gently between primary A and companion B.
    for (let k = 0; k <= 28; k++) {
      const u = k / 28
      const arcAng = q + u * Math.PI
      const radShare = 0.38 * (1 - u) + 0.92 * u + Math.sin(u * Math.PI) * 0.16
      const bp = binAt(arcAng, radShare)
      const density = Math.sin(u * Math.PI) * 0.34
      f.disc(bp.x, bp.y, 3.6 * unit, (_dx, _dy, rr) => (1 - rr) * density)
    }

    // Crisp fading inner trails trailing directly behind primary star A and companion star B!
    for (const [startAng, share, arcSpan] of [[q, 0.38, Math.PI * 1.15], [q + Math.PI, 0.92, Math.PI * 1.25]] as const) {
      const pts: OrbitTrail['points'] = []
      for (let k = 0; k <= 44; k++) {
        const wa = startAng - (k / 44) * arcSpan
        const wp = binAt(wa, share)
        pts.push({ x: wp.x, y: wp.y, s: wp.s, hidden: false })
      }
      trails.push({ points: pts, online: true, active: false, subtle: true })
    }

    // Circumbinary device orbits aligned to the binary pair's exact orbital plane (`tilt`).
    orbits([210, 290, 360], Math.min(1.18, binLean * 0.95), tilt, 0.92, 0, Math.PI * 1.18)
    clearCoreR = 0
  } else if (body === 'galaxy') {
    // Mathematically phase-locked spiral galaxy: outer arms use the EXACT same mark-radius
    // coordinate `gr = rad / drawR`, `lean`, `tilt`, `wind`, and `rot = markPhase / arms` as
    // `identityMark.ts`, so inner and outer arms fuse into ONE seamless cosmic spiral!
    const lean = Math.acos(.45 + byte(5) * .35)
    const arms = 2 + (d[3] % 2)
    const wind = 2.4 + byte(4) * 1.2
    const rot = markPhase / arms
    const maxGr = Math.min(3.5, Math.max(2.1, Math.min(room.x, room.y / Math.max(0.45, Math.cos(lean))) / drawR))
    const projGal = (gx: number, gy: number) => {
      const z = (gy / (maxGr * 0.95)) * Math.sin(lean) * 0.85
      const s = EYE / Math.max(0.6, EYE - z)
      const px0 = gx * drawR * s, py0 = gy * drawR * Math.cos(lean) * s
      return {
        x: cx + px0 * Math.cos(tilt) - py0 * Math.sin(tilt),
        y: cy + px0 * Math.sin(tilt) + py0 * Math.cos(tilt),
        z, s,
      }
    }

    // Seamless outer spiral arms starting right inside the outer fade of `identityMark` (`gr = 0.78`).
    for (let arm = 0; arm < arms; arm++) {
      for (let gr = 0.76; gr < maxGr; gr += 0.012) {
        const ang = light + rot + wind * Math.log(gr + 0.06) + arm * TAU / arms
        const fadeIn = clamp((gr - 0.72) / 0.22)
        const fadeOut = clamp((maxGr - gr) / (maxGr * 0.48))
        const spreadWidth = 0.045 + (gr / maxGr) * 0.055
        for (let w = -3; w <= 3; w++) {
          const ridge = Math.exp(-(w * w) / 4.0)
          const grain = Math.sin(gr * 73 + arm * 19 + w * 11) * 0.5 + 0.5
          if (grain <= 0.34 + (1 - ridge) * 0.36) continue
          const rOff = gr * (1 + w * spreadWidth)
          const aOff = ang + w * 0.032
          const p = projGal(Math.cos(aOff) * rOff, Math.sin(aOff) * rOff)
          const near = 0.65 + 0.35 * clamp((p.s - 0.7) / 0.6)
          f.put(p.x, p.y, ridge * fadeIn * fadeOut * near * (dark ? 0.5 : 0.46))
        }
      }

      // Luminous Bayer star-forming knots nested along each spiral arm.
      for (let k = 0; k < 4; k++) {
        const kgr = 1.05 + k * ((maxGr - 1.2) / 4) + byte(11 + k + arm * 3) * 0.16
        if (kgr >= maxGr - 0.15) continue
        const ka = light + rot + wind * Math.log(kgr + 0.06) + arm * TAU / arms
        const kp = projGal(Math.cos(ka) * kgr, Math.sin(ka) * kgr)
        f.disc(kp.x, kp.y, (3.2 + (1 - kgr / maxGr) * 2.2) * unit * kp.s, (_dx, _dy, rr) => (1 - rr) * 0.55)
      }
    }

    // Devices ride inside the spiral arms and leave long logarithmic spiral trails curving inward.
    devices.forEach((dev, i) => {
      const arm = i % arms
      const tier = Math.floor(i / arms)
      const gr = Math.min(maxGr * 0.92, Math.max(minClear / drawR, 1.48 + (i % 3) * 0.38 + tier * 0.18))
      const ang = light + rot + wind * Math.log(gr + 0.06) + arm * TAU / arms + tier * 0.35
      const p = projGal(Math.cos(ang) * gr, Math.sin(ang) * gr)
      place(i, p.x, p.y, p.s)

      const pts: OrbitTrail['points'] = []
      const steps = 72
      for (let k = 0; k <= steps; k++) {
        const u = k / steps
        const wgr = Math.max(0.76, gr * (1 - u * 0.48))
        const wa = light + rot + wind * Math.log(wgr + 0.06) + arm * TAU / arms + tier * 0.35 - u * 0.72
        const wp = projGal(Math.cos(wa) * wgr, Math.sin(wa) * wgr)
        pts.push({ x: wp.x, y: wp.y, s: wp.s, hidden: false })
      }
      trails.push({ points: pts, online: dev.online, active: !!(dev.selected || dev.hovered) })
    })
    clearCoreR = drawR * 0.65
    // Spiral arms + curved trails connect everything naturally; only draw straight radial link on hover/select.
    linked = true
    stars.forEach((s, i) => {
      if (s.hidden || !(devices[i].selected || devices[i].hovered)) return
      const dx = s.x - cx, dy = s.y - cy, dist = Math.hypot(dx, dy)
      if (dist < drawR + s.r) return
      const ux = dx / dist, uy = dy / dist
      vectorLinks.push({ ax: cx + ux * drawR * 0.8, ay: cy + uy * drawR * 0.8, bx: s.x - ux * (s.r + 14), by: s.y - uy * (s.r + 14), online: devices[i].online, active: true, phase: T * .24 + i * .31 })
    })
  } else if (body === 'comet') {
    // 100% angle-matched comet: sky ion tail, curved Bayer dust plume, and open parabolic
    // trajectory align to the EXACT solar direction `light` of `identityMark`'s comet head!
    const cosL = Math.cos(light), sinL = Math.sin(light)
    const hx = cx + cosL * drawR * 0.32
    const hy = cy + sinL * drawR * 0.32
    // Anti-solar tail axis (-cosL, -sinL) and perpendicular (-sinL, cosL) matching `identityMark.ts`.
    const tailLen = Math.min(Math.max(room.x, room.y) * 1.15, 340 * unit)
    const tailPt = (along: number, across: number): [number, number] => [
      hx - cosL * along - sinL * across,
      hy - sinL * along + cosL * across,
    ]

    // 1. Broad, gently curving Bayer dust tail streaming seamlessly out of the coma (`along` from 0.75*drawR to tailLen).
    const dustCount = 860
    for (let k = 0; k < dustCount; k++) {
      const u = ((k / dustCount) + T * 0.022) % 1
      const along = drawR * 0.72 + u * (tailLen - drawR * 0.72)
      const curve = (along / drawR) ** 1.55 * drawR * 0.16
      const sway = Math.sin(markPhase) * 0.045 * along
      const spread = (6 + u * 34) * unit
      const across = curve - sway + (Math.sin(k * 12.9898) * 0.65 + Math.cos(k * 7.233) * 0.35) * spread
      const [x, y] = tailPt(along, across)
      const fade = (1 - u) ** 1.2
      f.put(x, y, fade * (dark ? 0.56 : 0.52))
    }

    // 2. Crisp straight pixel-dotted Type-I ion tail shooting directly anti-solar behind the nucleus.
    const ionPts: OrbitTrail['points'] = []
    for (let k = 0; k <= 52; k++) {
      const u = k / 52
      const along = drawR * 0.82 + u * tailLen * 1.05
      const [ix, iy] = tailPt(along, 0)
      ionPts.push({ x: ix, y: iy, s: 1, hidden: false })
    }
    trails.push({ points: ionPts, online: true, active: false, subtle: true })

    // 3. Open hyperbolic/parabolic orbital path curving gently through the comet's head;
    //    devices sit as orbital stations along the curve with long fading trails behind them.
    const pathSpan = Math.min(room.x * 1.65, room.y * 1.65, 560 * unit)
    const pathTilt = light + Math.PI * 0.18
    const cosP = Math.cos(pathTilt), sinP = Math.sin(pathTilt)
    const orbitPt = (t: number): [number, number] => {
      const s = (t - 0.5) * 2 // [-1, 1]
      const lx = s * pathSpan * 0.52
      const ly = (s * s) * pathSpan * 0.22
      return [hx + lx * cosP - ly * sinP, hy + lx * sinP + ly * cosP]
    }
    const spots = [0.14, 0.86, 0.32, 0.70, 0.94, 0.22, 0.62, 0.40]
    devices.forEach((dev, i) => {
      const spot = spots[i % spots.length] + Math.floor(i / spots.length) * 0.03
      const [x, y] = orbitPt(spot)
      place(i, x, y)
      const pts: OrbitTrail['points'] = []
      for (let k = 0; k <= 52; k++) {
        const [tx, ty] = orbitPt(Math.max(0.02, spot - (k / 52) * 0.36))
        pts.push({ x: tx, y: ty, s: 1, hidden: false })
      }
      trails.push({ points: pts, online: dev.online, active: !!(dev.selected || dev.hovered) })
    })
    clearCoreR = drawR * 0.62
    // Keep the comet tail pure; show radial link only on selected/hovered station.
    linked = true
    stars.forEach((s, i) => {
      if (s.hidden || !(devices[i].selected || devices[i].hovered)) return
      const dx = s.x - hx, dy = s.y - hy, dist = Math.hypot(dx, dy)
      if (dist < 40) return
      const ux = dx / dist, uy = dy / dist
      vectorLinks.push({ ax: hx + ux * 26, ay: hy + uy * 26, bx: s.x - ux * (s.r + 14), by: s.y - uy * (s.r + 14), online: devices[i].online, active: true, phase: T * .24 + i * .31 })
    })
  } else if (body === 'constellation') {
    // Full-sky engraved celestial asterism: one luminous Alpha star at (cx, cy) (this computer),
    // surrounded by 4–5 well-separated secondary asterism stars (relaxation-spaced so they NEVER
    // clump on any seed) and the user's devices, all joined by a clean crossing-free MST.
    const alphaR = Math.max(11, R * 0.19)
    const pulse = 0.88 + 0.12 * Math.cos(markPhase * 2)
    // Luminous Bayer Alpha star at the centre (replaces the cramped mini-constellation mark).
    f.disc(cx, cy, alphaR * 2.4, (_dx, _dy, rr) => {
      if (rr < 1 / 2.4) return 0
      return gauss(rr - 1 / 2.4, 0.28) * 0.34 * pulse
    })
    f.disc(cx, cy, alphaR, (_dx, _dy, rr) => (1 - rr * rr * 0.72) * 0.96)
    extraCrosses.push({ x: cx, y: cy, r: Math.round(alphaR * 2.15), alpha: 0.72 })

    // Place 4–5 secondary asterism stars in distinct angular sectors with guaranteed minimum spacing.
    const secN = 4 + (d[3] % 2)
    const minBand = Math.max(R * 0.78, 42)
    const maxBand = Math.min(Math.max(R * 1.48, minBand + 24), Math.min(room.x, room.y) * 0.62)
    const secPts: { x: number; y: number; r: number }[] = []
    const baseAng = byte(5) * TAU
    for (let i = 0; i < secN; i++) {
      const sector = baseAng + (i / secN) * TAU + (byte(7 + i) - 0.5) * (TAU / secN) * 0.55
      const rad = minBand + byte(13 + i) * (maxBand - minBand)
      secPts.push({
        x: cx + Math.cos(sector) * rad,
        y: cy + Math.sin(sector) * rad,
        r: (i % 2 === 0 ? 4.4 : 3.4) * Math.max(0.85, Math.min(1.15, unit)),
      })
    }

    // Relaxation pass: enforce generous spacing between every pair of asterism stars & the Alpha star.
    const minSep = Math.max(46, R * 0.64)
    for (let pass = 0; pass < 6; pass++) {
      for (let i = 0; i < secPts.length; i++) {
        // Keep clear of the central Alpha star.
        const cdx = secPts[i].x - cx, cdy = secPts[i].y - cy, cd = Math.hypot(cdx, cdy)
        if (cd < minBand) {
          const a = cd > 1e-3 ? Math.atan2(cdy, cdx) : baseAng + i
          secPts[i].x = cx + Math.cos(a) * minBand
          secPts[i].y = cy + Math.sin(a) * minBand
        }
        // Keep clear of sibling asterism stars.
        for (let j = i + 1; j < secPts.length; j++) {
          const dx = secPts[j].x - secPts[i].x, dy = secPts[j].y - secPts[i].y
          const dist = Math.hypot(dx, dy)
          if (dist < minSep) {
            const push = (minSep - dist) * 0.52
            const ang = dist > 1e-3 ? Math.atan2(dy, dx) : (i + j)
            secPts[i].x -= Math.cos(ang) * push
            secPts[i].y -= Math.sin(ang) * push
            secPts[j].x += Math.cos(ang) * push
            secPts[j].y += Math.sin(ang) * push
          }
        }
      }
    }

    // Render crisp Bayer cores & subtle crosses on each spacious secondary asterism star.
    secPts.forEach((sp, idx) => {
      const tw = 0.86 + 0.14 * Math.cos(markPhase * 2 - (idx + 1) * TAU / (secN + 1))
      f.disc(sp.x, sp.y, sp.r * 2.2, (_dx, _dy, rr) => gauss(rr, 0.45) * 0.26 * tw)
      f.disc(sp.x, sp.y, sp.r, (_dx, _dy, rr) => (1 - rr * rr * 0.5) * 0.92)
      extraCrosses.push({ x: sp.x, y: sp.y, r: Math.round(sp.r * 2.2), alpha: 0.45 })
    })

    // Place device stars cleanly around the outer asterism shell.
    devices.forEach((_, i) => {
      const a = baseAng + 0.45 + (i / Math.max(1, n)) * TAU + (byte(19 + i) - 0.5) * 0.5
      const rad = 0.72 + 0.24 * byte(23 + i)
      const x = cx + Math.cos(a) * rad * Math.min(395 * unit, room.x)
      const y = cy + Math.sin(a) * rad * Math.min(265 * unit, room.y)
      place(i, x, y)
    })

    // Build a clean crossing-free Minimum Spanning Tree across Alpha + secondary stars + devices.
    type Node = { x: number; y: number; pad: number; online: boolean; active: boolean; kind: 'alpha' | 'sec' | 'dev'; idx: number }
    const nodes: Node[] = [
      { x: cx, y: cy, pad: alphaR + 12, online: true, active: !!o.centreSelected, kind: 'alpha', idx: -1 },
      ...secPts.map((sp, i) => ({ x: sp.x, y: sp.y, pad: sp.r + 8, online: false, active: false, kind: 'sec' as const, idx: i })),
      ...stars.filter(s => !s.hidden).map((s, i) => ({
        x: s.x, y: s.y, pad: s.r + 12, online: devices[i].online, active: !!(devices[i].selected || devices[i].hovered), kind: 'dev' as const, idx: i,
      })),
    ]
    const inTree = new Array(nodes.length).fill(false)
    inTree[0] = true
    const edges: [number, number][] = []
    for (let step = 1; step < nodes.length; step++) {
      let bestU = -1, bestV = -1, bestD = Infinity
      for (let u = 0; u < nodes.length; u++) {
        if (!inTree[u]) continue
        for (let v = 0; v < nodes.length; v++) {
          if (inTree[v]) continue
          const dd = Math.hypot(nodes[u].x - nodes[v].x, nodes[u].y - nodes[v].y)
          if (dd < bestD) { bestD = dd; bestU = u; bestV = v }
        }
      }
      if (bestU >= 0 && bestV >= 0) {
        inTree[bestV] = true
        edges.push([bestU, bestV])
      }
    }

    edges.forEach(([u, v], eIdx) => {
      const a = nodes[u], b = nodes[v]
      const dx = b.x - a.x, dy = b.y - a.y, dist = Math.hypot(dx, dy)
      if (dist <= a.pad + b.pad + 4) return
      const ux = dx / dist, uy = dy / dist
      const sx = a.x + ux * a.pad, sy = a.y + uy * a.pad
      const ex = b.x - ux * b.pad, ey = b.y - uy * b.pad
      const on = a.online || b.online
      const active = a.active || b.active
      if (hasVector) vectorLinks.push({ ax: sx, ay: sy, bx: ex, by: ey, online: on && (a.kind === 'dev' || b.kind === 'dev'), active, phase: T * .22 + eIdx * .23, strong: true })
      else f.path([[sx, sy], [ex, ey]], .6, on ? 0 : 4, 4)
    })

    stars.forEach((s, i) => {
      if (!s.hidden) extraCrosses.push({ x: s.x, y: s.y, r: Math.round(s.r * 1.45), alpha: devices[i].online ? 0.5 : 0.28 })
    })
    linked = true
    clearCoreR = 0
  } else {
    // eclipse: dramatic totality with delicate Bayer radial coronal streamers tapering
    // directly from the central corona into deep space, and light beads tracing long coronal arcs.
    const streamerCount = 6 + (d[4] % 3)
    const maxLen = Math.min(245 * unit, room.x * 0.92, room.y * 0.92)
    for (let sIdx = 0; sIdx < streamerCount; sIdx++) {
      const sa = light + (sIdx / streamerCount) * TAU + (byte(7 + sIdx) - 0.5) * 0.25
      const len = maxLen * (0.62 + 0.38 * ((sIdx % 2 === 0) ? 1 : 0.65))
      for (let r = drawR * 0.55; r < len; r += 2.2) {
        const u = (r - drawR * 0.55) / (len - drawR * 0.55)
        const halfW = (1 - u) ** 1.35 * 14 * unit + 1.5
        const stepsW = Math.max(1, Math.ceil(halfW / 2))
        for (let w = -stepsW; w <= stepsW; w++) {
          const off = (w / stepsW) * halfW
          const rx = cx + Math.cos(sa) * r - Math.sin(sa) * off
          const ry = cy + Math.sin(sa) * r + Math.cos(sa) * off
          const radialFade = (1 - u) ** 1.4
          const lateralFade = Math.exp(-((off / Math.max(1, halfW)) ** 2) * 2.2)
          f.put(rx, ry, radialFade * lateralFade * (dark ? 0.42 : 0.38))
        }
      }
    }

    // Subtle diamond-ring bead glint at the active edge of totality.
    const beadX = cx - Math.cos(light) * drawR * 0.36
    const beadY = cy - Math.sin(light) * drawR * 0.36
    extraCrosses.push({ x: beadX, y: beadY, r: 9, alpha: 0.62 })

    // Devices orbit as coronal light beads with long graceful fading arc trails (no chunky outer tire!).
    const ring = Math.max(minClear * 1.06, Math.min(220 * unit, room.x * 0.88, room.y * 0.88))
    devices.forEach((dev, i) => {
      const a = light + i * TAU / Math.max(1, n) + T * .08
      place(i, cx + Math.cos(a) * ring, cy + Math.sin(a) * ring)
      const pts: OrbitTrail['points'] = []
      const steps = 72
      const span = dev.online ? Math.PI * 1.15 : Math.PI * 0.92
      for (let k = 0; k <= steps; k++) {
        const wa = a - (k / steps) * span
        pts.push({ x: cx + Math.cos(wa) * ring, y: cy + Math.sin(wa) * ring, s: 1, hidden: false })
      }
      trails.push({ points: pts, online: dev.online, active: !!(dev.selected || dev.hovered) })
    })
    clearCoreR = drawR * 0.42
  }

  // Quiet radial telemetry links from this computer to each device (stronger when selected/hovered).
  if (!linked) stars.forEach((s, i) => {
    if (s.hidden) return
    const dev = devices[i]
    const dx = s.x - cx, dy = s.y - cy, dist = Math.hypot(dx, dy)
    const startPad = drawR * 0.68
    const endPad = s.r + (dev.selected || dev.hovered ? 14 : 10)
    if (dist < startPad + endPad + 12) return
    const ux = dx / dist, uy = dy / dist
    const ax = cx + ux * startPad, ay = cy + uy * startPad
    const bx = s.x - ux * endPad, by = s.y - uy * endPad
    if (hasVector) {
      vectorLinks.push({ ax, ay, bx, by, online: dev.online, active: !!(dev.selected || dev.hovered), phase: T * .24 + i * .31 })
    } else {
      f.path([[ax, ay], [bx, by]], dev.online ? .5 : .32, dev.online ? 0 : 5, dev.online ? 0 : 5)
    }
  })

  if (clearCoreR > 0) f.clear(cx, cy, clearCoreR)

  // Paint online device Bayer spheres with a clean, airy halftone aura (no cluttered overlapping rings).
  stars.forEach((s, i) => {
    if (s.hidden) return
    const dev = devices[i]
    f.clear(s.x, s.y, s.r * 2.0)
    if (dev.online) {
      const la = body === 'moon' ? light : Math.atan2(cy - s.y, cx - s.x), lx = Math.cos(la), ly = Math.sin(la)
      f.disc(s.x, s.y, s.r * 1.95, (_x, _y, rr) => (rr < 1 / 1.95 ? 0 : gauss(rr - 1 / 1.95, .2) * (dev.selected ? .28 : .2)))
      f.disc(s.x, s.y, s.r, (dx, dy, rr) => {
        const nz = Math.sqrt(Math.max(0, 1 - rr * rr)), lit = Math.max(0, (dx * lx + dy * ly + nz * .6) / Math.hypot(1, .6))
        return Math.max(dark ? .14 + .86 * lit : .14 + .84 * (1 - lit) ** 1.3, rr > .85 ? .84 : 0)
      })
    } else if (!hasVector) {
      const pts: [number, number][] = Array.from({ length: 49 }, (_, k) => [s.x + Math.cos(k / 48 * TAU) * s.r, s.y + Math.sin(k / 48 * TAU) * s.r])
      f.path(pts, .9, 3, 3)
    }
  })

  // 1. Calm steady background pinpoint stars (zero static dartboard circles, zero flickering).
  if (hasVector) {
    ctx.save()
    ctx.fillStyle = color
    for (const s of bgDots) {
      if (s.cross) {
        drawPixelStarCross(ctx, s.x, s.y, 4, color, s.alpha)
      } else {
        ctx.globalAlpha = s.alpha
        ctx.fillRect(Math.round(s.x), Math.round(s.y), s.size, s.size)
      }
    }
    // Crisp engraved barycenter crosshair for binary pair only.
    if (body === 'binary') {
      ctx.globalAlpha = dark ? 0.42 : 0.4
      const rx = Math.round(cx), ry = Math.round(cy)
      ctx.fillRect(rx - 3, ry, 7, 1)
      ctx.fillRect(rx, ry - 3, 1, 7)
    }
    ctx.restore()
  }

  // 2. Bayer halftone field (spiral arms, tidal bridge, comet dust, eclipse streamers, online spheres).
  // While the sky opens, ink arrives as dots along a front moving out from the centre,
  // and each device star fills in on its own turn.
  const reveal = clamp(o.reveal ?? 1), front = 150
  const reach = (1 - (1 - reveal) ** 2) * (Math.hypot(o.width, o.height) / 2 + front)
  const lit = devices.map((_, i) => clamp(o.lit?.(i) ?? 1))
  const opening = reveal < 1 || lit.some(k => k < 1)
  const shown = (x: number, y: number) => {
    let k = clamp((reach - Math.hypot(x - cx, y - cy)) / front)
    stars.forEach((s, i) => { if (lit[i] < 1 && Math.hypot(x - s.x, y - s.y) < s.r * 2) k *= lit[i] })
    return k
  }
  f.paint(ctx, color, opening ? shown : undefined)

  // 3. Long fading pixel-dot orbital trails, quiet telemetry links, clean device markers & corner brackets.
  if (hasVector) {
    for (const trail of trails) {
      drawFadingTrail(ctx, trail, stars, color, dark)
    }

    ctx.save()
    for (const link of vectorLinks) {
      const spacing = link.online ? 5 : 8.5
      const dot = link.active ? 1.45 : (link.online ? 1.15 : 1.0)
      const alpha = link.strong
        ? (link.active ? 0.62 : (link.online ? 0.38 : 0.24))
        : link.online
          ? (link.active ? 0.54 : (dark ? 0.22 : 0.22))
          : (link.active ? 0.4 : (dark ? 0.14 : 0.14))
      drawDotLine(ctx, link.ax, link.ay, link.bx, link.by, spacing, dot, color, alpha)

      if (link.online && time > 0) {
        for (let pIdx = 0; pIdx < 2; pIdx++) {
          const u = (link.phase + pIdx * 0.5) % 1
          const sx = link.ax + (link.bx - link.ax) * u
          const sy = link.ay + (link.by - link.ay) * u
          const edgeFade = Math.sin(u * Math.PI)
          ctx.fillStyle = color
          ctx.globalAlpha = edgeFade * (link.active ? 0.88 : 0.58)
          const sz = link.active ? 3.0 : 2.4
          ctx.fillRect(Math.round(sx) - sz / 2, Math.round(sy) - sz / 2, sz, sz)
        }
      }
    }
    ctx.restore()

    for (const c of extraCrosses) {
      drawPixelStarCross(ctx, c.x, c.y, c.r, color, c.alpha)
    }

    // Per-device clean markers & snapping zero-radius corner brackets (no cluttered multi-rings).
    stars.forEach((s, i) => {
      if (s.hidden) return
      const dev = devices[i]
      if (!dev.online) {
        drawDotRing(ctx, s.x, s.y, s.r, 4.8, 1.35, color, dev.selected ? 0.86 : (dark ? 0.58 : 0.56))
        ctx.save()
        ctx.fillStyle = color
        ctx.globalAlpha = dev.selected ? 0.8 : 0.48
        ctx.fillRect(Math.round(s.x) - 1, Math.round(s.y) - 1, 2, 2)
        ctx.restore()
      }

      if (dev.selected || dev.hovered) {
        const snap = o.selectFlash && o.selectFlash.key === s.key
          ? (1 - clamp(o.selectFlash.progress)) ** 3 * 10
          : 0
        drawBrackets(ctx, s.x, s.y, s.r + 3, color, !!dev.selected, snap)
      }
    })

    if (o.centreSelected || o.centreHovered) {
      const snap = o.selectFlash && o.centreSelected
        ? (1 - clamp(o.selectFlash.progress)) ** 3 * 12
        : 0
      drawBrackets(ctx, cx, cy, drawR * 0.78, color, !!o.centreSelected, snap)
    }
  }

  // The fine lines and markers above follow the same front as the dots.
  if (opening && hasVector) {
    ctx.save()
    if (reveal < 1) {
      ctx.globalCompositeOperation = 'destination-in'
      const edge = ctx.createRadialGradient(cx, cy, Math.max(0, reach - front), cx, cy, Math.max(1, reach))
      edge.addColorStop(0, '#000')
      edge.addColorStop(1, 'transparent')
      ctx.fillStyle = edge
      ctx.fillRect(0, 0, o.width, o.height)
    }
    ctx.globalCompositeOperation = 'destination-out'
    ctx.fillStyle = '#000'
    stars.forEach((s, i) => {
      if (s.hidden || lit[i] >= 1 || devices[i].online) return
      ctx.globalAlpha = 1 - lit[i]
      ctx.beginPath()
      ctx.arc(s.x, s.y, s.r * 2, 0, TAU)
      ctx.fill()
    })
    ctx.restore()
  }

  if (o.ripple && hasVector) {
    const p = clamp(o.ripple.progress), out = 1 - (1 - p) ** 3
    const star = stars.find(s => s.key === o.ripple!.key && !s.hidden)
    const from = star ? { x: star.x, y: star.y, r: star.r + 6 } : o.ripple.key === o.centreKey ? { x: cx, y: cy, r: drawR } : null
    if (from) for (const [lag, strength] of [[0, .95], [.25, .55]]) {
      const q = clamp((out - lag) / (1 - lag))
      if (q > 0 && q < 1) drawDotRing(ctx, from.x, from.y, from.r + q * 48, 6, 1.9, color, strength * (1 - q) ** .7)
    }
  }

  // 4. Hero central celestial mark drawn clean at high lithographic Bayer resolution
  //    (constellation draws its own spacious Alpha star + relaxed asterism directly above).
  if (body !== 'constellation') {
    // With a cache the mark's phase steps at 30 per second (the sky's frame
    // rate), so its 9-second loop repeats exactly and each step is computed once.
    const phase = o.markCache ? Math.round(markPhase / TAU * MARK_STEPS) % MARK_STEPS * TAU / MARK_STEPS : markPhase
    drawIdentityMark(ctx, cx, cy, drawR, d, color, { phase, dark, grid: Math.round(drawR * 2 / 1.65), clean: true, cache: o.markCache, gather: reveal })
  }
  return stars
}
