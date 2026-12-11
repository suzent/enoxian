import { useCallback, useEffect, useRef, useState } from 'react'
import { modeLabel, wardenModes } from '../lib/wardenModes'
import DeciderPicker, { WARDEN_SAMPLES } from './DeciderPicker'
import NumberField from './ui/NumberField'
import { ConfirmDialog } from './ui/Dialog'
import {
  getWarden, resetWardenSpec, setWardenConfig, setWardenKey, setWardenSpec, testWarden,
  type WardenDecision, type WardenView,
} from '../api'
import { useT, tx, t as translate } from '../i18n'

/** One line for a decision: what it chose, and why. */
export function describeDecision(d: WardenDecision): string {
  const c = d.choice
  const what = !c.admit || !c.mode
    ? translate('nobody answers')
    : c.mode === 'vote'
      ? translate('{mode}, {n} voters', { mode: translate(wardenModes.vote.label), n: `${c.listeners}${c.max_listeners > c.listeners ? `–${c.max_listeners}` : ''}` })
      : c.mode === 'room'
        ? translate('{mode}, {n} agents', { mode: translate(wardenModes.room.label), n: c.listeners })
        : `${translate(wardenModes.single.label)} (${c.agents[0] ?? '?'})`
  return `${what} — ${d.reason}`
}

const pct = (p?: number) => (p === undefined ? '–' : `${Math.round(p * 100)}%`)

function DecisionView({ decision, questions }: { decision: WardenDecision; questions?: string[] }) {
  const t = useT()
  return (
    <div className="font-mono text-[10px] border border-obsidian/30 p-2 mt-2 space-y-1">
      <div className="text-[11px] font-bold">{describeDecision(decision)}</div>
      <div className="text-slate">
        {decision.decider}
        {decision.latency_ms !== undefined && ` · ${decision.latency_ms} ms`}
        {decision.cost_usd !== undefined && ` · $${decision.cost_usd.toFixed(5)}`}
        {decision.input_tokens !== undefined && ` · ${t('{n} tokens in', { n: decision.input_tokens })}`}
        {decision.cached_tokens !== undefined && ` (${t('{n} cached', { n: decision.cached_tokens })})`}
      </div>
      {decision.fallback && <div role="alert">{t('The rules decided instead:')} {decision.fallback}</div>}
      {decision.p_admit !== undefined && <div>{t('Needs an answer:')} {pct(decision.p_admit)}</div>}
      {decision.p_success && Object.keys(decision.p_success).length > 0 && (
        <div>
          {t('Would succeed:')}{' '}
          {Object.entries(decision.p_success).map(([mode, p]) => (
            <span key={mode} className="mr-2">{modeLabel(mode)} {pct(p)}
              {decision.scores?.[mode] !== undefined && <span className="text-slate"> ({t('score {n}', { n: decision.scores[mode].toFixed(2) })})</span>}
            </span>
          ))}
        </div>
      )}
      {decision.choice.agents.length > 1 && (
        <div>
          {t('Order:')}{' '}
          {decision.choice.agents.map(a => (
            <span key={a} className="mr-2">@{a}{decision.p_agent?.[a] !== undefined && ` ${pct(decision.p_agent[a])}`}</span>
          ))}
        </div>
      )}
      {questions && <div className="text-slate">{t('Asked:')} {questions.join(', ')}</div>}
    </div>
  )
}

/**
 * The warden's device-wide settings: which decider it asks, its key, the spec
 * it decides by, and a way to try it on a sample message. Whether it acts in a
 * Circle is set per Circle, under Behaviour.
 */
export default function WardenSettings({ circleId, onDirtyChange, onBusyChange }: { circleId?: string | null; onDirtyChange?: (dirty: boolean) => void; onBusyChange?: (busy: boolean) => void }) {
  const t = useT()
  const [view, setView] = useState<WardenView | null>(null)
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  const [draft, setDraft] = useState<{ endpoint: string; model: string; key_env: string; timeout_secs: number }>({
    endpoint: '', model: '', key_env: '', timeout_secs: 5,
  })
  const [keyDirty, setKeyDirty] = useState(false)
  const [specText, setSpecText] = useState('')
  const [sample, setSample] = useState('')
  const [asAgent, setAsAgent] = useState(false)
  const [tried, setTried] = useState<{ decision: WardenDecision; questions: string[] } | null>(null)
  const [notice, setNotice] = useState<string | null>(null)

  const [confirmation, setConfirmation] = useState<{ title: string; detail: string; action: () => void } | null>(null)
  const loadingId = useRef(0)
  const running = useRef(false)
  const configDraft = (v: WardenView) => ({ endpoint: v.config.endpoint ?? '', model: v.config.model ?? '', key_env: v.config.key_env ?? '', timeout_secs: v.config.timeout_secs })
  const configDirty = !!view && JSON.stringify(draft) !== JSON.stringify(configDraft(view))
  const specDirty = !!view && specText !== view.spec_toml
  useEffect(() => { onDirtyChange?.(configDirty || specDirty || keyDirty) }, [configDirty, specDirty, keyDirty, onDirtyChange])
  useEffect(() => { onBusyChange?.(busy) }, [busy, onBusyChange])

  const refresh = useCallback(async () => {
    const request = ++loadingId.current
    setError(null)
    try {
      const v = await getWarden()
      if (request !== loadingId.current) return
      setView(v)
      setDraft(configDraft(v))
      setSpecText(v.spec_toml)
    } catch (e) { if (request === loadingId.current) setError(e instanceof Error ? e.message : t('Unable to load Warden settings')) }
  }, [])
  useEffect(() => { void refresh(); return () => { loadingId.current += 1 } }, [refresh])

  const run = async (fn: () => Promise<unknown>, done?: string, reload: 'none' | 'view' | 'config' | 'spec' = 'view') => {
    if (running.current) return false
    running.current = true
    setBusy(true)
    setError(null)
    setNotice(null)
    try {
      await fn()
      if (reload !== 'none') {
        const v = await getWarden()
        setView(v)
        // Refresh only what this action saved. Other drafts belong to the user.
        if (reload === 'config') setDraft(configDraft(v))
        if (reload === 'spec') setSpecText(v.spec_toml)
      }
      if (done) setNotice(done)
      return true
    } catch (e) { setError(e instanceof Error ? e.message : t('Unable to update Warden')); return false }
    finally { running.current = false; setBusy(false) }
  }

  if (!view) return <div className="warden-loading">{error ? <><p role="alert">{error}</p><button className="enox-btn" onClick={() => void refresh()}>{t('Try again')}</button></> : <p role="status">{t('Loading Warden settings…')}</p>}</div>
  const kind = view.kinds.find(k => k.id === view.config.decider)
  const asksModel = kind && kind.protocol !== 'rules'
  // A proxy is nothing without its address; a hosted decider needs only a key.
  const proxy = !!kind && asksModel && (!kind.key_url || !kind.endpoint)

  return (
    <section className="warden-settings">
      <section className="warden-group">
      <div className="flex items-baseline justify-between gap-2 mb-2">
        <h3 className="!m-0">{t('Decision provider')}</h3>
        <span className="text-[11px] text-slate">{t('Global on this device')}</span>
      </div>
      <p className={`warden-status${view.problem ? ' is-problem' : ''}`} role={view.problem ? 'alert' : 'status'}>
        {view.problem
          ? <>{t('Not ready: {problem}. The built-in rules decide until it is.', { problem: view.problem })}</>
          : <>{t('Ready')} · {kind?.name ?? view.config.decider}{view.config.model ? ` · ${view.config.model}` : ''}</>}
      </p>
      {/* A reserved line, so feedback never pushes the panel down. */}
      <p className={`warden-feedback${error ? ' is-error' : ''}`} role={error ? 'alert' : 'status'} aria-live="polite">
        {error ?? (busy ? t('Working…') : notice) ?? ''}
      </p>

      <DeciderPicker kinds={view.kinds} value={view.config.decider} busy={busy}
        endpoint={view.config.endpoint} model={draft.model}
        onSelectModel={m => {
          setDraft(d => ({ ...d, model: m }))
          if (m !== (view.config.model ?? '')) {
            void run(() => setWardenConfig({ model: m }), t('Model updated.'), 'config')
          }
        }}
        keyFromEnv={view.config.key_env}
        onKeyDraftChange={setKeyDirty}
        onSelect={value => {
          const change = () => void run(() => setWardenConfig({ decider: value }), t('Decision provider updated.'), 'config')
          if (configDirty || keyDirty) setConfirmation({ title: t('Change decision provider?'), detail: t('Unsaved connection settings and the entered key will be discarded. Your policy draft is kept.'), action: change })
          else change()
        }}
        onSaveKey={async (id, value) => {
          if (!await run(() => setWardenKey(id, value), t('Key saved on this device.'))) throw new Error('not saved')
        }}
        onRemoveKey={id => setConfirmation({ title: t('Remove saved API key?'), detail: t('The built-in rules decide until a key is set again.'), action: () => void run(() => setWardenKey(id, null), t('Key removed.')) })} />

      {/* Kept in place for the rules too, so changing decider does not move the page. */}
      <details className="warden-connection" open={proxy || undefined}>
        <summary>{t('Connection details')}</summary>
      {!asksModel ? <p className="decider-note mt-2">{t('The built-in rules run here and connect to nothing.')}</p> : (
        <div className="warden-conn-grid">
          <label className="warden-conn-row">
            <span>{t('Endpoint')} <small className="text-slate">· {proxy ? t('proxy address') : t('optional override')}</small></span>
            <input value={draft.endpoint} disabled={busy}
              placeholder={kind?.endpoint ?? 'https://…'} aria-label={t('Endpoint')}
              onChange={e => setDraft({ ...draft, endpoint: e.target.value })} />
          </label>
          <label className="warden-conn-row">
            <span>{t('Model')}</span>
            <input value={draft.model} disabled={busy}
              placeholder={kind?.model ?? t('model id')} aria-label={t('Model')}
              onChange={e => setDraft({ ...draft, model: e.target.value })} />
          </label>
          <label className="warden-conn-row">
            <span>{t('Key environment variable')} <small className="text-slate">· {t('optional')}</small></span>
            <input value={draft.key_env} disabled={busy}
              placeholder={t('e.g. {example}', { example: 'TYPESAFE_API_KEY' })} aria-label={t('Key environment variable')}
              onChange={e => setDraft({ ...draft, key_env: e.target.value })} />
          </label>
          <label className="warden-conn-row">
            <span>{t('Timeout')} <small className="text-slate">· {t('falls back to rules')}</small></span>
            <span className="engagement-number">
              <NumberField min={1} max={30} disabled={busy}
                value={draft.timeout_secs} aria-label={t('Timeout seconds')}
                onCommit={value => setDraft({ ...draft, timeout_secs: value })} />
              <span>{t('sec')}</span>
            </span>
          </label>
          <div className="warden-conn-actions">
            <button type="button" className="enox-btn" disabled={busy || !configDirty}
              onClick={() => void run(() => setWardenConfig(draft), t('Connection settings saved.'), 'config')}>{t('Save connection')}</button>
          </div>
        </div>
      )}
      </details>

      </section>
      <div className="engagement-row">
        <div className="engagement-row__label"><span>{t("Agents' messages too")}</span></div>
        <div className="engagement-row__control">
          <label className="engagement-toggle">
            <input type="checkbox" aria-label={t("Agents' messages too")} disabled={busy}
              checked={!!view.config.agent_messages}
              onChange={e => void run(() => setWardenConfig({ agent_messages: e.target.checked }))} />
            <span>{view.config.agent_messages ? t('on') : t('off')}</span>
          </label>
        </div>
        <div className="engagement-row__hint">
          {t('Lets agents talk to each other unprompted, up to the hand-off chain limit.')}
          {view.config.agent_messages && (kind?.protocol === 'rules' || view.problem) && (
            <span role="alert" className="block text-[11px] text-obsidian font-medium mt-1">
              {t('Needs a working decision model; the built-in rules never answer agents.')}
            </span>
          )}
        </div>
      </div>

      <fieldset className="warden-group" disabled={busy || specDirty}>
        <legend>{t('Allowed reply modes')}</legend>
        {Object.entries(wardenModes).map(([id, mode]) => {
          const checked = view.spec.modes.includes(id)
          return <label key={id} className="block my-2">
            <input type="checkbox" checked={checked} aria-label={t(mode.label)}
              disabled={checked && view.spec.modes.length === 1}
              onChange={() => {
                const modes = checked ? view.spec.modes.filter(m => m !== id) : [...view.spec.modes, id]
                void run(() => setWardenSpec(view.spec_toml, modes), t('Reply modes saved.'), 'spec')
              }} />
            <strong className="ml-2">{t(mode.label)}</strong>
            <span className="block ml-5 text-[12px] text-slate">{t(mode.description)}</span>
          </label>
        })}
      </fieldset>

      <section className="warden-group">
        <div className="warden-try-head">
          <h3>{t('Try a message')}</h3>
          <label className="engagement-toggle text-[12px]">
            <input type="checkbox" checked={asAgent} disabled={busy} onChange={e => setAsAgent(e.target.checked)} />
            <span>{t("as an agent's message")}</span>
          </label>
        </div>
        <div className="warden-samples">
          {WARDEN_SAMPLES.map(text => (
            <button key={text} type="button" className="warden-sample" disabled={busy} onClick={() => setSample(t(text))}>{t(text)}</button>
          ))}
        </div>
        <div className="decider-key__row mt-2">
          <input type="text" value={sample} disabled={busy}
            aria-label={t('Sample message')} placeholder={t('A message someone might post in the room')}
            onChange={e => setSample(e.target.value)} />
          <button type="button" className="enox-btn" disabled={busy || !sample.trim()}
            onClick={() => void run(async () => setTried(await testWarden(sample, circleId, asAgent)), undefined, 'none')}>{t('Test decision')}</button>
        </div>
        {tried && <DecisionView decision={tried.decision} questions={tried.questions} />}
      </section>

      <details className="warden-policy warden-group">
        <summary>{t('Edit policy file')}</summary>
        <div className="flex items-baseline justify-between mb-2">
          <span className="text-[12px]">{t('Spec')} <span className="text-slate">· {String(view.spec.version)} · {view.spec_source.kind === 'file' ? t('from file') : view.spec_source.kind === 'invalid' ? t('file invalid, using built-in') : t('built-in')}</span></span>
        </div>
        {view.spec_source.kind === 'invalid' && <p role="alert" className="text-[11px]">{view.spec_source.error}</p>}
        <textarea className="block w-full border p-2 text-[11px] font-mono" rows={10} value={specText}
          aria-label={t('Warden spec')} spellCheck={false} disabled={busy}
          onChange={e => setSpecText(e.target.value)} />
        <div className="flex gap-2 mt-2">
          <button type="button" className="enox-btn" disabled={busy || specText === view.spec_toml}
            onClick={() => void run(() => setWardenSpec(specText), t('Policy applied.'), 'spec')}>{t('Apply policy')}</button>
          {view.spec_source.kind !== 'default' && (
            <button type="button" className="enox-btn" disabled={busy}
              onClick={() => setConfirmation({ title: t('Reset to built-in policy?'), detail: t('This replaces the saved custom policy and any policy edits here.'), action: () => void run(resetWardenSpec, t('Built-in policy restored.'), 'spec') })}>{t('Reset to built-in')}</button>
          )}
        </div>
        <span className="block text-[11px] text-slate mt-2">
          {tx('Validated before it is applied. Kept at {path}.', { path: <code>{view.spec_path ?? '~/.enoxian/warden/spec.toml'}</code> })}
        </span>
      </details>
      {confirmation && <ConfirmDialog title={confirmation.title} onClose={() => setConfirmation(null)}
        onConfirm={() => { const action = confirmation.action; setConfirmation(null); action() }}>
        {confirmation.detail}
      </ConfirmDialog>}
    </section>
  )
}
