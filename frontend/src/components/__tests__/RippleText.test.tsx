import { act, render } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import RippleText from '../ui/RippleText'

const letters = (root: HTMLElement) => root.querySelectorAll('.ripple-letter').length
afterEach(() => { vi.useRealTimers(); vi.unstubAllGlobals() })

it('runs once when the name is picked, then is plain text again', () => {
  vi.useFakeTimers()
  const { container, rerender } = render(<RippleText text="设计 lab" active={false} />)
  expect(letters(container)).toBe(0)
  rerender(<RippleText text="设计 lab" active />)
  expect(letters(container)).toBe(6)
  expect(container.querySelector('.sr-only')!.textContent).toBe('设计 lab')
  act(() => { vi.advanceTimersByTime(1000) })
  expect(container.innerHTML).toBe('设计 lab')
})

it('stays plain for a name already picked, and with reduced motion', () => {
  expect(letters(render(<RippleText text="ops" active />).container)).toBe(0)
  vi.stubGlobal('matchMedia', () => ({ matches: true }))
  expect(letters(render(<RippleText text="ops" active arriving />).container)).toBe(0)
})
