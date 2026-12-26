import { useT } from '../i18n'
import HalftoneButton from './ui/HalftoneButton'

interface Props {
  name: string
  onNameChange: (name: string) => void
  onCreate: () => void
  onBack: () => void
  error: string
  loading?: boolean
  nameRequired?: boolean
}

export default function CreateCircleForm({ name, onNameChange, onCreate, onBack, error, loading, nameRequired }: Props) {
  const t = useT()
  return (
    <form onSubmit={event => { event.preventDefault(); onCreate() }} className="ritual-panel__form">
      <div className="ritual-panel__header">{t('CREATE NEW CIRCLE')}</div>
      <div className="ritual-panel__body">
        <div className="ritual-divider" />
        <label className="ritual-field">
          <span className="ritual-label">{t('CIRCLE NAME')}</span>
          <input
            className="ritual-input"
            type="text"
            required={nameRequired}
            value={name}
            onChange={e => onNameChange(e.target.value)}
            placeholder={t('NAME')}
            autoFocus
          />
        </label>
        {error && <div className="ritual-error">{error}</div>}
        <div className="ritual-actions">
          <HalftoneButton type="submit" busy={loading} disabled={loading} className="ritual-btn ritual-btn--primary">{loading ? '…' : t('CREATE')}</HalftoneButton>
          <button type="button" onClick={onBack} disabled={loading} className="ritual-btn ritual-btn--secondary">{t('BACK')}</button>
        </div>
      </div>
    </form>
  )
}
