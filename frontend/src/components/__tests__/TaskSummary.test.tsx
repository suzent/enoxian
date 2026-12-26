import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import type { Task } from '../../types'
import TaskSummary, { doneByDay } from '../TaskSummary'

const daysAgo = (n: number) => { const d = new Date(); d.setDate(d.getDate() - n); return d.toISOString() }
const task = (status: string, updated_at: string) => ({ task_id: updated_at + status, title: 't', status, updated_at }) as Task

describe('TaskSummary', () => {
  it('counts finished tasks by day over the last week only', () => {
    const counts = doneByDay([task('done', daysAgo(0)), task('done', daysAgo(2)), task('open', daysAgo(0)), task('done', daysAgo(9))]).map(d => d.count)
    expect(counts).toEqual([0, 0, 0, 0, 1, 0, 1])
  })

  it('leads with running work, then open tasks, then nothing', () => {
    const { rerender } = render(<TaskSummary tasks={[]} running={2} agents={2} open={4} progress={0.44} />)
    expect(screen.getByText('2 tasks in progress')).toBeTruthy()
    expect(screen.getByText('44%')).toBeTruthy()
    rerender(<TaskSummary tasks={[]} running={0} agents={0} open={4} />)
    expect(screen.getByText('4 tasks to do')).toBeTruthy()
    rerender(<TaskSummary tasks={[]} running={0} agents={0} open={0} />)
    expect(screen.getByText('Nothing left to do')).toBeTruthy()
    expect(screen.queryByText('Done in 7 days')).toBeNull()
  })
})
