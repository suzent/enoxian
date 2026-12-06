/**
 * An agent woken in one channel is working there, not in every channel: the
 * activity strip beside the composer shows only the open channel's activity.
 */
import { describe, it, expect, vi } from 'vitest'
import { render, screen, waitFor } from '@testing-library/react'

const now = Math.floor(Date.now() / 1000)
const working = (agent: string, channel: string | null) => ({
  activity_id: `agent:m-${agent}:${agent}:p1`,
  actor_id: agent,
  peer_id: 'p1',
  kind: 'working',
  message_id: `m-${agent}`,
  channel,
  updated_at: now,
  expires_at: now + 60,
})

vi.mock('../../api', () => ({
  getAgentConfigFor: vi.fn(async () => ({ global_settings: { max_relay_turns: 20 }, circle: null })),
  postChat: vi.fn(),
  getExecutions: vi.fn(async () => ({ runs: [] })),
  updateExecution: vi.fn(),
  getChat: vi.fn(async () => []),
  getMembers: vi.fn(async () => []),
  getWho: vi.fn(async () => []),
  getChatActivity: vi.fn(async () => [working('claude', 'c-design'), working('codex', null)]),
  setChatTyping: vi.fn(async () => ({ ok: true })),
  uploadAttachment: vi.fn(),
  stopRelay: vi.fn(async () => ({ ok: true, root: 'r' })),
  getEngagement: vi.fn(async () => ({ agent: null, window_secs: 180 })),
  exitEngagement: vi.fn(async () => ({ ok: true })),
  blobUrl: (_c: string, h: string) => `/blob/${h}`,
  MAX_ATTACHMENT_BYTES: 10 * 1024 * 1024,
  chatStream: () => ({ onopen: null, onerror: null, addEventListener: vi.fn(), close: vi.fn() }),
}))

vi.mock('../../context/AppContext', () => ({
  useApp: () => ({
    activeCircleId: 'c1',
    circles: [{ circle_id: 'c1', circle_name: 'Test', disabled: false }],
    status: { agent_id: 'alice' },
  }),
}))

const open = vi.hoisted(() => {
  const noop = () => {}
  const asyncNoop = async () => {}
  return {
    channel: 'c-design' as string | null,
    channels: [
      { id: null, name: 'general', purpose: '', created_by: '', created_at: 0, archived: false },
      { id: 'c-design', name: 'design', purpose: '', created_by: '', created_at: 0, archived: false },
    ],
    unread: {},
    noop,
    asyncNoop,
  }
})
vi.mock('../../context/ChannelContext', () => ({
  channelKey: (id: string | null | undefined) => id ?? '',
  useChannels: () => ({
    channels: open.channels,
    channel: open.channel,
    unread: open.unread,
    selectChannel: open.noop,
    createChannel: open.asyncNoop,
    archiveChannel: open.asyncNoop,
    refreshChannels: open.noop,
    noteUnread: open.noop,
  }),
}))

const { default: ChatPanel } = await import('../ChatPanel')

describe('activity strip', () => {
  it("shows only the open channel's agents", async () => {
    const { rerender } = render(<ChatPanel />)
    const strip = await screen.findByRole('status')
    await waitFor(() => expect(strip).toHaveTextContent('claude'))
    expect(strip).not.toHaveTextContent('codex')

    open.channel = null
    rerender(<ChatPanel />)
    await waitFor(() => expect(screen.getByRole('status')).toHaveTextContent('codex'))
    expect(screen.getByRole('status')).not.toHaveTextContent('claude')
  })
})
