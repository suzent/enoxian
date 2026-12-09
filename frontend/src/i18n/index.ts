import { Fragment, createElement, useSyncExternalStore, type ReactNode } from 'react'
import zh from './zh'

/**
 * Minimal i18n for the web UI. English source strings are the keys: `t('Save')`
 * looks the string up in the active locale's dictionary and falls back to the
 * English text, so an untranslated string still reads correctly. `{name}`
 * placeholders are filled from `vars`.
 *
 * Components call `useT()` so they re-render when the language changes.
 */

export type Locale = 'en' | 'zh'

export const LOCALES: readonly { value: Locale; label: string }[] = [
  { value: 'en', label: 'English' },
  { value: 'zh', label: '简体中文' },
]

const STORAGE_KEY = 'enoxian.locale'
const DICTIONARIES: Record<Locale, Record<string, string>> = { en: {}, zh }

function detectLocale(): Locale {
  try {
    const saved = localStorage.getItem(STORAGE_KEY)
    if (saved === 'en' || saved === 'zh') return saved
  } catch {}
  const languages = typeof navigator === 'undefined' ? [] : navigator.languages ?? [navigator.language]
  return languages.some(language => language?.toLowerCase().startsWith('zh')) ? 'zh' : 'en'
}

let current: Locale = detectLocale()
const listeners = new Set<() => void>()

function applyDocumentLanguage() {
  if (typeof document !== 'undefined') document.documentElement.lang = current === 'zh' ? 'zh-CN' : 'en'
}
applyDocumentLanguage()

export function getLocale(): Locale {
  return current
}

export function setLocale(locale: Locale) {
  if (locale === current) return
  current = locale
  try { localStorage.setItem(STORAGE_KEY, locale) } catch {}
  applyDocumentLanguage()
  listeners.forEach(listener => listener())
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

export type Vars = Record<string, string | number>

export function t(text: string, vars?: Vars): string {
  const translated = DICTIONARIES[current][text] ?? text
  if (!vars) return translated
  return translated.replace(/\{(\w+)\}/g, (match, key: string) => key in vars ? String(vars[key]) : match)
}

/** Marks an English string for translation where it is stored untranslated and passed to `t` later. */
export const msg = (text: string): string => text

/**
 * Like `t`, for sentences that embed markup: `{name}` placeholders are filled
 * with React nodes, so a translation can move a link or `<code>` around.
 */
export function tx(text: string, nodes: Record<string, ReactNode>): ReactNode[] {
  const translated = DICTIONARIES[current][text] ?? text
  return translated.split(/(\{\w+\})/).filter(Boolean).map((part, index) => {
    const key = /^\{(\w+)\}$/.exec(part)?.[1]
    return createElement(Fragment, { key: index }, key && key in nodes ? nodes[key] : part)
  })
}

/** Current locale; re-renders the caller when it changes. */
export function useLocale(): Locale {
  return useSyncExternalStore(subscribe, getLocale, getLocale)
}

/** `t`, with a subscription so the caller re-renders on a language change. */
export function useT(): typeof t {
  useLocale()
  return t
}

/** Locale-aware number/date formatting tag for `Intl` and `toLocale*`. */
export function intlLocale(): string {
  return current === 'zh' ? 'zh-CN' : 'en-US'
}
