import { act, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import HoldButton from '../ui/HoldButton'

beforeEach(() => { vi.useFakeTimers({ toFake: ['requestAnimationFrame', 'cancelAnimationFrame', 'performance'] }) })
afterEach(() => { vi.useRealTimers() })

const wait = (ms: number) => act(() => { vi.advanceTimersByTime(ms) })

describe('HoldButton', () => {
  it('ignores a tap', () => {
    const onConfirm = vi.fn()
    render(<HoldButton label="Hold to remove" onConfirm={onConfirm} />)
    const button = screen.getByRole('button')
    fireEvent.pointerDown(button)
    wait(200)
    fireEvent.pointerUp(button)
    fireEvent.click(button, { detail: 1 })
    wait(2000)
    expect(onConfirm).not.toHaveBeenCalled()
    expect(button).not.toHaveClass('is-holding')
  })

  it('confirms once after a full hold', () => {
    const onConfirm = vi.fn()
    render(<HoldButton label="Hold to remove" onConfirm={onConfirm} />)
    const button = screen.getByRole('button')
    fireEvent.pointerDown(button)
    wait(2000)
    fireEvent.pointerUp(button)
    fireEvent.click(button, { detail: 1 })
    wait(500)
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })

  it('works as a normal button from the keyboard', () => {
    const onConfirm = vi.fn()
    render(<HoldButton label="Hold to remove" onConfirm={onConfirm} />)
    fireEvent.click(screen.getByRole('button'), { detail: 0 })
    expect(onConfirm).toHaveBeenCalledTimes(1)
  })
})
