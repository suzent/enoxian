import { useId, useState, type ReactNode } from 'react'
import NumberField from './ui/NumberField'
import WardenIcon from './WardenIcon'
import './WardenMode.css'
import { ConfirmDialog } from './ui/Dialog'
import type { CircleSettingsView, SettingsView } from '../types'
import { useT } from '../i18n'

/** One setting, at one scope. `null` means "inherit" and is only offered on a
 *  Circle — the global scope has nothing above it to inherit from. */
export type Patch = {
  ambient_responders?: number | null
  ambient_rotate_count?: boolean | null
  ambient_backlog_tail?: number | null
  ambient_max_attempts?: number | null
  reaction?: 'push' | 'pull' | null
  engagement_window_secs?: number | null
  ambient?: string[] | null
  max_relay_turns?: number | null
  warden_mode?: 'off' | 'shadow' | 'act' | null
}

interface Props {
  /** Agents this device can actually run — the only ones worth listing. */
  agentNames: string[]
  /** What applies everywhere. */
  global: SettingsView
  /** The Circle being edited, or null for the global scope. */
  circle: CircleSettingsView | null
  /** Which scope the controls edit. */
  scope: 'global' | 'circle'
  busy: boolean
  onChange: (patch: Patch) => void
  wardenSettings?: ReactNode
  /** Rarely changed device-wide rows, shown first in the Advanced section. */
  advanced?: ReactNode
  onConfigureGlobal?: () => void
}

/**
 * Engagement settings for one scope.
 *
 * There is deliberately no per-agent "accepts hand-offs" switch. An agent
 * allowed into a Circle is reachable by the other agents in it; what remains
 * configurable is how far a chain may run, not who may start one.
 */
export default function EngagementSettings({
  agentNames, global, circle, scope, busy, onChange, wardenSettings, advanced, onConfigureGlobal,
}: Props) {
  const t = useT()
  const [confirmation, setConfirmation] = useState<{ title: string; detail: string; patch: Patch } | null>(null)
  const modeGroup = useId()
  const modeLabels = { off: t('Off'), shadow: t('Shadow'), act: t('On') }
  const isCircle = scope === 'circle'
  const over = circle?.overrides ?? {}
  const effective = isCircle ? circle?.effective ?? global : global

  // At Circle scope a setting is either overridden or inherited, and the UI has
  // to show which — an inherited value that looks set is how you end up
  // changing the wrong scope.
  const inherits = (key: keyof Patch) => isCircle && over[key] === undefined
  // With the warden deciding, the listener count is a ceiling and rotation
  // has nothing left to choose.
  const warding = effective.warden_mode === 'act'
  const wardenFootnote = effective.reaction !== 'push'
    ? t('Paused: turn on “Run agents when mentioned” above.')
    : effective.ambient.length === 0
      ? t('Select at least one listener above to use this mode.')
      : warding ? t('Direct mentions still go to the named agent.') : null

  const row = (key: keyof Patch, label: string, control: React.ReactNode, hint: string) => (
    <div className={`engagement-row${key === 'ambient' ? ' engagement-row--agents' : ''}${inherits(key) ? ' engagement-row--inherited' : ''}`}>
      <div className="engagement-row__label">
        <span>{label}</span>
        {isCircle && (
          inherits(key)
            ? <span className="engagement-row__badge">{t('Using default')}</span>
            : <button
                type="button"
                className="engagement-row__reset"
                disabled={busy}
                onClick={() => onChange({ [key]: null } as Patch)}
                title={t('Remove this Circle override and use the default for all Circles')}
              >{t('Use default')}</button>
        )}
      </div>
      <div className="engagement-row__control">{control}</div>
      <div className="engagement-row__hint">{hint}</div>
    </div>
  )

  return (
    <div className="engagement-settings">
      <section className="settings-option-group">
      <h3 className="settings-group-title">{t('When agents respond')}</h3>
      {row('reaction', t('Run agents when mentioned'),
        <label className="engagement-toggle">
          <input
            type="checkbox"
            aria-label={t('Run agents when mentioned')}
            checked={effective.reaction === 'push'}
            disabled={busy}
            onChange={e => {
              if (e.target.checked) {
                setConfirmation({ title: t('Run agents when mentioned?'), detail: scope === 'global'
                  ? t('Members of Circles using this default can start your agents as processes on this machine by mentioning them.')
                  : t('Anyone in this Circle who mentions one of your agents can start it as a process on this machine.'), patch: { reaction: 'push' } })
                return
              }
              onChange({ reaction: e.target.checked ? 'push' : 'pull' })
            }}
          />
          <span>{effective.reaction === 'push' ? t('on') : t('off')}</span>
        </label>,
        effective.reaction === 'push'
          ? t('Mentioned agents and listeners can run here.')
          : t('Automatic replies are paused on this device.'))}

      </section>
      <section className="settings-option-group">
      <h3 className="settings-group-title">{t('Who responds to unaddressed messages')}</h3>
      {row('ambient', t('Listeners'),
        <div className="engagement-agents">
          {agentNames.length === 0 && <span className="engagement-row__hint">{t('No agents configured.')}</span>}
          {agentNames.map(name => {
            const on = effective.ambient.includes(name)
            return (
              <label key={name} className="engagement-toggle">
                <input
                  type="checkbox"
                  checked={on}
                  disabled={busy}
                  onChange={() => {
                    if (!on) {
                      setConfirmation({ title: t('Let @{agent} listen to the room?', { agent: name }),
                        detail: t('Unaddressed messages may be sent to this agent’s model provider, and it may reply. Everyone can see that it is listening.'),
                        patch: { ambient: [...effective.ambient, name] } })
                      return
                    }
                    onChange({
                      ambient: on
                        ? effective.ambient.filter(a => a !== name)
                        : [...effective.ambient, name],
                    })
                  }}
                />
                <span>@{name}</span>
              </label>
            )
          })}
        </div>,
        effective.ambient.length === 0
          ? t('Select local agents that may reply when someone posts without mentioning an agent.')
          : effective.reaction !== 'push'
            ? t('Paused: turn on “Run agents when mentioned” above.')
            : effective.warden_mode === 'act'
              ? t('The warden decides which messages these listeners get.')
              : t('Listeners take turns on unaddressed human messages.'))}
      <fieldset className="warden-mode" disabled={busy}>
        <legend><WardenIcon size={14} />{t('Warden')}</legend>
        <div className="warden-mode__scope">
          <span>{isCircle
            ? inherits('warden_mode')
              ? `${t('Using global setting')} · ${modeLabels[global.warden_mode ?? 'off']}`
              : t('Custom setting for this Circle')
            : t('Default for all Circles on this device')}</span>
          {isCircle && !inherits('warden_mode') && (
            <button type="button" disabled={busy} onClick={() => onChange({ warden_mode: null })}>
              {t('Use global setting')} ({modeLabels[global.warden_mode ?? 'off']})
            </button>
          )}
        </div>
        <div className="warden-mode__options">
          {([
            { value: 'off', title: t('Off'), caption: t('Rotation only') },
            { value: 'shadow', title: t('Shadow'), caption: t('Observe only') },
            { value: 'act', title: t('On'), caption: t('Let Warden decide') },
          ] as const)
            // Shadow is for studying the warden and is set from the CLI
            // (`enox warden mode shadow`); it shows here only while in force.
            .filter(mode => mode.value !== 'shadow' || effective.warden_mode === 'shadow')
            .map(mode => (
            <label key={mode.value} className={`warden-mode__card${(effective.warden_mode ?? 'off') === mode.value ? ' is-selected' : ''}`}>
              <span className="warden-mode__choice">
                <input type="radio" name={modeGroup} value={mode.value}
                  aria-label={mode.title} checked={(effective.warden_mode ?? 'off') === mode.value}
                  onChange={() => onChange({ warden_mode: mode.value })} />
                <strong>{mode.title}</strong>
              </span>
              <span className="warden-mode__caption">{mode.caption}</span>
            </label>
          ))}
        </div>
        {wardenFootnote && <p className="warden-mode__footnote">{wardenFootnote}</p>}
      </fieldset>
      {isCircle ? (
        <div className="warden-mode__shared">
          <p>{t('Model and policy are set globally.')}</p>
          {onConfigureGlobal && <button type="button" className="engagement-row__reset" disabled={busy} onClick={onConfigureGlobal}>{t('Edit global Behaviour settings')} →</button>}
        </div>
      ) : wardenSettings && (
        <details className="warden-mode__configuration" open={(effective.warden_mode ?? 'off') !== 'off'}>
          <summary>{t('How Warden decides')} <span>{t('Decision model, policy and a test message')}</span></summary>
          {wardenSettings}
        </details>
      )}
      <details className="settings-advanced">
      <summary>{t('Advanced')}</summary>
      {advanced}
      {row('engagement_window_secs', t('Unthreaded follow-ups'),
        <span className="engagement-number">
          <NumberField min={0} step={30}
            value={effective.engagement_window_secs}
            disabled={busy}
            onCommit={value => onChange({ engagement_window_secs: value })}
            aria-label={t('Follow-up window in seconds')}
          />
          <span>{t('sec')}</span>
        </span>,
        effective.engagement_window_secs > 0
          ? t('Unaddressed messages go to the last agent for {n}s.', { n: effective.engagement_window_secs })
          : t('Use Reply on an agent’s message or @mention it.'))}

      {row('max_relay_turns', t('Hand-off chain limit'),
        <span className="engagement-number">
          <NumberField min={1} max={50}
            value={effective.max_relay_turns}
            disabled={busy}
            onCommit={value => onChange({ max_relay_turns: value })}
            aria-label={t('Maximum agent turns in one chain')}
          />
          <span>{t('turns')}</span>
        </span>,
        t('Agents may hand work to each other; a chain stops after {n} turns.', { n: effective.max_relay_turns }))}

      {row('ambient_responders', warding ? t('Most listeners per message') : t('Listeners per message'),
        <span className="engagement-number">
          <NumberField min={1} max={32} aria-label={t('Listeners per message')}
            value={effective.ambient_responders ?? 1} disabled={busy}
            onCommit={value => onChange({ ambient_responders: value })} />
        </span>,
        warding
          ? t('The warden chooses 1 to {n} listeners per message. Set at least 2 to allow multiple agents to answer.', { n: effective.ambient_responders ?? 1 })
          : t('How many listeners consider each message.'))}
      {row('ambient_rotate_count', t('Vary the number of listeners'),
        <label className="engagement-toggle"><input type="checkbox" aria-label={t('Vary the number of listeners')}
          checked={effective.ambient_rotate_count ?? false} disabled={busy || warding}
          onChange={e => onChange({ ambient_rotate_count: e.target.checked })} /><span>{effective.ambient_rotate_count ? t('on') : t('off')}</span></label>,
        warding
          ? t('The warden decides how many listeners each message gets.')
          : effective.ambient_rotate_count
          ? t('Cycle between 1 and {n} listeners.', { n: effective.ambient_responders ?? 1 })
          : t('Always use the same number.'))}
      {row('ambient_backlog_tail', t('Messages read after a gap'),
        <span className="engagement-number">
          <NumberField min={1} max={16} aria-label={t('Messages read after a gap')}
            value={effective.ambient_backlog_tail ?? 1} disabled={busy}
            onCommit={value => onChange({ ambient_backlog_tail: value })} />
        </span>,
        t('After a restart or reconnect, only this many recent messages get a turn.'))}
      {row('ambient_max_attempts', t('Tries before giving up'),
        <span className="engagement-number">
          <NumberField min={1} max={8} aria-label={t('Tries before giving up')}
            value={effective.ambient_max_attempts ?? 2} disabled={busy}
            onCommit={value => onChange({ ambient_max_attempts: value })} />
        </span>,
        t('Listeners tried before the room is told nobody could answer.'))}
      </details>
      </section>
      {confirmation && <ConfirmDialog title={confirmation.title} confirmLabel={t('Enable')} onClose={() => setConfirmation(null)}
        onConfirm={() => { onChange(confirmation.patch); setConfirmation(null) }}>
        {confirmation.detail}
      </ConfirmDialog>}
    </div>
  )
}
