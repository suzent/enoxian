import { describe, expect, it, vi } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import LandingPage from '../LandingPage'

const reloadCircles = vi.fn(async () => {})
const setActiveCircleId = vi.fn()
const leaveMock = vi.fn((_onDone: () => void) => {})

vi.mock('../../context/AppContext', () => ({
  useApp: () => ({ reloadCircles, setActiveCircleId }),
}))

vi.mock('../../api', () => ({
  getIdentity: vi.fn(async () => ({
    user_handle: 'suzy',
    device_label: 'macbook',
    has_user_key: true,
    user_pubkey_hex: 'aa'.repeat(32),
  })),
  setIdentity: vi.fn(async () => ({})),
  linkDevice: vi.fn(async () => ({ user_handle: 'suzy' })),
  initCircle: vi.fn(async () => ({ circle_id: 'circle-1' })),
  enterCircle: vi.fn(async () => ({ circle_id: 'circle-1' })),
  createUserIdentity: vi.fn(async () => ({ mnemonic: 'a b c' })),
}))

vi.mock('../ObeliskScene', () => ({
  buildObeliskScene: vi.fn(() => ({
    leave: leaveMock,
    dispose: vi.fn(),
  })),
}))

vi.mock('../OnboardingSetup', () => ({
  default: ({ onDone }: { onDone: () => void }) => (
    <button type="button" onClick={onDone}>finish-onboard</button>
  ),
}))

vi.mock('../CreateCircleForm', () => ({
  default: ({ onCreate }: { onCreate: () => void }) => (
    <button type="button" onClick={onCreate}>submit-create</button>
  ),
}))

describe('LandingPage exit transition', () => {
  it('plays the obelisk leave animation before reloading circles so the landing is not unmounted early', async () => {
    reloadCircles.mockClear()
    setActiveCircleId.mockClear()
    leaveMock.mockClear()
    const onEntered = vi.fn()

    render(<LandingPage onEntered={onEntered} />)

    fireEvent.click(await screen.findByText('CREATE NEW CIRCLE'))
    fireEvent.click(await screen.findByText('submit-create'))
    fireEvent.click(await screen.findByText('finish-onboard'))

    await waitFor(() => expect(leaveMock).toHaveBeenCalledTimes(1))
    // Must not reload circles while leave() is still playing, or App unmounts LandingPage mid-animation.
    expect(reloadCircles).not.toHaveBeenCalled()
    expect(onEntered).not.toHaveBeenCalled()

    const onLeaveDone = leaveMock.mock.calls[0][0]
    onLeaveDone()
    await waitFor(() => {
      expect(reloadCircles).toHaveBeenCalledTimes(1)
      expect(setActiveCircleId).toHaveBeenCalledWith('circle-1')
      expect(onEntered).toHaveBeenCalledWith('circle-1', 'DEFAULT')
    })
  })
})
