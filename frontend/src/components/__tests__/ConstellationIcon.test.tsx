import { render } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import ConstellationIcon from '../ConstellationIcon'

const waving = (root: HTMLElement) => !!root.querySelector('.circle-row__wave')

describe('ConstellationIcon', () => {
  afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals() })

  const withCanvas = () => vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
    scale() {}, clearRect() {}, fillRect() {},
  } as unknown as CanvasRenderingContext2D)

  it('plays when its row is picked, not when it is already open', () => {
    withCanvas()
    const { container, rerender } = render(<ConstellationIcon active />)
    expect(waving(container)).toBe(false)
    rerender(<ConstellationIcon active={false} />)
    rerender(<ConstellationIcon active />)
    expect(waving(container)).toBe(true)
    rerender(<ConstellationIcon active={false} />)
    expect(waving(container)).toBe(false)
  })

  it('stays still when the system asks for reduced motion', () => {
    withCanvas()
    vi.stubGlobal('matchMedia', () => ({ matches: true }))
    const { container, rerender } = render(<ConstellationIcon active={false} />)
    rerender(<ConstellationIcon active />)
    expect(waving(container)).toBe(false)
  })
})
