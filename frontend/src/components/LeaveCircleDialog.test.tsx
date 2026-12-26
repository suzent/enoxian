import { render, screen, fireEvent } from '@testing-library/react'
import { describe, it, expect, vi } from 'vitest'
import LeaveCircleDialog from './LeaveCircleDialog'
import type { Circle, CircleWorkspace } from '../types'

const circle = (workspace: Partial<CircleWorkspace>): Circle => ({
  circle_id: 'c1',
  circle_name: 'notes',
  workspace: { path: '/Users/me/enoxian/notes', managed: true, missing: false, refused: null, ...workspace },
})

describe('leave circle dialog', () => {
  it('keeps files unless the box is ticked', () => {
    const onConfirm = vi.fn()
    render(<LeaveCircleDialog circle={circle({})} onConfirm={onConfirm} onClose={() => {}} />)
    expect((screen.getByRole('checkbox') as HTMLInputElement).checked).toBe(false)
    fireEvent.click(screen.getByRole('button', { name: 'Leave' }))
    expect(onConfirm).toHaveBeenCalledWith({ deleteFiles: false })
  })

  it('asks to delete files once ticked', () => {
    const onConfirm = vi.fn()
    render(<LeaveCircleDialog circle={circle({})} onConfirm={onConfirm} onClose={() => {}} />)
    fireEvent.click(screen.getByRole('checkbox'))
    expect(screen.getByText('Other members keep their copies.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Hold to leave and delete' }))
    expect(onConfirm).toHaveBeenCalledWith({ deleteFiles: true })
  })

  it('disables the box with the reason when the folder may not be deleted', () => {
    render(<LeaveCircleDialog circle={circle({ refused: 'workspace /x is a git repository' })} onConfirm={() => {}} onClose={() => {}} />)
    expect((screen.getByRole('checkbox') as HTMLInputElement).disabled).toBe(true)
    expect(screen.getByText(/git repository/)).toBeTruthy()
  })

  it('needs a second tick for a folder outside ~/enoxian/', () => {
    const onConfirm = vi.fn()
    render(<LeaveCircleDialog circle={circle({ path: '/Users/me/Documents', managed: false })} onConfirm={onConfirm} onClose={() => {}} />)
    fireEvent.click(screen.getByRole('checkbox'))
    const confirm = screen.getByRole('button', { name: 'Leave & delete' }) as HTMLButtonElement
    expect(confirm.disabled).toBe(true)
    fireEvent.click(screen.getAllByRole('checkbox')[1])
    fireEvent.click(screen.getByRole('button', { name: 'Hold to leave and delete' }))
    expect(onConfirm).toHaveBeenCalledWith({ deleteFiles: true })
  })
})
