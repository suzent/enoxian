import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import RightPanel from '../RightPanel'
import type { Proposal } from '../../types'

const proposal = (id: string, path: string, status: Proposal['status']): Proposal => ({
  id, circle_id: 'c1', base_snapshot: 'a', result_snapshot: 'b', changed_paths: [path], status,
  source: 'acp', actor_id: 'claude', actor_hint: null, confidence: 'high', origin_peer_id: 'p',
  origin_device: 'dgx', created_at: new Date().toISOString(),
} as Proposal)

vi.mock('../../api', async importOriginal => ({
  ...await importOriginal<typeof import('../../api')>(),
  getWho: vi.fn(async () => []), getTasks: vi.fn(async () => []),
  getFiles: vi.fn(async () => ['notes/brief.md']), getMembers: vi.fn(async () => []),
  getPending: vi.fn(async () => []),
  getProposals: vi.fn(async () => [proposal('p0', 'eval/run.py', 'pending'), proposal('p1', 'plan.md', 'conflicted'), proposal('p2', 'notes/brief.md', 'synced')]),
  eventStream: () => ({ addEventListener: vi.fn(), close: vi.fn() }),
}))
vi.mock('../../context/AppContext', () => ({ useApp: () => ({
  activeCircleId: 'c1', circles: [{ circle_id: 'c1', circle_name: 'Test' }],
  reloadCircles: vi.fn(), status: { agent_id: 'self', workspace: '/home/me/Enoxian/Test' },
}) }))

describe('workspace change history', () => {
  it('stays behind Files as a quiet link, not a tab, with nothing asking for review', async () => {
    render(<RightPanel onFileSelect={vi.fn()} selectedFile={null} activeTab="workspace" onClose={vi.fn()} />)
    expect(await screen.findByRole('button', { name: /Change history/ })).toBeTruthy()
    expect(screen.queryByText(/review|conflict/i)).toBeNull()
    expect(screen.queryByRole('tab')).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: /Change history/ }))
    expect(screen.getByText('eval/run.py')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Files' }))
    fireEvent.click(await screen.findByRole('button', { name: 'notes' }))
    fireEvent.contextMenu(screen.getByRole('button', { name: 'brief.md' }), { clientX: 80, clientY: 90 })
    fireEvent.click(screen.getByRole('menuitem', { name: 'Show history' }))
    expect(screen.getByText('SYNCED')).toBeTruthy()
    expect(screen.queryByText('CONFLICTED')).toBeNull()
  })
})
