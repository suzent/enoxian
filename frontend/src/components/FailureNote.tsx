import { explainFailure } from '../lib/failureText'
import { openAgentSettings } from '../lib/openAgentSettings'
import { useT } from '../i18n'

/**
 * A failed turn's error in plain words: what happened, what to do, a button
 * when the fix is in this device's settings, and the raw error folded away
 * under "Details" for whoever is fixing it.
 */
export default function FailureNote({ detail, agent, local, className }: {
  detail: string
  agent: string
  /** Whether the agent runs on this device, so its settings are here. */
  local: boolean
  className?: string
}) {
  const t = useT()
  const failure = explainFailure(detail)
  if (!failure) return null
  const summary = failure.problem
    ? t('unavailable: {problem}', { problem: t(failure.summary) })
    : t(failure.summary)
  const fix = local && (failure.problem === 'sign_in' || failure.problem === 'missing')
  return (
    <div className={`failure-note ${className ?? ''}`}>
      <span className="failure-note__summary">{summary}</span>
      {failure.hint && <span className="failure-note__hint">{t(failure.hint)}</span>}
      {fix && <button type="button" className="failure-note__fix" onClick={() => openAgentSettings(agent)}>
        {failure.problem === 'sign_in' ? t('Sign in') : t('Fix')} →
      </button>}
      {failure.summary !== failure.raw && <details className="failure-note__details">
        <summary>{t('Details')}</summary>
        <code>{failure.raw}</code>
      </details>}
    </div>
  )
}
