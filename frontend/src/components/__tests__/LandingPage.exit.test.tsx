import { describe, expect, it, vi, beforeEach } from 'vitest'
import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import LandingPage from '../LandingPage'

const reloadCircles = vi.fn(async () => {})
const setActiveCircleId = vi.fn()
const leaveMock = vi.fn((_onDone: () => void) => {})

const getIdentityMock = vi.fn()
const createUserIdentityMock = vi.fn()
const linkDeviceMock = vi.fn()
const ensureConstellationMock = vi.fn()

vi.mock('../../context/AppContext', () => ({
  useApp: () => ({ reloadCircles, setActiveCircleId }),
}))

vi.mock('../../api', () => ({
  getIdentity: () => getIdentityMock(),
  setIdentity: vi.fn(async () => ({})),
  createUserIdentity: (handle: string) => createUserIdentityMock(handle),
  linkDevice: (handle: string, mnemonic: string) => linkDeviceMock(handle, mnemonic),
  ensureConstellation: () => ensureConstellationMock(),
}))

vi.mock('../ObeliskScene', () => ({
  buildObeliskScene: vi.fn(() => ({
    leave: leaveMock,
    dispose: vi.fn(),
  })),
}))

describe('LandingPage identity-first onboarding', () => {
  beforeEach(() => {
    reloadCircles.mockClear()
    setActiveCircleId.mockClear()
    leaveMock.mockClear()
    getIdentityMock.mockReset()
    createUserIdentityMock.mockReset()
    linkDeviceMock.mockReset()
    ensureConstellationMock.mockReset()
  })

  it('creates an identity, shows the recovery phrase, and plays the obelisk reveal before reloading circles', async () => {
    getIdentityMock
      .mockResolvedValueOnce({ user_handle: null, device_label: 'macbook', has_user_key: false })
      .mockResolvedValueOnce({ user_handle: 'suzy', device_label: 'macbook', has_user_key: false })
      .mockResolvedValue({ user_handle: 'suzy', device_label: 'macbook', has_user_key: true, user_pubkey_hex: 'aa'.repeat(32) })
    createUserIdentityMock.mockResolvedValue({
      status: 'created',
      handle: 'suzy',
      mnemonic: 'word1 word2 word3',
      circle_id: 'constellation-1',
      note: '',
    })

    const onEntered = vi.fn()
    render(<LandingPage onEntered={onEntered} />)

    fireEvent.change(await screen.findByLabelText('USER NAME'), { target: { value: 'suzy' } })
    fireEvent.click(screen.getByText('CREATE IDENTITY'))

    await screen.findByText('SAVE YOUR RECOVERY PHRASE')
    expect(screen.getAllByRole('listitem').map(word => word.textContent)).toEqual(['word1', 'word2', 'word3'])
    expect(reloadCircles).not.toHaveBeenCalled()

    fireEvent.click(screen.getByText('I HAVE SAVED IT'))

    await waitFor(() => expect(leaveMock).toHaveBeenCalledTimes(1))
    // Must not reload circles while leave() is still playing, or App unmounts LandingPage mid-animation.
    expect(reloadCircles).not.toHaveBeenCalled()
    expect(onEntered).not.toHaveBeenCalled()

    const onLeaveDone = leaveMock.mock.calls[0][0]
    onLeaveDone()
    await waitFor(() => {
      expect(reloadCircles).toHaveBeenCalledTimes(1)
      expect(setActiveCircleId).toHaveBeenCalledWith('constellation-1')
      expect(onEntered).toHaveBeenCalledWith('constellation-1')
    })
  })

  it('recovers an existing identity and triggers the obelisk reveal immediately', async () => {
    getIdentityMock.mockResolvedValue({
      user_handle: null,
      device_label: 'laptop',
      has_user_key: false,
      user_pubkey_hex: 'bb'.repeat(32),
    })
    linkDeviceMock.mockResolvedValue({
      status: 'linked',
      user_handle: 'suzy',
      circle_id: 'constellation-2',
    })

    const onEntered = vi.fn()
    render(<LandingPage onEntered={onEntered} />)

    fireEvent.click(await screen.findByText('LINK EXISTING IDENTITY'))
    fireEvent.change(screen.getByLabelText('USER NAME'), { target: { value: 'suzy' } })
    fireEvent.change(screen.getByPlaceholderText('24 WORDS'), { target: { value: 'one two three' } })
    fireEvent.click(screen.getByText('LINK DEVICE'))

    await waitFor(() => expect(leaveMock).toHaveBeenCalledTimes(1))
    expect(reloadCircles).not.toHaveBeenCalled()

    leaveMock.mock.calls[0][0]()
    await waitFor(() => {
      expect(reloadCircles).toHaveBeenCalledTimes(1)
      expect(setActiveCircleId).toHaveBeenCalledWith('constellation-2')
      expect(onEntered).toHaveBeenCalledWith('constellation-2')
    })
  })
})
