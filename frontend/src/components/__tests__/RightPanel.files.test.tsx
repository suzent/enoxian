import { fireEvent, render, screen, waitFor } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { renameFile } from '../../api'
import RightPanel, { absoluteWorkspacePath, movedPath } from '../RightPanel'

vi.mock('../../api', async importOriginal => ({
  ...await importOriginal<typeof import('../../api')>(),
  getWho: vi.fn(async () => []), getTasks: vi.fn(async () => []),
  getFiles: vi.fn(async () => ['notes/brief.md']), getMembers: vi.fn(async () => []),
  getPending: vi.fn(async () => []), getProposals: vi.fn(async () => []),
  renameFile: vi.fn(async () => ({ status: 'renamed', from: 'notes', to: 'docs' })),
  eventStream: () => ({ addEventListener: vi.fn(), close: vi.fn() }),
}))
vi.mock('../../context/AppContext', () => ({ useApp: () => ({
  activeCircleId: 'c1', circles: [{ circle_id: 'c1', circle_name: 'Test' }],
  reloadCircles: vi.fn(), status: { agent_id: 'self', workspace: '/home/me/Enoxian/Test' },
}) }))

describe('file interaction entry points', () => {
  it('joins Windows workspaces with backslashes', () => {
    expect(absoluteWorkspacePath('C:\\Users\\me\\Enoxian\\Test\\', 'notes/brief.md')).toBe('C:\\Users\\me\\Enoxian\\Test\\notes\\brief.md')
  })

  it('opens the same actions from right-click and overflow and copies the absolute path', async () => {
    const writeText = vi.fn(async () => {})
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
    render(<RightPanel onFileSelect={vi.fn()} selectedFile={null} activeTab="workspace" onClose={vi.fn()} />)
    fireEvent.click(await screen.findByRole('button', { name: 'notes' }))
    fireEvent.contextMenu(screen.getByRole('button', { name: 'brief.md' }), { clientX: 80, clientY: 90 })
    expect(screen.getAllByRole('menuitem').map(item => item.textContent)).toEqual(['Open in center', 'Copy file path', 'Rename', 'Delete'])
    fireEvent.click(screen.getByRole('menuitem', { name: 'Copy file path' }))
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('/home/me/Enoxian/Test/notes/brief.md'))
    expect(await screen.findByText('Copied absolute path.')).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'More actions for notes/brief.md' }))
    expect(screen.getAllByRole('menuitem')).toHaveLength(4)
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' })
    fireEvent.click(screen.getByRole('button', { name: 'New file' }))
    expect(screen.getByRole('menuitem', { name: 'Upload text files…' })).toBeTruthy()
    fireEvent.click(screen.getByRole('menuitem', { name: 'Create blank file' }))
    expect(screen.getByRole('textbox', { name: 'New file path' })).toBeTruthy()
  })

  it('moves paths under a renamed folder and leaves siblings alone', () => {
    expect(movedPath('notes', 'notes', 'docs')).toBe('docs')
    expect(movedPath('notes/a/brief.md', 'notes', 'docs')).toBe('docs/a/brief.md')
    expect(movedPath('notes-old/brief.md', 'notes', 'docs')).toBe('notes-old/brief.md')
  })

  it('offers copy path and rename on folders, from right-click and overflow', async () => {
    const writeText = vi.fn(async () => {})
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText } })
    render(<RightPanel onFileSelect={vi.fn()} selectedFile={null} activeTab="workspace" onClose={vi.fn()} />)
    fireEvent.contextMenu(await screen.findByRole('button', { name: 'notes' }), { clientX: 80, clientY: 90 })
    expect(screen.getByRole('menu', { name: 'Folder actions' })).toBeTruthy()
    expect(screen.getAllByRole('menuitem').map(item => item.textContent)).toEqual(['Copy folder path', 'Rename'])
    fireEvent.click(screen.getByRole('menuitem', { name: 'Copy folder path' }))
    await waitFor(() => expect(writeText).toHaveBeenCalledWith('/home/me/Enoxian/Test/notes'))
    expect(screen.getByRole('button', { name: 'notes' }).getAttribute('aria-expanded')).toBe('false')

    fireEvent.click(screen.getByRole('button', { name: 'More actions for notes' }))
    fireEvent.click(screen.getByRole('menuitem', { name: 'Rename' }))
    expect(screen.getByText('RENAME FOLDER')).toBeTruthy()
    fireEvent.change(screen.getByDisplayValue('notes'), { target: { value: 'docs' } })
    fireEvent.click(screen.getByRole('button', { name: 'RENAME' }))
    await waitFor(() => expect(renameFile).toHaveBeenCalledWith('c1', 'notes', 'docs'))
  })
})
