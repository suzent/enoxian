import { LOCALES, setLocale, useLocale, useT } from '../i18n'

/** Compact EN / 中文 toggle, for places without a full settings panel. */
export default function LanguageSwitch({ className = '' }: { className?: string }) {
  const locale = useLocale()
  const t = useT()
  return (
    <div className={`language-switch ${className}`.trim()} role="group" aria-label={t('Language')}>
      {LOCALES.map(option => (
        <button
          key={option.value}
          type="button"
          lang={option.value === 'zh' ? 'zh-CN' : 'en'}
          aria-pressed={locale === option.value}
          className={locale === option.value ? 'is-active' : undefined}
          onClick={() => setLocale(option.value)}
        >
          {option.value === 'zh' ? '中文' : 'EN'}
        </button>
      ))}
    </div>
  )
}
