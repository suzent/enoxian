import { describe, expect, it } from 'vitest'
import { evenly } from './circleHalftone'

describe('evenly', () => {
  it('keeps the same distance between dots all the way round a flat ellipse', () => {
    const dots = evenly(a => ({ x: Math.cos(a) * 40, y: Math.sin(a) * 9 }), 1.15)
    const gaps = dots.map((p, i) => { const q = dots[(i + 1) % dots.length]; return Math.hypot(p.x - q.x, p.y - q.y) })
    expect(Math.min(...gaps)).toBeGreaterThan(1.1)
    expect(Math.max(...gaps)).toBeLessThan(1.2)
  })
})
