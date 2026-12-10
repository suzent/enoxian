import { LogOut, PauseCircle, PlayCircle } from 'lucide-react'
import { useT } from '../i18n'

interface Props {
  busy?: boolean
  error?: string | null
  disabled: boolean
  onToggle: () => void
  onLeave: () => void
}

export default function CircleMembership({ disabled, onToggle, onLeave, busy, error }: Props) {
  const t = useT()
  return (
    <div className="circle-membership">
      {error && <p role="alert" className="file-error">{error}</p>}
      <section className="membership-action" aria-labelledby="membership-participation-title">
        <div className="membership-action__icon" aria-hidden="true">{disabled ? <PlayCircle size={20} /> : <PauseCircle size={20} />}</div>
        <div className="membership-action__copy">
          <div className="membership-action__heading">
            <h3 id="membership-participation-title">{t('Participation')}</h3>
            <span className={`membership-status${disabled ? ' is-paused' : ''}`}>{disabled ? t('Disabled') : t('Enabled')}</span>
          </div>
          <p>{disabled ? t('Participation is paused on this device. Enable to resume.') : t('Pause this Circle on this device. You can enable it again anytime.')}</p>
        </div>
        <button type="button" className="membership-action__button" disabled={busy} onClick={onToggle}>{busy ? t('Updating…') : disabled ? t('Enable Circle') : t('Disable Circle')}</button>
      </section>
      <section className="membership-action membership-action--leave" aria-labelledby="membership-leave-title">
        <div className="membership-action__icon" aria-hidden="true"><LogOut size={20} /></div>
        <div className="membership-action__copy">
          <h3 id="membership-leave-title">{t('Leave this Circle')}</h3>
          <p>{t('Remove this Circle’s configuration from this device. Your workspace files are kept.')}</p>
          <span className="membership-action__hint">{t('You’ll be asked to confirm before leaving.')}</span>
        </div>
        <button type="button" className="membership-action__button membership-action__button--leave" disabled={busy} onClick={onLeave}>{t('Leave Circle…')}</button>
      </section>
    </div>
  )
}
