import Select from './ui/Select'
import { useCallback, useEffect, useRef, useState } from 'react'
import { cancelAgentAuth, getAgentAuth, startAgentAuth, type AgentAuthState } from '../api'
import { useT, tx, msg, t as translate } from '../i18n'

export function authActive(state?: AgentAuthState): boolean {
  return !!state && ['checking', 'authenticating', 'terminal', 'verifying'].includes(state.status)
}

/** Statuses worth checking again when the operator comes back: they may have signed in elsewhere. */
const RECHECK_ON_RETURN: AgentAuthState['status'][] = ['auth_required', 'failed', 'cancelled']
/** A signed-in agent is checked again on return only after this long, since a check starts the agent. */
const READY_RECHECK_MS = 5 * 60_000
/** How soon a first check that could not start is tried again. */
const AUTO_RETRY_MS = 3_000

export function useAgentAuthentication(enabled: boolean, circleId?: string | null) {
  const [states, setStates] = useState<Record<string, AgentAuthState>>({})
  const [loaded, setLoaded] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [pending, setPending] = useState<Record<string, boolean>>({})
  const statesRef = useRef(states)
  statesRef.current = states
  const autoChecked = useRef(new Set<string>())
  /** When each agent was last checked, or first seen if this page did not check it. */
  const probedAt = useRef(new Map<string, number>())
  useEffect(() => {
    if (!enabled) return
    let cancelled = false
    let timer: ReturnType<typeof setTimeout>
    const poll = async () => {
      try {
        const next = await getAgentAuth()
        if (cancelled) return
        // A result this page did not ask for counts as fresh from first sight,
        // so the clock runs from then rather than from the next return.
        for (const id of Object.keys(next)) if (!probedAt.current.has(id)) probedAt.current.set(id, Date.now())
        setStates(next); setLoaded(true); setError(null)
      } catch {
        if (!cancelled) setError(translate('Could not read sign-in status. Check the local daemon connection.'))
      } finally { if (!cancelled) timer = setTimeout(() => void poll(), 1000) }
    }
    void poll()
    return () => { cancelled = true; clearTimeout(timer) }
  }, [enabled])
  const act = useCallback(async (id: string, action: 'probe' | 'login' | 'cancel', method?: string) => {
    setPending(previous => ({ ...previous, [id]: true }))
    try {
      if (action === 'cancel') await cancelAgentAuth(id)
      else {
        const state = await startAgentAuth(id, action, method, circleId)
        setStates(previous => ({ ...previous, [id]: state }))
      }
      setError(null)
    } catch {
      setError(translate('Could not start or cancel sign-in. Check the agent configuration and retry.'))
    } finally { setPending(previous => ({ ...previous, [id]: false })) }
  }, [circleId])
  // A check the operator did not ask for stays quiet when it cannot start
  // (the daemon limits concurrent checks); the caller decides whether to retry.
  const probeQuietly = useCallback(async (id: string): Promise<boolean> => {
    probedAt.current.set(id, Date.now())
    try {
      const state = await startAgentAuth(id, 'probe', undefined, circleId)
      if (state) setStates(previous => ({ ...previous, [id]: state }))
      return true
    } catch { return false }
  }, [circleId])
  // A first check that could not start (too many at once, or a failed
  // request) is tried again shortly, since nothing else would start it.
  const retries = useRef(new Set<ReturnType<typeof setTimeout>>())
  useEffect(() => () => { retries.current.forEach(clearTimeout); retries.current.clear() }, [])
  const autoCheckRef = useRef<(id: string) => void>(() => {})
  /** Checks an agent once, as soon as the daemon has said it has no result for it yet. */
  const autoCheck = useCallback((id: string) => {
    if (!enabled || !loaded || autoChecked.current.has(id)) return
    const status = statesRef.current[id]?.status ?? 'unknown'
    if (status !== 'unknown') return
    autoChecked.current.add(id)
    void probeQuietly(id).then(started => {
      if (started) return
      autoChecked.current.delete(id)
      const timer = setTimeout(() => { retries.current.delete(timer); autoCheckRef.current(id) }, AUTO_RETRY_MS)
      retries.current.add(timer)
    })
  }, [enabled, loaded, probeQuietly])
  autoCheckRef.current = autoCheck
  useEffect(() => {
    if (!enabled) return
    const recheck = () => {
      if (document.visibilityState !== 'visible') return
      for (const [id, state] of Object.entries(statesRef.current)) {
        const stale = Date.now() - (probedAt.current.get(id) ?? 0) > READY_RECHECK_MS
        if (RECHECK_ON_RETURN.includes(state.status) || (state.status === 'ready' && stale)) void probeQuietly(id)
      }
    }
    window.addEventListener('focus', recheck)
    document.addEventListener('visibilitychange', recheck)
    return () => { window.removeEventListener('focus', recheck); document.removeEventListener('visibilitychange', recheck) }
  }, [enabled, probeQuietly])
  return { states, error, pending, act, autoCheck }
}

// Short enough for one line beside the controls; the in-progress ones say
// where to finish, since nothing else on the row does.
const LABELS: Record<AgentAuthState['status'], string> = {
  unknown: msg('Not checked'), checking: msg('Checking…'), auth_required: msg('Not signed in'),
  authenticating: msg('Finish in the browser…'), terminal: msg('Finish in the terminal…'),
  verifying: msg('Verifying…'), ready: msg('Signed in'), failed: msg('Check failed'), cancelled: msg('Sign-in cancelled'),
}
const PRIMARY_LABELS = [msg('SIGN IN'), msg('SIGN IN AGAIN'), msg('CANCEL')]

/** The agent's sign-in link, only when it is a web address. */
export function signInLink(link?: string | null): string | undefined {
  if (!link) return undefined
  try {
    const url = new URL(link)
    return url.protocol === 'http:' || url.protocol === 'https:' ? url.href : undefined
  } catch { return undefined }
}

interface Props {
  agent: string
  state?: AgentAuthState
  pending?: boolean
  onAction: (agent: string, action: 'probe' | 'login' | 'cancel', method?: string) => Promise<void>
  /** Called while no check has run for this agent; the hook decides whether one starts. */
  onAutoCheck?: (agent: string) => void
}
export default function AgentAuthentication({ agent, state, pending, onAction, onAutoCheck }: Props) {
  const t = useT()
  const [method, setMethod] = useState('')
  const status = state?.status ?? 'unknown'
  const active = authActive(state)
  // While a check or sign-in runs, keep showing the controls of the state it
  // started from, so pressing a button never adds or removes one.
  const idleSignedIn = useRef(false)
  if (!active) idleSignedIn.current = status === 'ready'
  const signedIn = idleSignedIn.current
  // A new check starts with no methods until the agent reports them again;
  // keep the last list so the method picker does not vanish mid-check.
  const lastMethods = useRef<AgentAuthState['methods']>([])
  if (state?.methods.length) lastMethods.current = state.methods
  const methods = lastMethods.current.filter(item => item.available)
  useEffect(() => {
    if (status === 'unknown') onAutoCheck?.(agent)
  }, [agent, status, onAutoCheck])
  // One button slot: SIGN IN / SIGN IN AGAIN while idle, CANCEL while a
  // check or sign-in runs; every label sits in the same cell, so the button
  // is always as wide as the longest.
  // Signing in again is rare once signed in, so it is a quiet text button.
  const primary = active ? 'CANCEL' : signedIn ? 'SIGN IN AGAIN' : 'SIGN IN'
  const onPrimary = () => active
    ? void onAction(agent, 'cancel')
    : void onAction(agent, 'login', methods.some(item => item.id === method) ? method : undefined)
  const tone = status === 'ready' ? 'is-ready' : active ? 'is-busy' : 'is-idle'
  return (
    // Status, controls and error are siblings so a host layout (the agent
    // card in settings) can place them into its own grid.
    <div className="agent-auth">
      <span className={`agent-auth__status ${tone}`} role="status" title={state?.error ?? t(LABELS[status])}>
        <i aria-hidden="true" />{t(LABELS[status])}
      </span>
      <div className="agent-auth__controls">
        {!signedIn && methods.length > 1 && <Select aria-label={t('@{agent} sign-in method', { agent })} value={method} disabled={active || !!pending}
          onChange={setMethod} options={[{ value: '', label: t('Automatic') }, ...methods.map(item => ({ value: item.id, label: item.name }))]} />}
        <button type="button" className={`agent-btn agent-auth__primary${primary === 'SIGN IN AGAIN' ? ' agent-btn--quiet' : ''}`} aria-label={t(primary)} disabled={!!pending}
          onClick={onPrimary}>
          {PRIMARY_LABELS.map(label => (
            <span key={label} aria-hidden="true" className={label === primary ? '' : 'invisible'}>{t(label)}</span>
          ))}
        </button>
      </div>
      {status === 'authenticating' && signInLink(state?.link) && (
        <p className="agent-auth__note">
          {tx('Browser did not open? {link}', { link: <a href={signInLink(state?.link)} target="_blank" rel="noreferrer">{t('Open the sign-in page')} ↗</a> })}
        </p>
      )}
      {state?.error && <p role="alert" className="agent-auth__error">{state.error}</p>}
    </div>
  )
}
