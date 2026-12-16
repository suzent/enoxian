/**
 * The user's own devices, brought into a Circle without a link.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import type { MyDevice } from '../../api'

const api = vi.hoisted(() => ({
  getMyDevices: vi.fn(),
  offerCircleToDevice: vi.fn(),
  cancelDeviceOffer: vi.fn(),
}))
vi.mock('../../api', () => api)

import { MyDevicesList, OwnDevicesInvite } from '../MyDevices'

const device = (over: Partial<MyDevice>): MyDevice => ({
  device_key: 'k', fingerprint: 'f', name: 'd', preset: 'full', can_link: true,
  this_device: false, online: false, last_seen: null, circles: [], pending_circles: [],
  reachable: true, ...over,
})

const DEVICES = [
  device({ device_key: 'me', name: 'laptop', this_device: true, online: true, circles: ['c1'] }),
  device({ device_key: 'dgx', name: 'dgx-station', online: true, circles: ['c2'] }),
  device({ device_key: 'air', name: 'macbook-air', pending_circles: ['c1'] }),
  device({ device_key: 'desk', name: 'desktop', circles: ['c1'] }),
  device({ device_key: 'far', name: 'far-away', reachable: false }),
]

afterEach(() => vi.clearAllMocks())

describe('bringing my devices into a Circle', () => {
  it('offers each other device the step that fits it', async () => {
    api.getMyDevices.mockResolvedValue({ devices: DEVICES, circles: [] })
    render(<OwnDevicesInvite circleId="c1" />)
    await screen.findByText('dgx-station')
    expect(screen.queryByText('laptop')).toBeNull()
    expect(screen.getAllByRole('button', { name: 'Add to Circle' })).toHaveLength(1)
    expect(screen.getByRole('button', { name: 'Undo' })).toBeTruthy()
    expect(screen.getByText('In this Circle')).toBeTruthy()
    expect(screen.getByText(/Send it an invite link meanwhile/)).toBeTruthy()
  })

  it('sends the offer and takes it back', async () => {
    api.getMyDevices.mockResolvedValue({ devices: DEVICES, circles: [] })
    api.offerCircleToDevice.mockResolvedValue({ status: 'sent', circles: 1 })
    api.cancelDeviceOffer.mockResolvedValue({ status: 'cancelled', removed: 1 })
    render(<OwnDevicesInvite circleId="c1" />)
    await userEvent.click(await screen.findByRole('button', { name: 'Add to Circle' }))
    expect(api.offerCircleToDevice).toHaveBeenCalledWith('dgx', 'c1')
    await userEvent.click(screen.getByRole('button', { name: 'Undo' }))
    expect(api.cancelDeviceOffer).toHaveBeenCalledWith('air', 'c1')
  })

  it('says why an offer failed', async () => {
    api.getMyDevices.mockResolvedValue({ devices: DEVICES, circles: [] })
    api.offerCircleToDevice.mockRejectedValue(new Error('the shared Circles are busy'))
    render(<OwnDevicesInvite circleId="c1" />)
    await userEvent.click(await screen.findByRole('button', { name: 'Add to Circle' }))
    expect((await screen.findByRole('alert')).textContent).toContain('busy')
  })

  it('in the personal Circle, lists only the devices not in it yet', async () => {
    api.getMyDevices.mockResolvedValue({ devices: DEVICES, circles: [] })
    render(<OwnDevicesInvite circleId="c1" personal />)
    await screen.findByText('dgx-station')
    expect(screen.queryByText('desktop')).toBeNull()
    expect(screen.queryByText('Invite someone else')).toBeNull()
  })

  it('shows nothing when this is the only device', async () => {
    api.getMyDevices.mockResolvedValue({ devices: [DEVICES[0]], circles: [] })
    const { container } = render(<OwnDevicesInvite circleId="c1" />)
    await waitFor(() => expect(api.getMyDevices).toHaveBeenCalled())
    expect(container.textContent).toBe('')
  })
})

describe('my devices in settings', () => {
  it('lists every device, this one marked', async () => {
    api.getMyDevices.mockResolvedValue({ devices: DEVICES, circles: [] })
    render(<MyDevicesList />)
    await screen.findByText('dgx-station')
    expect(screen.getByText('This computer')).toBeTruthy()
    expect(screen.getAllByText(/in none of your Circles here/)).toHaveLength(2)
    expect(screen.getAllByText('Full control')).toHaveLength(5)
  })
})
