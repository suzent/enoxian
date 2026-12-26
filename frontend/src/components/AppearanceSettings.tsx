import { useEffect, useState, type CSSProperties } from 'react'
import { Monitor, Moon, Sun } from 'lucide-react'
import { currentTheme, followSystemTheme, hasSavedTheme, onThemeChange, setTheme } from '../lib/theme'
import { setTone, TONES, useTone } from '../lib/tone'
import { msg, useT } from '../i18n'

const MODES = [
  { value: 'light', name: msg('Light'), Icon: Sun },
  { value: 'dark', name: msg('Dark'), Icon: Moon },
  { value: 'system', name: msg('Match system'), Icon: Monitor },
] as const

/** Theme and colourway pickers for Global settings → Appearance. Stored in this browser only. */
export default function AppearanceSettings() {
  const t = useT()
  const tone = useTone()
  const read = () => ({ theme: currentTheme(), saved: hasSavedTheme() })
  const [{ theme, saved }, setState] = useState(read)
  useEffect(() => onThemeChange(() => setState(read())), [])
  const mode = saved ? theme : 'system'
  return <>
    <section className="appearance-group">
      <h3 id="appearance-mode">{t('Theme')}</h3>
      <div className="appearance-modes" role="radiogroup" aria-labelledby="appearance-mode">
        {MODES.map(({ value, name, Icon }) => <label key={value} className={mode === value ? 'is-on' : ''}>
          <input type="radio" name="appearance-mode" checked={mode === value} onChange={() => value === 'system' ? followSystemTheme() : setTheme(value)} />
          <Icon size={15} strokeWidth={1.75} aria-hidden="true" />{t(name)}
        </label>)}
      </div>
    </section>
    <section className="appearance-group">
      <h3 id="appearance-tone">{t('Colours')}</h3>
      <div className="appearance-tones" role="radiogroup" aria-labelledby="appearance-tone">
        {TONES.map(option => {
          const i = theme === 'dark' ? 1 : 0
          return <label key={option.value} className={tone === option.value ? 'is-on' : ''} style={{ '--paper': option.paper[i], '--mark': option.mark[i] } as CSSProperties}>
            <input type="radio" name="appearance-tone" checked={tone === option.value} onChange={() => setTone(option.value)} />
            <span className="appearance-swatch" aria-hidden="true"><i /><b /></span>
            <strong>{t(option.name)}</strong><small>{t(option.note)}</small>
          </label>
        })}
      </div>
      <p className="appearance-note">{t('Saved in this browser only.')}</p>
    </section>
  </>
}
