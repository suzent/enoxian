import { useEffect, useState } from 'react'
import { Moon, Sun } from 'lucide-react'
import { currentTheme, onThemeChange, setTheme, type Theme } from '../lib/theme'

/** Quiet sun/moon switch between the light and dark themes. */
export default function ThemeToggle({ className = '' }: { className?: string }) {
  const [theme, setLocal] = useState<Theme>(currentTheme)
  useEffect(() => onThemeChange(setLocal), [])
  const next: Theme = theme === 'dark' ? 'light' : 'dark'
  const label = next === 'dark' ? 'Switch to dark theme' : 'Switch to light theme'
  const Icon = theme === 'dark' ? Sun : Moon
  return (
    <button type="button" className={`theme-toggle ${className}`.trim()} onClick={() => setTheme(next)} aria-label={label} title={label}>
      <Icon size={14} strokeWidth={1.75} aria-hidden="true" />
    </button>
  )
}
