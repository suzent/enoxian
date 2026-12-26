import { fireEvent, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it } from 'vitest'
import AppearanceSettings from '../AppearanceSettings'
import { followSystemTheme } from '../../lib/theme'
import { initTone, setTone } from '../../lib/tone'

const root = document.documentElement
afterEach(() => { followSystemTheme(); setTone('ink'); localStorage.clear(); delete root.dataset.tone })

describe('appearance settings', () => {
  it('applies and remembers the colours', () => {
    render(<AppearanceSettings />)
    expect(screen.getByRole('radio', { name: /Ink/ })).toBeChecked()
    fireEvent.click(screen.getByRole('radio', { name: /Rust/ }))
    expect(screen.getByRole('radio', { name: /Rust/ })).toBeChecked()
    expect(root.dataset.tone).toBe('rust')
    delete root.dataset.tone
    initTone()
    expect(root.dataset.tone).toBe('rust')
  })

  it('ignores an unknown saved value', () => {
    localStorage.setItem('enox-tone', 'plaid')
    initTone()
    expect(root.dataset.tone).toBe('ink')
  })

  it('picks a theme and can go back to the system one', () => {
    render(<AppearanceSettings />)
    fireEvent.click(screen.getByRole('radio', { name: 'Dark' }))
    expect(root.dataset.theme).toBe('dark')
    expect(localStorage.getItem('enox-theme')).toBe('dark')
    fireEvent.click(screen.getByRole('radio', { name: 'Match system' }))
    expect(localStorage.getItem('enox-theme')).toBeNull()
    expect(screen.getByRole('radio', { name: 'Match system' })).toBeChecked()
  })
})
