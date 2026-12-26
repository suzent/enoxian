import { afterEach, expect, it, vi } from 'vitest'
import { circleDissolve, cover } from './circleDissolve'

afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals(); document.body.innerHTML = '' })

it('covers everything at first and nothing at the end, the near edge clearing first', () => {
  expect(cover(0, 0)).toBeGreaterThanOrEqual(1)
  expect(cover(1, 1)).toBeLessThanOrEqual(0)
  expect(cover(0, .5)).toBeLessThan(cover(1, .5))
})

it('removes its canvas when it finishes, and at once when another switch interrupts it', () => {
  let frame: FrameRequestCallback = () => {}
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { frame = cb; return 1 })
  vi.stubGlobal('cancelAnimationFrame', () => {})
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({ fillRect() {}, putImageData() {}, getImageData: (_x: number, _y: number, w: number, h: number) => ({ data: new Uint8ClampedArray(w * h * 4) }) } as unknown as CanvasRenderingContext2D)
  const list = document.body.appendChild(document.createElement('div'))
  Object.defineProperties(list, { clientWidth: { value: 80 }, clientHeight: { value: 40 } })
  const canvases = () => document.querySelectorAll('.circle-dissolve').length
  circleDissolve(list)
  frame(10); frame(60)
  expect(canvases()).toBe(1)
  frame(1000)
  expect(canvases()).toBe(0)
  const stop = circleDissolve(list)
  stop()
  expect(canvases()).toBe(0)
})
