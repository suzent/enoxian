import { beforeEach, describe, expect, it, vi } from 'vitest'
import { render, screen, waitFor, cleanup, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
const getExecutions = vi.fn()
const updateExecution = vi.fn(async () => ({}))
const getWardenDecisions = vi.fn()
vi.mock('../../api', () => ({ getExecutions, updateExecution, getWardenDecisions, getAgentIcons: vi.fn(async () => ({ icons: {} })), agentIconUrl: (id: string) => `/api/agent-icons/${id}.svg` }))
const { default: ExecutionStatus } = await import('../ExecutionStatus')
const { default: ActivityTimeline, dots, timelineEvents, verdict, dayLabel } = await import('../ActivityTimeline')

const now = Date.now() / 1000
const messages = [
  { id: 'old', agent_id: 'vm', text: 'Why is the nightly build slow?', mentions: [], ts: now - 1800 },
  { id: 'new', agent_id: 'vm', text: '@codex review pay.ts', mentions: ['codex'], ts: now - 60 },
]
const decision = (agents: string[], mode: 'single' | 'vote', p: Record<string, number>) => ({
  choice: { admit: true, mode, listeners: agents.length, max_listeners: 3, agents }, decider: 'qwen', spec_version: '1', p_agent: p, reason: 'build question',
})

beforeEach(() => {
  cleanup(); vi.clearAllMocks(); localStorage.removeItem('enoxian.activityView')
  getExecutions.mockResolvedValue({ peer_id: 'local', runs: [
    { run_id: 'r1', message_id: 'old', agent_id: '~ambient:claude', peer_id: 'local', status: 'completed', ambient: true, admitted_at: now - 1800, updated_at: now - 1560 },
    { run_id: 'r2', message_id: 'new', agent_id: 'codex', peer_id: 'local', status: 'failed', detail: 'Agent exited before replying', ambient: false, admitted_at: now - 60, updated_at: now - 30 },
  ], skips: [{ message_id: 'old', agent: 'gemini', reason: 'below the admit threshold', count: 1, first_at: now, last_at: now }] })
  getWardenDecisions.mockResolvedValue({ mode: 'act', records: [
    { ts: now - 1800, message_id: 'old', phase: 'act', decision: decision(['claude'], 'single', { claude: 0.82, codex: 0.41 }) },
  ] })
})

describe('activity timeline', () => {
  it('is the default view and lists the newest message first', async () => {
    render(<ExecutionStatus circleId="circle" messages={messages as never} />)
    const timeline = await screen.findByRole('list', { name: 'Agent timeline' })
    const texts = within(timeline).getAllByRole('link').map(a => a.textContent)
    expect(texts).toEqual(['@codex review pay.ts', 'Why is the nightly build slow?'])
  })

  it('shows how the warden routed a message, whom it weighed and who passed', async () => {
    render(<ExecutionStatus circleId="circle" messages={messages as never} />)
    await screen.findByText('solo')
    expect(screen.getByTitle('claude 0.82').className).toContain('is-chosen')
    expect(screen.getByTitle('codex 0.41').className).not.toContain('is-chosen')
    expect(screen.getByTitle('below the admit threshold').textContent).toContain('@gemini')
    // An @mention is said as such, with no warden.
    expect(screen.getByText('@ mentioned')).toBeTruthy()
  })

  it('offers a retry for a failed turn on this device', async () => {
    vi.spyOn(window, 'confirm').mockReturnValue(true)
    render(<ExecutionStatus circleId="circle" messages={messages as never} />)
    expect(await screen.findByText('Agent exited before replying')).toBeTruthy()
    await userEvent.click(screen.getByRole('button', { name: 'Try again' }))
    await waitFor(() => expect(updateExecution).toHaveBeenCalledWith('circle', 'r2', 'retry'))
  })

  it('does not offer a retry for a turn already put back', async () => {
    getExecutions.mockResolvedValue({ peer_id: 'local', runs: [
      { run_id: 'dead', message_id: 'new', agent_id: 'codex', peer_id: 'local', status: 'expired', ambient: false, admitted_at: now - 60, updated_at: now - 50 },
      { run_id: 'back', message_id: 'new', agent_id: 'codex', peer_id: 'local', status: 'running', ambient: false, admitted_at: now - 40, updated_at: now - 1 },
    ] })
    render(<ExecutionStatus circleId="circle" messages={messages as never} />)
    await screen.findByRole('button', { name: 'Stop' })
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
  })

  it('opens the channel of a message outside the open one', async () => {
    const onOpenChannel = vi.fn()
    const onNavigate = vi.fn()
    render(<ActivityTimeline
      runs={[{ run_id: 'x', message_id: 'far', agent_id: 'claude', peer_id: 'local', status: 'completed', ambient: false, admitted_at: now - 10, updated_at: now - 5 }] as never}
      activity={{}} warden={{ decided: {}, votes: {} }} skips={[]} messages={[]} members={[]} busy={null} filter="all"
      sources={{ far: { channel: 'ch-design', text: 'Pick a palette' } }}
      onAct={() => {}} onNavigate={onNavigate} onOpenChannel={onOpenChannel} channelName={id => `#${id}`} />)
    await userEvent.click(screen.getByRole('button', { name: /Pick a palette/ }))
    expect(onOpenChannel).toHaveBeenCalledWith('ch-design')
    expect(onNavigate).toHaveBeenCalled()
    expect(screen.getByText('#ch-design')).toBeTruthy()
  })

  it('heads each day, so times from different days are not read as one', async () => {
    const yesterday = now - 86_400
    render(<ActivityTimeline
      runs={[
        { run_id: 'a', message_id: 'm1', agent_id: 'claude', status: 'completed', ambient: false, admitted_at: now - 5, updated_at: now - 1 },
        { run_id: 'b', message_id: 'm2', agent_id: 'claude', status: 'completed', ambient: false, admitted_at: yesterday, updated_at: yesterday + 5 },
      ] as never}
      activity={{}} warden={{ decided: {}, votes: {} }} skips={[]} messages={[]} members={[]} busy={null} filter="all" onAct={() => {}} />)
    expect(screen.getByText('Today')).toBeTruthy()
    expect(screen.getByText('Yesterday')).toBeTruthy()
  })

  it('says a broken agent once, with its fix, and not its raw error on each row', async () => {
    const detail = 'ACP handshake failed: agent closed the connection (code -32000)'
    getExecutions.mockResolvedValue({ peer_id: 'local', runs: [1, 2, 3].map(i => (
      { run_id: `f${i}`, message_id: `m${i}`, agent_id: 'codex', peer_id: 'remote-peer-123456', status: 'failed', detail, ambient: true, admitted_at: now - i * 60, updated_at: now - i * 60 }
    )) })
    render(<ExecutionStatus circleId="circle" messages={[]} />)
    const notice = await screen.findByRole('list', { name: 'Unavailable agents' })
    expect(within(notice).getByText('@codex')).toBeTruthy()
    expect(screen.queryByText(detail)).toBeNull()
    expect(screen.getAllByText('unavailable: needs to sign in again')).toHaveLength(3)
    // Retrying waits on the fix, so the rows offer none.
    expect(screen.queryByRole('button', { name: 'Try again' })).toBeNull()
  })

  it('keeps an older failure, from before the agent last worked, as it was', async () => {
    const detail = 'ACP handshake failed: agent closed the connection (code -32000)'
    const run = (id: string, status: string, ago: number, d?: string) => (
      { run_id: id, message_id: id, agent_id: 'codex', peer_id: 'remote-peer-123456', status, detail: d, ambient: true, admitted_at: now - ago, updated_at: now - ago }
    )
    getExecutions.mockResolvedValue({ peer_id: 'local', runs: [
      run('a', 'failed', 60, detail), run('b', 'failed', 120, detail), run('ok', 'completed', 600),
      run('old', 'failed', 1200, 'Agent ran out of time'),
    ] })
    render(<ExecutionStatus circleId="circle" messages={[]} />)
    await screen.findByRole('list', { name: 'Unavailable agents' })
    expect(screen.getAllByText('unavailable: needs to sign in again')).toHaveLength(2)
    expect(screen.getByText('Agent ran out of time')).toBeTruthy()
  })

  it('remembers the list view', async () => {
    render(<ExecutionStatus circleId="circle" messages={messages as never} />)
    await userEvent.click(await screen.findByRole('button', { name: 'List' }))
    expect(localStorage.getItem('enoxian.activityView')).toBe('list')
    expect(screen.queryByRole('list', { name: 'Agent timeline' })).toBeNull()
  })
})

describe('timeline helpers', () => {
  it('names a day by how far back it is', () => {
    const t = (k: string) => k
    const noon = new Date(); noon.setHours(12, 0, 0, 0)
    const at = noon.getTime() / 1000
    expect(dayLabel(at, at, t)).toBe('Today')
    expect(dayLabel(at - 86_400, at, t)).toBe('Yesterday')
    expect(dayLabel(at - 3 * 86_400, at, t)).not.toMatch(/Today|Yesterday/)
  })

  it('draws a probability as five dots', () => {
    expect(dots(0.82)).toBe('●●●●○')
    expect(dots(0)).toBe('○○○○○')
    expect(dots(1)).toBe('●●●●●')
  })

  it('claims agreement only when more than one voter answered', () => {
    const ballots = (...results: string[]) => results.map((result, i) => ({ agent: `a${i}`, result }))
    expect(verdict({ ballots: ballots('answered', 'failed', 'passed'), groups: [['a0']], judged_by: 'q', action: 'post', posted_by: 'a0' }))
      .toEqual(['1 of 3 answered', 'posted @a0'])
    expect(verdict({ ballots: ballots('answered', 'answered'), groups: [['a0', 'a1']], judged_by: 'q', action: 'post' }))
      .toEqual(['2 of 2 answered', 'all agree'])
  })

  it('groups runs by message, and the failed filter skips ones answered anyway', () => {
    const runs = [
      { run_id: 'a', message_id: 'm', agent_id: 'claude', status: 'completed', ambient: true, admitted_at: 10, updated_at: 20 },
      { run_id: 'b', message_id: 'm', agent_id: 'codex', status: 'failed', ambient: true, admitted_at: 10, updated_at: 12 },
      { run_id: 'c', message_id: 'n', agent_id: 'codex', status: 'failed', ambient: false, admitted_at: 30, updated_at: 31 },
    ] as never
    const empty = { decided: {}, votes: {} }
    expect(timelineEvents(runs, empty, [], 'all', 100).map(e => [e.messageId, e.runs.length])).toEqual([['n', 1], ['m', 2]])
    expect(timelineEvents(runs, empty, [], 'failed', 100).map(e => e.messageId)).toEqual(['n'])
  })
})
