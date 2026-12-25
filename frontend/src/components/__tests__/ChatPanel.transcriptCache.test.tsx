import { act, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { getChat } from '../../api'

const old = { id: 'old', agent_id: 'bob', text: 'History', ts: 100, mentions: [] }
vi.mock('../../api', () => ({
  getAgentConfigFor: vi.fn(async () => ({ global_settings: { max_relay_turns: 20 }, circle: null })),
  getChat: vi.fn(async () => [old]),
  getMembers: vi.fn(async () => []), getWho: vi.fn(async () => []),
  getChatActivity: vi.fn(async () => []),
  getEngagement: vi.fn(async () => ({ agent: null, window_secs: 180 })),
  getExecutions: vi.fn(async () => ({ runs: [] })),
  chatStream: () => ({ onopen: null, close: vi.fn(), addEventListener: vi.fn() }),
  postChat: vi.fn(), setChatTyping: vi.fn(), uploadAttachment: vi.fn(), stopRelay: vi.fn(), exitEngagement: vi.fn(),
  blobUrl: vi.fn(), MAX_ATTACHMENT_BYTES: 100,
}))
vi.mock('../../context/AppContext', () => ({ useApp: () => ({
  activeCircleId: 'circle', circles: [{ circle_id: 'circle', circle_name: 'Design' }], status: { agent_id: 'alice' },
}) }))
vi.mock('../CircleGlyph', () => ({ default: () => <span /> }))
const { default: ChatPanel } = await import('../ChatPanel')

it('shows the transcript it last showed at once when a Circle is opened again', async () => {
  const first = render(<ChatPanel variant="main" />)
  await screen.findByText('History')
  // The transcript counts as loaded one animation frame after it shows; only
  // a loaded one is kept. Let that frame run before leaving, or this races.
  await act(() => new Promise<void>(resolve => window.requestAnimationFrame(() => resolve())))
  first.unmount()

  // The daemon is slow this time: the cached transcript shows meanwhile, and
  // the catch-up asks only for what came after it.
  vi.mocked(getChat).mockClear()
  vi.mocked(getChat).mockImplementation(() => new Promise(() => {}))
  render(<ChatPanel variant="main" />)
  expect(screen.getByText('History')).toBeInTheDocument()
  expect(screen.queryByText('Loading messages…')).toBeNull()
  expect(vi.mocked(getChat).mock.calls[0]?.[1]).toBe(99)
})
