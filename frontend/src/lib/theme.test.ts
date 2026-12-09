import { afterEach, describe, expect, it } from 'vitest'
import { currentTheme, initTheme, onThemeChange, setTheme } from './theme'

afterEach(() => {
  localStorage.clear()
  delete document.documentElement.dataset.theme
})

describe('theme', () => {
  it('keeps a pick for this page when localStorage throws', () => {
    const original = Storage.prototype.setItem
    Storage.prototype.setItem = () => { throw new Error('denied') }
    try {
      setTheme('dark')
      expect(currentTheme()).toBe('dark')
      setTheme('light')
      expect(currentTheme()).toBe('light')
    } finally {
      Storage.prototype.setItem = original
    }
  })

  it('falls back to light when nothing is saved and the system is not dark', () => {
    initTheme()
    expect(currentTheme()).toBe('light')
    expect(document.documentElement.dataset.theme).toBe('light')
  })

  it('applies, remembers and announces a picked theme', () => {
    const seen: string[] = []
    const stop = onThemeChange(theme => seen.push(theme))
    setTheme('dark')
    stop()
    expect(document.documentElement.dataset.theme).toBe('dark')
    expect(localStorage.getItem('enox-theme')).toBe('dark')
    expect(currentTheme()).toBe('dark')
    expect(seen).toEqual(['dark'])
  })
})
