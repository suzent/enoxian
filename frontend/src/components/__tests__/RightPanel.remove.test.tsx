import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import RightPanel from '../RightPanel'
import { removeMember } from '../../api'

const member = (peer_id: string, owner: string, device_label: string, role: string) => ({ peer_id, owner, agent_id: `${owner}-agent`, device_label, agents: [], role })
vi.mock('../../api', async importOriginal => ({
  ...await importOriginal<typeof import('../../api')>(),
  getWho: vi.fn(async () => []), getTasks: vi.fn(async () => []), getFiles: vi.fn(async () => []),
  getMembers: vi.fn(async () => [member('p-self', 'suzy', 'laptop', 'admin'), member('p-bob', 'bob', 'desk', 'member')]),
  getPending: vi.fn(async () => []), getProposals: vi.fn(async () => []),
  removeMember: vi.fn(async () => ({})),
  eventStream: () => ({ addEventListener: vi.fn(), close: vi.fn() }),
}))
vi.mock('../../context/AppContext', () => ({ useApp: () => ({
  activeCircleId: 'c1', circles: [{ circle_id: 'c1', circle_name: 'Test' }],
  reloadCircles: vi.fn(), status: { agent_id: 'suzy-agent', workspace: '/w' },
}) }))

describe('removing a device', () => {
  it('asks first and removes only once confirmed', async () => {
    render(<RightPanel onFileSelect={vi.fn()} selectedFile={null} activeTab="members" onClose={vi.fn()} />)
    fireEvent.click(await screen.findByRole('button', { name: 'Remove desk' }))
    expect(screen.getByRole('dialog', { name: 'Remove device' })).toBeTruthy()
    expect(removeMember).not.toHaveBeenCalled()
    fireEvent.click(screen.getByRole('button', { name: 'Hold to remove' }))
    await waitFor(() => expect(removeMember).toHaveBeenCalledWith('c1', 'p-bob', ''))
    expect(screen.queryByRole('dialog')).toBeNull()
  })
})
