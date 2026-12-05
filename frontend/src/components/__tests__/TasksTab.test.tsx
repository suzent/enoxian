import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import TasksTab from '../TasksTab'
import type { ChatActivity, Member, Task } from '../../types'
import { assignTask, createTask, getChatActivity, reopenTask } from '../../api'

vi.mock('../../api', async importOriginal => ({
  ...await importOriginal<typeof import('../../api')>(),
  createTask: vi.fn(async () => ({ task_id: 'new-1', status: 'created' })),
  claimTask: vi.fn(async () => ({ status: 'claimed' })),
  assignTask: vi.fn(async () => ({ status: 'claimed' })),
  doneTask: vi.fn(async () => ({ status: 'done' })),
  reopenTask: vi.fn(async () => ({ status: 'open' })),
  getChatActivity: vi.fn(async () => []),
  eventStream: vi.fn(() => ({ addEventListener: vi.fn(), close: vi.fn() })),
}))

const MEMBERS: Member[] = [
  {
    peer_id: 'peer-win',
    owner: 'suzy',
    agent_id: 'suzy-win',
    device_label: 'jessair',
    agents: ['suzent'],
    role: 'admin',
  },
  {
    peer_id: 'peer-mac',
    owner: 'suzy',
    agent_id: 'suzy-mac',
    device_label: 'macbook',
    agents: ['claude'],
    role: 'member',
  },
]

const NOW = new Date().toISOString()
const THREE_DAYS_AGO = new Date(Date.now() - 3 * 24 * 60 * 60 * 1000).toISOString()

function makeTask(overrides: Partial<Task> = {}): Task {
  return {
    task_id: 'abcd1234-task',
    title: 'Fix MLS reconnect epoch drift',
    status: 'open',
    created_by: 'suzy-win',
    created_by_peer_id: 'peer-win',
    created_at: NOW,
    updated_at: NOW,
    ...overrides,
  }
}

describe('TasksTab v2', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    window.localStorage.clear()
    vi.mocked(getChatActivity).mockResolvedValue([])
  })

  it('quick-adds a to-do on Enter', async () => {
    const onChanged = vi.fn()
    render(
      <TasksTab
        circleId="c1"
        channelId="ch-dev"
        tasks={[]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={onChanged}
      />,
    )

    const input = screen.getByRole('textbox', { name: 'Add a to-do' })
    fireEvent.change(input, { target: { value: 'Ship task v2' } })
    fireEvent.submit(input.closest('form')!)

    await waitFor(() => {
      expect(createTask).toHaveBeenCalledWith('c1', 'Ship task v2', '', 'suzy-win')
      expect(onChanged).toHaveBeenCalledTimes(1)
    })
  })

  it('groups 1-level subtasks with ratio badge and adds new subtasks inline', async () => {
    const onChanged = vi.fn()
    const parent = makeTask({ task_id: 'p1', title: 'ARR 2027 experiments' })
    const subDone = makeTask({ task_id: 's1', title: 'Audit code', parent_task_id: 'p1', status: 'done' })
    const subOpen = makeTask({ task_id: 's2', title: 'Run pilot', parent_task_id: 'p1', status: 'open' })

    render(
      <TasksTab
        circleId="c1"
        tasks={[parent, subDone, subOpen]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={onChanged}
      />,
    )

    await waitFor(() => expect(getChatActivity).toHaveBeenCalledTimes(1))
    expect(screen.getByText('1/2')).toBeTruthy()

    fireEvent.click(screen.getByText('ARR 2027 experiments'))
    expect(screen.getByText('Audit code')).toBeTruthy()
    expect(screen.getByText('Run pilot')).toBeTruthy()

    expect(screen.queryByRole('textbox', { name: 'Add subtask to ARR 2027 experiments' })).toBeNull()
    fireEvent.click(screen.getByRole('button', { name: '+ Subtask' }))
    const subInput = screen.getByRole('textbox', { name: 'Add subtask to ARR 2027 experiments' })
    fireEvent.change(subInput, { target: { value: 'Write report' } })
    fireEvent.submit(subInput.closest('form')!)

    await waitFor(() => {
      expect(createTask).toHaveBeenCalledWith('c1', 'Write report', '', 'suzy-win', 'p1')
      expect(onChanged).toHaveBeenCalledTimes(1)
    })
  })

  it('assigns and unassigns a task via the unified Assignee popover with active channel', async () => {
    const onChanged = vi.fn()
    const openTask = makeTask({ task_id: 't1', title: 'Investigate lock drift', status: 'open' })

    render(
      <TasksTab
        circleId="c1"
        channelId="ch-eng"
        tasks={[openTask]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={onChanged}
      />,
    )

    await waitFor(() => expect(getChatActivity).toHaveBeenCalledTimes(1))
    fireEvent.click(screen.getByRole('button', { name: 'Assign "Investigate lock drift"' }))
    fireEvent.click(screen.getByRole('menuitem', { name: /claude/ }))

    await waitFor(() => {
      expect(assignTask).toHaveBeenCalledWith('c1', 't1', 'claude', 'peer-mac', 'suzy-win', 'ch-eng')
      expect(onChanged).toHaveBeenCalledTimes(1)
    })
  })

  it('shows exact task_id-bound live RunProgress only on the matching task', async () => {
    const activity: ChatActivity[] = [{
      activity_id: 'act-1',
      actor_id: 'claude',
      peer_id: 'peer-mac',
      kind: 'working',
      message_id: 'm1',
      task_id: 't-live',
      updated_at: 100,
      expires_at: 200,
      progress: {
        started_at: 90,
        open_tools: 1,
        plan_done: 2,
        plan_total: 4,
        tool: { kind: 'edit', path: 'src/api/lock.rs', since: 95 },
      },
    }]
    vi.mocked(getChatActivity).mockResolvedValue(activity)

    const liveTask = makeTask({
      task_id: 't-live',
      title: 'Live agent task',
      status: 'claimed',
      claimed_by: 'claude',
      claimed_by_peer_id: 'peer-mac',
    })
    const otherTask = makeTask({
      task_id: 't-other',
      title: 'Second claimed task',
      status: 'claimed',
      claimed_by: 'claude',
      claimed_by_peer_id: 'peer-mac',
    })

    render(
      <TasksTab
        circleId="c1"
        tasks={[liveTask, otherTask]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={vi.fn()}
      />,
    )

    await waitFor(() => expect(screen.getByText('edit · src/api/lock.rs')).toBeTruthy())
    expect(screen.getByText('2/4')).toBeTruthy()
    expect(screen.getByText('Running now')).toBeTruthy()
  })

  it('reopens a completed task from the Done tab and sweeps stale agent claims', async () => {
    const onChanged = vi.fn()
    const staleTask = makeTask({
      task_id: 'stale-1',
      title: 'Old codex job',
      status: 'claimed',
      claimed_by: 'codex-old',
      claimed_by_peer_id: 'peer-mac',
      updated_at: THREE_DAYS_AGO,
    })
    const doneItem = makeTask({
      task_id: 'done-1',
      title: 'Finished release notes',
      status: 'done',
      completed_by: 'suzy-win',
    })

    render(
      <TasksTab
        circleId="c1"
        tasks={[staleTask, doneItem]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={onChanged}
      />,
    )

    await waitFor(() => expect(getChatActivity).toHaveBeenCalledTimes(1))
    fireEvent.click(screen.getByRole('button', { name: /Inactive agent claims \(1\)/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Unassign "Old codex job"' }))
    await waitFor(() => {
      expect(assignTask).toHaveBeenCalledWith('c1', 'stale-1', null, null, 'suzy-win', undefined)
    })

    fireEvent.click(screen.getByRole('tab', { name: /Done/ }))
    fireEvent.click(screen.getByRole('button', { name: 'Reopen "Finished release notes"' }))
    await waitFor(() => {
      expect(reopenTask).toHaveBeenCalledWith('c1', 'done-1', 'suzy-win')
      expect(onChanged).toHaveBeenCalledTimes(2)
    })
  })

  it('removes duplicate bottom Assign button and offers Unassign for claimed cards', async () => {
    const openTask = makeTask({ task_id: 'open-1', title: '北京天气', status: 'open' })
    const claimedTask = makeTask({
      task_id: 'claimed-1',
      title: '上海天气',
      status: 'claimed',
      claimed_by: 'suzent',
      claimed_by_peer_id: 'peer-win',
    })

    render(
      <TasksTab
        circleId="c1"
        tasks={[openTask, claimedTask]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={vi.fn()}
      />,
    )

    await waitFor(() => expect(getChatActivity).toHaveBeenCalledTimes(1))
    fireEvent.click(screen.getByText('北京天气'))
    expect(screen.queryByRole('button', { name: 'Assign…' })).toBeNull()
    expect(screen.getByRole('button', { name: 'Assign "北京天气"' })).toBeTruthy()

    fireEvent.click(screen.getByText('上海天气'))
    fireEvent.click(screen.getByRole('button', { name: 'Unassign' }))
    await waitFor(() => {
      expect(assignTask).toHaveBeenCalledWith('c1', 'claimed-1', null, null, 'suzy-win', undefined)
    })
  })

  it('shows 24h recently completed tasks in Active (previewing 3) and offers Undo toast on completion', async () => {
    const openTask = makeTask({ task_id: 't-open', title: 'Check weather' })
    const recentDone = [1, 2, 3, 4].map(i =>
      makeTask({
        task_id: `rd-${i}`,
        title: `Recent done ${i}`,
        status: 'done',
        completed_by: 'suzent',
        updated_at: new Date(Date.now() - i * 60_000).toISOString(),
      }),
    )
    const oldDone = makeTask({
      task_id: 'old-done',
      title: 'Ancient archive item',
      status: 'done',
      completed_by: 'suzy-win',
      updated_at: THREE_DAYS_AGO,
    })

    render(
      <TasksTab
        circleId="c1"
        tasks={[openTask, ...recentDone, oldDone]}
        members={MEMBERS}
        selfAgentId="suzy-win"
        onChanged={vi.fn()}
      />,
    )

    await waitFor(() => expect(getChatActivity).toHaveBeenCalledTimes(1))
    expect(screen.getByText('Recently done')).toBeTruthy()
    expect(screen.getByText('Recent done 1')).toBeTruthy()
    expect(screen.getByText('Recent done 3')).toBeTruthy()
    expect(screen.queryByText('Recent done 4')).toBeNull()
    expect(screen.queryByText('Ancient archive item')).toBeNull()

    fireEvent.click(screen.getByRole('button', { name: 'Show 1 more' }))
    expect(screen.getByText('Recent done 4')).toBeTruthy()

    fireEvent.click(screen.getByRole('button', { name: 'Mark "Check weather" done' }))
    await waitFor(() => expect(screen.getByText(/Completed “Check weather”/)).toBeTruthy())

    fireEvent.click(screen.getByRole('button', { name: 'Undo' }))
    await waitFor(() => {
      expect(reopenTask).toHaveBeenCalledWith('c1', 't-open', 'suzy-win')
      expect(screen.queryByText(/Completed “Check weather”/)).toBeNull()
    })
  })
})
