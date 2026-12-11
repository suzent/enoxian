import { explainFailure } from '../lib/failureText'
import { Fragment } from 'react'
import type { AdmissionSkip, ChatMessage, ExecutionRun, Member, RunActivity, RunSource } from '../types'
import type { WardenRecord } from '../api'
import { PROBLEM_LONG, type BrokenAgent } from '../lib/agentHealth'
import WardenIcon from './WardenIcon'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import { modeLabel } from '../lib/wardenModes'
import { useT, intlLocale, msg, t } from '../i18n'

/** Every run that answered one message, with how it got to them. */
export interface TimelineEvent {
  messageId: string
  /** When the first of its runs was admitted, seconds. */
  at: number
  runs: ExecutionRun[]
  decided?: WardenRecord
  vote?: WardenRecord
  /** Agents that saw the message and let it pass, with why. */
  passed: AdmissionSkip[]
}

export type TimelineFilter = 'all' | 'now' | 'failed'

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
  if (s < 3600) return `${Math.floor(s / 60)}m`
  return `${Math.floor(s / 3600)}h${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}`
}

/** The calendar day a time falls on, as a heading: Today, Yesterday, or the
 *  date, with the year only when it is not this one. */
export function dayLabel(secs: number, now: number, t: (key: string) => string): string {
  const day = new Date(secs * 1000); day.setHours(0, 0, 0, 0)
  const today = new Date(now * 1000); today.setHours(0, 0, 0, 0)
  const diff = Math.round((today.getTime() - day.getTime()) / 86_400_000)
  if (diff === 0) return t('Today')
  if (diff === 1) return t('Yesterday')
  const date = day.toLocaleDateString(intlLocale(), {
    month: 'short', day: 'numeric',
    ...(day.getFullYear() !== today.getFullYear() ? { year: 'numeric' } : {}),
  })
  // Within the week the weekday says more than the date alone.
  return diff < 7 ? `${date} · ${day.toLocaleDateString(intlLocale(), { weekday: 'short' })}` : date
}

const dayOf = (secs: number) => { const d = new Date(secs * 1000); return `${d.getFullYear()}-${d.getMonth()}-${d.getDate()}` }

/** A probability as five dots, filled to the nearest fifth. */
export function dots(p: number) {
  const n = Math.max(0, Math.min(5, Math.round(p * 5)))
  return '●'.repeat(n) + '○'.repeat(5 - n)
}

type Vote = NonNullable<WardenRecord['vote']>

/** A vote's outcome as the list says it: the tally first, and agreement only
 *  when more than one voter answered (one answer agrees with nobody). */
export function verdict(vote: Vote): string[] {
  const answered = vote.ballots.filter(b => b.result === 'answered').length
  return [
    t('{n} of {total} answered', { n: answered, total: vote.ballots.length }),
    answered > 1 ? (vote.groups.length === 1 ? t('all agree') : t('{n} different answers', { n: vote.groups.length })) : '',
    vote.posted_by ? t('posted @{agent}', { agent: vote.posted_by }) : '',
  ].filter(Boolean)
}

/** Runs grouped by the message they answered, newest first, filtered. */
export function timelineEvents(
  runs: ExecutionRun[],
  warden: { decided: Record<string, WardenRecord>; votes: Record<string, WardenRecord> },
  skips: AdmissionSkip[],
  filter: TimelineFilter,
  now: number,
): TimelineEvent[] {
  const byMessage = new Map<string, TimelineEvent>()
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
  let events = [...byMessage.values()]
  if (filter === 'now') events = events.filter(e => e.runs.some(isLive))
  if (filter === 'failed') events = events.filter(e => e.runs.some(isFailed) && !e.runs.some(r => r.status === 'completed' || isLive(r)))
  return events.sort((a, b) => b.at - a.at).slice(0, 40)
}

/**
 * The Circle's agent work along a rail, newest first. Each message is a dot
 * on it; under the message, one line on how it was routed (an @mention, or
 * the warden's mode and the agents it weighed, as five dots each), then a row
 * for every agent that took it.
 */
export default function ActivityTimeline({
  runs, activity, warden, skips, messages, sources, members, selfPeer, busy, filter, onAct, onNavigate, onOpenChannel, channelName, broken,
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
  /** Opens a message's channel, for one outside the open transcript. */
  onOpenChannel?: (channel: string | null) => void
  channelName?: (channel: string | null) => string
  /** The agent's standing problem on its device, if it is broken there. */
  broken?: (run: ExecutionRun) => BrokenAgent | undefined
}) {
  const t = useT()
  const now = Date.now() / 1000
  const events = timelineEvents(runs, warden, skips, filter, now)
  if (events.length === 0) return <p className="agent-activity__empty">{filter === 'all' ? t('No agent has worked here yet') : t('Nothing here')}</p>

  const text = (messageId: string) => messages.find(m => m.id === messageId)?.text ?? sources?.[messageId]?.text
  const device = (run: ExecutionRun) => {
    const host = members.find(m => m.peer_id === run.peer_id)
    if (host?.device_label) return host.device_label
    if (run.peer_id && run.peer_id === selfPeer) return t('this device')
    return run.peer_id ? t('device {id}', { id: run.peer_id.slice(-8) }) : ''
  }

  return <ol className="activity-tl" aria-label={t('Agent timeline')}>
    {events.map((event, index) => {
      // A heading where the day changes, so 23:44 and 15:55 are not read as
      // the same evening.
      const newDay = index === 0 || dayOf(events[index - 1].at) !== dayOf(event.at)
      const body = text(event.messageId)
      const decision = event.decided?.decision
      const shadow = event.decided?.phase === 'shadow'
      const chosen = new Set(decision?.choice.agents ?? [])
      const weighed = decision?.p_agent ? Object.entries(decision.p_agent).sort((a, b) => b[1] - a[1]).slice(0, 3) : []
      const ambient = event.runs.some(r => r.ambient || r.agent_id.startsWith('~ambient:'))
      // Answered, or already put back: a retry would only duplicate it.
      const movedOn = event.runs.some(r => r.status === 'completed' || isLive(r))
      const vote = event.vote?.vote
      return <Fragment key={event.messageId}>
      {newDay && <li className="activity-tl__day">{dayLabel(event.at, now, t)}</li>}
      <li className={`activity-tl__event${event.runs.some(isLive) ? ' is-live' : ''}`}>
        <time className="activity-tl__time" dateTime={new Date(event.at * 1000).toISOString()}>{clock(event.at)}</time>
        {!body
          ? <span className="agent-activity__unavailable">{t('Message unavailable')}</span>
          : messages.some(m => m.id === event.messageId)
            ? <a className="activity-tl__text" href={`#chat-message-${event.messageId}`} onClick={onNavigate} title={body}>{body}</a>
            // In another channel: open that channel first, as the list does.
            : <button type="button" className="activity-tl__text activity-tl__text--elsewhere" title={body} onClick={() => { onOpenChannel?.(sources?.[event.messageId]?.channel ?? null); onNavigate?.() }}>
              {channelName && <span className="agent-activity__channel">{channelName(sources?.[event.messageId]?.channel ?? null)}</span>}{body}
            </button>}

        <div className="activity-tl__route">
          {decision ? <>
            <span
              className={`activity-tl__warden${shadow ? ' is-shadow' : ''}`}
              title={shadow
                ? t('Shadow mode: the warden only recorded its choice. {ran} ran as usual.', { ran: event.runs.map(r => `@${agentName(r)}`).join(', ') })
                : decision.reason}
            >
              <WardenIcon size={10} />
              {decision.choice.mode && <span title={modeLabel(decision.choice.mode)}>{t(SHORT_MODE[decision.choice.mode] ?? decision.choice.mode)}</span>}
              {shadow && <span>· {t('shadow')}</span>}
            </span>
            {weighed.map(([agent, p]) => <span key={agent} className={`activity-tl__candidate${chosen.has(agent) ? ' is-chosen' : ''}`} title={`${agent} ${p.toFixed(2)}`}>
              {agent} <b aria-hidden="true">{dots(p)}</b>
            </span>)}
          </> : <span className="activity-tl__warden">{ambient ? `↻ ${t('from the room')}` : `@ ${t('mentioned')}`}</span>}
        </div>

        {event.runs.map(run => {
          const a = activity[run.run_id]
          const local = !!selfPeer && run.peer_id === selfPeer
          const failed = isFailed(run)
          // An agent broken on its device fails this way on every message: name
          // the standing problem, said in full once above, not its raw error.
          const fault = failed ? broken?.(run) : undefined
          // The rest are said plainly too; the raw error stays in the tooltip.
          const explained = failed ? explainFailure(run.detail) : null
          const doing = run.status === 'pending' ? t('queued')
            : run.status === 'running' ? (a?.stopping ? t('Stopping…') : a?.open_tools[0] ? t('using {tool}', { tool: a.open_tools[0].title }) : t('working'))
            : fault ? t('unavailable: {problem}', { problem: t(PROBLEM_LONG[fault.problem]) })
            : failed ? (!explained ? t('failed')
              : explained.problem ? t('unavailable: {problem}', { problem: t(explained.summary) })
              : t(explained.summary))
            : run.status === 'cancelled' ? t('cancelled') : ''
          const secs = (isLive(run) ? now : run.updated_at ?? now) - (run.admitted_at ?? event.at)
          // A turn that failed at once took no time worth saying.
          const took = run.status === 'pending' || (failed && secs < 1) ? '' : span(secs)
          return <div key={run.run_id} className={`activity-tl__run is-${failed ? 'failed' : run.status}`}>
            {run.status === 'running'
              ? <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" className="activity-tl__glyph" />
              : <span className="activity-tl__glyph" aria-hidden="true">{run.status === 'completed' ? '■' : failed ? '×' : run.status === 'pending' ? '□' : '–'}</span>}
            <strong>@{agentName(run)}</strong>
            <span className="activity-tl__meta">{took && <span>{took}</span>}<span className="activity-tl__device" title={device(run)}>{device(run)}</span></span>
            {local && run.status === 'running' && !a?.stopping && <button type="button" className="activity-tl__act" disabled={busy !== null} onClick={() => onAct(run, 'cancel')}>{t('Stop')}</button>}
            {local && run.status === 'pending' && <button type="button" className="activity-tl__act" disabled={busy !== null} onClick={() => onAct(run, 'cancel')}>{t('Cancel')}</button>}
            {local && failed && !movedOn && !fault && <button type="button" className="activity-tl__act" disabled={busy !== null} onClick={() => onAct(run, 'retry')}>{t('Try again')}</button>}
            {doing && <span className="activity-tl__doing" title={run.detail ?? doing}>{doing}</span>}
          </div>
        })}
        {event.passed.map(skip => <div key={`passed:${skip.agent}`} className="activity-tl__run is-passed" title={skip.reason}>
          <span className="activity-tl__glyph" aria-hidden="true">·</span>
          <s>@{skip.agent}</s>
          <span className="activity-tl__doing">{t('passed')}</span>
        </div>)}
        {vote && <div className="activity-tl__run is-verdict">
          <span className="activity-tl__glyph" aria-hidden="true">⊢</span>
          <span>
            {verdict(vote).join(' · ')}
          </span>
        </div>}
      </li>
      </Fragment>
    })}
  </ol>
}
