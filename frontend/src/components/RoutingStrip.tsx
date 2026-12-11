import { useState, type CSSProperties } from 'react'
import type { ChatMessage, ExecutionRun } from '../types'
import AgentIcon from './AgentIcon'
import UserSigil from './UserSigil'
import WardenIcon from './WardenIcon'
import FailureNote from './FailureNote'
import { resolveUserIdentity } from '../lib/userIdentity'
import AsciiReel, {
  ASCII_BRAILLE_SPINNER,
  ASCII_CARET_CLOSE,
  ASCII_CARET_OPEN,
  ASCII_STEP_DONE,
  ASCII_STEP_FAIL,
} from './AsciiReel'
import { useT, msg, t as translate } from '../i18n'

/**
 * Who a message was routed to, and what happened to it, under the message.
 *
 * Built from the synced execution receipts, so every device tells the same
 * story whichever device's warden or rotation picked the agent. Collapsed to
 * one line (the routing chip) while things are going to plan; opened into the
 * lifecycle strip when a turn failed or the message was handed on, which is
 * when someone wants to know why.
 */

/** Text of a daemon notice this strip replaces, for the message it replies to. */
export function isRoutingNotice(msg: ChatMessage): boolean {
  if (msg.agent_id !== 'system' || !msg.reply_to) return false
  return msg.text.startsWith('No agent could answer') || / could not answer\b/.test(msg.text)
}

export type RoutingState = 'working' | 'answered' | 'passed' | 'failed'

export interface RoutingStep {
  key: string
  tone: 'done' | 'active' | 'failed' | 'muted'
  text: string
  detail?: string
  /** The agent and device a failed turn was on, so its error can offer a fix
   *  where the fix is this device's. */
  agent?: string
  peerId?: string
  /** For a step about one agent's turn: who, and how it went, so the strip
   *  can set the name and the outcome apart instead of one run-on sentence. */
  who?: string
  status?: string
  handedOn?: boolean
}

/** Where one agent's turn on the message stands, by its latest run. */
export type AgentOutcome = 'queued' | 'working' | 'answered' | 'voted' | 'passed' | 'failed' | 'stopped'

export interface RoutedAgent {
  name: string
  outcome: AgentOutcome
}

export interface Routing {
  routedBy: 'warden' | 'rotation' | 'mention' | null
  /** The listeners first chosen, as the transcript names them. */
  chosen: string[]
  mode?: string
  confidence?: number
  state: RoutingState
  handedOn: boolean
  steps: RoutingStep[]
  /** Every agent that took a turn on the message, in the order they started. */
  agents: RoutedAgent[]
}

const STATUS_TEXT: Record<ExecutionRun['status'], string> = {
  pending: msg('queued'),
  running: msg('working'),
  completed: msg('finished'),
  failed: msg('could not answer'),
  interrupted: msg('stopped when its daemon restarted'),
  expired: msg('not run in time'),
  cancelled: msg('stopped'),
  legacy_suppressed: msg('outcome unavailable'),
}

const TERMINAL_FAILURE = new Set<ExecutionRun['status']>(['failed', 'interrupted', 'expired'])

function pct(p: number) {
  return `${Math.round(Math.max(0, Math.min(1, p)) * 100)}%`
}

/**
 * Fold what the room knows about one message into a routing account.
 *
 * `runs` are every device's receipts for it; `answeredBy` names the agents
 * whose replies to it are in the transcript; `notices` are the daemon's
 * "could not answer" posts for it. Returns `null` when there is nothing worth
 * showing: an addressed turn that went fine needs no explanation.
 */
export function deriveRouting(
  runs: ExecutionRun[],
  answeredBy: string[],
  notices: ChatMessage[],
  nameOf: (agent: string, peer?: string) => string,
): Routing | null {
  const visible = runs.filter(r => r.status !== 'legacy_suppressed')
  if (visible.length === 0 && notices.length === 0) return null
  const ordered = [...visible].sort((a, b) =>
    (a.admitted_at ?? 0) - (b.admitted_at ?? 0) || a.run_id.localeCompare(b.run_id))

  // A run admitted after an earlier one for this message had already failed
  // is the message being handed on: a retry, an untried listener, a voter.
  // Receipts are stamped to the second, so a run admitted in the second the
  // failure landed counts only if it was admitted after the failed run was.
  const failedAt = (r: ExecutionRun) => r.updated_at ?? r.admitted_at ?? 0
  const failing = ordered
    .filter(r => TERMINAL_FAILURE.has(r.status))
    .sort((a, b) => failedAt(a) - failedAt(b))[0]
  const isHandOff = (r: ExecutionRun) => {
    if (!failing || r === failing) return false
    const admitted = r.admitted_at ?? 0
    return admitted > failedAt(failing)
      || (admitted === failedAt(failing) && admitted > (failing.admitted_at ?? 0))
  }
  const first = ordered.filter(r => !isHandOff(r))
  const handedOn = ordered.some(isHandOff)

  const lead = first.find(r => r.routed_by === 'warden') ?? first[0]
  const routedBy = lead?.routed_by ?? (lead ? (lead.ambient ? 'rotation' : 'mention') : null)
  const chosen = [...new Set(first.map(r => nameOf(r.agent_id, r.peer_id)))]

  const answered = answeredBy.length > 0
  const working = visible.some(r => r.status === 'pending' || r.status === 'running')
  const state: RoutingState = answered ? 'answered'
    : working ? 'working'
    : visible.some(r => r.status === 'completed') ? 'passed'
    : 'failed'

  // Nothing to explain: someone named the agent and it answered, or is on it.
  if (routedBy === 'mention' && !handedOn && state !== 'failed' && notices.length === 0) return null
  if (visible.length === 0 && answered) return null

  const steps: RoutingStep[] = []
  const outcomes = new Map<string, AgentOutcome>()
  const repliedInRuns = new Set<string>()
  const note = lead?.warden
  if (routedBy === 'warden' && note) {
    const deciderPart = note.decider
      ? `${note.decider}${note.fallback ? ` (${translate('fell back to rules')})` : ''}`
      : note.fallback ? translate('fell back to rules') : null
    const tookPart = note.latency_ms != null ? `${(note.latency_ms / 1000).toFixed(1)}s` : null
    const summary = [deciderPart, note.mode, tookPart].filter(Boolean).join(' · ')
    const text = note.reason
      ? (summary ? `${summary} — ${note.reason}` : note.reason)
      : summary
    if (text) {
      steps.push({ key: 'decided', tone: 'muted', text })
    }
  } else if (routedBy === 'rotation' && ordered.length === 0 && chosen.length > 0) {
    steps.push({ key: 'decided', tone: 'muted', text: `${translate('round-robin')} → ${chosen.join(', ')}` })
  } else if (routedBy === 'mention' && ordered.length === 0 && chosen.length > 0) {
    steps.push({ key: 'decided', tone: 'muted', text: `${translate('direct mention')} → ${chosen.join(', ')}` })
  }
  for (const r of ordered) {
    const who = nameOf(r.agent_id, r.peer_id)
    const replied = answeredBy.includes(who) || answeredBy.includes(r.agent_id)
    if (replied && r.status === 'completed') {
      repliedInRuns.add(who)
      repliedInRuns.add(r.agent_id)
    }
    // In a vote every listener finishes, and only the chosen answer is posted:
    // the others voted rather than passed.
    const voted = (r.warden?.mode ?? note?.mode) === 'vote'
    const status = translate(r.status === 'completed' ? (replied ? 'answered' : voted ? 'voted' : 'passed') : STATUS_TEXT[r.status])
    // Later runs for the same agent overwrite earlier ones: a retry that
    // answered means the agent answered.
    outcomes.set(who, replied && r.status === 'completed' ? 'answered'
      : r.status === 'completed' ? (voted ? 'voted' : 'passed')
      : r.status === 'running' ? 'working'
      : r.status === 'pending' ? 'queued'
      : TERMINAL_FAILURE.has(r.status) ? 'failed'
      : 'stopped')
    steps.push({
      who, status, handedOn: isHandOff(r),
      key: r.run_id,
      tone: r.status === 'pending' || r.status === 'running' ? 'active'
        : TERMINAL_FAILURE.has(r.status) ? 'failed'
        : r.status === 'completed' ? 'done' : 'muted',
      text: `${isHandOff(r) ? `${translate('Handed on to')} ` : ''}${who}: ${status}`,
      // A stopped run says why, too: "stopped" alone reads as a dead end.
      detail: (TERMINAL_FAILURE.has(r.status) || r.status === 'cancelled') && r.detail ? r.detail : undefined,
      agent: r.agent_id.replace(/^~ambient:/, ''),
      peerId: r.peer_id ?? undefined,
    })
  }
  if (answered) {
    const unlistedAnswerers = answeredBy.filter(a => !repliedInRuns.has(a))
    if (unlistedAnswerers.length > 0) {
      steps.push({ key: 'answered', tone: 'done', text: translate('Answered by {names}', { names: unlistedAnswerers.join(', ') }) })
    }
  } else if (!working) {
    // The daemon's own verdict, from whichever devices posted one. Shown here
    // rather than as a separate notice, and dropped once anyone answers.
    for (const n of notices) steps.push({ key: n.id, tone: 'failed', text: n.text })
    if (notices.length === 0 && ordered.length === 0 && state === 'failed') {
      steps.push({ key: 'unanswered', tone: 'failed', text: translate('No answer yet') })
    }
  }

  return {
    routedBy,
    chosen,
    mode: note?.mode,
    confidence: chosen.length === 1 ? note?.confidence : undefined,
    state,
    handedOn,
    steps,
    agents: [...outcomes].map(([name, outcome]) => ({ name, outcome })),
  }
}

const STATE_TEXT: Record<RoutingState, string> = {
  working: msg('working'),
  answered: msg('answered'),
  passed: msg('no reply'),
  failed: msg('no answer'),
}

const OUTCOME_TEXT: Record<AgentOutcome, string> = {
  queued: msg('queued'),
  working: msg('working'),
  answered: msg('answered'),
  voted: msg('voted'),
  passed: msg('passed'),
  failed: msg('failed'),
  stopped: msg('stopped'),
}

const MODE_TEXT: Record<string, string> = {
  vote: msg('vote'),
  together: msg('together'),
}

const OUTCOME_GLYPH: Record<AgentOutcome, string> = {
  queued: '·',
  working: '⠋',
  answered: '•',
  voted: '•',
  passed: '·',
  failed: '×',
  stopped: '·',
}

const STEP_GLYPH: Record<RoutingStep['tone'], string> = {
  active: '⠋',
  done: '•',
  failed: '×',
  muted: '·',
}

function RoutedAgentLabel({ name, sortedOwners }: { name: string; sortedOwners?: readonly string[] }) {
  const sepIdx = name.indexOf(' › ')
  if (sepIdx > 0) {
    const addr = name.slice(0, sepIdx).trim()
    const agentName = name.slice(sepIdx + 3).trim()
    const atIdx = addr.indexOf('@')
    const owner = atIdx >= 0 ? addr.slice(0, atIdx) : addr
    const device = atIdx >= 0 ? addr.slice(atIdx + 1) : null
    const id = resolveUserIdentity(owner, sortedOwners)
    return (
      <span
        className="chat-routing__identity"
        style={{ '--user-ink': id.inkLight, '--user-ink-dark': id.inkDark } as CSSProperties}
      >
        <UserSigil shape={id.shape} size={8.5} className="chat-routing__user-sigil" />
        <span className="chat-routing__user">{owner}</span>
        {device && (
          <>
            <span className="chat-routing__at">@</span>
            <span className="chat-routing__device">{device}</span>
          </>
        )}
        <span className="chat-routing__sep">{' › '}</span>
        <AgentIcon name={agentName} size={11} className="chat-routing__agent-icon" />
        <span className="chat-routing__name">{agentName}</span>
      </span>
    )
  }
  return (
    <>
      <AgentIcon name={name} size={11} className="chat-routing__agent-icon" />
      <span className="chat-routing__name">{name}</span>
    </>
  )
}

function shortAgentHandle(name: string): string {
  const sepIdx = name.indexOf(' › ')
  return sepIdx > 0 ? name.slice(sepIdx + 3).trim() : name
}

export default function RoutingStrip({ routing, sortedOwners, selfPeer }: { routing: Routing; sortedOwners?: readonly string[]; selfPeer?: string }) {
  const t = useT()
  const [open, setOpen] = useState<boolean | null>(null)
  const expanded = open ?? false
  const who = routing.routedBy === 'warden' ? t('warden')
    : routing.routedBy === 'rotation' ? t('rotation')
    : routing.routedBy === 'mention' ? t('asked')
    : null
  // Agents that only joined after a failure are named in the steps, not here:
  // the thread says who was chosen, and expands into the full lifecycle.
  const outcomeOf = new Map(routing.agents.map(a => [a.name, a.outcome]))
  const handleCounts = new Map<string, number>()
  for (const name of routing.chosen) {
    const h = shortAgentHandle(name).toLowerCase()
    handleCounts.set(h, (handleCounts.get(h) ?? 0) + 1)
  }
  const meta = [
    routing.mode && routing.mode !== 'single' ? (MODE_TEXT[routing.mode] ? t(MODE_TEXT[routing.mode]) : routing.mode) : null,
    routing.confidence != null ? pct(routing.confidence) : null,
    routing.handedOn ? t('handed on') : null,
  ].filter(Boolean)
  // No agent took the message at all: say so in one phrase rather than
  // "agents · no answer", which reads as a count with the number missing.
  const nobody = who === null
  const showStateText = routing.state !== 'answered' && !nobody

  return (
    <div className={`chat-routing chat-routing--${routing.state}`} role="group" aria-label={t('How this message was routed')}>
      <span className="chat-routing__elbow" aria-hidden="true" />
      <div className="chat-routing__body">
        <button
          type="button"
          className="chat-routing__chip"
          aria-expanded={expanded}
          onClick={() => setOpen(!expanded)}
          title={expanded ? t('Hide how this message was routed') : t('Show how this message was routed')}
        >
          {routing.routedBy === 'warden' && <WardenIcon size={10} className="chat-routing__warden-icon" />}
          {nobody ? (
            <span className={`chat-routing__state chat-routing__state--${routing.state}`}>
              {t('No agent answered')}
            </span>
          ) : (
            <span className="chat-routing__who">{who}</span>
          )}
          {routing.chosen.length > 0 && <span className="chat-routing__arrow" aria-hidden="true">→</span>}
          {routing.chosen.map((name, idx) => {
            const outcome = outcomeOf.get(name)
            const short = shortAgentHandle(name)
            const compactLabel = (handleCounts.get(short.toLowerCase()) ?? 0) > 1 ? name : short
            const showGlyph = outcome === 'working' || outcome === 'failed' || routing.chosen.length > 1
            return (
              <span key={name} className={`chat-routing__agent chat-routing__agent--${outcome ?? 'queued'}`} title={outcome ? `${name}: ${t(OUTCOME_TEXT[outcome])}` : name}>
                {idx > 0 && <span className="chat-routing__comma" aria-hidden="true">, </span>}
                {showGlyph && (
                  <span className="chat-routing__dot-inline" aria-hidden="true">
                    {outcome === 'working' ? (
                      <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
                    ) : (
                      OUTCOME_GLYPH[outcome ?? 'queued']
                    )}
                  </span>
                )}
                <span className="chat-routing__compact-name">{compactLabel}</span>
              </span>
            )
          })}
          {meta.map(m => <span key={m} className="chat-routing__meta">· {m}</span>)}
          {showStateText && (
            <span className={`chat-routing__state chat-routing__state--${routing.state}`}>
              · {t(STATE_TEXT[routing.state])}
            </span>
          )}
          <span className="chat-routing__caret" aria-hidden="true">
            {open !== null ? (
              <AsciiReel
                key={expanded ? 'open' : 'closed'}
                frames={expanded ? ASCII_CARET_OPEN : ASCII_CARET_CLOSE}
                mode="once"
                durationMs={150}
              />
            ) : (
              expanded ? '▾' : '▸'
            )}
          </span>
        </button>
        {expanded && (
          <ol className="chat-routing__steps">
            {routing.steps.map(step => (
              <li key={step.key} className={`chat-routing__step chat-routing__step--${step.tone}`}>
                <span className="chat-routing__dot" aria-hidden="true">
                  {step.tone === 'active' ? (
                    <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
                  ) : open === true && step.tone === 'done' ? (
                    <AsciiReel frames={ASCII_STEP_DONE} mode="once" durationMs={160} />
                  ) : open === true && step.tone === 'failed' ? (
                    <AsciiReel frames={ASCII_STEP_FAIL} mode="once" durationMs={160} />
                  ) : (
                    STEP_GLYPH[step.tone]
                  )}
                </span>
                {step.who ? (
                  <span className="chat-routing__text chat-routing__text--agent">
                    {step.handedOn && <span className="chat-routing__handoff">{t('handed on to')}</span>}
                    <RoutedAgentLabel name={step.who} sortedOwners={sortedOwners} />
                    <span className={`chat-routing__outcome chat-routing__outcome--${step.tone}`}>· {step.status}</span>
                  </span>
                ) : (
                  <span className="chat-routing__text">{step.text}</span>
                )}
                {step.detail && (step.tone === 'failed' && step.agent
                  ? <FailureNote className="chat-routing__detail" detail={step.detail} agent={step.agent} local={!!selfPeer && step.peerId === selfPeer} />
                  : <span className="chat-routing__detail">{step.detail}</span>)}
              </li>
            ))}
          </ol>
        )}
      </div>
    </div>
  )
}
