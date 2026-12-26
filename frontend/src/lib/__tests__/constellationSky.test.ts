import { describe, expect, it } from 'vitest'
import { drawSky, type SkyOptions } from '../constellationSky'
import { IDENTITY_BODIES } from '../identityMark'

/** Enough of a 2D context to count the dots drawn. */
function fakeContext() {
  let dots = 0
  const ctx = {
    fillStyle: '',
    save() {}, restore() {},
    fillRect() { dots++ },
  }
  return { ctx: ctx as unknown as CanvasRenderingContext2D, dots: () => dots }
}

const digestFor = (bodyIndex: number) => {
  const d = new Uint8Array(32).map((_, i) => (i * 37 + 11) & 255)
  d[31] = 8 * 5 + bodyIndex
  return d
}

const DEVICES = [
  { key: 'mac', online: true, selected: true },
  { key: 'dgx', online: false },
  { key: 'ipad', online: true },
]

const sky = (bodyIndex: number, time: number, opening: Partial<SkyOptions> = {}) => {
  const { ctx, dots } = fakeContext()
  const stars = drawSky(ctx, {
    digest: digestFor(bodyIndex), devices: DEVICES, width: 900, height: 640,
    cx: 450, cy: 330, markR: 82, time, dark: false, color: '#000', ...opening,
  })
  return { stars, dots: dots() }
}

describe('My constellation sky', () => {
  it.each(IDENTITY_BODIES.map((body, i) => [body, i] as const))('places every device for a %s', (_body, i) => {
    const { stars, dots } = sky(i, 3)
    expect(stars.map(s => s.key)).toEqual(['mac', 'dgx', 'ipad'])
    for (const star of stars) {
      expect(Number.isFinite(star.x) && Number.isFinite(star.y)).toBe(true)
      expect(star.r).toBeGreaterThan(0)
      // Away from the mark, so a star never sits on this device.
      if (!star.hidden) expect(Math.hypot(star.x - 450, star.y - 330)).toBeGreaterThan(82)
    }
    expect(dots).toBeGreaterThan(500)
  })

  it('opens from nothing to the finished sky without moving a star', () => {
    const sun = IDENTITY_BODIES.indexOf('sun')
    const [none, half, full, plain] = [
      sky(sun, 5, { reveal: 0, lit: () => 0 }), sky(sun, 5, { reveal: .5, lit: () => .5 }), sky(sun, 5, { reveal: 1, lit: () => 1 }), sky(sun, 5),
    ]
    expect(none.dots).toBe(0)
    expect(half.dots).toBeGreaterThan(0)
    expect(half.dots).toBeLessThan(full.dots)
    expect(full.dots).toBe(plain.dots)
    expect(half.stars).toEqual(plain.stars)
  })

  it('draws the same sky for the same moment', () => {
    const sun = IDENTITY_BODIES.indexOf('sun')
    expect(sky(sun, 5).stars).toEqual(sky(sun, 5).stars)
  })

  it('moves the devices along their orbits as time passes', () => {
    const sun = IDENTITY_BODIES.indexOf('sun')
    const [a, b] = [sky(sun, 0).stars[0], sky(sun, 20).stars[0]]
    expect(Math.hypot(a.x - b.x, a.y - b.y)).toBeGreaterThan(5)
  })

  it.each(IDENTITY_BODIES.map((body, i) => [body, i] as const))('keeps every %s star on a narrow page', (_body, i) => {
    for (const seed of [0, 64, 128, 255]) {
      const d = digestFor(i); d[5] = seed; d[13] = 255 - seed
      const { ctx } = fakeContext()
      for (const time of [0, 7, 31]) {
        const stars = drawSky(ctx, { digest: d, devices: DEVICES, width: 375, height: 600, cx: 187.5, cy: 316, markR: 56, time, dark: true, color: '#fff' })
        for (const s of stars.filter(s => !s.hidden)) {
          expect(s.x).toBeGreaterThanOrEqual(0)
          expect(s.x).toBeLessThanOrEqual(375)
          expect(s.y).toBeGreaterThanOrEqual(0)
          expect(s.y).toBeLessThanOrEqual(600)
        }
      }
    }
  })

  it.each(IDENTITY_BODIES.map((body, i) => [body, i] as const))('keeps every %s star clear of the right drawer and central mark', (_body, i) => {
    const d = digestFor(i)
    const { ctx } = fakeContext()
    const drawer = 312
    const width = 1200, height = 760
    const cx = (width - drawer) / 2, cy = height / 2 + 12, markR = 80
    const safeInset = { left: 90, right: drawer + 90, top: 108, bottom: 84 }
    for (const time of [0, 6, 17]) {
      const stars = drawSky(ctx, { digest: d, devices: DEVICES, width, height, cx, cy, markR, time, dark: false, color: '#000', safeInset })
      for (const s of stars.filter(s => !s.hidden)) {
        expect(s.x).toBeGreaterThanOrEqual(safeInset.left)
        expect(s.x).toBeLessThanOrEqual(width - safeInset.right)
        expect(s.y).toBeGreaterThanOrEqual(safeInset.top)
        expect(s.y).toBeLessThanOrEqual(height - safeInset.bottom)
        expect(Math.hypot(s.x - cx, s.y - cy)).toBeGreaterThan(markR + 24)
      }
    }
  })
})
