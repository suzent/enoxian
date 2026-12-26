/**
 * A person's mark, drawn the way Circle marks are: density fields printed on a
 * 64-cell Bayer grid of small square ink dots, in one colour.
 *
 * It reads the same digest as Suzent's star-chart avatar (sha256("sky" + key)),
 * and the same byte picks the same celestial body, so one key shows the same
 * kind of body in both apps; enoxian draws it in its own dot language.
 * A fine dotted rim sets people apart from Circles, which have none.
 *
 * Shading follows the ink: on a light theme ink is shadow, on a dark theme ink
 * is light, so a lit face stays lit in both. Each body moves in its own way
 * (a moon changes phase, a comet's tail streams, two stars orbit), always over
 * one cycle of `phase` from 0 to 2π, where 0 is the mark at rest.
 */

import { clamp01, speck } from './halftone'

export const IDENTITY_BODIES = ['planet', 'moon', 'sun', 'galaxy', 'comet', 'constellation', 'eclipse', 'binary'] as const
export type IdentityBody = typeof IDENTITY_BODIES[number]

export interface MarkOptions {
  /** 0 is loose dots around the mark, 1 the finished mark. Each dot flies to its own place. */
  gather?: number
  /** Where the mark is in its motion cycle, in radians; 0 is at rest. */
  phase?: number
  /** True when the ink is light on a dark ground. */
  dark?: boolean
  /** Dots across the mark when drawn; 64 unless set. A big mark needs more so its dots stay fine. */
  grid?: number
  /** Whether to include the dotted outer rim (true by default). */
  rim?: boolean
  /** Omit the small-avatar dotted rim and inner noise specks when framed by the full sky. */
  clean?: boolean
  /** Remember which dots each frame inks, so a mark that loops through the same
   *  phases (the star map's centre) is computed once per phase, not every frame. */
  cache?: MarkFrameCache
}

/** Dots inked per (grid, theme, phase), for one digest, as cell indices. See
 *  `MarkOptions.cache`. A frame is a few KB; one 9-second loop of the star map
 *  at 30 fps is 270 of them. */
export class MarkFrameCache {
  private frames = new Map<string, Uint32Array>()
  private digest: Uint8Array | null = null
  constructor(private readonly limit = 400) {}
  get(digest: Uint8Array, key: string, make: () => Uint32Array): Uint32Array {
    if (digest !== this.digest) { this.frames.clear(); this.digest = digest }
    let frame = this.frames.get(key)
    if (!frame) {
      if (this.frames.size >= this.limit) this.frames.clear()
      frame = make()
      this.frames.set(key, frame)
    }
    return frame
  }
}

const GRID = 64
const BAYER = [0, 8, 2, 10, 12, 4, 14, 6, 3, 11, 1, 9, 15, 7, 13, 5]
const TAU = Math.PI * 2

/** The body this digest draws; the same rule Suzent uses (last byte, mod 8). */
export function identityBody(digest: Uint8Array): IdentityBody {
  return IDENTITY_BODIES[digest[31] % IDENTITY_BODIES.length]
}

const byte = (d: Uint8Array, i: number) => d[i % d.length] / 255
const gauss = (x: number, w: number) => Math.exp(-(x * x) / (w * w))
const wrap = (a: number) => Math.atan2(Math.sin(a), Math.cos(a))
const clamp = (x: number) => Math.max(0, Math.min(1, x))
const smooth = (e0: number, e1: number, x: number) => { const t = clamp((x - e0) / (e1 - e0)); return t * t * (3 - 2 * t) }

/** Ink for a surface lit by `lit` in [0, 1]: shadow on light themes, light on dark ones. */
const surface = (lit: number, dark: boolean) => dark ? .04 + .82 * lit ** 1.15 : .06 + .82 * (1 - lit) ** 1.35

/** Unit normal of a sphere at (u, v), or null outside it. */
function normal(u: number, v: number, cx: number, cy: number, r: number): [number, number, number] | null {
  const x = (u - cx) / r, y = (v - cy) / r, q = x * x + y * y
  return q > 1 ? null : [x, y, Math.sqrt(1 - q)]
}

/** Lambert light on a normal from a direction in the picture plane, `lift` towards the viewer. */
function lambert(n: [number, number, number], angle: number, lift = .55): number {
  const lx = Math.cos(angle), ly = Math.sin(angle), len = Math.hypot(1, lift)
  return Math.max(0, (n[0] * lx + n[1] * ly + n[2] * lift) / len)
}

const EYE = 2.4 // how far the viewer stands, in mark radii; nearer means stronger perspective

/** A point (x, y) on a disc tilted by `lean` away from the viewer, as seen in perspective. */
function project(x: number, y: number, lean: number) {
  const z = y * Math.sin(lean), scale = EYE / (EYE - z)
  return { x: x * scale, y: y * Math.cos(lean) * scale, z, scale }
}

/** The point on that tilted disc that the viewer sees at (u, v); inverse of `project`. */
function plane(u: number, v: number, lean: number) {
  const c = Math.cos(lean), sn = Math.sin(lean), depth = c * EYE + v * sn
  if (depth < .05) return { x: 99, y: -99, scale: .01 } // past the disc's horizon
  const y = v * EYE / depth, scale = EYE / (EYE - y * sn)
  return { x: u / scale, y, scale }
}

/** The dotted silhouette edge that keeps a sphere's night side visible. */
const limb = (n: [number, number, number]) => smooth(.25, .08, n[2]) * .75

function segment(u: number, v: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax, dy = by - ay, t = clamp(((u - ax) * dx + (v - ay) * dy) / (dx * dx + dy * dy))
  return Math.hypot(u - ax - t * dx, v - ay - t * dy)
}

/** Ink density in [0, 1] at (u, v), both in [-1, 1]. */
export function identityDensity(digest: Uint8Array, u: number, v: number, options: MarkOptions = {}): number {
  const d = digest, body = identityBody(d), p = options.phase ?? 0, dark = !!options.dark
  const light = byte(d, 1) * TAU, tilt = (byte(d, 2) - .5) * 1.1
  const r = Math.hypot(u, v), a = Math.atan2(v, u)
  // Coordinates turned by the body's tilt, for rings and orbits.
  const tu = u * Math.cos(tilt) + v * Math.sin(tilt), tv = -u * Math.sin(tilt) + v * Math.cos(tilt)
  let k = 0

  if (body === 'planet') {
    // A banded globe that spins (a storm crosses its face) inside a ring with a
    // gap; a small moon circles on the ring's plane and passes behind the globe.
    const R = .34 + byte(d, 3) * .08, squash = .26
    const n = normal(tu, tv, 0, 0, R)
    const ringR = Math.hypot(tu, tv / squash) / R
    const ring = (ringR > 1.4 && ringR < 2.05 && Math.abs(ringR - 1.72) > .07) ? (ringR < 1.72 ? .62 : .45) : 0
    if (n) {
      const lit = lambert(n, light - tilt)
      const band = .5 + .5 * Math.sin(n[1] * 7 + byte(d, 4) * 6)
      let ink = surface(lit * (.82 + .18 * band), dark)
      const lon = Math.atan2(n[0], n[2]) - p * 2 - byte(d, 5) * TAU, lat = n[1] - (byte(d, 6) - .5) * .8
      if (Math.cos(lon) > 0 && gauss(wrap(lon), .32) * gauss(lat, .12) > .45) ink = dark ? Math.max(ink, .55) : Math.max(ink, .7)
      k = Math.max(ink, limb(n))
      if (tv > 0 && ring) k = Math.max(k * .35, ring) // the near half of the ring crosses the globe
    } else if (ring) k = ring
    const m = byte(d, 7) * TAU + p, mx = Math.cos(m) * R * 2.35, my = Math.sin(m) * R * 2.35 * squash
    const behind = Math.sin(m) < 0 && Math.hypot(mx, my) < R
    if (!behind && Math.hypot(tu - mx, tv - my) < .05) k = 1
  } else if (body === 'moon') {
    // Real phases: lit from the side by the sun, the terminator sweeps as it waxes and wanes.
    const R = .5, phaseAngle = .7 + byte(d, 3) * .8 + .6 * Math.sin(p)
    const n = normal(u, v, 0, 0, R)
    if (n) {
      const sx = Math.cos(light) * Math.sin(phaseAngle), sy = Math.sin(light) * Math.sin(phaseAngle), sz = Math.cos(phaseAngle)
      let lit = Math.max(0, n[0] * sx + n[1] * sy + n[2] * sz)
      for (let i = 0; i < 4; i++) {
        const cx = (byte(d, 4 + i) - .5) * .62, cy = (byte(d, 9 + i) - .5) * .62, cr = .05 + byte(d, 14 + i) * .05
        const dc = Math.hypot(u - cx, v - cy)
        if (dc < cr) lit *= dc > cr * .65 ? .55 : .85 // a crater's rim reads darker than its floor
      }
      k = Math.max(surface(lit, dark), limb(n))
    }
  } else if (body === 'sun') {
    // A granular disc whose alternate rays breathe in and out.
    const core = .27 + byte(d, 3) * .05, rays = 2 * (4 + (d[4] % 3))
    if (r < core) {
      const g = Math.sin(u * 37 + byte(d, 5) * 9) * Math.sin(v * 41 + byte(d, 6) * 9) + .5 * Math.sin((u + v) * 23 - p * 2)
      k = r > core - .05 ? 1 : .72 + .14 * g // granulation that churns
    }
    else {
      const i = Math.round((a - light) / TAU * rays), spoke = wrap(a - light - i / rays * TAU)
      const long = (i % 2 === 0 ? .5 : .3) * (1 + .22 * Math.sin(p * 2 + (i % 2) * Math.PI))
      const along = (r - core) / long
      k = along < 1 ? gauss(spoke * r, .03 + .02 * (1 - along)) * (1 - along * .6) : 0
      k = Math.max(k, gauss(r - core, .045) * .5)
    }
  } else if (body === 'galaxy') {
    // A spiral disc tilted away from the viewer and seen in perspective: the
    // near side is larger and brighter, the far side smaller and fainter, and
    // the near rim of the disc crosses in front of the bulge as a dust lane.
    // The arms turn one symmetry step per cycle.
    const lean = Math.acos(.45 + byte(d, 5) * .35)
    const g = plane(tu, tv, lean), gr = Math.hypot(g.x, g.y), ga = Math.atan2(g.y, g.x)
    const arms = 2 + (d[3] % 2), wind = 2.4 + byte(d, 4) * 1.2
    const spiral = wrap((ga - wind * Math.log(gr + .06) - light - p / arms) * arms) / arms
    const near = .7 + .3 * (g.scale - .7) / .6 // distance fades the far side
    let disc = gauss(spiral, .34 - gr * .14) * clamp(1 - gr / .92) * .9 * near
    // Knots of star formation, the same on every arm, so one arm step per cycle
    // brings the galaxy back to how it started; nearer knots look bigger.
    for (let i = 0; i < 2 * arms; i++) {
      const t = .25 + byte(d, 10 + Math.floor(i / arms)) * .55, ka = light + p / arms + wind * Math.log(t + .06) + (i % arms) * TAU / arms
      const kn = project(Math.cos(ka) * t, Math.sin(ka) * t, lean)
      if (Math.hypot(tu - kn.x, tv - kn.y) < .028 * kn.scale) disc = Math.max(disc, .95 * near)
    }
    const bulge = gauss(r, .15 + .012 * Math.sin(p * 2)) * .95
    const lane = g.y > 0 && gr < .3 ? gauss(gr - .2, .05) : 0 // the near rim passes in front of the bulge
    k = Math.max(disc, bulge * (1 - lane * .75))
  } else if (body === 'comet') {
    // A lit nucleus in a glowing coma; the tail points away from the sun and streams.
    const hx = Math.cos(light) * .32, hy = Math.sin(light) * .32
    const tx = u - hx, ty = v - hy, along = -(tx * Math.cos(light) + ty * Math.sin(light))
    const across = -tx * Math.sin(light) + ty * Math.cos(light)
    const curve = across - along * along * .22 // the dust tail bends; the ion tail stays straight
    const n = normal(u, v, hx, hy, .12)
    if (n) k = Math.max(surface(lambert(n, light), dark), limb(n))
    else {
      const coma = gauss(Math.hypot(tx, ty) - .1, .1) * .9
      const sway = Math.sin(p) * .05 * along // the tail swings a little as the comet turns
      const flow = .78 + .22 * Math.sin(along * 18 - p * 4) // knots stream away from the head
      const dust = along > 0 ? gauss(curve - sway, .06 + along * .2) * clamp(1 - along / 1.15) ** .7 * flow : 0
      const ion = along > 0 ? gauss(across, .02 + along * .015) * clamp(1 - along / 1.3) * (.6 + .4 * Math.sin(along * 26 - p * 6)) : 0
      k = Math.max(coma, dust, ion)
    }
  } else if (body === 'constellation') {
    // Stars joined by a line that is drawn afresh each cycle; each star twinkles in turn.
    const n = 5 + (d[3] % 2)
    const pts = Array.from({ length: n }, (_, i) => [(byte(d, 5 + i) - .5) * 1.25, (byte(d, 13 + i) - .5) * 1.25] as const)
    const lengths = pts.slice(1).map((q, i) => Math.hypot(q[0] - pts[i][0], q[1] - pts[i][1]))
    const total = lengths.reduce((x, y) => x + y, 0)
    // The line wipes from the first star and draws itself back in, star by star.
    const drawn = total * smooth(0, 1, .5 + .5 * Math.cos(p))
    let start = 0
    for (let i = 0; i < n; i++) {
      const [x, y] = pts[i], twinkle = .5 + .5 * Math.cos(p * 2 - i * TAU / n)
      if (Math.hypot(u - x, v - y) < (i === 0 ? .075 : .05) * (.75 + .25 * twinkle)) k = 1
      if (i) {
        const len = lengths[i - 1], shown = clamp((drawn - start) / len)
        const [ax, ay] = pts[i - 1], bx = ax + (x - ax) * shown, by = ay + (y - ay) * shown
        if (shown > 0 && segment(u, v, ax, ay, bx, by) < .02) k = Math.max(k, .6)
        start += len
      }
    }
  } else if (body === 'eclipse') {
    // Totality at rest; the moon slides off and back, a bright bead appears at
    // the edge and the corona dims while the sun shows.
    const R = .34, slide = .5 - .5 * Math.cos(p), mx = Math.cos(light) * slide * .16, my = Math.sin(light) * slide * .16
    // The sun and its corona give off light, so they are ink in both themes,
    // like the sun body; the moon is a hole with only a faint edge.
    const dm = Math.hypot(u - mx, v - my), inMoon = dm < R
    const corona = (gauss(r - R, .13) * (.7 + .25 * Math.cos(a - light)) + gauss(wrap((a - light) * 6) / 6, .05) * clamp(1 - (r - R) / .5) * .55) * (1 - slide * .55)
    if (inMoon) k = dm > R - .03 ? .3 : 0
    else if (r < R) k = .85
    else k = corona
    const bead = gauss(Math.hypot(u + Math.cos(light) * R, v + Math.sin(light) * R), .08) * slide
    k = Math.max(k, bead)
  } else {
    // Two stars of different mass orbit their common centre in a plane tilted
    // away from the viewer, seen in perspective: the star coming towards us
    // grows and brightens and passes in front, the receding one shrinks and dims.
    const lean = Math.acos(.35 + byte(d, 5) * .25), reach = .5, q = (d[7] % 2) * Math.PI + p // side by side at rest
    const at = (t: number, share: number) => project(Math.cos(t) * reach * share, Math.sin(t) * reach * share, lean)
    const A = at(q, .38), B = at(q + Math.PI, .92)
    const star = (s: { x: number; y: number; scale: number }, rad: number) => {
      const rr = Math.hypot(tu - s.x, tv - s.y) / (rad * s.scale), glow = .6 + .4 * (s.scale - .7) / .6
      return rr < 1 ? (.55 + .45 * (1 - rr * rr)) * glow : gauss(rr - 1, .45) * .35 * glow
    }
    const sa = star(A, .17), sb = star(B, .105)
    const o = plane(tu, tv, lean), on = (share: number) => Math.abs(Math.hypot(o.x, o.y) - reach * share) < .02 * o.scale
    const dash = Math.floor((Math.atan2(o.y, o.x) + Math.PI) / TAU * 44) % 2 === 0
    const orbit = dash && (on(.92) || on(.38)) ? .35 + .3 * (o.scale - .7) / .6 : 0
    const [front, back] = A.z > B.z ? [sa, sb] : [sb, sa]
    k = front >= .5 ? front : Math.max(front, back, orbit)
  }

  if (!options.clean) {
    // Background stars that twinkle, then the dotted rim that marks a person.
    for (let i = 0; i < 5; i++) {
      const sx = (byte(d, 20 + i) - .5) * 1.5, sy = (byte(d, 25 + i) - .5) * 1.5
      const twinkle = .5 + .5 * Math.cos(p * (1 + (i % 3)))
      if (Math.hypot(sx, sy) > .6 && Math.hypot(u - sx, v - sy) < .018 + .017 * twinkle) k = Math.max(k, .45 + .55 * twinkle)
    }
    if (options.rim !== false && Math.abs(r - .94) < .025 && Math.floor((a + Math.PI) / TAU * 96) % 2 === 0) k = 1
  }
  return clamp(k)
}

/** Draw the mark into `ctx`, centred at (x, y) with radius `radius`, in `color`. */
export function drawIdentityMark(ctx: CanvasRenderingContext2D, x: number, y: number, radius: number, digest: Uint8Array, color: string, options: MarkOptions = {}) {
  const grid = Math.max(GRID, Math.round(options.grid ?? GRID)), half = grid / 2
  const cell = (radius * 2) / grid, dot = Math.max(.6, cell * .82)
  const bodyOpts: MarkOptions = { ...options, rim: false, cache: undefined }
  const inked = () => {
    const on: number[] = []
    for (let iy = 0; iy < grid; iy++) for (let ix = 0; ix < grid; ix++) {
      const u = (ix - half + .5) / half, v = (iy - half + .5) / half
      if (u * u + v * v > 1) continue
      if (identityDensity(digest, u, v, bodyOpts) > (BAYER[(iy % 4) * 4 + ix % 4] + .5) / 16) on.push(iy * grid + ix)
    }
    return Uint32Array.from(on)
  }
  const on = options.cache
    ? options.cache.get(digest, `${grid}|${options.dark ? 1 : 0}|${options.clean ? 1 : 0}|${options.phase ?? 0}`, inked)
    : inked()
  const gather = options.gather ?? 1
  ctx.save()
  ctx.fillStyle = color
  for (const i of on) {
    const ix = i % grid, iy = (i - ix) / grid
    const u = (ix - half + .5) / half, v = (iy - half + .5) / half
    if (gather >= 1) { ctx.fillRect(x + u * radius - dot / 2, y + v * radius - dot / 2, dot, dot); continue }
    // Every dot leaves at its own moment and drifts in along its own bearing.
    const own = speck(ix, iy), k = clamp01((gather - own * .45) / .55)
    if (k <= 0) continue
    const away = (1 - k) ** 3 * radius * (.35 + .8 * speck(iy, ix)), bearing = Math.atan2(v, u) + (own - .5) * 1.6
    ctx.globalAlpha = Math.min(1, k * 2)
    ctx.fillRect(x + u * radius + Math.cos(bearing) * away - dot / 2, y + v * radius + Math.sin(bearing) * away - dot / 2, dot, dot)
  }
  ctx.globalAlpha = 1
  // Draw the dotted rim in polar coordinates so every dot stays crisp and
  // uniform at any mark size instead of turning into jagged Cartesian clusters.
  if (options.rim !== false) {
    const rimR = radius * .94
    const count = Math.max(48, Math.min(120, Math.round((TAU * rimR) / (dot * 5.2))))
    // While the mark gathers, the rim is drawn round from the top.
    for (let i = 0; i < count * gather; i++) {
      const a = (i / count) * TAU - (gather < 1 ? TAU / 4 : 0)
      ctx.fillRect(x + Math.cos(a) * rimR - dot / 2, y + Math.sin(a) * rimR - dot / 2, dot, dot)
    }
  }
  ctx.restore()
}

/** Whether a CSS colour is light, i.e. the ink of a dark theme. */
export function isLightInk(color: string): boolean {
  const m = color.match(/\d+(\.\d+)?/g)
  if (color.startsWith('#')) {
    const h = color.length === 4 ? color.slice(1).split('').map(c => c + c).join('') : color.slice(1, 7)
    const [r, g, b] = [0, 2, 4].map(i => parseInt(h.slice(i, i + 2), 16))
    return .3 * r + .59 * g + .11 * b > 128
  }
  if (!m || m.length < 3) return false
  return .3 * +m[0] + .59 * +m[1] + .11 * +m[2] > 128
}
