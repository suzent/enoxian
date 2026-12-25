import { describe, expect, it } from 'vitest'
import { IDENTITY_BODIES, MarkFrameCache, drawIdentityMark, identityBody, identityDensity } from './identityMark'

const digest = (last: number, fill = 7) => {
  const d = new Uint8Array(32).map((_, i) => (i * 37 + fill) % 256)
  d[31] = last
  return d
}

describe('identity mark', () => {
  it('picks the body with the same rule as Suzent’s avatar', () => {
    IDENTITY_BODIES.forEach((body, i) => expect(identityBody(digest(i))).toBe(body))
    expect(identityBody(digest(8 + 2))).toBe('sun')
  })

  it('is the same for the same key and stays within [0, 1]', () => {
    for (let b = 0; b < 8; b++) {
      const d = digest(b)
      for (let i = 0; i < 200; i++) {
        const u = Math.cos(i) * (i % 10) / 10, v = Math.sin(i * 1.3) * (i % 7) / 7
        const k = identityDensity(d, u, v)
        expect(k).toBeGreaterThanOrEqual(0)
        expect(k).toBeLessThanOrEqual(1)
        expect(identityDensity(digest(b), u, v)).toBe(k)
      }
    }
  })

  it('gives every person the dotted rim that Circle marks lack', () => {
    const d = digest(3)
    const rim = Array.from({ length: 96 }, (_, i) => identityDensity(d, Math.cos(i / 96 * Math.PI * 2 + .01) * .94, Math.sin(i / 96 * Math.PI * 2 + .01) * .94))
    expect(rim.filter(k => k === 1).length).toBeGreaterThan(30)
  })

  it('ends each motion cycle where it started, so a mark settles back to rest', () => {
    for (let b = 0; b < 8; b++) {
      const d = digest(b)
      for (let i = 0; i < 200; i++) {
        const u = Math.cos(i) * (i % 10) / 10, v = Math.sin(i * 1.3) * (i % 7) / 7
        for (const dark of [false, true]) {
          expect(identityDensity(d, u, v, { phase: Math.PI * 2, dark })).toBeCloseTo(identityDensity(d, u, v, { dark }), 6)
        }
      }
    }
  })
})

describe('MarkFrameCache', () => {
  const markDigest = digest(7)
  const recorder = () => {
    const rects: number[][] = []
    const ctx = { save() {}, restore() {}, fillStyle: '', fillRect: (...r: number[]) => { rects.push(r) } }
    return { ctx: ctx as unknown as CanvasRenderingContext2D, rects }
  }

  it('draws exactly the same dots as an uncached mark, and reuses the frame', () => {
    const cache = new MarkFrameCache()
    const plain = recorder(), first = recorder(), again = recorder()
    const opts = { phase: 1.2, grid: 96, clean: true }
    drawIdentityMark(plain.ctx, 50, 50, 40, markDigest, '#000', opts)
    drawIdentityMark(first.ctx, 50, 50, 40, markDigest, '#000', { ...opts, cache })
    drawIdentityMark(again.ctx, 50, 50, 40, markDigest, '#000', { ...opts, cache })
    expect(first.rects).toEqual(plain.rects)
    expect(again.rects).toEqual(plain.rects)
  })
})
