/**
 * My constellation's home page: pick a device, see its Circles, add the rest.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { MyDevice } from '../../api'

const api = vi.hoisted(() => ({
  getMyDevices: vi.fn(),
  getIdentity: vi.fn(),
  offerCircleToDevice: vi.fn(),
  cancelDeviceOffer: vi.fn(),
}))
vi.mock('../../api', () => api)

import ConstellationHome from '../ConstellationHome'

const device = (over: Partial<MyDevice>): MyDevice => ({
  device_key: 'k', fingerprint: 'f', name: 'd', preset: 'full', can_link: true,
  this_device: false, online: true, last_seen: null, circles: [], pending_circles: [],
  reachable: true, ...over,
})

const CIRCLES = [
  { id: 'p', name: '~devices-1', personal: true },
  { id: 'a', name: 'papers' },
  { id: 'b', name: 'research' },
  { id: 'c', name: 'iroh-test' },
]

afterEach(() => vi.clearAllMocks())

describe('My constellation home', () => {
  it('opens on a device that is missing Circles and adds them', async () => {
    api.getIdentity.mockResolvedValue({})
    api.getMyDevices.mockResolvedValue({
      circles: CIRCLES,
      devices: [
        device({ device_key: 'me', name: 'laptop', this_device: true, circles: ['p', 'a', 'b', 'c'] }),
        device({ device_key: 'mac', name: 'macbook', circles: ['p', 'a'], pending_circles: ['b'] }),
      ],
    })
    api.offerCircleToDevice.mockResolvedValue({ status: 'ok', circles: 1 })
    render(<ConstellationHome />)
    const drawer = await screen.findByRole('complementary', { name: 'macbook' })
    // The personal Circle is not one of "your Circles".
    expect(within(drawer).queryByText('~devices-1')).toBeNull()
    expect(within(drawer).getByText('papers')).toBeTruthy()
    expect(within(drawer).getByRole('button', { name: /Undo/ })).toBeTruthy()
    await userEvent.click(within(drawer).getByRole('button', { name: 'Add' }))
    expect(api.offerCircleToDevice).toHaveBeenCalledWith('mac', 'c')
  })

  it('shows this computer when its star is picked', async () => {
    api.getIdentity.mockResolvedValue({})
    api.getMyDevices.mockResolvedValue({
      circles: CIRCLES,
      devices: [
        device({ device_key: 'me', name: 'laptop', this_device: true, circles: ['p', 'a', 'b', 'c'] }),
        device({ device_key: 'mac', name: 'macbook', circles: ['p', 'a', 'b', 'c'] }),
      ],
    })
    render(<ConstellationHome />)
    await screen.findByRole('button', { name: /laptop/ })
    expect(screen.queryByRole('complementary')).toBeNull()
    await userEvent.click(screen.getByRole('button', { name: /laptop/ }))
    const drawer = await screen.findByRole('complementary', { name: 'laptop' })
    expect(within(drawer).getByText('All your Circles are on this computer.')).toBeTruthy()
    await waitFor(() => expect(within(drawer).queryByRole('button', { name: 'Add' })).toBeNull())
    await userEvent.click(within(drawer).getByRole('button', { name: 'Close' }))
    expect(screen.queryByRole('complementary')).toBeNull()
  })
})
