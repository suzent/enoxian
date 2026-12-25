import { wardenModes } from '../lib/wardenModes'
import { useEffect, useRef, useState } from 'react'
import { CircleCheck, Laptop, TriangleAlert } from 'lucide-react'
import { getExecutions, getWardenDecisions, updateExecution, type WardenRecord } from '../api'
import { describeDecision } from './WardenSettings'
import { brokenAgents, healthKey } from '../lib/agentHealth'
import AgentFixBadge from './AgentFixBadge'
import FailureNote from './FailureNote'
import type { AdmissionSkip, ChatMessage, ExecutionRun, Member, Readiness, RunActivity, RunSource, RunSpend, RunUsage } from '../types'
import AgentIcon from './AgentIcon'
import WardenIcon from './WardenIcon'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import { channelKey, useChannels } from '../context/ChannelContext'
import { useT, msg, intlLocale, t as translate } from '../i18n'

const retryable = new Set(['failed', 'interrupted', 'expired', 'cancelled'])
const statusLabels: Record<ExecutionRun['status'], string> = {
  pending: msg('Queued'), running: msg('Working'), completed: msg('Answered'),
  failed: msg('Failed'), interrupted: msg('Interrupted'),
  expired: msg('Not run'), cancelled: msg('Cancelled'), legacy_suppressed: msg('Unknown'),
}

function ago(secs: number) {
  const s = Math.max(0, Math.floor(secs))
  if (s < 60) return translate('{n}s', { n: s })
  if (s < 3600) return translate('{n}m', { n: Math.floor(s / 60) })
  return translate('{h}h {m}m', { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) })
}

/** How long a turn can say nothing, with no tool call open, before the panel
 *  mentions it. Only a hint for whoever is looking: nothing is stopped. */
export const QUIET_HINT_SECS = 10 * 60

/** How long a failed turn stays under "Failed · can retry" before it is
 *  filed under Done. */
export const RETRY_WINDOW_SECS = 24 * 60 * 60

/** Context-window share (%) from which a running turn shows its meter. */
const CONTEXT_BAR_FROM = 50

/** Human-readable label for the latest ACP event when no tool call is open. */
export function describePhase(lastKind?: string | null, lastFile?: string | null): string | undefined {
  switch (lastKind) {
    case 'agent_message_chunk':
    case 'agent_message':
      return translate('writing reply')
    case 'agent_thought_chunk':
    case 'agent_thought':
      return translate('thinking')
    case 'fs/read_text_file':
      return lastFile ? translate('reading {file}', { file: lastFile }) : translate('reading file')
    case 'fs/write_text_file':
      return lastFile ? translate('writing {file}', { file: lastFile }) : translate('writing file')
    case 'session/request_permission':
      return translate('requesting permission')
    case 'plan':
      return translate('updating plan')
    default:
      return undefined
  }
}

/** One line on what a running turn is doing: its open tool calls, or how long
 *  it has been quiet. */
export function describeActivity(activity: RunActivity, now: number): { text: string; quiet: boolean } {
  if (activity.stopping) return { text: translate('Stopping…'), quiet: false }
  const running = translate('Running {time}', { time: ago(now - activity.started_at) })
  if (activity.open_tools.length > 0) {
    const tools = activity.open_tools.map(tool => `${tool.title} (${ago(now - tool.since)})`).join(', ')
    return { text: `${running} · ${translate('using {tools}', { tools })}`, quiet: false }
  }
  const quiet = activity.idle_secs >= QUIET_HINT_SECS
  const phase = describePhase(activity.last_kind, activity.last_file)
  return {
    text: quiet
      ? `${running} · ${translate('nothing reported for {time}. It may be stuck; stop it if so.', { time: ago(activity.idle_secs) })}`
      : phase
        ? `${running} · ${phase} · ${translate('{time} ago', { time: ago(activity.idle_secs) })}`
        : `${running} · ${translate('last activity {time} ago', { time: ago(activity.idle_secs) })}`,
    quiet,
  }
}

function money(amount: number, currency: string) {
  try {
    return new Intl.NumberFormat(intlLocale(), { style: 'currency', currency, minimumFractionDigits: 2, maximumFractionDigits: amount < 1 ? 4 : 2 }).format(amount)
  } catch {
    return `${amount.toFixed(4)} ${currency}`
  }
}

function tokens(n: number) {
  if (n >= 1_000_000) return `${Number((n / 1_000_000).toFixed(1))}M`
  return n >= 1000 ? `${Math.round(n / 1000)}k` : String(n)
}

/** One line on what a finished or running turn used, as its agent reported it. */
export function describeUsage(usage: RunUsage): string {
  const context = usage.context_size > 0 ? translate('context {used} / {size}', { used: tokens(usage.context_used), size: tokens(usage.context_size) }) : undefined
  // An agent that reports no cost says nothing here: "cost not reported" on
  // every turn read as an error. The daily total still counts such turns.
  const cost = usage.cost ? money(usage.cost.amount, usage.cost.currency) : undefined
  const used = usage.tokens ? translate('{n} tokens', { n: tokens(usage.tokens.total) }) : undefined
  return [cost, used, context].filter(Boolean).join(' · ')
}

const REPORTED = msg('As reported by the agent, not a bill: on a subscription it may be what the turn would cost at API prices. Only this device sees it.')

function usageTitle(usage: RunUsage): string {
  const used = usage.tokens
  if (!used) return translate(REPORTED)
  return `${translate('{input} input, {output} output, {read} read from cache, {written} written to cache.', { input: used.input, output: used.output, read: used.cached_read, written: used.cached_write })} ${translate(REPORTED)}`
}

/** Today's reported spend on this device as one short figure, for the stats
 *  row; the breakdown is {@link usageToday}. */
export function todayCost(spend: RunSpend[], now: Date): string | undefined {
  const midnight = new Date(now); midnight.setHours(0, 0, 0, 0)
  const sums = new Map<string, number>()
  for (const s of spend) {
    if (s.updated_at < midnight.getTime() / 1000 || !s.usage.cost) continue
    sums.set(s.usage.cost.currency, (sums.get(s.usage.cost.currency) ?? 0) + s.usage.cost.amount)
  }
  if (sums.size === 0) return undefined
  return [...sums].map(([currency, amount]) => money(amount, currency)).join(' + ')
}

/** Today's spend on this device, scrying vs addressed. `spend` is every run
 *  this device executed in the last two days, straight from its own inbox, so
 *  the total is not limited to the runs listed. Turns whose agent reported no
 *  cost are counted apart rather than as free. */
export function usageToday(spend: RunSpend[], now: Date): string | undefined {
  const midnight = new Date(now); midnight.setHours(0, 0, 0, 0)
  const today = spend.filter(s => s.updated_at >= midnight.getTime() / 1000)
  if (today.length === 0) return undefined
  const part = (ambient: boolean, label: string) => {
    const group = today.filter(s => s.ambient === ambient)
    if (group.length === 0) return undefined
    const sums = new Map<string, number>()
    for (const { usage: { cost } } of group) {
      if (cost) sums.set(cost.currency, (sums.get(cost.currency) ?? 0) + cost.amount)
    }
    const total = [...sums].map(([currency, amount]) => money(amount, currency)).join(' + ') || translate('no cost reported')
    return `${label} ${total} (${group.length === 1 ? translate('1 turn') : translate('{n} turns', { n: group.length })})`
  }
  const unpriced = today.filter(s => !s.usage.cost).length
  return [
    part(true, translate('scrying')),
    part(false, translate('addressed')),
    unpriced > 0 ? translate('{n} without a cost', { n: unpriced }) : undefined,
  ].filter(Boolean).join(' · ')
}

function normalizedAgent(run: ExecutionRun) {
  return run.agent_id.replace(/^~ambient:/, '')
}

/** The standing reasons nothing can happen here, as opposed to the per-message
 *  ones below. Configuration is invisible from the transcript, and an empty
 *  listener list is the most common cause of "the agent wasn't triggered". */
function readinessSummary(readiness?: Readiness): string | undefined {
  if (!readiness) return undefined
  if (readiness.reaction !== 'push') return translate('Agents don’t start on their own on this device')
  if (readiness.ambient.length === 0 && readiness.engagement_window_secs <= 0) return translate('Agents here only answer an @mention')
  if (readiness.ambient.length === 0) return translate('No agent picks up messages that name nobody')
  if (readiness.ambient_unconfigured.length > 0) return translate('Some listeners aren’t set up on this device')
  return undefined
}

/** Asks the right panel to open this Circle's settings. */
export const OPEN_CIRCLE_SETTINGS_EVENT = 'enoxian:open-circle-settings'

function readinessWarnings(readiness?: Readiness): string[] {
  if (!readiness) return []
  const warnings: string[] = []
  if (readiness.reaction !== 'push')
    warnings.push(translate('This device is set to pull, so it never launches an agent on its own.'))
  if (readiness.ambient.length === 0 && readiness.engagement_window_secs <= 0)
    warnings.push(translate('No agent is set to scry (listen for unaddressed messages), and follow-ups are off — only an @mention reaches an agent here.'))
  else if (readiness.ambient.length === 0)
    warnings.push(translate('No agent is set to scry (listen for unaddressed messages). A message that names nobody only routes as a follow-up.'))
  if (readiness.ambient_unconfigured.length > 0)
    warnings.push(translate('Selected to listen for unaddressed messages, but missing from this device’s agent configuration: {agents}.', { agents: readiness.ambient_unconfigured.join(', ') }))
  return warnings
}

/** Current work is prominent; imported history should never look like a queue. */
export default function ExecutionStatus({ onNavigate, onOpenMembers, circleId, members = [], messages = [] }: {
  onNavigate?: () => void; onOpenMembers?: () => void; circleId: string; members?: Member[]; messages?: ChatMessage[]
}) {
  const t = useT()
  const [selfPeer, setSelfPeer] = useState<string | undefined>()
  const [verifiedAt, setVerifiedAt] = useState<Record<string, number>>()
  const [localBackends, setLocalBackends] = useState<Record<string, 'online' | 'offline'>>()
  const [runs, setRuns] = useState<ExecutionRun[]>([])
  const [activity, setActivity] = useState<Record<string, RunActivity>>({})
  const [usage, setUsage] = useState<Record<string, RunUsage>>({})
  const [spend, setSpend] = useState<RunSpend[]>([])
  const [skips, setSkips] = useState<AdmissionSkip[]>([])
  // Each listed run's message: its channel and text. Undefined from a daemon
  // predating it, and then the panel lists every channel's runs as before.
  const [sources, setSources] = useState<Record<string, RunSource> | undefined>()
  const [filter, setFilter] = useState<'now' | 'all' | 'failed'>('now')
  const { channels, selectChannel } = useChannels()
  const [readiness, setReadiness] = useState<Readiness | undefined>()
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState<string | null>(null)
  // Runs whose tool-call list is open. Collapsed by default: the live line
  // already says what the agent is doing now, and the list is for digging in.
  const [openTools, setOpenTools] = useState<Set<string>>(new Set())
  const toggleTools = (runId: string) => setOpenTools(prev => {
    const next = new Set(prev)
    if (next.has(runId)) next.delete(runId); else next.add(runId)
    return next
  })
  const generation = useRef(0)
  const refreshNowRef = useRef<(() => void) | null>(null)
  // The warden's records, by message: its latest decision, and how a vote went.
  // Polled slower than runs: decisions are made once per message.
  const [warden, setWarden] = useState<{ decided: Record<string, WardenRecord>; votes: Record<string, WardenRecord> }>({ decided: {}, votes: {} })
  useEffect(() => {
    let disposed = false
    setWarden({ decided: {}, votes: {} })
    const refresh = () => getWardenDecisions(circleId, 100).then(page => {
      if (disposed) return
      const decided: Record<string, WardenRecord> = {}
      const votes: Record<string, WardenRecord> = {}
      // Newest first: keep the first seen for each message.
      for (const record of page.records) {
        if (record.vote) { votes[record.message_id] ??= record }
        else if (record.decision && record.phase !== 'sampled') decided[record.message_id] ??= record
      }
      setWarden({ decided, votes })
    }).catch(() => {})
    void refresh()
    const timer = window.setInterval(refresh, 10_000)
    return () => { disposed = true; window.clearInterval(timer) }
  }, [circleId])
  useEffect(() => {
    const current = ++generation.current
    let disposed = false
    let loading = false
    setRuns([]); setActivity({}); setUsage({}); setSpend([]); setSkips([]); setSources(undefined); setReadiness(undefined); setSelfPeer(undefined); setLocalBackends(undefined); setError(null); setBusy(null)
    // Poll quickly only while a turn is queued or running; otherwise slowly,
    // and more slowly still while the page is hidden. A new chat message (the
    // usual start of a turn) refreshes at once, see `refreshNow` below.
    let timer: number | undefined
    let lastPage = ''
    let busyRuns = false
    const schedule = () => {
      window.clearTimeout(timer)
      if (disposed) return
      timer = window.setTimeout(refresh, document.hidden ? 15_000 : busyRuns ? 3000 : 10_000)
    }
    const refresh = async () => {
      if (loading) return
      loading = true
      try {
        const page = await getExecutions(circleId)
        busyRuns = page.runs.some(r => r.status === 'running' || r.status === 'pending')
        // Unchanged since the last poll: skip the re-render.
        const text = JSON.stringify(page)
        if (!disposed && generation.current === current) {
          setError(null)
          if (text !== lastPage) {
            lastPage = text
            setVerifiedAt(page.verified_at); setLocalBackends(page.local_backends); setRuns(page.runs); setActivity(page.activity ?? {}); setUsage(page.usage ?? {}); setSpend(page.spend ?? []); setSkips(page.skips ?? []); setSources(page.sources); setReadiness(page.readiness)
            setSelfPeer(page.peer_id)
          }
        }
      } catch {
        if (!disposed) setError(translate('Could not refresh agent activity. Showing the last reported status.'))
      } finally { loading = false; schedule() }
    }
    const onVisible = () => { if (!document.hidden) void refresh() }
    refreshNowRef.current = () => { void refresh() }
    void refresh()
    document.addEventListener('visibilitychange', onVisible)
    return () => {
      disposed = true; generation.current++; window.clearTimeout(timer)
      document.removeEventListener('visibilitychange', onVisible)
      refreshNowRef.current = null
    }
  }, [circleId])
  const latestMessageId = messages[messages.length - 1]?.id
  useEffect(() => { if (latestMessageId) refreshNowRef.current?.() }, [latestMessageId])
  const act = async (run: ExecutionRun, action: 'retry' | 'cancel') => {
    if (action === 'retry' && !window.confirm(t('Run this request again? The earlier attempt may already have changed files or performed actions.'))) return
    if (action === 'cancel' && run.status === 'running' && !window.confirm(t('Stop this turn? The agent is asked to wind down and posts nothing; anything it already changed stays.'))) return
    const current = generation.current
    setBusy(run.run_id)
    try {
      await updateExecution(circleId, run.run_id, action)
      const page = await getExecutions(circleId)
      if (generation.current === current) {
        setVerifiedAt(page.verified_at); setLocalBackends(page.local_backends); setRuns(page.runs); setActivity(page.activity ?? {}); setUsage(page.usage ?? {}); setSpend(page.spend ?? []); setSkips(page.skips ?? []); setSources(page.sources); setReadiness(page.readiness)
        setSelfPeer(page.peer_id); setError(null)
      }
    } catch (e) {
      if (generation.current === current) setError(e instanceof Error ? e.message : String(e))
    } finally { if (generation.current === current) setBusy(null) }
  }
  // Every channel's runs: one marked with its channel when it is not the open
  // one. A per-channel toggle was one more switch for little.
  const here = (_messageId: string) => true
  const channelName = (id: string | null | undefined) => `#${channels.find(c => channelKey(c.id) === channelKey(id))?.name ?? (id ? 'unknown' : 'general')}`
  const everywhereActive = runs.filter(r => r.status === 'running' || r.status === 'pending')
  const active = everywhereActive.filter(r => here(r.message_id))
  // A message the device has since picked up again, or already answered. Its
  // earlier failures are history, not something anyone needs to act on: a turn
  // killed by a restart and automatically put back would otherwise sit under
  // "Failed" offering a "Try again" that has already happened, which
  // makes a successful recovery read as an outstanding failure.
  const movedOn = new Set(
    runs.filter(r => r.status === 'completed' || r.status === 'running' || r.status === 'pending')
      .map(r => r.message_id),
  )
  const failed = (r: ExecutionRun) =>
    r.status === 'failed' || r.status === 'interrupted' || r.status === 'expired'
  // An agent that is broken on its device fails every message the same way.
  // Those failures are one fact about the agent, said once below and in
  // Members, not one card per message here.
  const broken = brokenAgents(runs, selfPeer, verifiedAt, localBackends)
  const agentFault = (r: ExecutionRun) => {
    const b = broken.get(healthKey(r.peer_id, normalizedAgent(r)))
    // Every failure since it last worked: they all wait on the same fix.
    return failed(r) && !!b && b.failures > 0 && (r.updated_at ?? 0) >= b.since
  }
  // A failure from days ago is history, not a to-do: the conversation has
  // moved on, and retrying it now would answer a question nobody is waiting on.
  const stale = (r: ExecutionRun) => r.updated_at != null && r.updated_at < Date.now() / 1000 - RETRY_WINDOW_SECS
  const attention = runs.filter(r => here(r.message_id) && failed(r) && !movedOn.has(r.message_id) && !agentFault(r) && !stale(r))
  // Listed explicitly rather than as "everything else": an imported marker is
  // shown nowhere at all, and a catch-all would surface it as history.
  const history = runs.filter(r => here(r.message_id)).filter(
    r => r.status === 'completed' || r.status === 'cancelled' || (failed(r) && (movedOn.has(r.message_id) || agentFault(r) || stale(r))),
  )
  // Retrying a run the device has already replaced just starts a duplicate
  // turn on a question that is being answered.
  const canRetry = (r: ExecutionRun) => retryable.has(r.status) && !movedOn.has(r.message_id) && !agentFault(r) && !stale(r)
  // The message a run or skip answers. One in the open channel links to it in
  // place; one elsewhere names its channel, and following it opens that
  // channel first.
  const sourceLine = (messageId: string) => {
    const open = messages.find(m => m.id === messageId)
    if (open) return <a className="agent-activity__source" href={`#chat-message-${messageId}`} onClick={onNavigate} title={open.text}>{open.text}</a>
    const elsewhere = sources?.[messageId]
    if (!elsewhere) return <span className="agent-activity__unavailable">{t('Message unavailable')}</span>
    const where = channelName(elsewhere.channel)
    return <button type="button" className="agent-activity__source agent-activity__source--elsewhere" title={t('In {channel}: {text}', { channel: where, text: elsewhere.text })} onClick={() => { selectChannel(elsewhere.channel ?? null); onNavigate?.() }}>
      <span className="agent-activity__channel">{where}</span>{elsewhere.text}
    </button>
  }
  const rows = (items: ExecutionRun[]) => <ul className="agent-activity__list">
    {items.map(run => {
      const agent = normalizedAgent(run)
      const host = members.find(m => m.peer_id === run.peer_id)
      const local = !!selfPeer && run.peer_id === selfPeer
      const device = host?.device_label || (local ? t('This device') : run.peer_id ? t('Device {id}', { id: run.peer_id.slice(-8) }) : t('Unknown device'))
      const ambient = run.ambient || run.agent_id.startsWith('~ambient:')
      const label = run.status === 'completed' && run.detail === 'No reply needed' ? msg('No reply') : statusLabels[run.status]
      const running = activity[run.run_id]
      const live = running ? describeActivity(running, Date.now() / 1000) : undefined
      return <li key={run.run_id} className={`agent-activity__item agent-activity__item--${run.status}`}>
        <div className="agent-activity__identity">
          <span className="agent-activity__who">
            <AgentIcon name={agent} className="agent-activity__bot" />
            <strong className="agent-activity__name">@{agent}</strong>
          </span>
          <span className="agent-activity__status-wrap">
            {failed(run) && <TriangleAlert size={13} />}
            {run.status === 'completed' && <CircleCheck size={13} />}
            {run.status === 'running' && <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />}
            <span className={`agent-activity__status agent-activity__status--${run.status}`}>{t(label)}</span>
          </span>
        </div>
        <div className="agent-activity__meta">
          <span className="agent-activity__device" title={`${t('Device')}: ${host?.owner ? `${host.owner} · ${device}` : device}`}><Laptop size={11} aria-hidden="true" />{device}{local && host?.device_label ? ` ${t('(this one)')}` : ''}</span>
          <span title={ambient ? t('Nobody named this agent: it picked the message up from the room') : t('Someone @mentioned this agent')}>{ambient ? t('from room') : t('mentioned')}</span>
          {run.updated_at != null && <time dateTime={new Date(run.updated_at * 1000).toISOString()} title={t('Last status update from this device')}>{new Date(run.updated_at * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })}</time>}
        </div>
        {sourceLine(run.message_id)}
        {run.status === 'running' && live && <p className={`agent-activity__live${live.quiet ? ' agent-activity__live--quiet' : ''}`}>{live.text}</p>}
        {run.status === 'running' && running?.plan && running.plan.length > 0 && <ul className="agent-activity__plan" aria-label={t('Agent plan')}>
          {running.plan.map((step, idx) => {
            const mark = step.status === 'completed' ? '✓' : step.status === 'in_progress' ? '●' : '○'
            return <li key={`${idx}:${step.content}`} className={`agent-activity__plan-step agent-activity__plan-step--${step.status}`}>
              <span className="agent-activity__plan-mark" aria-hidden="true">{mark}</span>
              <span>{step.content}</span>
            </li>
          })}
        </ul>}
        {run.status === 'running' && running?.recent_tools && running.recent_tools.length > 0 && (() => {
          const tools = running.recent_tools
          const failures = tools.filter(t => t.status !== 'completed').length
          const open = openTools.has(run.run_id)
          return <button type="button" className="agent-activity__tools-toggle" aria-expanded={open} onClick={() => toggleTools(run.run_id)}>
            <span className="agent-activity__tools-caret" aria-hidden="true">▸</span>
            {tools.length === 1 ? t('1 tool') : t('{n} tools', { n: tools.length })}
            {failures > 0 && <span className="agent-activity__tools-failed">{t('{n} failed', { n: failures })}</span>}
          </button>
        })()}
        {run.status === 'running' && running?.recent_tools && running.recent_tools.length > 0 && openTools.has(run.run_id) && <ul className="agent-activity__tools" aria-label={t('Completed tool calls')}>
          {running.recent_tools.map((tool, idx) => {
            const mark = tool.status === 'completed' ? '✓' : '✗'
            return <li key={`${idx}:${tool.finished_at}:${tool.title}`} className={`agent-activity__tool agent-activity__tool--${tool.status}`}>
              <span className="agent-activity__tool-mark" aria-hidden="true">{mark}</span>
              {tool.kind && <span className="agent-activity__tool-kind">{tool.kind}</span>}
              <span className="agent-activity__tool-title">{tool.title}</span>
              <span className="agent-activity__tool-duration">{ago(tool.duration_secs)}</span>
            </li>
          })}
        </ul>}
        {run.detail && failed(run)
          ? <FailureNote className="agent-activity__detail" detail={run.detail} agent={agent} local={local && !agentFault(run)} />
          : run.detail && run.detail !== label && run.detail !== 'No reply needed' && <p className="agent-activity__detail">{run.detail}</p>}
        {ambient && warden.decided[run.message_id]?.decision && <p className="agent-activity__warden" title={warden.decided[run.message_id].decision!.decider}>
          <WardenIcon size={11} className="agent-activity__warden-icon" />
          <span>
            {warden.decided[run.message_id].phase === 'shadow' ? t('Warden would have chosen: ') : t('Warden: ')}
            {describeDecision(warden.decided[run.message_id].decision!)}
          </span>
        </p>}
        {ambient && warden.votes[run.message_id]?.vote && (() => {
          // What the voters actually did. "N different answers" counted groups
          // of conclusions, so a vote where one agent answered and two failed
          // read the same as three agents disagreeing — and the posted message
          // already carries the verdict, so this only has to add the tally.
          const vote = warden.votes[run.message_id].vote!
          const count = (result: string) => vote.ballots.filter(b => b.result === result).length
          const answered = count('answered')
          const tally = [
            t('{n} of {total} answered', { n: answered, total: vote.ballots.length }),
            count('passed') ? t('{n} passed', { n: count('passed') }) : '',
            count('failed') ? t('{n} failed', { n: count('failed') }) : '',
          ].filter(Boolean).join(' · ')
          return <p className="agent-activity__warden" title={vote.judged_by ? t('Agreement judged by {name}', { name: vote.judged_by }) : undefined}>
            {t(wardenModes.vote.label)} · {tally}
            {vote.posted_by ? ` · ${t('posted @{agent}', { agent: vote.posted_by })}` : vote.added ? ` · ${t('asked @{agent} too', { agent: vote.added })}` : ''}
          </p>
        })()}
        {local && usage[run.run_id] && (() => {
          const u = usage[run.run_id]
          const ratio = u.context_size > 0 ? Math.min(100, Math.round((u.context_used / u.context_size) * 100)) : null
          const text = describeUsage(u)
          return <>
            {text && <p className="agent-activity__usage" title={usageTitle(u)}>{text}</p>}
            {/* A bar for a window that is mostly empty is noise; it shows
                once the context is worth watching. */}
            {ratio !== null && ratio >= CONTEXT_BAR_FROM && <div className={`agent-activity__context-bar${ratio >= 80 ? ' agent-activity__context-bar--high' : ''}`} role="meter" aria-label={t('Context window usage')} aria-valuemin={0} aria-valuemax={100} aria-valuenow={ratio} title={t('Context window {n}% used', { n: ratio })}>
              <span style={{ width: `${ratio}%` }} />
            </div>}
          </>
        })()}
        <div className="agent-activity__actions">
          {local && run.status === 'running' && <button type="button" className="underline underline-offset-2" disabled={busy !== null || running?.stopping} onClick={() => void act(run, 'cancel')}>{running?.stopping ? t('Stopping…') : busy === run.run_id ? t('Updating…') : t('Stop')}</button>}
          {local && run.status === 'pending' && <button type="button" className="underline underline-offset-2" disabled={busy !== null} onClick={() => void act(run, 'cancel')}>{busy === run.run_id ? t('Updating…') : t('Cancel request')}</button>}
          {local && canRetry(run) && <button type="button" className="underline underline-offset-2" disabled={busy !== null} onClick={() => void act(run, 'retry')}>{busy === run.run_id ? t('Updating…') : t('Try again')}</button>}
          {!local && canRetry(run) && <span className="text-slate">{t('Retry on {device}.', { device })}</span>}
        </div>
      </li>
    })}
  </ul>
  const warnings = readinessWarnings(readiness)
  const spent = usageToday(spend, new Date())
  // A run that exists is a better answer than a reason it might not have, so a
  // message with either is only ever listed once, under its run.
  const ran = new Set(runs.map(r => r.message_id))
  const notPickedUp = skips.filter(s => !ran.has(s.message_id) && here(s.message_id))
  const working = active.filter(r => r.status === 'running').length
  const waiting = active.length - working
  const today = spend.length > 0 ? todayCost(spend, new Date()) : undefined
  const activeSummary = [
    working > 0 ? t('{n} working', { n: working }) : '',
    waiting > 0 ? t('{n} queued', { n: waiting }) : '',
  ].filter(Boolean).join(' · ')
  const section = (label: string, meta?: string, metaTitle?: string) => (
    <h4 className="agent-activity__section">
      <span>{label}</span>
      {meta && <span className="agent-activity__section-count" title={metaTitle}>{meta}</span>}
    </h4>
  )
  const failures = runs.filter(r => here(r.message_id) && failed(r) && !movedOn.has(r.message_id))
  const individualFailures = failures.filter(r => !agentFault(r))
  const seenKey = 'enoxian.activitySeen.' + circleId
  const latestFailure = failures.reduce<ExecutionRun | undefined>((latest, run) =>
    !latest || (run.updated_at ?? 0) > (latest.updated_at ?? 0) ? run : latest, undefined)
  const failureStamp = latestFailure && latestFailure.run_id + ':' + latestFailure.updated_at
  const [seen, setSeen] = useState(() => localStorage.getItem(seenKey))
  useEffect(() => setSeen(localStorage.getItem(seenKey)), [seenKey])
  useEffect(() => {
    if (filter === 'failed' && failureStamp) setSeen(failureStamp)
  }, [filter, failureStamp])
  useEffect(() => {
    if (seen && seen === failureStamp) localStorage.setItem(seenKey, seen)
  }, [seen, failureStamp, seenKey])
  const unseen = failureStamp && seen !== failureStamp
  return <section aria-label={t('Agent activity')} className="agent-activity">
    {error && <p role="status" className="agent-activity__error">{error}</p>}
    <div className="agent-activity__filters" role="group" aria-label={t('Show')}>
      <button type="button" aria-pressed={filter === 'now'} onClick={() => setFilter('now')}>{t('Now')} <span>{active.length}</span></button>
      <button type="button" aria-pressed={filter === 'all'} onClick={() => setFilter('all')}>{t('All')}</button>
      <button type="button" className={unseen ? 'is-attention' : ''} aria-pressed={filter === 'failed'} onClick={() => setFilter('failed')}>{t('Failed')} <span>{failures.length}</span></button>
    </div>
    {/* Standing configuration, not an event: one quiet line, reasons on demand. */}
    {warnings.length > 0 && <details className="agent-activity__readiness">
      <summary>
        <TriangleAlert size={13} aria-hidden="true" />
        <span>{readinessSummary(readiness) ?? warnings[0]}</span>
        <span className="agent-activity__readiness-why">{t('Why?')}</span>
      </summary>
      {warnings.map(warning => <p key={warning}>{warning}</p>)}
      <button type="button" className="agent-activity__section-link" onClick={() => window.dispatchEvent(new CustomEvent(OPEN_CIRCLE_SETTINGS_EVENT, { detail: circleId }))}>{t('Change in Circle settings')} →</button>
    </details>}
    {filter === 'failed' && (failures.length || broken.size ? rows(individualFailures) : <p className="agent-activity__empty">{t('Nothing here')}</p>)}
    {filter === 'all' && attention.length > 0 && <details className={unseen ? 'agent-activity__group agent-activity__group--attention' : 'agent-activity__group'}
      onToggle={event => { if (event.currentTarget.open && failureStamp) setSeen(failureStamp) }}>
      <summary title={t('Turns from the last day that failed, were interrupted, or never ran, and can be tried again')}>{t('Failed')} <span>{attention.length}</span></summary>
      {rows(attention)}
    </details>}
    {filter !== 'failed' && <div className="agent-activity__block">
      {(filter === 'all' || active.length > 0) && section(
        t('Now'),
        activeSummary || undefined,
        t('Status is reported by each device and may be out of date while it’s disconnected. A missing entry doesn’t confirm delivery.'),
      )}
      {active.length > 0 ? rows(active) : <p className="agent-activity__empty">{t('Nothing running')}</p>}
      {filter === 'now' && !active.length && <button type="button" className="agent-activity__section-link" onClick={() => setFilter('all')}>{t('All')} →</button>}
    </div>}
    {/* Said once and folded away: each is a fact about an agent, fixed on its
        own device, not a to-do for this one. Members marks them too. */}
    {filter === 'failed' && broken.size > 0 && <details className="agent-activity__group agent-activity__group--broken">
      <summary title={t('Agents that fail every message on their device until someone fixes them there')}>{t('Unavailable agents')} <span>{broken.size}</span></summary>
      <ul className="agent-activity__broken">
        {[...broken.values()].map(b => {
          const host = members.find(m => m.peer_id === b.peerId)
          const device = host?.device_label || (b.peerId === selfPeer ? t('this device') : t('device {id}', { id: b.peerId.slice(-8) }))
          return <li key={`${b.peerId}|${b.agent}`}>
            <div className="agent-activity__identity">
              <span className="agent-activity__who">
                <AgentIcon name={b.agent} className="agent-activity__bot" />
                <strong className="agent-activity__name">@{b.agent}</strong>
              </span>
              <AgentFixBadge broken={b} device={device} local={b.peerId === selfPeer} />
            </div>
            <div className="agent-activity__meta">
              <span className="agent-activity__device"><Laptop size={11} aria-hidden="true" />{device}</span>
              <span>{t('{n} missed', { n: b.failures })}</span>
            </div>
          </li>
        })}
      </ul>
      {onOpenMembers && <button type="button" className="agent-activity__section-link agent-activity__members-link" onClick={onOpenMembers}>{t('See all agents in Members')} →</button>}
    </details>}
    {filter === 'all' && history.length > 0 && <details className="agent-activity__group"><summary>{t('Done')} <span>{history.length}</span></summary>{rows([...history].sort((a, b) => (b.updated_at ?? 0) - (a.updated_at ?? 0)))}</details>}
    {filter === 'all' && notPickedUp.length > 0 && <details className="agent-activity__group">
      <summary title={t("Messages this device's agents saw and decided not to answer, with the reason. Cleared when the daemon restarts.")}>{t('Skipped')} <span>{notPickedUp.length}</span></summary>
      <ul className="agent-activity__list">
        {notPickedUp.map(skip => {
          return <li key={`${skip.message_id}:${skip.agent ?? ''}:${skip.reason}`} className="agent-activity__item agent-activity__item--skipped">
            <div className="agent-activity__identity">
              <strong className="agent-activity__name">{skip.agent ? `@${skip.agent}` : t('Nobody')}</strong>
              <span className="agent-activity__status">{t('Skipped')}</span>
            </div>
            <p className="agent-activity__detail">{skip.reason}</p>
    {sourceLine(skip.message_id)}
            <div className="agent-activity__meta">
              {skip.count > 1 ? t('Still true after {n} checks', { n: skip.count }) : t('Decided once')}
              <time dateTime={new Date(skip.last_at * 1000).toISOString()} title={t('Last time this device re-checked')}>{new Date(skip.last_at * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit' })}</time>
            </div>
          </li>
        })}
      </ul>
    </details>}
    {today && (
      <p
        className="agent-activity__today"
        title={t("Today on this device: {spent}. What this device's agents reported spending since midnight — their figures, not a bill; on a subscription they may be API-price equivalents. Only this device sees it.", { spent: spent ?? '' })}
      >
        {t('Today on this device')} · {today}
      </p>
    )}
  </section>
}
