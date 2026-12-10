/**
 * A person's mark, drawn the way Circle marks are: density fields printed on a
 * 64-cell Bayer grid of small square ink dots, in one colour.
 *
 * It reads the same digest as Suzent's star-chart avatar (sha256("sky" + key)),
 * and the same byte picks the same celestial body, so one key shows the same
 * kind of body in both apps; enoxian draws it in its own dot language.
 * A fine dotted rim sets people apart from Circles, which have none.
 */

export const IDENTITY_BODIES = ['planet', 'moon', 'sun', 'galaxy', 'comet', 'constellation', 'eclipse', 'binary'] as const
export type IdentityBody = typeof IDENTITY_BODIES[number]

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

/** Shading of a ball lit from `light`: dark on the far side, as Circle orbs are. */
function ball(u: number, v: number, cx: number, cy: number, r: number, light: number): number {
  const nx = (u - cx) / r, ny = (v - cy) / r, q = nx * nx + ny * ny
  if (q > 1) return -1
  const nz = Math.sqrt(1 - q)
  const lx = Math.cos(light) * .65, ly = Math.sin(light) * .65, lz = .85
  const lit = Math.max(0, (nx * lx + ny * ly + nz * lz) / Math.hypot(lx, ly, lz))
  return .1 + .85 * (1 - lit) ** 1.3
}

/** Distance from (u, v) to the segment a–b. */
function segment(u: number, v: number, ax: number, ay: number, bx: number, by: number): number {
  const dx = bx - ax, dy = by - ay, t = Math.max(0, Math.min(1, ((u - ax) * dx + (v - ay) * dy) / (dx * dx + dy * dy)))
  return Math.hypot(u - ax - t * dx, v - ay - t * dy)
}

/**
 * Ink density in [0, 1] at (u, v), both in [-1, 1]. `turn` (radians) animates
 * the mark: the light swings round, a galaxy spins, rays and the rim rotate,
 * stars twinkle. At 0 it is the mark at rest.
 */
export function identityDensity(digest: Uint8Array, u: number, v: number, turn = 0): number {
  const d = digest, body = identityBody(d)
  const light = byte(d, 1) * TAU + turn, tilt = (byte(d, 2) - .5) * 1.2
  const r = Math.hypot(u, v), a = Math.atan2(v, u)
  let k = 0

  if (body === 'planet') {
    const R = .38 + byte(d, 3) * .1
    const ru = u * Math.cos(tilt) + v * Math.sin(tilt), rv = (-u * Math.sin(tilt) + v * Math.cos(tilt)) / .28
    const ring = gauss(Math.hypot(ru, rv) - R * 1.75, .09 / .28 * .28) * .85
    const s = ball(u, v, 0, 0, R, light)
    k = s >= 0 ? (rv < 0 ? Math.max(s, ring) : s) : ring
  } else if (body === 'moon') {
    const R = .5, off = .35 + byte(d, 3) * .2
    if (r < R) {
      // The night side is the disc covered by a second disc shifted away from the light.
      const inShadow = Math.hypot(u + Math.cos(light) * off, v + Math.sin(light) * off) < R
      k = inShadow ? .92 : .12
      // Craters: a few pale pits on the lit side.
      for (let i = 0; i < 3; i++) {
        const cx = (byte(d, 4 + i) - .5) * .6, cy = (byte(d, 8 + i) - .5) * .6
        if (Math.hypot(u - cx, v - cy) < .06 + byte(d, 12 + i) * .05) k = Math.max(k, .45)
      }
    }
  } else if (body === 'sun') {
    const core = .26 + byte(d, 3) * .06, rays = 8 + (d[4] % 5)
    if (r < core) k = .95
    else {
      const spoke = gauss(wrap(a * rays + light) / rays, .09)
      k = Math.max(gauss(r - core - .02, .05) * .7, spoke * Math.max(0, 1 - (r - core) / .55) * .9)
    }
  } else if (body === 'galaxy') {
    const arms = 2 + (d[3] % 2), wind = 2.2 + byte(d, 4) * 1.4
    const spiral = wrap((a - wind * Math.log(r + .05) - light) * arms) / arms
    k = gauss(spiral, .32 - r * .12) * Math.max(0, 1 - r / .9) * .95 + gauss(r, .12) * .9
  } else if (body === 'comet') {
    const hx = Math.cos(light) * .3, hy = Math.sin(light) * .3
    const s = ball(u, v, hx, hy, .17, light + Math.PI)
    // The tail streams away from the light, widening and fading.
    const tx = u - hx, ty = v - hy, along = -(tx * Math.cos(light) + ty * Math.sin(light))
    const across = Math.abs(-tx * Math.sin(light) + ty * Math.cos(light))
    const tail = along > 0 ? gauss(across, .05 + along * .22) * Math.max(0, 1 - along / 1.05) * .85 : 0
    k = s >= 0 ? Math.max(s, .5) : tail
  } else if (body === 'constellation') {
    const n = 5 + (d[3] % 2)
    const pts = Array.from({ length: n }, (_, i) => [(byte(d, 5 + i) - .5) * 1.25, (byte(d, 13 + i) - .5) * 1.25] as const)
    for (let i = 0; i < n; i++) {
      const [x, y] = pts[i]
      if (Math.hypot(u - x, v - y) < (i === 0 ? .085 : .055)) k = 1
      if (i && segment(u, v, pts[i - 1][0], pts[i - 1][1], x, y) < .022) k = Math.max(k, .55)
    }
  } else if (body === 'eclipse') {
    const R = .36
    // A black disc and its corona, brighter toward the light, with a few streamers.
    const streamers = gauss(wrap((a - light) * 6) / 6, .06) * Math.max(0, 1 - (r - R) / .5)
    k = r < R ? 1 : Math.max(gauss(r - R, .16) * (.75 + .2 * Math.cos(a - light)), streamers * .8)
  } else {
    // Binary: two bodies on a shared, faint orbit.
    const t = light, ox = Math.cos(t) * .36, oy = Math.sin(t) * .36
    const big = ball(u, v, ox, oy, .23, t + 2), small = ball(u, v, -ox * 1.1, -oy * 1.1, .15, t + 2)
    const ex = u * Math.cos(tilt) + v * Math.sin(tilt), ey = (-u * Math.sin(tilt) + v * Math.cos(tilt)) / .55
    const orbit = gauss(Math.hypot(ex, ey) - .4, .022) * .6
    k = Math.max(big, small, orbit)
  }

  // A few background stars, then the dotted rim that marks a person.
  for (let i = 0; i < 5; i++) {
    const sx = (byte(d, 20 + i) - .5) * 1.5, sy = (byte(d, 25 + i) - .5) * 1.5
    const twinkle = turn ? .5 + .5 * Math.cos(turn * 3 + i * 1.7) : 1
    if (Math.hypot(sx, sy) > .55 && Math.hypot(u - sx, v - sy) < .02 + .02 * twinkle) k = Math.max(k, .4 + .6 * twinkle)
  }
  const rim = a + Math.PI - turn * .25
  if (Math.abs(r - .94) < .025 && Math.floor((((rim % TAU) + TAU) % TAU) / TAU * 96) % 2 === 0) k = 1
  return Math.max(0, Math.min(1, k))
}

/** Draw the mark into `ctx`, centred at (x, y) with radius `radius`, in `color`. */
export function drawIdentityMark(ctx: CanvasRenderingContext2D, x: number, y: number, radius: number, digest: Uint8Array, color: string, turn = 0) {
  const cell = (radius * 2) / GRID, dot = Math.max(.6, cell * .82)
  ctx.save()
  ctx.fillStyle = color
  for (let iy = 0; iy < GRID; iy++) for (let ix = 0; ix < GRID; ix++) {
    const u = (ix - 31.5) / 32, v = (iy - 31.5) / 32
    if (u * u + v * v > 1) continue
    if (identityDensity(digest, u, v, turn) > (BAYER[(iy % 4) * 4 + ix % 4] + .5) / 16) ctx.fillRect(x + u * radius - dot / 2, y + v * radius - dot / 2, dot, dot)
  }
  ctx.restore()
}
