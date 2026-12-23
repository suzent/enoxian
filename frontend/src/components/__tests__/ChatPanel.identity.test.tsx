import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { getChat, getMembers } from '../../api'

let receive: (event: {data: string}) => void
const old = { id: 'old', agent_id: 'bob', text: 'History', ts: 1, mentions: [] }
vi.mock('../../api', () => ({
  getAgentConfigFor: vi.fn(async () => ({ global_settings: { max_relay_turns: 20 }, circle: null })),
  getChat: vi.fn(async () => [old]),
  getMembers: vi.fn(async () => []), getWho: vi.fn(async () => []),
  getChatActivity: vi.fn(async () => []),
  getEngagement: vi.fn(async () => ({agent: null, window_secs: 180})),
  getExecutions: vi.fn(async () => ({runs: []})),
  chatStream: () => ({onopen: null, close: vi.fn(), addEventListener: (_: string, cb: typeof receive) => { receive = cb }}),
  postChat: vi.fn(), setChatTyping: vi.fn(), uploadAttachment: vi.fn(), stopRelay: vi.fn(), exitEngagement: vi.fn(), getChannels: vi.fn(async () => []), createChannel: vi.fn(), updateChannel: vi.fn(),
  blobUrl: vi.fn(), MAX_ATTACHMENT_BYTES: 100,
}))
vi.mock('../../context/AppContext', () => ({useApp: () => ({
  activeCircleId: 'circle', circles: [{circle_id: 'circle', circle_name: 'Design'}], status: {agent_id: 'alice'},
})}))
vi.mock('../CircleGlyph', () => ({default: () => <span />}))
const { default: ChatPanel, senderInitial } = await import('../ChatPanel')
afterEach(() => { vi.restoreAllMocks(); vi.unstubAllGlobals() })

it('derives human avatar initials from the owner rather than the device name', () => {
  expect(senderInitial({ user: 'you', owner: 'suzy', device: 'macbook-pro', agent: null })).toBe('SU')
  expect(senderInitial({ user: 'slian', owner: 'slian', device: 'MacBook', agent: null })).toBe('SL')
  expect(senderInitial({ user: 'ness-su', owner: 'ness-su', device: 'mac-mini', agent: null })).toBe('NS')
  expect(senderInitial({ user: '池一舟', owner: '池一舟', device: 'macbook-pro', agent: null })).toBe('池')
})

it('shows the owner and single host device for an agent absent from the advertised agents', async () => {
  vi.mocked(getMembers).mockResolvedValueOnce([
    { peer_id: 'slian-peer', owner: 'slian', agent_id: 'slian-device', device_label: 'MacBook', agents: [], role: 'member' },
  ])
  vi.mocked(getChat).mockResolvedValueOnce([
    { ...old, agent_id: 'codex-plan-reply', peer_id: 'slian-peer', text: 'Plan update' },
  ])
  render(<ChatPanel variant="main" />)
  const name = await screen.findByText('codex-plan-reply')
  await waitFor(() => {
    const header = name.closest('header')!
    expect(header).toHaveTextContent('slian@MacBook')
    expect(header).toHaveTextContent('codex-plan-reply')
    expect(header.querySelector('.user-sigil')).not.toBeNull()
  })
})

it('only signals unseen incoming live messages, then clears when the transcript is read', async () => {
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { cb(0); return 1 })
  vi.spyOn(document, 'hasFocus').mockReturnValue(false)
  const view = render(<ChatPanel variant="main" />)
  await screen.findByText('History')
  const notify = (id: string, agent_id = 'bob') => act(() => receive({data: JSON.stringify({type:'message_posted',message:{...old,id,agent_id,text:id}})}))
  expect(screen.queryByText('New messages')).toBeNull()
  notify('old')
  notify('self', 'alice')
  expect(screen.queryByText('New messages')).toBeNull()
  notify('incoming')
  await waitFor(() => expect(screen.getByText('New messages')).toBeInTheDocument())
  fireEvent.scroll(view.container.querySelector('.chat-message-list')!)
  expect(screen.queryByText('New messages')).toBeNull()
  notify('incoming')
  expect(screen.queryByText('New messages')).toBeNull()
})

it('routes each workspace shortcut to its own contextual destination and marks the open tab', async () => {
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { cb(0); return 1 })
  const navigate = vi.fn()
  const { rerender } = render(<ChatPanel variant="main" activeDetail="activity" onOpenCircleDetails={navigate} />)
  await screen.findByText('History')
  const activityBtn = screen.getByRole('button', { name: 'View activity for Design' })
  const membersBtn = screen.getByRole('button', { name: 'View 0 members, 0 online' })
  const tasksBtn = screen.getByRole('button', { name: /^Tasks$/ })
  const workspaceBtn = screen.getByRole('button', { name: /^Workspace$/ })
  expect(activityBtn).toHaveAttribute('aria-pressed', 'true')
  expect(membersBtn).toHaveAttribute('aria-pressed', 'false')
  fireEvent.click(activityBtn)
  expect(navigate).toHaveBeenLastCalledWith('activity')
  rerender(<ChatPanel variant="main" activeDetail="members" onOpenCircleDetails={navigate} />)
  expect(activityBtn).toHaveAttribute('aria-pressed', 'false')
  expect(membersBtn).toHaveAttribute('aria-pressed', 'true')
  fireEvent.click(membersBtn)
  expect(navigate).toHaveBeenLastCalledWith('members')
  fireEvent.click(tasksBtn)
  expect(navigate).toHaveBeenLastCalledWith('tasks')
  fireEvent.click(workspaceBtn)
  expect(navigate).toHaveBeenLastCalledWith('workspace')
})

it('counts messages that arrive while a home page covers the chat as unread', async () => {
  vi.stubGlobal('requestAnimationFrame', (cb: FrameRequestCallback) => { cb(0); return 1 })
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  const view = render(<ChatPanel variant="main" home={<div>Star map here</div>} />)
  await screen.findByText('History')
  act(() => receive({data: JSON.stringify({type:'message_posted',message:{...old,id:'while-away',agent_id:'bob',text:'while-away'}})}))
  view.rerender(<ChatPanel variant="main" />)
  await waitFor(() => expect(screen.getByText('New messages')).toBeInTheDocument())
})
