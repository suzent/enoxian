import type { AdmissionSkip, ChatMessage, ExecutionRun, Member, RunActivity, RunSource } from '../types'
import type { WardenRecord } from '../api'
import AgentIcon from './AgentIcon'
import WardenIcon from './WardenIcon'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import { modeLabel } from '../lib/wardenModes'
import { useT, intlLocale, msg } from '../i18n'
import { describeActivity } from './ExecutionStatus'
import { Ledger, Lanes, Quiet, Tree, Axis } from './ActivityTimelineVariants'

/** Every run that answered one message, with how it got to them. */
interface Event {
  messageId: string
  at: number
  runs: ExecutionRun[]
  decided?: WardenRecord
  vote?: WardenRecord
  passed: AdmissionSkip[]
}

/** Short words for the warden's modes, to fit one line of a narrow panel. */
const SHORT_MODE: Record<string, string> = { single: msg('solo'), room: msg('discussion'), vote: msg('vote') }

const agentName = (run: ExecutionRun) => run.agent_id.replace(/^~ambient:/, '')
const isFailed = (r: ExecutionRun) => r.status === 'failed' || r.status === 'interrupted' || r.status === 'expired'
const isLive = (r: ExecutionRun) => r.status === 'running' || r.status === 'pending'

function clock(secs: number) {
  return new Date(secs * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit', hour12: false })
}

function span(secs: number) {
  const s = Math.max(0, Math.round(secs))
  if (s < 60) return `${s}s`
  if (s < 3600) return `${Math.floor(s / 60)}m${s % 60 ? String(s % 60).padStart(2, '0') : ''}`
  return `${Math.floor(s / 3600)}h${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}`
}

export type TimelineFilter = 'all' | 'now' | 'failed'

/**
 * The Circle's agent work as one line in time: each message a mark on the
 * channel's rail, the way it was routed (an @mention, or the warden and the
 * agents it weighed), and a branch for every agent that took it, drawn to
 * the same clock so parallel answers line up.
 */
export default function ActivityTimeline({
  runs, activity, warden, skips, messages, sources, members, selfPeer, busy, filter, onAct, onNavigate,
}: {
  runs: ExecutionRun[]
  activity: Record<string, RunActivity>
  warden: { decided: Record<string, WardenRecord>; votes: Record<string, WardenRecord> }
  skips: AdmissionSkip[]
  messages: ChatMessage[]
  sources?: Record<string, RunSource>
  members: Member[]
  selfPeer?: string
  busy: string | null
  filter: TimelineFilter
  onAct: (run: ExecutionRun, action: 'retry' | 'cancel') => void
  onNavigate?: () => void
}) {
  const t = useT()
  const now = Date.now() / 1000
  const byMessage = new Map<string, Event>()
  for (const run of runs) {
    const at = run.admitted_at ?? run.updated_at ?? now
    const event = byMessage.get(run.message_id) ?? {
      messageId: run.message_id, at, runs: [],
      decided: warden.decided[run.message_id], vote: warden.votes[run.message_id],
      passed: skips.filter(s => s.message_id === run.message_id && s.agent),
    }
    event.at = Math.min(event.at, at)
    event.runs.push(run)
    byMessage.set(run.message_id, event)
  }
  let events = [...byMessage.values()].sort((a, b) => a.at - b.at)
  if (filter === 'now') events = events.filter(e => e.runs.some(isLive))
  if (filter === 'failed') events = events.filter(e => e.runs.some(isFailed))
  events = events.slice(-40)

  if (events.length === 0) return <p className="agent-activity__empty">{filter === 'all' ? t('Nothing yet') : t('Nothing here')}</p>

  const text = (messageId: string) => messages.find(m => m.id === messageId)?.text ?? sources?.[messageId]?.text
  const device = (run: ExecutionRun) => {
    const host = members.find(m => m.peer_id === run.peer_id)
    return host?.device_label || (run.peer_id && run.peer_id === selfPeer ? t('this device') : run.peer_id ? run.peer_id.slice(-6) : '')
  }

  // Prototype: compare layouts of the same events.
  const variant = localStorage.getItem('enoxian.tlVariant')
  const ctx = { events, activity, text, device, now }
  if (variant === 'ledger') return <Ledger {...ctx} />
  if (variant === 'lanes') return <Lanes {...ctx} />
  if (variant === 'quiet') return <Quiet {...ctx} />
  if (variant === 'tree') return <Tree {...ctx} />
  if (variant === 'axis') return <Axis {...ctx} />

  return <ol className="activity-tl" aria-label={t('Agent timeline')}>
    {events.map(event => {
      const body = text(event.messageId)
      const ambient = event.runs.some(r => r.ambient || r.agent_id.startsWith('~ambient:'))
      const decision = event.decided?.decision
      const shadow = event.decided?.phase === 'shadow'
      const chosen = new Set(decision?.choice.agents ?? [])
      const weighed = decision?.p_agent
        ? Object.entries(decision.p_agent).sort((a, b) => b[1] - a[1]).slice(0, 4)
        : []
      const start = event.at
      const end = Math.max(...event.runs.map(r => isLive(r) ? now : (r.updated_at ?? now)), start + 1)
      const scale = (v: number) => `${Math.max(0, Math.min(100, ((v - start) / (end - start)) * 100))}%`
      const live = event.runs.some(isLive)
      const failed = event.runs.some(isFailed) && !event.runs.some(r => r.status === 'completed' || isLive(r))
      const vote = event.vote?.vote
      // Several agents on one message share a clock, so their bars compare.
      const parallel = event.runs.length > 1
      const answered = event.runs.some(r => r.status === 'completed')
      return <li key={event.messageId} className={`activity-tl__event${live ? ' is-live' : ''}${failed ? ' is-failed' : ''}`}>
        <time className="activity-tl__time" dateTime={new Date(start * 1000).toISOString()}>{clock(start)}</time>
        <span className="activity-tl__node" aria-hidden="true" />
        <div className="activity-tl__head">
          {body
            ? <a className="activity-tl__text" href={`#chat-message-${event.messageId}`} onClick={onNavigate} title={body}>{body}</a>
            : <span className="agent-activity__unavailable">{t('Message unavailable')}</span>}
        </div>

        {/* How the message reached its agents. */}
        {ambient && decision ? (
          <div className={`activity-tl__route activity-tl__route--warden${shadow ? ' is-shadow' : ''}`} title={decision.reason}>
            <div className="activity-tl__route-line">
              <WardenIcon size={11} />
              <strong>{t('Warden')}</strong>
              {decision.choice.mode && <span className="activity-tl__mode" title={modeLabel(decision.choice.mode)}>{t(SHORT_MODE[decision.choice.mode] ?? decision.choice.mode)}</span>}
              {shadow && <span className="activity-tl__tag">{t('shadow')}</span>}
              {decision.latency_ms != null && <span className="activity-tl__muted">{span(decision.latency_ms / 1000)}</span>}
            </div>
            {weighed.length > 0 && <ul className="activity-tl__weighed" aria-label={t('Agents the warden weighed')}>
              {weighed.map(([agent, p]) => <li key={agent} className={chosen.has(agent) ? 'is-chosen' : ''}>
                <span className="activity-tl__pick" aria-hidden="true">{chosen.has(agent) ? '→' : ''}</span>
                <span className="activity-tl__agent">{agent}</span>
                <span className="activity-tl__meter"><span style={{ width: `${Math.round(p * 100)}%` }} /></span>
                <span className="activity-tl__p">{p.toFixed(2)}</span>
              </li>)}
            </ul>}
            {shadow && chosen.size > 0 && <p className="activity-tl__muted">{t('Shadow only: would have chosen {agents}; {ran} ran by rotation.', { agents: [...chosen].map(a => `@${a}`).join(', '), ran: event.runs.map(r => `@${agentName(r)}`).join(', ') })}</p>}
          </div>
        ) : (
          <div className="activity-tl__route">
            <div className="activity-tl__route-line">
              <span aria-hidden="true">{ambient ? '↻' : '@'}</span>
              <strong>{ambient ? t('From the room') : t('Mentioned')}</strong>
            </div>
          </div>
        )}

        {/* One branch per agent that took it, on the event's own clock. */}
        <ul className="activity-tl__branches">
          {event.runs.map(run => {
            const a = activity[run.run_id]
            const from = run.admitted_at ?? start
            const to = isLive(run) ? now : (run.updated_at ?? now)
            const liveLine = run.status === 'running' && a ? describeActivity(a, now) : undefined
            const local = !!selfPeer && run.peer_id === selfPeer
            const done = a?.plan?.filter(s => s.status === 'completed').length ?? 0
            return <li key={run.run_id} className={`activity-tl__branch activity-tl__branch--${run.status}`}>
              <div className="activity-tl__branch-head">
                <AgentIcon name={agentName(run)} size={12} className="agent-activity__bot" />
                <strong className="agent-activity__name">@{agentName(run)}</strong>
                {run.status === 'running' && <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />}
                <span className={`agent-activity__status agent-activity__status--${run.status}`}>
                  {run.status === 'running' ? t('Working') : run.status === 'pending' ? t('Queued') : run.status === 'completed' ? t('Answered') : run.status === 'cancelled' ? t('Cancelled') : t('Failed')}
                </span>
              </div>
              {/* The run on the event's clock: where it started and stopped,
                  and a tick per tool call it reported. */}
              {(parallel || isLive(run)) && <div className="activity-tl__track" aria-hidden="true">
                <span className="activity-tl__bar" style={{ left: scale(from), width: `calc(${scale(to)} - ${scale(from)})` }}>
                  {a?.recent_tools?.map((tool, i) => <i key={i} className={tool.status === 'completed' ? '' : 'is-failed'} style={{ left: `${Math.max(0, Math.min(100, ((tool.finished_at - from) / Math.max(1, to - from)) * 100))}%` }} />)}
                </span>
                <span className="activity-tl__end" style={{ left: scale(to) }}>{run.status === 'completed' ? '■' : isFailed(run) ? '×' : run.status === 'pending' ? '' : '▸'}</span>
              </div>}
              <div className="activity-tl__branch-meta">
                <span>{[device(run), run.status === 'pending' ? '' : span(to - from), a?.plan?.length ? t('step {n} of {total}', { n: Math.min(done + 1, a.plan.length), total: a.plan.length }) : ''].filter(Boolean).join(' · ')}</span>
                {run.detail && run.detail !== 'No reply needed' && <span className="activity-tl__detail">{run.detail}</span>}
              </div>
              {liveLine && <p className={`agent-activity__live${liveLine.quiet ? ' agent-activity__live--quiet' : ''}`}>{liveLine.text}</p>}
              <div className="agent-activity__actions">
                {local && run.status === 'running' && <button type="button" disabled={busy !== null} onClick={() => onAct(run, 'cancel')}>{t('Stop')}</button>}
                {local && isFailed(run) && !answered && <button type="button" disabled={busy !== null} onClick={() => onAct(run, 'retry')}>{t('Try again')}</button>}
              </div>
            </li>
          })}
          {event.passed.map(skip => <li key={`skip:${skip.agent}`} className="activity-tl__branch activity-tl__branch--passed" title={skip.reason}>
            <div className="activity-tl__branch-head">
              <span className="agent-activity__name">@{skip.agent}</span>
              <span className="activity-tl__muted">{t('passed')} · {skip.reason}</span>
            </div>
          </li>)}
        </ul>

        {vote && <div className="activity-tl__verdict">
          <WardenIcon size={11} />
          <span>
            {t('{n} of {total} answered', { n: vote.ballots.filter(b => b.result === 'answered').length, total: vote.ballots.length })}
            {' · '}{vote.groups.length === 1 ? t('all agree') : t('{n} different answers', { n: vote.groups.length })}
            {vote.posted_by ? ` · ${t('posted @{agent}', { agent: vote.posted_by })}` : ''}
          </span>
        </div>}
      </li>
    })}
  </ol>
}
