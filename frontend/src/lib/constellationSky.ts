/**
 * My constellation's sky: the user's mark at the centre and each of their
 * other devices as a star around it, drawn in the same Bayer dots as the mark.
 *
 * How the devices sit and move follows the body the user's key draws, so the
 * sky reads as that body's system: planets orbit a sun, moons circle a ringed
 * planet, a moon's companions show phases, stars ride a galaxy's arms, a comet
 * passes stations along its path, a constellation is drawn line by line, beads
 * sit on an eclipse's corona and planets circle a binary pair.
 *
 * An online device is a small lit sphere with a faint glow; an offline one is a
 * dotted hollow ring on a dashed line. `time` is in seconds.
 */
import { drawIdentityMark, identityBody, type IdentityBody } from './identityMark'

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
  /** Whether the centre (this device) is the selected star. */
  centreSelected?: boolean
}

/** Ink densities on a grid of cells, painted as Bayer dots at the end. */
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
  paint(ctx: CanvasRenderingContext2D, color: string) {
    const dot = CELL * .78
    ctx.fillStyle = color
    for (let j = 0; j < this.rows; j++) for (let i = 0; i < this.cols; i++) {
      const k = this.buf[j * this.cols + i]
      if (k > 0 && k > (BAYER[(j % 4) * 4 + i % 4] + .5) / 16) ctx.fillRect(i * CELL - dot / 2, j * CELL - dot / 2, dot, dot)
    }
  }
}

const circle = (x: number, y: number, r: number, n = 64): [number, number][] =>
  Array.from({ length: n + 1 }, (_, i) => [x + Math.cos(i / n * TAU) * r, y + Math.sin(i / n * TAU) * r])

/** A point on a disc tilted `lean` away from the viewer and turned by `tilt`, seen in mild perspective. */
function project(cx: number, cy: number, x: number, y: number, lean: number, tilt: number, depth: number) {
  const z = (y / depth) * Math.sin(lean) * .9, s = EYE / (EYE - z)
  const px = x * s, py = y * Math.cos(lean) * s
  return { x: cx + px * Math.cos(tilt) - py * Math.sin(tilt), y: cy + px * Math.sin(tilt) + py * Math.cos(tilt), z, s }
}

/** Draw the sky and return where each device's star is, for labels and clicks. */
export function drawSky(ctx: CanvasRenderingContext2D, o: SkyOptions): SkyStar[] {
  const { digest: d, devices, width: W, height: H, cx, cy, markR: R, time, dark, color } = o
  const body: IdentityBody = identityBody(d)
  const byte = (i: number) => d[i % d.length] / 255
  const light = byte(1) * TAU, tilt = (byte(2) - .5) * 1.1
  // Distances scale with the mark, so the sky keeps its shape at any size.
  const unit = R / 82, devR = 10 * Math.max(.8, Math.min(1.2, unit))
  const T = time * .6
  const f = new Field(W, H)
  const stars: SkyStar[] = []
  let linked = false
  // How far from the centre a star may sit and keep its label on the page.
  const room = { x: Math.max(R * 1.4, Math.min(cx, W - cx) - 70), y: Math.max(R * 1.4, Math.min(cy, H - cy) - 44) }

  // Background stars that twinkle.
  let seed = d[0] * 256 + d[1] + 1
  const rnd = () => { seed = (seed * 9301 + 49297) % 233280; return seed / 233280 }
  const count = Math.round(W * H / 2600)
  for (let i = 0; i < count; i++) {
    const x = rnd() * W, y = rnd() * H, b = .15 + rnd() * .5, ph = rnd() * TAU, speed = .6 + rnd(), big = rnd() < .12
    const twinkle = .55 + .45 * Math.cos(T * speed + ph)
    if (big) f.disc(x, y, 3.2, (_x, _y, rr) => (1 - rr) * b * 1.4 * twinkle)
    else f.put(x, y, b * twinkle)
  }

  const n = devices.length
  // Every star stays on the page, with room for its label, so it can be picked.
  const place = (i: number, x: number, y: number, s = 1, hidden = false) =>
    stars.push({ key: devices[i].key, x: Math.max(60, Math.min(W - 60, x)), y: Math.max(20, Math.min(H - 44, y)), r: devR * s, hidden })

  /** Devices on dotted orbits around the centre; inner ones go round faster. */
  const orbits = (radii: number[], lean: number, turn: number, speed: number, occlude = 0) => {
    // The inner orbit's near and far sides stay well clear of the mark.
    const roomy = Math.max(unit, (R * 2.4) / (radii[0] * unit * Math.cos(lean)) * unit)
    const wanted = radii.map(r => r * Math.min(roomy, unit * 2))
    // but every orbit stays on the page.
    const far = Math.max(...wanted.slice(0, Math.max(1, Math.min(n, wanted.length))))
    const fit = Math.min(1, (Math.min(cx, W - cx) - 24) / (far * 1.15), (Math.min(cy, H - cy) - 48) / (far * Math.cos(lean) * 1.35))
    const rs = wanted.map(r => r * fit), depth = Math.max(...rs) * 1.2
    for (const a of rs.slice(0, Math.max(1, Math.min(n, rs.length)))) {
      let prev: ReturnType<typeof project> | null = null
      for (let k = 0; k <= 360; k++) {
        const t = k / 360 * TAU, p = project(cx, cy, Math.cos(t) * a, Math.sin(t) * a, lean, turn, depth)
        const behind = occlude && p.z < 0 && Math.hypot(p.x - cx, p.y - cy) < occlude
        if (prev && !behind && k % 3 === 0) f.put(p.x, p.y, .3 + .25 * (p.s - .7) / .6)
        prev = p
      }
    }
    devices.forEach((_, i) => {
      const a = rs[i % rs.length], w = speed * (rs[0] / a) ** 1.5
      const ang = byte(10) * TAU + i * TAU / n + .5 + T * w * .25
      const p = project(cx, cy, Math.cos(ang) * a, Math.sin(ang) * a, lean, turn, depth)
      place(i, p.x, p.y, p.s, !!occlude && p.z < 0 && Math.hypot(p.x - cx, p.y - cy) < occlude)
    })
  }

  if (body === 'sun') orbits([215, 285, 355], 1, -.1, .9)
  else if (body === 'binary') orbits([200, 280, 350], 1.05, tilt * .5, 1)
  else if (body === 'planet') orbits([180, 260, 340], 1.3, tilt * .6, 1.2, R * .9)
  else if (body === 'moon') orbits([280], 1.15, -.1, .5)
  else if (body === 'galaxy') {
    // The galaxy's arms reach out past the mark; devices ride them as it turns.
    const lean = Math.acos(.45 + byte(5) * .35), arms = 2 + (d[3] % 2), wind = 2.4 + byte(4) * 1.2, rot = T * .06
    const reach = Math.min(250 * unit, room.x / 1.45, room.y / (1.45 * Math.cos(lean) + .2))
    for (let arm = 0; arm < arms; arm++) for (let t = .32; t < 1.45; t += .004) {
      const ang = light + rot + wind * Math.log(t + .06) + arm * TAU / arms
      for (let w = -2; w <= 2; w++) {
        if (Math.sin(t * 97 + arm * 13 + w * 7) * .5 + .5 <= .45) continue
        const rad = t * reach * (1 + w * .03), p = project(cx, cy, Math.cos(ang + w * .02) * rad, Math.sin(ang + w * .02) * rad, lean, tilt, reach * 1.4)
        f.put(p.x, p.y, (.18 + .3 * (p.s - .7) / .6) * clamp(1.5 - t) * (w === 0 ? 1.4 : .8))
      }
    }
    devices.forEach((_, i) => {
      const t = .82 + (i % 3) * .24, ang = light + rot + wind * Math.log(t + .06) + (i % arms) * TAU / arms + Math.floor(i / 3) * .9
      const p = project(cx, cy, Math.cos(ang) * t * reach, Math.sin(ang) * t * reach, lean, tilt, reach * 1.4)
      place(i, p.x, p.y, p.s)
    })
  } else if (body === 'comet') {
    // The comet's path is a long open curve; devices are stations along it and
    // dust streams back along the path behind the head.
    const span = Math.min(Math.max(W * 1.1, 700 * unit), room.x / .4)
    const path = (t: number): [number, number] => {
      const x = (t - .5) * span, y = 70 * unit - ((t - .5) * 2) ** 2 * 170 * unit
      return [cx + x * Math.cos(.18) - y * Math.sin(.18), cy + x * Math.sin(.18) + y * Math.cos(.18)]
    }
    f.path(Array.from({ length: 301 }, (_, i) => path(i / 300)), .35, 2, 6, -T * 30)
    for (let k = 0; k < 700; k++) {
      const along = ((k / 700) + T * .03) % 1, [x, y] = path(.5 - along * .42), spread = along * 22 * unit
      f.put(x + Math.sin(k * 12.9) * spread, y + Math.cos(k * 7.3) * spread, .55 * (1 - along))
    }
    const spots = [.14, .8, .66, .3, .9, .22, .58, .4]
    devices.forEach((_, i) => { const [x, y] = path(spots[i % spots.length] + Math.floor(i / spots.length) * .03); place(i, x, y) })
  } else if (body === 'constellation') {
    // Devices are the figure's stars, joined line by line, redrawn each cycle.
    const pts: [number, number][] = [[cx, cy]]
    devices.forEach((_, i) => {
      const a = byte(5) * TAU + i * 2.39996, rad = (230 + 90 * byte(13 + i)) / 320
      const x = cx + Math.cos(a) * rad * Math.min(416 * unit, room.x), y = cy + Math.sin(a) * rad * Math.min(272 * unit, room.y)
      pts.push([x, y]); place(i, x, y)
    })
    const drawn = clamp(((T * .35) % 1) / .6)
    for (let i = 1; i < pts.length; i++) {
      const shown = clamp(drawn * (pts.length - 1) - (i - 1))
      if (shown <= 0) break
      const [ax, ay] = pts[i === 1 ? 0 : i - 1], [bx, by] = pts[i]
      const off = !devices[i - 1].online || (i > 1 && !devices[i - 2].online)
      f.path([[ax, ay], [ax + (bx - ax) * shown, ay + (by - ay) * shown]], .6, off ? 4 : 0, 4)
    }
    linked = true
  } else {
    // eclipse: devices are beads of light on the corona.
    const ring = Math.min(220 * unit, room.x, room.y)
    f.disc(cx, cy, ring + 40 * unit, (dx, dy, rr) => gauss(rr * (ring + 40 * unit) - ring, 7) * (.38 + .2 * Math.cos(Math.atan2(dy, dx) * 5 + T * .5)))
    devices.forEach((_, i) => { const a = light + i * TAU / n + T * .08; place(i, cx + Math.cos(a) * ring, cy + Math.sin(a) * ring) })
  }

  // A line from this device to each of the others: solid if it is online.
  if (!linked) stars.forEach((s, i) => {
    if (s.hidden) return
    const on = devices[i].online
    f.path([[cx, cy], [s.x, s.y]], on ? .5 : .32, on ? 0 : 5, on ? 0 : 5)
  })

  f.clear(cx, cy, R + 4)
  if (o.centreSelected) f.path(circle(cx, cy, R + 10, 160), .75, 2, 3)
  stars.forEach((s, i) => {
    if (s.hidden) return
    const dev = devices[i]
    f.clear(s.x, s.y, s.r * 2.3)
    if (dev.online) {
      // Lit from the centre, a moon's companions from the sun's side.
      const la = body === 'moon' ? light : Math.atan2(cy - s.y, cx - s.x), lx = Math.cos(la), ly = Math.sin(la)
      f.disc(s.x, s.y, s.r * 2.2, (_x, _y, rr) => (rr < 1 / 2.2 ? 0 : gauss(rr - 1 / 2.2, .18) * .32))
      f.disc(s.x, s.y, s.r, (dx, dy, rr) => {
        const nz = Math.sqrt(Math.max(0, 1 - rr * rr)), lit = Math.max(0, (dx * lx + dy * ly + nz * .6) / Math.hypot(1, .6))
        return Math.max(dark ? .1 + .9 * lit : .12 + .85 * (1 - lit) ** 1.3, rr > .84 ? .8 : 0)
      })
    } else f.path(circle(s.x, s.y, s.r, 48), .9, 3, 3)
    if (dev.selected) f.path(circle(s.x, s.y, s.r + 9, 72), .75, 2, 3)
  })

  f.paint(ctx, color)
  drawIdentityMark(ctx, cx, cy, R, d, color, { phase: (time * TAU / 9) % TAU, dark, grid: Math.round(R * 2 / 2.4) })
  return stars
}
