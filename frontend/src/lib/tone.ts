// Colourway. Like the theme (lib/theme.ts), the choice lives on this device only
// (localStorage) and is applied as <html data-tone="…">, which globals.css keys
// its accent tokens on. index.html sets it before first paint.
import { useSyncExternalStore } from 'react'
import { msg } from '../i18n'

export type Tone = 'ink' | 'rust' | 'indigo'

/** `paper` and `mark` paint the previews in settings, as [light, dark]. */
export const TONES: readonly { value: Tone; name: string; note: string; paper: [string, string]; mark: [string, string] }[] = [
  { value: 'ink', name: msg('Ink'), note: msg('Warm paper, black and white'), paper: ['#f4f3ef', '#1a1a18'], mark: ['#1b1a17', '#eceae3'] },
  { value: 'rust', name: msg('Rust'), note: msg('Warm paper, burnt orange'), paper: ['#f4f3ef', '#1a1a18'], mark: ['#b0481d', '#e08254'] },
  { value: 'indigo', name: msg('Indigo'), note: msg('Cool grey, deep blue'), paper: ['#f7f7f7', '#17171a'], mark: ['#303f70', '#a3b1e0'] },
]

const STORAGE_KEY = 'enox-tone'
const parse = (value?: string | null): Tone => TONES.find(tone => tone.value === value)?.value ?? 'ink'
const listeners = new Set<() => void>()

export const currentTone = (): Tone => parse(document.documentElement.dataset.tone)

export function setTone(tone: Tone) {
  try {
    localStorage.setItem(STORAGE_KEY, tone)
  } catch {
    // Private mode or storage disabled: the choice lasts for this page only.
  }
  document.documentElement.dataset.tone = tone
  listeners.forEach(listener => listener())
}

export function initTone() {
  let saved: string | null = null
  try {
    saved = localStorage.getItem(STORAGE_KEY)
  } catch {
    // Storage disabled: start on the default.
  }
  document.documentElement.dataset.tone = parse(saved)
}

const subscribe = (listener: () => void) => {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}
export const useTone = () => useSyncExternalStore(subscribe, currentTone)
