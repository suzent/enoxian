import { LOCALES, setLocale, useLocale, useT, type Locale } from '../i18n'
import Select from './ui/Select'

/** Interface language picker for Global settings → Device. Stored in this browser only. */
export default function LanguageSettings() {
  const locale = useLocale()
  const t = useT()
  return (
    <section className="settings-option-group settings-language">
      <div>
        <div className="engagement-row__label">{t('Language')}</div>
        <span className="block text-slate text-[12px]">{t('Interface language for this browser.')}</span>
      </div>
      <Select aria-label={t('Language')} value={locale}
        onChange={value => setLocale(value as Locale)}
        options={LOCALES.map(option => ({ value: option.value, label: option.label }))} />
    </section>
  )
}
