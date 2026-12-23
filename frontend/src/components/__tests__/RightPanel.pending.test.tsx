import { render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import RightPanel from '../RightPanel'

vi.mock('../../api', async importOriginal => ({
  ...await importOriginal<typeof import('../../api')>(),
  getWho: vi.fn(async () => []), getTasks: vi.fn(async () => []), getFiles: vi.fn(async () => []),
  getMembers: vi.fn(async () => [
    { peer_id: 'p-self', owner: 'suzy', agent_id: 'self', device_label: 'laptop', agents: [], role: 'admin' },
  ]),
  getPending: vi.fn(async () => [{
    peer_id: 'p-old', owner: 'bob', agent_id: 'bob-agent', device_label: 'old-pc', agents: [],
    owner_sig: '', requested_at: new Date().toISOString(), automatic: false,
    approval_error: 'key package not found', needs_update: true,
  }]),
  getProposals: vi.fn(async () => []),
  eventStream: () => ({ addEventListener: vi.fn(), close: vi.fn() }),
}))
vi.mock('../../context/AppContext', () => ({ useApp: () => ({
  activeCircleId: 'c1', circles: [{ circle_id: 'c1', circle_name: 'Test' }],
  reloadCircles: vi.fn(), status: { agent_id: 'self', workspace: '/w' },
}) }))

describe('a joiner too old for a quantum-resistant Circle', () => {
  it('asks them to update and cannot be approved yet', async () => {
    render(<RightPanel onFileSelect={vi.fn()} selectedFile={null} activeTab="members" onClose={vi.fn()} />)
    expect(await screen.findByText(/too old for this quantum-resistant Circle/)).toBeTruthy()
    expect(screen.queryByText('key package not found')).toBeNull()
    expect(screen.getByRole('button', { name: 'APPROVE' })).toBeDisabled()
  })
})
