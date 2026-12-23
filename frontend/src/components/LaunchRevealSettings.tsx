import { useState } from 'react'
import { Sparkles } from 'lucide-react'
import { isLaunchRevealEnabled, setLaunchRevealEnabled } from '../lib/launchReveal'
import { useT } from '../i18n'

interface Props {
  canPreview?: boolean
  onPreview?: () => void
}

/** Toggle for the lightweight HD celestial reveal on launch, stored in this browser. */
export default function LaunchRevealSettings({ canPreview, onPreview }: Props) {
  const t = useT()
  const [enabled, setEnabled] = useState(isLaunchRevealEnabled)

  const toggle = () => {
    const next = !enabled
    setEnabled(next)
    setLaunchRevealEnabled(next)
  }

  return (
    <section className="settings-option-group settings-language">
      <div>
        <div className="engagement-row__label">{t('Identity reveal on launch')}</div>
        <span className="block text-slate text-[12px]">
          {t('Show a brief full-screen reveal of your celestial identity when opening enoxian.')}
        </span>
      </div>
      <div className="flex items-center gap-2">
        {canPreview && onPreview && (
          <button type="button" className="enox-btn" onClick={onPreview}>
            <Sparkles size={12} aria-hidden="true" />
            {t('Preview')}
          </button>
        )}
        <button
          type="button"
          role="switch"
          aria-checked={enabled}
          aria-label={t('Identity reveal on launch')}
          className={`settings-switch${enabled ? ' is-on' : ''}`}
          onClick={toggle}
        >
          <span className="settings-switch__thumb" />
        </button>
      </div>
    </section>
  )
}
