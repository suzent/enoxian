import { describe, expect, it } from 'vitest'
import { evenly, rings, seeds } from './circleHalftone'

describe('evenly', () => {
  it('keeps the same distance between dots all the way round a flat ellipse', () => {
    const dots = evenly(a => ({ x: Math.cos(a) * 40, y: Math.sin(a) * 9 }), 1.15)
    const gaps = dots.map((p, i) => { const q = dots[(i + 1) % dots.length]; return Math.hypot(p.x - q.x, p.y - q.y) })
    expect(Math.min(...gaps)).toBeGreaterThan(1.1)
    expect(Math.max(...gaps)).toBeLessThan(1.2)
  })
})

describe('rings and seeds', () => {
  const nearest = (dots: { x: number; y: number }[]) => dots.map((p, i) => Math.min(...dots.filter((_, j) => j !== i).map(q => Math.hypot(p.x - q.x, p.y - q.y))))

  it('gives a thin line a whole ring of its own', () => {
    const line = rings(18, [11.5, 4.1]).filter(p => Math.abs(Math.hypot(p.x, p.y) - 4.1) < .001)
    expect(line).toHaveLength(Math.round(Math.PI * 2 * 4.1))
  })

  it('keeps dots inside the disc and from touching', () => {
    for (const dots of [rings(18), rings(18, [11.5, 4.1]), seeds(18)]) {
      expect(Math.max(...dots.map(p => Math.hypot(p.x, p.y)))).toBeLessThanOrEqual(18.02)
      expect(Math.min(...nearest(dots))).toBeGreaterThan(.7)
    }
  })
})
