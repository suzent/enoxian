import { describe, expect, it } from 'vitest'
import { render } from '@testing-library/react'
import AsciiReel, { ASCII_BRAILLE_SPINNER, ASCII_LOCK_CHEVRON } from '../AsciiReel'

describe('AsciiReel', () => {
  it('renders an aria-hidden vertical glyph track for one-shot and looping ASCII reels', () => {
    const { container, rerender } = render(<AsciiReel frames={ASCII_LOCK_CHEVRON} mode="once" />)
    const root = container.querySelector('.ascii-reel--once') as HTMLElement
    expect(root).not.toBeNull()
    expect(root.getAttribute('aria-hidden')).toBe('true')
    expect(root.getAttribute('data-frames')).toBe('4')
    expect(root.style.getPropertyValue('--reel-end-once')).toBe('-75%')
    expect(root.querySelectorAll('.ascii-reel__cell')).toHaveLength(4)

    rerender(<AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />)
    const loop = container.querySelector('.ascii-reel--loop') as HTMLElement
    expect(loop).not.toBeNull()
    expect(loop.getAttribute('data-frames')).toBe('10')
    expect(loop.querySelectorAll('.ascii-reel__cell')).toHaveLength(10)
  })
})
