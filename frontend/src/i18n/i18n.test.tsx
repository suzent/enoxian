import { afterEach, describe, expect, it } from 'vitest'
import { act, render, screen } from '@testing-library/react'
import { getLocale, msg, setLocale, t, tx, useT } from './index'
import zh from './zh'

// Every literal passed to t / translate / msg / tx must have a Chinese entry,
// so a new English string cannot ship untranslated without this test failing.
const sources = import.meta.glob(['../**/*.{ts,tsx}', '!../**/*.test.{ts,tsx}', '!../i18n/**', '!../test/**'], {
  query: '?raw', import: 'default', eager: true,
}) as Record<string, string>

const CALL = /\b(?:t|translate|msg|tx)\(\s*(?:'((?:[^'\\\n]|\\.)*)'|"((?:[^"\\\n]|\\.)*)")/g
const unescape = (raw: string) => raw.replace(/\\(.)/g, '$1')
const placeholders = (text: string) => (text.match(/\{\w+\}/g) ?? []).sort().join(',')

function sourceKeys(): Map<string, string> {
  const keys = new Map<string, string>()
  for (const [file, text] of Object.entries(sources)) {
    for (const match of text.matchAll(CALL)) {
      const key = unescape(match[1] ?? match[2])
      if (!keys.has(key)) keys.set(key, file)
    }
  }
  return keys
}

afterEach(() => setLocale('en'))

describe('Chinese dictionary', () => {
  it('translates every interface string', () => {
    const keys = sourceKeys()
    expect(keys.size).toBeGreaterThan(500)
    const missing = [...keys].filter(([key]) => !(key in zh)).map(([key, file]) => `${file}: ${key}`)
    expect(missing).toEqual([])
  })

  it('keeps the same placeholders as the English text', () => {
    const broken = Object.entries(zh).filter(([en, cn]) => placeholders(en) !== placeholders(cn)).map(([en]) => en)
    expect(broken).toEqual([])
  })
})

describe('translate', () => {
  it('falls back to English and fills placeholders', () => {
    expect(t('Hello {name}', { name: 'Ada' })).toBe('Hello Ada')
    setLocale('zh')
    expect(t('Not in the dictionary')).toBe('Not in the dictionary')
    expect(t('{n} files', { n: 3 })).toBe('3 个文件')
    expect(msg('Send')).toBe('Send')
  })

  it('fills placeholders with elements', () => {
    render(<p>{tx('install it from {link}.', { link: <a href="#x">here</a> })}</p>)
    expect(screen.getByRole('link', { name: 'here' })).toBeTruthy()
    expect(screen.getByText(/install it from/)).toBeTruthy()
  })

  it('re-renders components when the language changes', () => {
    function Label() {
      const t = useT()
      return <span>{t('Send')}</span>
    }
    render(<Label />)
    expect(screen.getByText('Send')).toBeTruthy()
    act(() => setLocale('zh'))
    expect(getLocale()).toBe('zh')
    expect(screen.getByText('发送')).toBeTruthy()
    expect(document.documentElement.lang).toBe('zh-CN')
  })
})
