import type { ReactNode } from 'react'
import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import App from './App'

vi.mock('./context/AppContext', () => ({
  AppProvider: ({ children }: { children: ReactNode }) => children,
  useApp: () => ({ circles: [{ circle_id: 'test' }], activeCircleId: 'test' }),
}))
vi.mock('./context/ChannelContext', () => ({
  ChannelProvider: ({ children }: { children: ReactNode }) => children,
  useChannels: () => ({ home: false }),
}))
vi.mock('./context/DmContext', () => ({
  DmProvider: ({ children }: { children: ReactNode }) => children,
  useDm: () => ({ open: null }),
}))
vi.mock('./components/CircleSidebar', () => ({ default: () => <aside className="app-circles-sidebar" /> }))
vi.mock('./components/RightPanel', () => ({ default: () => <aside className="app-right-panel" /> }))
vi.mock('./components/ChatPanel', () => ({ default: () => null }))
vi.mock('./components/RecommendedSetup', () => ({ default: () => null }))
vi.mock('./components/RitualTransition', () => ({ default: () => null }))

afterEach(() => {
  vi.unstubAllGlobals()
  localStorage.clear()
})

it.each([
  { name: 'circles', side: 'left', initial: 220, delta: 50 },
  { name: 'workspace', side: 'right', initial: 300, delta: -50 },
])('resizes the $name sidebar live and restores the committed width on cancel', ({ name, side, initial, delta }) => {
  vi.stubGlobal('innerWidth', 1440)
  vi.stubGlobal('matchMedia', () => ({ matches: false, addEventListener() {}, removeEventListener() {} }))
  let paint = () => {}
  const requestFrame = vi.fn((callback: () => void) => { paint = callback; return 1 })
  vi.stubGlobal('requestAnimationFrame', requestFrame)
  vi.stubGlobal('cancelAnimationFrame', vi.fn())
  localStorage.setItem('enoxian.layout.v4', JSON.stringify({ rightPanelOpen: true }))
  const { container } = render(<App />)
  const handle = screen.getByRole('separator', { name: `Resize ${name} sidebar` })
  const shell = container.querySelector<HTMLElement>('.app-shell')!
  const width = () => shell.style.getPropertyValue(`--${side}-panel-width`)
  handle.setPointerCapture = vi.fn()
  handle.hasPointerCapture = () => false
  const panel = container.querySelector(side === 'left' ? '.app-circles-sidebar' : '.app-right-panel')!
  vi.spyOn(panel, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, initial, 600))
  const pointer = { pointerId: 1, isPrimary: true, button: 0 }
  fireEvent.pointerDown(handle, { ...pointer, clientX: 500 })
  fireEvent.pointerMove(handle, { ...pointer, clientX: 500 + delta / 2 })
  fireEvent.pointerMove(handle, { ...pointer, clientX: 500 + delta })
  expect(requestFrame).toHaveBeenCalledTimes(1)
  paint()
  expect(width()).toBe(`${initial + 50}px`)
  expect(handle).toHaveAttribute('aria-valuenow', String(initial + 50))
  fireEvent.pointerUp(handle, { ...pointer, clientX: 500 + delta * 2 })
  expect(handle).toHaveAttribute('aria-valuenow', String(initial + 100))
  expect(width()).toBe(`${initial + 100}px`)
  vi.mocked(panel.getBoundingClientRect).mockReturnValue(new DOMRect(0, 0, initial + 100, 600))
  fireEvent.pointerDown(handle, { ...pointer, clientX: 500 })
  fireEvent.pointerMove(handle, { ...pointer, clientX: 500 - delta })
  paint()
  expect(width()).toBe(`${initial + 50}px`)
  fireEvent.pointerCancel(handle, pointer)
  expect(width()).toBe(`${initial + 100}px`)
  expect(handle).toHaveAttribute('aria-valuenow', String(initial + 100))
  expect(handle).not.toHaveClass('is-dragging')
})
