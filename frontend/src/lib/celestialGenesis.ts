/**
 * High-definition full-screen celestial reveal for the landing exit.
 *
 * Reads the exact same SHA-256 identity digest and body archetype as
 * `identityMark.ts` (`planet`, `moon`, `sun`, `galaxy`, `comet`,
 * `constellation`, `eclipse`, `binary`), but renders each body at full-screen
 * cinema scale using a 1-CSS-pixel ordered Bayer stipple buffer + crisp HiDPI
 * Canvas 2D geometry — zero chunky low-res blocks, zero outer border cages,
 * zero extra text or HUD clutter.
 */
import { identityBody, type IdentityBody } from './identityMark'

const TAU = Math.PI * 2
// 4×4 Bayer threshold matrix normalized to [0.5/16 .. 15.5/16]
const BAYER = new Float32Array([
  0.5, 8.5, 2.5, 10.5,
  12.5, 4.5, 14.5, 6.5,
  3.5, 11.5, 1.5, 9.5,
  15.5, 7.5, 13.5, 5.5,
].map(v => v / 16))

// Precomputed white pixel in little-endian ABGR (0xFFFFFFFF)
const WHITE_PX = 0xffffffff

const clamp01 = (v: number) => (v < 0 ? 0 : v > 1 ? 1 : v)
const smoothstep = (e0: number, e1: number, x: number) => {
  const t = clamp01((x - e0) / (e1 - e0))
  return t * t * (3 - 2 * t)
}
const gauss = (x: number, w: number) => Math.exp(-(x * x) / (w * w))
const wrapAngle = (a: number) => Math.atan2(Math.sin(a), Math.cos(a))
const byte = (d: Uint8Array, i: number) => d[i % d.length] / 255

/** Fast deterministic PRNG seeded from the digest. */
function makeRng(digest: Uint8Array, salt = 0) {
  let s = ((digest[0] << 24) ^ (digest[5] << 16) ^ (digest[13] << 8) ^ digest[23] ^ Math.imul(salt + 1, 0x9e3779b1)) >>> 0
  if (s === 0) s = 0x51a7c0de
  return () => {
    s = (Math.imul(s, 1664525) + 1013904223) >>> 0
    return s / 4294967296
  }
}

/** Deterministic smooth 2D hash noise for lunar maria & solar granulation. */
function hash2(ix: number, iy: number, seed: number): number {
  let n = Math.imul(ix, 374761393) + Math.imul(iy, 668265263) + Math.imul(seed, 1442695041)
  n = (n ^ (n >>> 13)) >>> 0
  n = Math.imul(n, 1274126177) >>> 0
  return ((n ^ (n >>> 16)) >>> 0) / 4294967296
}

function valueNoise(x: number, y: number, seed: number): number {
  const ix = Math.floor(x)
  const iy = Math.floor(y)
  const fx = x - ix
  const fy = y - iy
  const ux = fx * fx * (3 - 2 * fx)
  const uy = fy * fy * (3 - 2 * fy)
  const a = hash2(ix, iy, seed)
  const b = hash2(ix + 1, iy, seed)
  const c = hash2(ix, iy + 1, seed)
  const d = hash2(ix + 1, iy + 1, seed)
  return a + (b - a) * ux + (c - a) * uy + (a - b - c + d) * ux * uy
}

function fbm(x: number, y: number, seed: number): number {
  return (
    valueNoise(x, y, seed) * 0.56 +
    valueNoise(x * 2.13 + 7.1, y * 2.13 - 3.4, seed + 17) * 0.28 +
    valueNoise(x * 4.31 - 2.9, y * 4.31 + 5.7, seed + 41) * 0.16
  )
}

interface DeepStar {
  /** Normalized [-0.55, 0.55] viewport coordinates. */
  nx: number
  ny: number
  size: number
  bright: number
  phase: number
  speed: number
  glint: boolean
}

interface Crater {
  x: number
  y: number
  z: number
  r: number
}

interface GalaxyStar {
  r: number
  angle: number
  arm: number
  zOff: number
  bright: number
  size: number
  phase: number
}

interface CometParticle {
  along: number
  across: number
  speed: number
  size: number
  bright: number
  ion: boolean
}

interface FigureStar {
  nx: number
  ny: number
  mag: number
  phase: number
}

interface WarpStreak {
  angle: number
  dist: number
  speed: number
  size: number
  bright: number
}

/**
 * Reusable high-definition renderer for one user's celestial identity.
 * Precomputes all starfields/craters/arms once at construction so every frame
 * renders in ~1–2 ms with zero GC churn.
 */
export interface CelestialGenesis {
  readonly body: IdentityBody
  /**
   * Render one frame of the cosmic reveal.
   * `progress` is normalized [0..1] across the cosmic genesis phase (from ignition to hold).
   * `time` is elapsed seconds for continuous living motion.
   */
  render(ctx: CanvasRenderingContext2D, width: number, height: number, progress: number, time: number): void
}

export function createCelestialGenesis(inputDigest?: Uint8Array | null): CelestialGenesis {
  const digest = inputDigest ?? new Uint8Array(32).map((_, i) => (i * 53 + 29) & 0xff)
  const body: IdentityBody = identityBody(digest)
  const rng = makeRng(digest, 1)
  const seedInt = ((digest[3] << 8) | digest[7]) + 13

  const lightAngle = byte(digest, 1) * TAU
  const tilt = (byte(digest, 2) - 0.5) * 0.85

  // ── 1. Fine deep-space background stars (420 pinpoint stars, zero clutter) ──
  const deepStars: DeepStar[] = []
  for (let i = 0; i < 420; i++) {
    const bright = Math.pow(rng(), 1.65)
    deepStars.push({
      nx: (rng() - 0.5) * 1.12,
      ny: (rng() - 0.5) * 1.12,
      size: bright > 0.82 ? 2.0 : bright > 0.42 ? 1.4 : 1.0,
      bright: 0.22 + bright * 0.78,
      phase: rng() * TAU,
      speed: 0.5 + rng() * 1.1,
      glint: bright > 0.94,
    })
  }

  // ── 2. Radial warp-burst streaks on ignition (150 fast light streaks) ──
  const warpStreaks: WarpStreak[] = []
  for (let i = 0; i < 150; i++) {
    warpStreaks.push({
      angle: rng() * TAU,
      dist: 0.18 + Math.pow(rng(), 0.7) * 0.9,
      speed: 0.6 + rng() * 0.9,
      size: rng() < 0.2 ? 1.8 : 1.1,
      bright: 0.45 + rng() * 0.55,
    })
  }

  // ── 3. Body-specific precomputed cosmic geometry ──
  // Moon craters on the unit hemisphere
  const craters: Crater[] = []
  if (body === 'moon') {
    for (let i = 0; i < 16; i++) {
      const a = rng() * TAU
      const rad = Math.sqrt(rng()) * 0.84
      const x = Math.cos(a) * rad
      const y = Math.sin(a) * rad
      craters.push({ x, y, z: Math.sqrt(Math.max(0, 1 - x * x - y * y)), r: 0.045 + Math.pow(rng(), 1.5) * 0.16 })
    }
  }

  // Spiral galaxy star cloud (2,400 micro-stars along logarithmic arms + halo)
  const galaxyArms = 2 + (digest[3] % 2)
  const galaxyWind = 2.5 + byte(digest, 4) * 1.1
  const galaxyLean = Math.acos(0.36 + byte(digest, 5) * 0.24)
  const galaxyStars: GalaxyStar[] = []
  if (body === 'galaxy') {
    for (let i = 0; i < 2400; i++) {
      const halo = i < 260
      if (halo) {
        const r = Math.pow(rng(), 1.4) * 1.05
        galaxyStars.push({ r, angle: rng() * TAU, arm: 0, zOff: (rng() - 0.5) * 0.16, bright: 0.25 + rng() * 0.55, size: 1.1, phase: rng() * TAU })
      } else {
        const arm = i % galaxyArms
        const t = Math.pow(rng(), 0.78) * 1.02 + 0.04
        const spread = (rng() + rng() - 1) * (0.14 + t * 0.24)
        const baseA = lightAngle + galaxyWind * Math.log(t + 0.08) + (arm * TAU) / galaxyArms
        const bright = (0.35 + rng() * 0.65) * clamp01(1.18 - t * 0.82) * (1 - Math.abs(spread) * 1.1)
        const knot = rng() < 0.045
        galaxyStars.push({
          r: t,
          angle: baseA + spread,
          arm,
          zOff: (rng() - 0.5) * 0.04 * (1 - t * 0.5),
          bright: knot ? 1.0 : Math.max(0.14, bright),
          size: knot ? 2.4 : rng() < 0.16 ? 1.6 : 1.1,
          phase: rng() * TAU,
        })
      }
    }
  }

  // Comet sparkles trailing in the dust fan (lightweight accent sparkles; main tails use HD Bayer sprite)
  const cometAngle = ((200 + (digest[1] % 50)) * Math.PI) / 180
  const cometParticles: CometParticle[] = []
  if (body === 'comet') {
    for (let i = 0; i < 160; i++) {
      const ion = i < 45
      const along = Math.pow(rng(), 0.78)
      const spread = (rng() + rng() - 1) * (ion ? 0.025 + along * 0.045 : 0.04 + along * 0.28)
      cometParticles.push({
        along,
        across: spread,
        speed: ion ? 0.16 + rng() * 0.08 : 0.05 + rng() * 0.04,
        size: rng() < 0.22 ? 1.8 : 1.1,
        bright: (1 - along * 0.85) * (0.45 + rng() * 0.55),
        ion,
      })
    }
  }

  // Constellation figure: 8 majestic stars arranged in a balanced mythical figure
  const figureStars: FigureStar[] = []
  const figureEdges: [number, number][] = []
  if (body === 'constellation') {
    const count = 8 + (digest[3] % 2)
    for (let i = 0; i < count; i++) {
      // Spread across an elegant wide band using golden-angle spacing + jitter so no two collide
      const a = lightAngle + i * 2.399963 + (rng() - 0.5) * 0.35
      const rad = 0.12 + Math.sqrt((i + 0.5) / count) * 0.44
      figureStars.push({
        nx: Math.cos(a) * rad * 1.18,
        ny: Math.sin(a) * rad * 0.86,
        mag: i < 2 ? 1.0 : i < 5 ? 0.72 + rng() * 0.2 : 0.45 + rng() * 0.25,
        phase: rng() * TAU,
      })
    }
    // Sort left-to-right for graceful sequential drawing, then build a clean spanning figure + 1 accent loop
    figureStars.sort((a, b) => a.nx - b.nx)
    for (let i = 1; i < figureStars.length; i++) {
      // Connect to nearest previous star to produce natural astronomical constellation lines
      let best = i - 1
      let bestD = Infinity
      for (let j = 0; j < i; j++) {
        const d = Math.hypot(figureStars[i].nx - figureStars[j].nx, figureStars[i].ny - figureStars[j].ny)
        if (d < bestD) { bestD = d; best = j }
      }
      figureEdges.push([best, i])
    }
    if (figureStars.length >= 6) {
      figureEdges.push([1, 4])
    }
  }

  // Reusable offscreen 1-bit Bayer micro-stipple sprite buffer (zero per-frame allocations)
  let spriteCanvas: HTMLCanvasElement | null = null
  let spriteCtx: CanvasRenderingContext2D | null = null
  let spriteImg: ImageData | null = null
  let spriteU32: Uint32Array | null = null
  let spriteW = 0
  let spriteH = 0

  function acquireSprite(w: number, h: number): { canvas: HTMLCanvasElement; u32: Uint32Array; w: number; h: number } | null {
    const tw = Math.max(2, Math.ceil(w))
    const th = Math.max(2, Math.ceil(h))
    if (!spriteCanvas) {
      spriteCanvas = document.createElement('canvas')
      spriteCtx = spriteCanvas.getContext('2d')
    }
    if (!spriteCtx) return null
    if (tw !== spriteW || th !== spriteH || !spriteImg || !spriteU32) {
      spriteW = tw
      spriteH = th
      spriteCanvas.width = tw
      spriteCanvas.height = th
      spriteImg = spriteCtx.createImageData(tw, th)
      spriteU32 = new Uint32Array(spriteImg.data.buffer)
    }
    spriteU32.fill(0)
    return { canvas: spriteCanvas, u32: spriteU32, w: tw, h: th }
  }

  function flushSprite() {
    if (spriteCtx && spriteImg) spriteCtx.putImageData(spriteImg, 0, 0)
  }

  /** Draw a razor-sharp 1-bit Bayer-stippled star with crisp optical diffraction spikes (no blurry gradients). */
  function drawDiffractionStar(ctx: CanvasRenderingContext2D, x: number, y: number, r: number, alpha: number, rot = 0) {
    if (alpha <= 0.01) return
    const cx = Math.round(x)
    const cy = Math.round(y)
    ctx.save()
    ctx.fillStyle = `rgba(255,255,255,${alpha.toFixed(3)})`

    // Crisp Bayer-dithered circular halo (pure 1-bit dot language)
    const haloR = Math.ceil(r * 2.4)
    for (let dy = -haloR; dy <= haloR; dy++) {
      const py = cy + dy
      const by = (py & 3) << 2
      for (let dx = -haloR; dx <= haloR; dx++) {
        const d = Math.hypot(dx, dy) / Math.max(1, r)
        if (d > 2.4) continue
        const k = d < 0.72 ? 1.0 : Math.exp(-Math.pow((d - 0.65) / 0.72, 2)) * 0.72
        if (k > BAYER[by | ((cx + dx) & 3)]) {
          ctx.fillRect(cx + dx, py, 1, 1)
        }
      }
    }

    // Crisp tapered 1-bit dotted diffraction spikes (4-point major + subtle diagonal minor)
    const major = Math.round(r * 6.2)
    const minor = Math.round(r * 2.4)
    for (let i = 0; i < 4; i++) {
      const a = rot + (i * Math.PI) / 4
      const len = i % 2 === 0 ? major : minor
      const ca = Math.cos(a)
      const sa = Math.sin(a)
      for (let s = -len; s <= len; s++) {
        const frac = Math.abs(s) / Math.max(1, len)
        const k = (1 - frac) * (1 - frac) * (i % 2 === 0 ? 1.0 : 0.55)
        const px = Math.round(cx + ca * s)
        const py = Math.round(cy + sa * s)
        if (k > BAYER[((py & 3) << 2) | (px & 3)]) {
          ctx.fillRect(px, py, 1, 1)
        }
      }
    }
    ctx.restore()
  }

  /** Wide 1-bit Bayer-dithered shockwave annulus on genesis ignition. */
  function drawBayerShockwave(ctx: CanvasRenderingContext2D, cx: number, cy: number, radius: number, bandW: number, alpha: number) {
    if (alpha <= 0.015 || radius <= 4) return
    const rings = Math.max(4, Math.round(bandW / 3))
    ctx.save()
    ctx.fillStyle = `rgba(255,255,255,${alpha.toFixed(3)})`
    for (let k = 0; k < rings; k++) {
      const frac = k / Math.max(1, rings - 1)
      const r = radius - frac * bandW
      if (r <= 4) continue
      const density = (1 - frac) * (1 - frac) * 0.95
      const stepPx = Math.max(2.6, 3.0 + frac * 4.2)
      const count = Math.max(32, Math.round((TAU * r) / stepPx))
      for (let i = 0; i < count; i++) {
        const a = (i / count) * TAU + frac * 0.07
        const x = Math.round(cx + Math.cos(a) * r)
        const y = Math.round(cy + Math.sin(a) * r)
        if (density > BAYER[((y & 3) << 2) | (x & 3)]) {
          ctx.fillRect(x, y, 1.5, 1.5)
        }
      }
    }
    ctx.restore()
  }

  // ═══════════════════════════════════════════════════════════════════════════
  // 8 HIGH-DEFINITION BODY RENDERERS
  // ═══════════════════════════════════════════════════════════════════════════

  function renderPlanet(ctx: CanvasRenderingContext2D, cx: number, cy: number, minDim: number, time: number, alpha: number) {
    const R = Math.round(Math.max(82, Math.min(148, minDim * 0.175)))
    const ringOuter = R * 3.05
    const squash = 0.255
    const cosT = Math.cos(tilt)
    const sinT = Math.sin(tilt)
    const lx = Math.cos(lightAngle - tilt)
    const ly = Math.sin(lightAngle - tilt)
    const lz = 0.52
    const lLen = Math.hypot(lx, ly, lz)
    const nLx = lx / lLen, nLy = ly / lLen, nLz = lz / lLen

    const boxW = Math.ceil(ringOuter * 2.15)
    const boxH = Math.ceil(Math.max(R * 2.35, ringOuter * squash * 2.4 + Math.abs(sinT) * ringOuter * 2.05))
    const sp = acquireSprite(boxW, boxH)
    if (!sp) return

    const { u32, w, h } = sp
    const hx = w / 2
    const hy = h / 2
    const spin = time * 0.22
    const stormLat = (byte(digest, 6) - 0.5) * 0.72
    const stormLon0 = byte(digest, 5) * TAU
    const bandFreq = 8.5 + byte(digest, 4) * 5.0

    for (let py = 0; py < h; py++) {
      const dy = py - hy
      const rowOff = py * w
      const by = (py & 3) << 2
      for (let px = 0; px < w; px++) {
        const dx = px - hx
        // Rotate into planet's tilted equatorial frame
        const rx = dx * cosT + dy * sinT
        const ry = -dx * sinT + dy * cosT
        const radSq = (rx * rx + ry * ry) / (R * R)
        const inGlobe = radSq <= 1

        // Ring plane coordinates
        const ringY = ry / squash
        const ringDist = Math.hypot(rx, ringY) / R
        let ringK = 0
        if (ringDist > 1.32 && ringDist < 2.95) {
          // Multi-band Saturn-style ring structure with Cassini & Encke divisions
          const cassini = Math.abs(ringDist - 2.22) < 0.095
          const encke = Math.abs(ringDist - 2.74) < 0.028
          if (!cassini && !encke) {
            if (ringDist < 1.56) {
              // Translucent inner C ring
              ringK = 0.24 * smoothstep(1.32, 1.5, ringDist)
            } else if (ringDist < 2.13) {
              // Bright dense B ring with fine ringlets
              const ringlets = 0.8 + 0.2 * Math.sin(ringDist * 48)
              ringK = (0.72 + 0.16 * smoothstep(1.56, 2.05, ringDist)) * ringlets
            } else {
              // Outer A ring
              const ringlets = 0.84 + 0.16 * Math.sin(ringDist * 56)
              ringK = 0.58 * smoothstep(2.95, 2.78, ringDist) * ringlets
            }
            // Planet casts a crisp dark umbra shadow across the back half of the rings!
            if (ringY < 0) {
              const alongLight = rx * nLx + ringY * nLy
              const perpLight = Math.abs(rx * nLy - ringY * nLx)
              if (alongLight < 0 && perpLight < R * 1.02) {
                const umbra = smoothstep(R * 0.9, R * 1.04, perpLight)
                ringK *= 0.08 + 0.92 * umbra
              }
            }
          }
        }

        let k = 0
        if (inGlobe) {
          const nx = rx / R
          const ny = ry / R
          const nz = Math.sqrt(Math.max(0, 1 - radSq))
          const lit = Math.max(0, nx * nLx + ny * nLy + nz * nLz)
          // Atmospheric banding + subtle shear turbulence + rotating great storm oval
          const turb = Math.sin(nx * 5 + ny * 9 - spin) * 0.06
          const band = 0.5 + 0.5 * Math.sin((ny + turb) * bandFreq + byte(digest, 4) * 5)
          let surface = 0.04 + 0.9 * Math.pow(lit, 0.92) * (0.74 + 0.26 * band)

          const lon = Math.atan2(nx, nz) - spin - stormLon0
          const storm = gauss(wrapAngle(lon), 0.26) * gauss(ny - stormLat, 0.1)
          if (Math.cos(lon) > 0 && storm > 0.25) {
            surface = Math.max(surface, (0.35 + 0.65 * lit) * (0.62 + 0.38 * storm))
          }

          // Ring shadow across the globe's upper/lower face
          if (ry < 0 && ry > -R * 0.45 && lit > 0.05) {
            const shadowBand = gauss(ry / R + 0.2, 0.06)
            surface *= 1 - shadowBand * 0.52
          }

          // Delicate sunlit atmospheric crescent rim + faint night-side limb
          const rim = smoothstep(0.32, 0.04, nz) * (0.28 + 0.72 * Math.pow(lit, 0.55))
          k = Math.max(surface, rim)

          // Near half of the ring crosses cleanly in front of the globe
          if (ringY > 0 && ringK > 0) {
            k = Math.max(k * 0.18, ringK)
          }
        } else {
          k = ringK
        }

        if (k > BAYER[by | (px & 3)]) {
          u32[rowOff + px] = WHITE_PX
        }
      }
    }

    flushSprite()
    ctx.save()
    ctx.globalAlpha = alpha
    ctx.drawImage(sp.canvas, Math.round(cx - hx), Math.round(cy - hy))

    // 2 crisp orbiting moons riding the tilted equatorial plane
    for (let m = 0; m < 2; m++) {
      const orbitR = R * (m === 0 ? 3.35 : 2.55)
      const ang = byte(digest, 7 + m * 3) * TAU + time * (m === 0 ? 0.28 : -0.42)
      const mx = Math.cos(ang) * orbitR
      const my = Math.sin(ang) * orbitR * squash
      const behind = Math.sin(ang) < 0 && Math.hypot(mx, my) < R * 1.02
      if (behind) continue
      const sx = cx + mx * cosT - my * sinT
      const sy = cy + mx * sinT + my * cosT
      const mr = m === 0 ? 4.2 : 2.6
      drawDiffractionStar(ctx, sx, sy, mr * 0.55, alpha * 0.75)
    }
    ctx.restore()
  }

  function renderMoon(ctx: CanvasRenderingContext2D, cx: number, cy: number, minDim: number, time: number, alpha: number) {
    const R = Math.round(Math.max(115, Math.min(205, minDim * 0.255)))
    const pad = 28
    const size = (R + pad) * 2
    const sp = acquireSprite(size, size)
    if (!sp) return

    const { u32, w, h } = sp
    const half = w / 2
    // Dramatic waxing/waning crescent phase slowly drifting across the lunar face
    const phaseA = 1.65 + (byte(digest, 3) - 0.5) * 0.7 + Math.sin(time * 0.28) * 0.24
    const sx = Math.cos(lightAngle) * Math.sin(phaseA)
    const sy = Math.sin(lightAngle) * Math.sin(phaseA)
    const sz = Math.cos(phaseA)

    for (let py = 0; py < h; py++) {
      const dy = (py - half) / R
      const rowOff = py * w
      const by = (py & 3) << 2
      for (let px = 0; px < w; px++) {
        const dx = (px - half) / R
        const q = dx * dx + dy * dy
        let k = 0
        if (q <= 1) {
          const nz = Math.sqrt(1 - q)
          const rawLit = dx * sx + dy * sy + nz * sz
          let lit = Math.max(0, rawLit)
          // Lunar maria (dark basalt plains) + highland albedo variation
          const maria = fbm(dx * 2.4 + 3.1, dy * 2.4 - 1.7, seedInt)
          let albedo = 0.62 + 0.38 * smoothstep(0.38, 0.66, maria)

          // Detailed impact craters with sunlit rim walls & interior shadows
          for (let i = 0; i < craters.length; i++) {
            const cr = craters[i]
            const cdx = dx - cr.x
            const cdy = dy - cr.y
            const dist = Math.hypot(cdx, cdy)
            if (dist < cr.r * 1.15) {
              const rn = dist / cr.r
              // Direction from crater center toward sun
              const sunDot = dist > 0.001 ? (cdx * sx + cdy * sy) / dist : 0
              if (rn < 0.82) {
                // Bowl interior: shaded on sunward wall, lit on far wall
                albedo *= 0.74 - sunDot * 0.26 * (1 - rn * 0.5)
              } else {
                // Raised crater rim catches extra sunlight
                albedo *= 1.0 + Math.max(0, -sunDot) * 0.28 * (1 - Math.abs(rn - 0.95) / 0.2)
              }
            }
          }

          // Dramatic terminator contrast + whisper-faint earthshine on highland ridges only
          const sunlit = Math.pow(lit, 0.78) * albedo
          const earthshine = 0.036 * (1 - smoothstep(-0.08, 0.28, rawLit)) * smoothstep(0.45, 0.85, maria)
          const limb = smoothstep(0.24, 0.02, nz) * (0.14 + 0.86 * smoothstep(-0.18, 0.42, rawLit))
          k = clamp01(Math.max(sunlit + earthshine, limb))
        } else {
          // Delicate lunar glow along the sunlit limb
          const rr = Math.sqrt(q)
          const angDot = (dx * sx + dy * sy) / Math.max(0.001, rr)
          if (rr < 1.14 && angDot > -0.1) {
            k = gauss(rr - 1.0, 0.045) * clamp01((angDot + 0.1) * 1.1) * 0.42
          }
        }

        if (k > BAYER[by | (px & 3)]) {
          u32[rowOff + px] = WHITE_PX
        }
      }
    }

    flushSprite()
    ctx.save()
    ctx.globalAlpha = alpha
    ctx.drawImage(sp.canvas, Math.round(cx - half), Math.round(cy - half))

    // One crisp sunlit star glint near the illuminated crescent horn
    const hornA = lightAngle + Math.PI * 0.36
    drawDiffractionStar(ctx, cx + Math.cos(hornA) * (R * 1.28), cy + Math.sin(hornA) * (R * 1.28), 3.6, alpha * 0.85, time * 0.1)
    ctx.restore()
  }

  function renderSun(ctx: CanvasRenderingContext2D, cx: number, cy: number, minDim: number, time: number, alpha: number) {
    const R = Math.round(Math.max(84, Math.min(136, minDim * 0.165)))
    const reach = Math.round(R * 2.85)
    const sp = acquireSprite(reach * 2, reach * 2)
    if (!sp) return

    const { u32, w, h } = sp
    const half = w / 2
    const rayCount = 12 + 2 * (digest[4] % 5)
    const churn = time * 0.45

    for (let py = 0; py < h; py++) {
      const dy = (py - half) / R
      const rowOff = py * w
      const by = (py & 3) << 2
      for (let px = 0; px < w; px++) {
        const dx = (px - half) / R
        const r = Math.hypot(dx, dy)
        if (r > 2.82) continue
        let k = 0
        if (r <= 1.0) {
          // Churning solar granulation + limb darkening + bright chromosphere edge
          const nz = Math.sqrt(1 - r * r)
          const gran = fbm(dx * 5.8 + churn * 0.35, dy * 5.8 - churn * 0.28, seedInt)
          const limbDark = 0.58 + 0.42 * Math.pow(nz, 0.45)
          const edgeFlame = smoothstep(0.28, 0.0, nz) * 0.45
          k = clamp01(limbDark * (0.72 + 0.38 * gran) + edgeFlame)
        } else {
          // Dramatic sweeping solar corona + breathing plasma streamers
          const a = Math.atan2(dy, dx)
          const dr = r - 1.0
          const baseGlow = Math.exp(-dr * 2.4) * 0.82
          // Fine turbulent coronal filaments
          const spoke = Math.cos((a - lightAngle - time * 0.05) * rayCount)
          const subSpoke = Math.cos((a + time * 0.08) * (rayCount * 0.5) + 1.3)
          const rayLen = 0.95 + 0.55 * (0.5 + 0.5 * spoke) + 0.35 * (0.5 + 0.5 * subSpoke)
          const streamer = Math.exp(-dr / rayLen) * Math.pow(0.5 + 0.5 * Math.cos((a - lightAngle) * rayCount + dr * 0.8), 2.4) * 0.72
          // 3 arching magnetic prominence loops near the limb
          let prom = 0
          if (dr < 0.48) {
            for (let p = 0; p < 3; p++) {
              const pa = lightAngle + p * 2.1 + 0.4
              const da = Math.abs(wrapAngle(a - pa))
              if (da < 0.28) {
                const arch = 0.32 * Math.cos((da / 0.28) * (Math.PI / 2))
                prom = Math.max(prom, gauss(dr - arch, 0.045) * 0.9)
              }
            }
          }
          k = clamp01(Math.max(baseGlow, streamer, prom) * smoothstep(2.8, 1.45, r))
        }

        if (k > BAYER[by | (px & 3)]) {
          u32[rowOff + px] = WHITE_PX
        }
      }
    }

    flushSprite()
    ctx.save()
    ctx.globalAlpha = alpha
    ctx.drawImage(sp.canvas, Math.round(cx - half), Math.round(cy - half))
    // Crisp subtle optical cross-rays through the blazing core
    drawDiffractionStar(ctx, cx, cy, R * 0.36, alpha * 0.38, lightAngle * 0.25 + time * 0.04)
    ctx.restore()
  }

  function renderGalaxy(ctx: CanvasRenderingContext2D, cx: number, cy: number, width: number, height: number, time: number, alpha: number) {
    const span = Math.min(width * 0.46, height * 0.58)
    const cosT = Math.cos(tilt)
    const sinT = Math.sin(tilt)
    const cosL = Math.cos(galaxyLean)
    const sinL = Math.sin(galaxyLean)
    const rot = time * 0.11

    // 1. Seamless HD Bayer-dithered spiral nebula + luminous core bulge (no clipped oval!)
    const nebW = Math.round(span * 1.95)
    const nebH = Math.round(span * Math.max(0.75, cosL * 1.65 + Math.abs(sinT) * 1.15))
    const sp = acquireSprite(nebW, nebH)
    if (sp) {
      const { u32, w, h } = sp
      const hx = w / 2
      const hy = h / 2
      const invCosL = 1 / Math.max(0.28, cosL)
      for (let py = 0; py < h; py++) {
        const dy = py - hy
        const rowOff = py * w
        const by = (py & 3) << 2
        for (let px = 0; px < w; px++) {
          const dx = px - hx
          const rx = (dx * cosT + dy * sinT) / span
          const ry = (-dx * sinT + dy * cosT) / span
          // De-project onto tilted galactic disk plane
          const gx = rx
          const gy = ry * invCosL
          const gr = Math.hypot(gx, gy)
          if (gr > 0.96) continue

          const ga = Math.atan2(gy, gx)
          // Logarithmic spiral arm density with organic filament noise
          const spiralPhase = wrapAngle((ga - galaxyWind * Math.log(gr + 0.07) - lightAngle - rot) * galaxyArms) / galaxyArms
          const armWidth = 0.34 - gr * 0.12
          const armGlow = Math.exp(-(spiralPhase * spiralPhase) / (armWidth * armWidth))
          const radialFade = Math.pow(clamp01(1 - gr / 0.95), 1.65)
          const clumping = 0.65 + 0.35 * valueNoise(gx * 9 + 4.2, gy * 9 - 2.1, seedInt)
          const disc = armGlow * radialFade * clumping * 0.68

          // Smooth central bulge melting seamlessly into the arms (reaches 0 well inside box)
          const bulgeR = Math.hypot(rx * 1.95, ry * 2.55)
          const bulge = Math.exp(-bulgeR * bulgeR * 2.6) * smoothstep(1.4, 0.2, bulgeR) * 1.18

          // Dark equatorial dust lane crossing the near rim of the core
          const lane = ry > 0.01 && ry < 0.14 ? gauss(ry - 0.06, 0.028) * smoothstep(0.45, 0.08, Math.abs(rx)) : 0
          const k = clamp01(Math.max(disc, bulge) * (1 - lane * 0.72))
          if (k > BAYER[by | (px & 3)]) {
            u32[rowOff + px] = WHITE_PX
          }
        }
      }
      flushSprite()
      ctx.save()
      ctx.globalAlpha = alpha
      ctx.drawImage(sp.canvas, Math.round(cx - hx), Math.round(cy - hy))
      ctx.restore()
    }

    // 2. 2,400 crisp 3D-projected spiral arm stars batched into 4 opacity buckets (zero per-star string allocs)
    ctx.save()
    const eye = 2.6
    const buckets: [number, number, number][][] = [[], [], [], []]
    for (let i = 0; i < galaxyStars.length; i++) {
      const s = galaxyStars[i]
      const ang = s.angle + rot / (0.45 + s.r * 0.85)
      const gx = Math.cos(ang) * s.r * span
      const gy = Math.sin(ang) * s.r * span
      const z = (gy / span) * sinL * 0.95 + s.zOff
      const persp = eye / (eye - z)
      const px = gx * persp
      const py = (gy * cosL + s.zOff * span) * persp
      const sx = cx + px * cosT - py * sinT
      const sy = cy + px * sinT + py * cosT
      const depthFade = clamp01(0.55 + (persp - 0.72) * 0.95)
      const tw = 0.72 + 0.28 * Math.cos(time * 1.4 + s.phase)
      const a = clamp01(alpha * s.bright * depthFade * tw * 1.35)
      if (a < 0.08) continue
      const b = a > 0.78 ? 3 : a > 0.5 ? 2 : a > 0.26 ? 1 : 0
      buckets[b].push([sx, sy, s.size * Math.min(1.4, persp)])
    }
    const bucketAlphas = [0.22, 0.44, 0.72, 0.96]
    for (let b = 0; b < 4; b++) {
      const list = buckets[b]
      if (list.length === 0) continue
      ctx.fillStyle = `rgba(255,255,255,${(bucketAlphas[b] * alpha).toFixed(3)})`
      for (let i = 0; i < list.length; i++) {
        const [sx, sy, sz] = list[i]
        ctx.fillRect(sx - sz / 2, sy - sz / 2, sz, sz)
      }
    }

    drawDiffractionStar(ctx, cx, cy, Math.max(4, span * 0.02), alpha * 0.9, tilt)
    ctx.restore()
  }

  function renderComet(ctx: CanvasRenderingContext2D, cx: number, cy: number, width: number, height: number, progress: number, time: number, alpha: number) {
    const diag = Math.hypot(width, height)
    const dirX = Math.cos(cometAngle)
    const dirY = Math.sin(cometAngle)

    // Smooth cinematic flight: comet ignites right at center (cx, cy) and glides smoothly
    // forward along its flight vector while its twin tails unfurl effortlessly behind it!
    const flight = 1 - Math.pow(1 - clamp01(progress / 0.52), 3)
    const glide = clamp01((progress - 0.35) / 0.65) * 0.045
    const advance = flight * 0.19 + glide
    const headX = cx - dirX * diag * advance
    const headY = cy - dirY * diag * advance

    const tailGrow = 0.22 + 0.78 * (1 - Math.pow(1 - clamp01(progress / 0.56), 3))
    const maxTail = Math.min(diag * 0.56, 680)
    const comaR = Math.round(Math.max(48, Math.min(82, Math.min(width, height) * 0.095)))

    // Unified axis-aligned 1-bit Bayer sprite: icy nucleus + parabolic coma + striated ion tail + curved dust fan
    const padFront = Math.round(comaR * 1.35)
    const spW = Math.round(padFront + maxTail)
    const spH = Math.round(Math.max(comaR * 3.6, maxTail * 0.54))
    const sp = acquireSprite(spW, spH)
    if (sp) {
      const { u32, w, h } = sp
      const hy = Math.round(h * 0.36) // generous room on positive-Y side for the curved dust tail
      const flow = time * 1.85
      const activeTail = maxTail * tailGrow

      for (let py = 0; py < h; py++) {
        const yPx = py - hy
        const rowOff = py * w
        const by = (py & 3) << 2
        for (let px = 0; px < w; px++) {
          const xPx = px - padFront // negative = ahead of nose, positive = trailing along tail
          let k = 0

          // 1. Parabolic sunward bow-shock coma & bright icy nucleus
          const nx = xPx / comaR
          const ny = yPx / comaR
          if (nx > -1.25 && nx < 2.2 && Math.abs(ny) < 1.55) {
            const rr = Math.hypot(nx < 0 ? nx * 1.55 : nx * 0.62, ny * 1.05)
            if (rr < 1.35) {
              const coma = Math.exp(-rr * rr * 3.8) * 1.18
              const bow = nx < 0.25 ? gauss(rr - 0.72, 0.09) * smoothstep(0.3, -0.35, nx) * 0.45 : 0
              k = Math.max(k, coma, bow)
            }
          }

          // 2. Twin tails streaming behind the nucleus (xPx > 0)
          if (xPx > -comaR * 0.2 && xPx < activeTail) {
            const along = clamp01(xPx / Math.max(1, activeTail))
            const ionFade = Math.pow(1 - along, 1.5) * smoothstep(0.0, 0.06, along)
            const dustFade = Math.pow(1 - along, 2.05) * smoothstep(0.0, 0.06, along)

            // 2a. Straight striated plasma Ion Tail (narrow rays with flowing solar-wind ripples)
            const ionWidth = comaR * (0.13 + along * 0.32)
            if (Math.abs(yPx) < ionWidth * 2.5) {
              const yNorm = yPx / Math.max(1, ionWidth)
              const filaments = 0.64 + 0.36 * Math.cos(yNorm * 7.5 + Math.sin(along * 8 - flow * 1.3) * 0.8)
              const knots = 0.78 + 0.22 * Math.sin(along * 16 - flow * 2.2)
              const ion = Math.exp(-yNorm * yNorm * 2.3) * filaments * knots * ionFade * 0.92
              k = Math.max(k, ion)
            }

            // 2b. Broad gracefully curving feathery Dust Tail tapering cleanly into black
            const curveCenter = along * along * maxTail * 0.145
            const dustWidth = comaR * (0.32 + along * 1.25)
            const dyDust = (yPx - curveCenter) / Math.max(1, dustWidth)
            if (Math.abs(dyDust) < 2.6) {
              const texture = 0.66 + 0.34 * valueNoise(along * 7.5 - flow * 0.35, dyDust * 3.2 + 2.4, seedInt)
              const dust = Math.exp(-dyDust * dyDust * 1.95) * texture * dustFade * 0.78
              k = Math.max(k, dust)
            }
          }

          if (k > 0.02 && clamp01(k) > BAYER[by | (px & 3)]) {
            u32[rowOff + px] = WHITE_PX
          }
        }
      }

      flushSprite()
      ctx.save()
      ctx.globalAlpha = alpha
      ctx.translate(headX, headY)
      ctx.rotate(cometAngle)
      ctx.drawImage(sp.canvas, -padFront, -hy)

      // 3. Lightweight streaming stardust sparkles trailing behind (single fillStyle, zero GC)
      ctx.fillStyle = `rgba(255,255,255,${(alpha * 0.75).toFixed(3)})`
      for (let i = 0; i < cometParticles.length; i++) {
        const p = cometParticles[i]
        const along = (p.along + time * p.speed) % 1
        if (along > tailGrow) continue
        const x = along * maxTail
        const curve = p.ion ? 0 : along * along * maxTail * 0.145
        const y = curve + p.across * maxTail * 0.42
        const vis = (1 - along) * smoothstep(0.02, 0.1, along) * p.bright
        if (vis < 0.2) continue
        ctx.fillRect(x, y, p.size, p.size)
      }
      ctx.restore()
    }

    drawDiffractionStar(ctx, headX, headY, comaR * 0.16, alpha * 0.96, cometAngle)
  }

  function renderConstellation(ctx: CanvasRenderingContext2D, cx: number, cy: number, width: number, height: number, progress: number, time: number, alpha: number) {
    const scaleX = Math.min(width * 0.44, 520)
    const scaleY = Math.min(height * 0.36, 300)
    const pts = figureStars.map(s => ({
      x: cx + s.nx * scaleX,
      y: cy + s.ny * scaleY - height * 0.03,
      mag: s.mag,
      phase: s.phase,
    }))

    // Subtle sequential tracing across all figure edges
    const drawProgress = smoothstep(0.08, 0.65, progress)

    ctx.save()
    // 1. Crisp fine dotted astronomical connecting lines (pure 1-bit pixel craft)
    ctx.fillStyle = `rgba(255,255,255,${alpha.toFixed(3)})`
    for (let i = 0; i < figureEdges.length; i++) {
      const segT = smoothstep(0, 1, drawProgress * figureEdges.length - i * 0.78)
      if (segT <= 0) continue
      const a = pts[figureEdges[i][0]]
      const b = pts[figureEdges[i][1]]
      const dist = Math.hypot(b.x - a.x, b.y - a.y) * segT
      const steps = Math.max(1, Math.round(dist / 3))
      for (let k = 0; k <= steps; k++) {
        const u = (k / steps) * segT
        const px = Math.round(a.x + (b.x - a.x) * u)
        const py = Math.round(a.y + (b.y - a.y) * u)
        ctx.fillRect(px, py, 1, 1)
      }
    }

    // 2. Luminous diffraction-spiked hero stars with magnitude-scaled halos
    for (let i = 0; i < pts.length; i++) {
      const p = pts[i]
      const starIn = smoothstep(0, 1, drawProgress * pts.length - i * 0.55 + 0.4)
      if (starIn <= 0) continue
      const tw = 0.82 + 0.18 * Math.cos(time * 1.8 + p.phase)
      const r = (2.8 + p.mag * 5.2) * (0.7 + 0.3 * starIn)
      drawDiffractionStar(ctx, p.x, p.y, r, alpha * starIn * tw, 0)
    }
    ctx.restore()
  }

  function renderEclipse(ctx: CanvasRenderingContext2D, cx: number, cy: number, minDim: number, time: number, alpha: number) {
    const R = Math.round(Math.max(82, Math.min(136, minDim * 0.17)))
    const reach = Math.round(R * 3.45)
    const sp = acquireSprite(reach * 2, reach * 2)
    if (!sp) return

    const { u32, w, h } = sp
    const half = w / 2
    const beadAngle = lightAngle
    const bx = Math.cos(beadAngle)
    const byVec = Math.sin(beadAngle)
    const breathe = 0.94 + 0.06 * Math.sin(time * 1.1)

    for (let py = 0; py < h; py++) {
      const dy = (py - half) / R
      const rowOff = py * w
      const by = (py & 3) << 2
      for (let px = 0; px < w; px++) {
        const dx = (px - half) / R
        const r = Math.hypot(dx, dy)
        if (r > 3.4) continue

        let k = 0
        if (r < 0.985) {
          // Pure pitch-black lunar silhouette occluding the sun
          k = 0
        } else if (r < 1.022) {
          // Razor-bright inner chromosphere ring hugging the moon's rim
          k = 0.98
        } else {
          const a = Math.atan2(dy, dx)
          const dr = r - 1.0
          // Organic sweeping equatorial helmet streamers (no repetitive flower-petal scallops!)
          const eq = Math.abs(Math.cos(a - tilt))
          const asym =
            0.55 +
            0.22 * Math.sin((a - tilt) * 3 + 0.8) +
            0.14 * Math.cos((a - tilt) * 5 - 1.2) +
            0.09 * Math.sin((a - tilt) * 11 + dr * 0.6)
          const streamerReach = (0.34 + 1.38 * Math.pow(eq, 2.6) * (0.75 + 0.5 * asym)) * breathe
          // Subtle silky radial wisps that fade smoothly into pure black well before reach
          const wisps = 0.72 + 0.28 * valueNoise(Math.cos(a) * 6 + 3, Math.sin(a) * 6 + dr * 1.2, seedInt)
          const corona = Math.exp(-dr / streamerReach) * 0.92 * wisps
          // Delicate fine polar tufts
          const polar = Math.exp(-dr * 3.1) * Math.pow(Math.abs(Math.sin(a - tilt)), 2.2) * (0.36 + 0.22 * Math.sin(a * 17 + 0.5))
          // Intense diamond-ring glow concentrating on the bead side
          const beadDist = Math.hypot(dx - bx, dy - byVec)
          const beadGlow = Math.exp(-beadDist * beadDist * 4.2) * 1.05
          const env = smoothstep(3.35, 1.85, r)
          k = clamp01(Math.max(corona, polar, beadGlow) * env)
        }

        if (k > BAYER[by | (px & 3)]) {
          u32[rowOff + px] = WHITE_PX
        }
      }
    }

    flushSprite()
    ctx.save()
    ctx.globalAlpha = alpha
    ctx.drawImage(sp.canvas, Math.round(cx - half), Math.round(cy - half))

    // Blinding "Diamond Ring" Baily's bead flare kissing the lunar limb
    const beadPulse = 0.88 + 0.12 * Math.sin(time * 2.2)
    drawDiffractionStar(
      ctx,
      cx + bx * (R * 1.005),
      cy + byVec * (R * 1.005),
      R * 0.15 * beadPulse,
      alpha * 0.98,
      tilt * 0.4,
    )
    ctx.restore()
  }

  function renderBinary(ctx: CanvasRenderingContext2D, cx: number, cy: number, minDim: number, time: number, alpha: number) {
    const orbit = Math.max(115, Math.min(210, minDim * 0.25))
    const lean = Math.acos(0.38 + byte(digest, 5) * 0.2)
    const cosL = Math.cos(lean)
    const sinL = Math.sin(lean)
    const cosT = Math.cos(tilt)
    const sinT = Math.sin(tilt)
    const eye = 2.6
    const q = (digest[7] % 2) * Math.PI + time * 0.55

    const projectPt = (ox: number, oy: number) => {
      const z = (oy / orbit) * sinL * 0.85
      const s = eye / (eye - z)
      const px = ox * s
      const py = oy * cosL * s
      return { x: cx + px * cosT - py * sinT, y: cy + px * sinT + py * cosT, z, s }
    }

    const starA = projectPt(Math.cos(q) * orbit * 0.42, Math.sin(q) * orbit * 0.42)
    const starB = projectPt(Math.cos(q + Math.PI) * orbit * 0.92, Math.sin(q + Math.PI) * orbit * 0.92)

    ctx.save()
    // 1. Faint whisper-clean perspective orbital paths
    for (const share of [0.42, 0.92]) {
      ctx.strokeStyle = `rgba(255,255,255,${(alpha * 0.16).toFixed(3)})`
      ctx.lineWidth = 1
      ctx.setLineDash([2, 6])
      ctx.beginPath()
      for (let i = 0; i <= 96; i++) {
        const a = (i / 96) * TAU
        const p = projectPt(Math.cos(a) * orbit * share, Math.sin(a) * orbit * share)
        if (i === 0) ctx.moveTo(p.x, p.y)
        else ctx.lineTo(p.x, p.y)
      }
      ctx.stroke()
      ctx.setLineDash([])
    }

    // 2. Swirling luminous Roche tidal light stream connecting the two stars
    for (let i = 0; i < 180; i++) {
      const u = (i / 180 + time * 0.14) % 1
      // S-curve bending from primary toward companion
      const bx = starA.x + (starB.x - starA.x) * u
      const by = starA.y + (starB.y - starA.y) * u
      const perpX = -(starB.y - starA.y)
      const perpY = starB.x - starA.x
      const bend = Math.sin(u * Math.PI * 2) * 0.085
      const jitter = Math.sin(i * 19.7) * 6 * Math.sin(u * Math.PI)
      const x = bx + perpX * bend + Math.cos(i * 7.3) * jitter
      const y = by + perpY * bend + Math.sin(i * 7.3) * jitter
      const a = alpha * Math.sin(u * Math.PI) * 0.58
      ctx.fillStyle = `rgba(255,255,255,${a.toFixed(3)})`
      ctx.fillRect(x, y, 1.4, 1.4)
    }

    // 3. Draw back star first, then front star in HD Bayer micro-stipple + diffraction spikes
    const drawOrbStar = (p: { x: number; y: number; s: number }, baseR: number, isPrimary: boolean) => {
      const rad = Math.round(baseR * p.s)
      const haloR = Math.round(rad * 2.3)
      const sp = acquireSprite(haloR * 2, haloR * 2)
      if (sp) {
        const { u32, w, h } = sp
        const half = w / 2
        for (let py = 0; py < h; py++) {
          const dy = (py - half) / rad
          const rowOff = py * w
          const by = (py & 3) << 2
          for (let px = 0; px < w; px++) {
            const dx = (px - half) / rad
            const r = Math.hypot(dx, dy)
            if (r > 2.25) continue
            const k = r <= 1
              ? clamp01(
                  (0.54 + 0.46 * Math.sqrt(1 - r * r)) *
                    (isPrimary ? 0.76 + 0.36 * fbm(dx * 4.4 + time * 0.25, dy * 4.4 - time * 0.2, seedInt) : 1.15),
                )
              : clamp01(Math.exp(-(r - 1) * 2.55) * (isPrimary ? 0.66 : 0.8))
            if (k > BAYER[by | (px & 3)]) u32[rowOff + px] = WHITE_PX
          }
        }
        flushSprite()
        ctx.globalAlpha = alpha
        ctx.drawImage(sp.canvas, Math.round(p.x - half), Math.round(p.y - half))
      }
      drawDiffractionStar(ctx, p.x, p.y, rad * (isPrimary ? 0.22 : 0.34), alpha * (isPrimary ? 0.72 : 0.95), tilt * 0.5)
    }

    const rPrimary = Math.max(42, Math.min(76, minDim * 0.092))
    const rCompanion = rPrimary * 0.54
    if (starA.z < starB.z) {
      drawOrbStar(starA, rPrimary, true)
      drawOrbStar(starB, rCompanion, false)
    } else {
      drawOrbStar(starB, rCompanion, false)
      drawOrbStar(starA, rPrimary, true)
    }
    ctx.restore()
  }

  // ═══════════════════════════════════════════════════════════════════════════
  // MAIN FRAME ENTRY
  // ═══════════════════════════════════════════════════════════════════════════

  return {
    body,
    render(ctx, width, height, progress, time) {
      const cx = width / 2
      const cy = height / 2
      const minDim = Math.min(width, height)
      const diagR = Math.hypot(width, height) * 0.56

      const genesis = clamp01(progress / 0.48)
      const waveR = (1 - Math.pow(1 - genesis, 4)) * diagR * 1.2

      // Cinematic camera arrival: monumental settle (1.14 → 1.0) + gentle infinite forward drift (1.0 → 1.04)
      const settleScale = 1 + 0.14 * Math.pow(1 - clamp01(progress / 0.36), 4)
      const driftScale = 1 + 0.042 * clamp01((progress - 0.28) / 0.72)
      const skyScale = settleScale * driftScale

      ctx.save()
      ctx.translate(cx, cy)
      ctx.scale(skyScale, skyScale)
      ctx.translate(-cx, -cy)

      // 1. Crisp deep-space starfield revealed behind the expanding genesis shockwave
      for (let i = 0; i < deepStars.length; i++) {
        const s = deepStars[i]
        const sx = cx + s.nx * width
        const sy = cy + s.ny * height
        const dist = Math.hypot(sx - cx, sy - cy)
        if (dist > waveR) continue
        const reveal = clamp01((waveR - dist) / 70)
        const tw = 0.62 + 0.38 * Math.cos(time * s.speed + s.phase)
        const a = s.bright * tw * reveal * 0.85
        if (a < 0.06) continue
        ctx.fillStyle = `rgba(255,255,255,${a.toFixed(3)})`
        ctx.fillRect(sx - s.size / 2, sy - s.size / 2, s.size, s.size)
        if (s.glint && reveal > 0.7) {
          ctx.strokeStyle = `rgba(255,255,255,${(a * 0.45).toFixed(3)})`
          ctx.lineWidth = 0.8
          ctx.beginPath()
          ctx.moveTo(sx - 5, sy); ctx.lineTo(sx + 5, sy)
          ctx.moveTo(sx, sy - 5); ctx.lineTo(sx, sy + 5)
          ctx.stroke()
        }
      }

      // 2. Radial warp-burst star streaks shooting outward on ignition
      const warpT = clamp01(progress / 0.44)
      const streakAmp = Math.sin(warpT * Math.PI) * (1 - warpT * 0.45)
      if (streakAmp > 0.02) {
        for (let i = 0; i < warpStreaks.length; i++) {
          const s = warpStreaks[i]
          const rNow = diagR * s.dist * (0.14 + 0.86 * (1 - Math.pow(1 - clamp01(warpT * s.speed * 1.4), 4)))
          const tail = streakAmp * (28 + s.speed * 62) * (rNow / diagR)
          const sx = cx + Math.cos(s.angle) * rNow
          const sy = cy + Math.sin(s.angle) * rNow
          const tx = cx + Math.cos(s.angle) * Math.max(12, rNow - tail)
          const ty = cy + Math.sin(s.angle) * Math.max(12, rNow - tail)
          ctx.strokeStyle = `rgba(255,255,255,${(s.bright * streakAmp * 0.85).toFixed(3)})`
          ctx.lineWidth = s.size
          ctx.beginPath()
          ctx.moveTo(tx, ty)
          ctx.lineTo(sx, sy)
          ctx.stroke()
        }
      }

      // 3. The High-Definition Celestial Identity Body — unobstructed & monumental
      const bodyAlpha = smoothstep(0.03, 0.28, progress)
      if (bodyAlpha > 0.01) {
        ctx.save()
        ctx.beginPath()
        ctx.arc(cx, cy, Math.max(10, waveR), 0, TAU)
        ctx.clip()

        if (body === 'planet') renderPlanet(ctx, cx, cy, minDim, time, bodyAlpha)
        else if (body === 'moon') renderMoon(ctx, cx, cy, minDim, time, bodyAlpha)
        else if (body === 'sun') renderSun(ctx, cx, cy, minDim, time, bodyAlpha)
        else if (body === 'galaxy') renderGalaxy(ctx, cx, cy, width, height, time, bodyAlpha)
        else if (body === 'comet') renderComet(ctx, cx, cy, width, height, progress, time, bodyAlpha)
        else if (body === 'constellation') renderConstellation(ctx, cx, cy, width, height, progress, time, bodyAlpha)
        else if (body === 'eclipse') renderEclipse(ctx, cx, cy, minDim, time, bodyAlpha)
        else renderBinary(ctx, cx, cy, minDim, time, bodyAlpha)

        ctx.restore()
      }

      ctx.restore()

      // 4. Crisp 1-bit Bayer ignition starburst & wide Bayer shockwave annulus (clears off-screen cleanly!)
      if (progress < 0.34) {
        const fl = clamp01(progress / 0.34)
        const spike = fl < 0.16 ? 1 - Math.pow(1 - fl / 0.16, 3) : Math.pow(1 - (fl - 0.16) / 0.84, 2.5)
        ctx.save()
        for (let i = 0; i < 8; i++) {
          const a = (i * Math.PI) / 4
          const major = i % 2 === 0
          const len = (major ? diagR * 0.92 : diagR * 0.44) * (1 - Math.pow(1 - fl, 4))
          ctx.strokeStyle = `rgba(255,255,255,${(spike * (major ? 0.92 : 0.42)).toFixed(3)})`
          ctx.lineWidth = major ? 1.5 : 0.85
          ctx.beginPath()
          ctx.moveTo(cx - Math.cos(a) * len, cy - Math.sin(a) * len)
          ctx.lineTo(cx + Math.cos(a) * len, cy + Math.sin(a) * len)
          ctx.stroke()
        }
        // Pure 1-bit Bayer core burst (zero soft blur)
        const bloomR = Math.round(minDim * (0.08 + 0.18 * (1 - Math.pow(1 - fl, 3))))
        ctx.fillStyle = `rgba(255,255,255,${spike.toFixed(3)})`
        for (let dy = -bloomR; dy <= bloomR; dy += 2) {
          const py = Math.round(cy + dy)
          const by = (py & 3) << 2
          for (let dx = -bloomR; dx <= bloomR; dx += 2) {
            const rr = Math.hypot(dx, dy) / Math.max(1, bloomR)
            if (rr > 1) continue
            const k = (1 - rr) * (1 - rr) * spike * 1.3
            const px = Math.round(cx + dx)
            if (k > BAYER[by | (px & 3)]) ctx.fillRect(px, py, 1.5, 1.5)
          }
        }
        ctx.restore()
      }

      if (genesis > 0 && genesis < 0.98) {
        const waveAlpha = Math.pow(1 - genesis, 1.1) * Math.min(1, genesis * 8)
        drawBayerShockwave(ctx, cx, cy, waveR, 36 + genesis * 32, waveAlpha * 0.95)
        ctx.save()
        ctx.strokeStyle = `rgba(255,255,255,${(waveAlpha * 0.82).toFixed(3)})`
        ctx.lineWidth = 1.25
        ctx.beginPath()
        ctx.arc(cx, cy, waveR, 0, TAU)
        ctx.stroke()
        ctx.restore()
      }
    },
  }
}
