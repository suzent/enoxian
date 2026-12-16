import { afterEach, describe, expect, it, vi } from 'vitest'

;(window as unknown as { __ENOX_TOKEN__?: string }).__ENOX_TOKEN__ = 'test-token'
const { getCircles } = await import('../api')

afterEach(() => vi.unstubAllGlobals())

describe('the Circle list', () => {
  it('puts the personal Circle first, under a readable name', async () => {
    vi.stubGlobal('fetch', vi.fn(async () => new Response(JSON.stringify([
      { circle_id: 'a', circle_name: 'research', personal: false },
      { circle_id: 'b', circle_name: '~devices-53956d8b', personal: true },
    ]), { status: 200, headers: { 'content-type': 'application/json' } })))
    const circles = await getCircles()
    expect(circles.map(c => c.circle_name)).toEqual(['My constellation', 'research'])
    expect(circles[0].circle_id).toBe('b')
  })
})
