// Light / dark theme. The choice lives on this device only (localStorage) and is
// applied as <html data-theme="…">, which globals.css keys its colour tokens on.
// With no saved choice the theme follows the operating system.

export type Theme = 'light' | 'dark'

const STORAGE_KEY = 'enox-theme'
const media = typeof window !== 'undefined' && window.matchMedia
  ? window.matchMedia('(prefers-color-scheme: dark)')
  : null

// The pick made on this page, so it holds even where localStorage can't be used.
let picked: Theme | null = null

function savedTheme(): Theme | null {
  if (picked) return picked
  try {
    const value = localStorage.getItem(STORAGE_KEY)
    return value === 'light' || value === 'dark' ? value : null
  } catch {
    return null
  }
}

export function currentTheme(): Theme {
  return savedTheme() ?? (media?.matches ? 'dark' : 'light')
}

const listeners = new Set<(theme: Theme) => void>()

function apply(theme: Theme) {
  document.documentElement.dataset.theme = theme
  listeners.forEach(listener => listener(theme))
}

export function setTheme(theme: Theme) {
  picked = theme
  try {
    localStorage.setItem(STORAGE_KEY, theme)
  } catch {
    // Private mode or storage disabled: the choice lasts for this page only.
  }
  apply(theme)
}

export const hasSavedTheme = () => savedTheme() !== null

/** Forget the pick and go back to following the operating system. */
export function followSystemTheme() {
  picked = null
  try {
    localStorage.removeItem(STORAGE_KEY)
  } catch {
    // Nothing was saved.
  }
  apply(currentTheme())
}

export function onThemeChange(listener: (theme: Theme) => void): () => void {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

/** Apply the saved or system theme, and keep following the system until the user picks one. */
export function initTheme() {
  apply(currentTheme())
  media?.addEventListener?.('change', () => {
    if (!savedTheme()) apply(currentTheme())
  })
}
