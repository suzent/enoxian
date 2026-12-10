import type { ExecutionRun, RunActivity } from '../types'
import type { WardenRecord } from '../api'
import WardenIcon from './WardenIcon'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import { modeLabel } from '../lib/wardenModes'
import { useT, intlLocale } from '../i18n'

/** Prototype: other layouts of the same events, to compare side by side. */
export interface TlEvent {
  messageId: string
  at: number
  runs: ExecutionRun[]
  decided?: WardenRecord
  vote?: WardenRecord
  passed: { agent?: string | null; reason: string }[]
}

interface Ctx {
  events: TlEvent[]
  activity: Record<string, RunActivity>
  text: (id: string) => string | undefined
  device: (run: ExecutionRun) => string
  now: number
}

const name = (r: ExecutionRun) => r.agent_id.replace(/^~ambient:/, '')
const failed = (r: ExecutionRun) => r.status === 'failed' || r.status === 'interrupted' || r.status === 'expired'
const live = (r: ExecutionRun) => r.status === 'running' || r.status === 'pending'
const clock = (s: number) => new Date(s * 1000).toLocaleTimeString(intlLocale(), { hour: '2-digit', minute: '2-digit', hour12: false })
const span = (secs: number) => {
  const s = Math.max(0, Math.round(secs))
  return s < 60 ? `${s}s` : s < 3600 ? `${Math.floor(s / 60)}m` : `${Math.floor(s / 3600)}h${String(Math.floor((s % 3600) / 60)).padStart(2, '0')}`
}
const SHORT: Record<string, string> = { single: 'solo', room: 'discussion', vote: 'vote' }

function Glyph({ run }: { run: ExecutionRun }) {
  if (run.status === 'running') return <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" className="tlv-glyph" />
  return <span className={`tlv-glyph tlv-glyph--${failed(run) ? 'failed' : run.status}`} aria-hidden="true">
    {run.status === 'completed' ? '■' : failed(run) ? '×' : run.status === 'pending' ? '□' : '–'}
  </span>
}

/** B · Ledger: one typeset entry per message, no rail and no boxes. */
export function Ledger({ events, text, device, now }: Ctx) {
  const t = useT()
  return <ol className="tlv-ledger">
    {events.map(e => {
      const d = e.decided?.decision
      const shadow = e.decided?.phase === 'shadow'
      const chosen = new Set(d?.choice.agents ?? [])
      const weighed = d?.p_agent ? Object.entries(d.p_agent).sort((a, b) => b[1] - a[1]) : []
      const vote = e.vote?.vote
      return <li key={e.messageId} className="tlv-ledger__entry">
        <time>{clock(e.at)}</time>
        <div>
          <p className="tlv-ledger__text">{text(e.messageId) ?? t('Message unavailable')}</p>
          {d ? <p className={`tlv-ledger__route${shadow ? ' is-shadow' : ''}`} title={d.reason}>
            <WardenIcon size={10} />
            <span className="tlv-ledger__mode" title={d.choice.mode ? modeLabel(d.choice.mode) : ''}>{d.choice.mode ? SHORT[d.choice.mode] : ''}{shadow ? ' · shadow' : ''}</span>
            {weighed.map(([a, p], i) => <span key={a} className={chosen.has(a) ? 'is-chosen' : ''}>{i > 0 && <i aria-hidden="true">›</i>}{a} <small>{p.toFixed(2).replace(/^0/, '')}</small></span>)}
          </p> : <p className="tlv-ledger__route"><span className="tlv-ledger__mode">@ {t('mentioned')}</span></p>}
          <ul className="tlv-ledger__runs">
            {e.runs.map(r => <li key={r.run_id} className={`is-${failed(r) ? 'failed' : r.status}`}>
              <Glyph run={r} />
              <strong>@{name(r)}</strong>
              <span>{r.status === 'pending' ? t('queued') : span((live(r) ? now : r.updated_at ?? now) - (r.admitted_at ?? e.at))}</span>
              <span className="tlv-ledger__device">{device(r)}</span>
            </li>)}
            {e.passed.map(p => <li key={`p${p.agent}`} className="is-passed" title={p.reason}><span className="tlv-glyph">·</span><s>@{p.agent}</s><span>{t('passed')}</span></li>)}
          </ul>
          {vote && <p className="tlv-ledger__verdict">⊢ {vote.ballots.filter(b => b.result === 'answered').length}/{vote.ballots.length} {t('answered')} · {vote.groups.length === 1 ? t('all agree') : t('{n} different answers', { n: vote.groups.length })}{vote.posted_by ? ` · ${t('posted @{agent}', { agent: vote.posted_by })}` : ''}</p>}
        </div>
      </li>
    })}
  </ol>
}

/** C · Lanes: time runs across; the channel, the warden and each agent a row. */
export function Lanes({ events, text, now }: Ctx) {
  const t = useT()
  if (events.length === 0) return null
  const start = Math.min(...events.map(e => e.at)) - 60
  const end = now + 30
  const x = (s: number) => `${((s - start) / (end - start)) * 100}%`
  const agents = [...new Set(events.flatMap(e => [...e.runs.map(name), ...e.passed.map(p => p.agent ?? '')]).filter(Boolean))].sort()
  const ticks: number[] = []
  const step = (end - start) > 3600 ? 900 : 600
  for (let s = Math.ceil(start / step) * step; s < end; s += step) ticks.push(s)
  return <div className="tlv-lanes">
    <div className="tlv-lanes__grid">
      <div className="tlv-lanes__axis"><span />{<div className="tlv-lanes__plot">{ticks.map(s => <time key={s} style={{ left: x(s) }}>{clock(s)}</time>)}</div>}</div>
      <div className="tlv-lanes__row tlv-lanes__row--channel">
        <span className="tlv-lanes__label">#general</span>
        <div className="tlv-lanes__plot">{events.map(e => <i key={e.messageId} className={`tlv-lanes__msg${e.runs.some(live) ? ' is-live' : ''}`} style={{ left: x(e.at) }} title={text(e.messageId)} />)}</div>
      </div>
      <div className="tlv-lanes__row tlv-lanes__row--warden">
        <span className="tlv-lanes__label"><WardenIcon size={10} /> warden</span>
        <div className="tlv-lanes__plot">{events.filter(e => e.decided?.decision).map(e => <span key={e.messageId} className={`tlv-lanes__gate${e.decided?.phase === 'shadow' ? ' is-shadow' : ''}`} style={{ left: x(e.at) }} title={`${modeLabel(e.decided!.decision!.choice.mode ?? '')} → ${e.decided!.decision!.choice.agents.join(', ')}`}>{SHORT[e.decided!.decision!.choice.mode ?? ''] === 'vote' ? 'V' : ''}</span>)}</div>
      </div>
      {agents.map(a => <div key={a} className="tlv-lanes__row">
        <span className="tlv-lanes__label">@{a}</span>
        <div className="tlv-lanes__plot">
          {events.flatMap(e => e.runs.filter(r => name(r) === a).map(r => {
            const from = r.admitted_at ?? e.at
            const to = live(r) ? now : (r.updated_at ?? now)
            return <span key={r.run_id} className={`tlv-lanes__bar is-${failed(r) ? 'failed' : r.status}`} style={{ left: x(from), width: `calc(${x(to)} - ${x(from)})` }} title={text(e.messageId)} />
          }))}
          {events.flatMap(e => e.passed.filter(p => p.agent === a).map(p => <span key={`p${e.messageId}`} className="tlv-lanes__pass" style={{ left: x(e.at) }} title={p.reason}>·</span>))}
        </div>
      </div>)}
    </div>
    <p className="tlv-lanes__legend">■ {t('answered')} ▨ {t('working')} ┄ {t('queued')} <span className="is-failed">■ {t('failed')}</span> ◇ warden</p>
    <ol className="tlv-lanes__list">
      {[...events].reverse().map(e => <li key={e.messageId}>
        <time>{clock(e.at)}</time>
        <span className="tlv-lanes__who">{e.runs.map(r => <span key={r.run_id} className={`is-${failed(r) ? 'failed' : r.status}`}><Glyph run={r} />{name(r)}</span>)}</span>
        <span className="tlv-lanes__text">{text(e.messageId)}</span>
      </li>)}
    </ol>
  </div>
}

/** D · Quiet rail: the rail kept, the warden said in one line of dots. */
export function Quiet({ events, text, device, now, activity }: Ctx) {
  const t = useT()
  const dots = (p: number) => '●●●●●'.slice(0, Math.round(p * 5)) + '○○○○○'.slice(Math.round(p * 5))
  return <ol className="tlv-quiet">
    {events.map(e => {
      const d = e.decided?.decision
      const shadow = e.decided?.phase === 'shadow'
      const chosen = new Set(d?.choice.agents ?? [])
      const weighed = d?.p_agent ? Object.entries(d.p_agent).sort((a, b) => b[1] - a[1]).slice(0, 3) : []
      const vote = e.vote?.vote
      return <li key={e.messageId} className={`tlv-quiet__event${e.runs.some(live) ? ' is-live' : ''}`}>
        <time>{clock(e.at)}</time>
        <p className="tlv-quiet__text">{text(e.messageId)}</p>
        <div className="tlv-quiet__route">
          {d ? <>
            <span className={`tlv-quiet__warden${shadow ? ' is-shadow' : ''}`}><WardenIcon size={10} /> {SHORT[d.choice.mode ?? ''] ?? ''}{shadow ? ` · ${t('shadow')}` : ''}</span>
            {weighed.map(([a, p]) => <span key={a} className={`tlv-quiet__cand${chosen.has(a) ? ' is-chosen' : ''}`}>{a} <b>{dots(p)}</b></span>)}
          </> : <span className="tlv-quiet__warden">@ {t('mentioned')}</span>}
        </div>
        {e.runs.map(r => {
          const a = activity[r.run_id]
          return <div key={r.run_id} className={`tlv-quiet__run is-${failed(r) ? 'failed' : r.status}`}>
            <Glyph run={r} />
            <strong>@{name(r)}</strong>
            <span>{r.status === 'pending' ? t('queued') : r.status === 'running' ? (a?.open_tools[0]?.title ?? t('working')) : failed(r) ? (r.detail ?? t('failed')) : ''}</span>
            <span className="tlv-quiet__meta">{r.status === 'pending' ? '' : span((live(r) ? now : r.updated_at ?? now) - (r.admitted_at ?? e.at))} · {device(r)}</span>
          </div>
        })}
        {vote && <div className="tlv-quiet__run is-verdict"><span className="tlv-glyph">⊢</span><span>{vote.groups.length === 1 ? t('all agree') : t('{n} different answers', { n: vote.groups.length })} · {t('posted @{agent}', { agent: vote.posted_by ?? '' })}</span></div>}
      </li>
    })}
  </ol>
}

/** E · Tree: message → how it was routed → the agents that took it, as a tree
 *  hanging off the channel's rail. No boxes; the lines carry the structure. */
export function Tree({ events, text, device, now, activity }: Ctx) {
  const t = useT()
  // Newest first: what is running now is what the panel is opened for.
  return <ol className="tlv-tree" reversed>
    {[...events].reverse().map(e => {
      const d = e.decided?.decision
      const shadow = e.decided?.phase === 'shadow'
      const chosen = new Set(d?.choice.agents ?? [])
      const weighed = d?.p_agent ? Object.entries(d.p_agent).sort((a, b) => b[1] - a[1]) : []
      const vote = e.vote?.vote
      return <li key={e.messageId} className={`tlv-tree__event${e.runs.some(live) ? ' is-live' : ''}`}>
        <time>{clock(e.at)}</time>
        <p className="tlv-tree__text">{text(e.messageId)}</p>
        <ul className="tlv-tree__kids">
          <li className={`tlv-tree__route${d ? ' is-warden' : ''}${shadow ? ' is-shadow' : ''}`} title={d?.reason}>
            <span className="tlv-tree__node">{d ? <WardenIcon size={11} /> : <span className="tlv-tree__at">@</span>}</span>
            {d ? <span className="tlv-tree__route-text">
              <b>{SHORT[d.choice.mode ?? ''] ?? ''}{shadow ? ` · ${t('shadow')}` : ''}</b>
              {weighed.map(([a, p], i) => <span key={a} className={chosen.has(a) ? 'is-chosen' : ''}>{i > 0 && <i>›</i>}{a} <small>{p.toFixed(2).replace(/^0/, '')}</small></span>)}
            </span> : <span className="tlv-tree__route-text"><b>{t('mentioned')}</b></span>}
            <ul className="tlv-tree__kids">
              {e.runs.map(r => {
                const a = activity[r.run_id]
                return <li key={r.run_id} className={`tlv-tree__run is-${failed(r) ? 'failed' : r.status}`}>
                  <span className="tlv-tree__node"><Glyph run={r} /></span>
                  <strong>@{name(r)}</strong>
                  <span className="tlv-tree__meta">{r.status === 'pending' ? '' : `${span((live(r) ? now : r.updated_at ?? now) - (r.admitted_at ?? e.at))} · `}{device(r)}</span>
                  {(r.status !== 'completed') && <span className="tlv-tree__what" title={r.detail ?? undefined}>{r.status === 'pending' ? t('queued') : r.status === 'running' ? (a?.open_tools[0]?.title ? t('using {tool}', { tool: a.open_tools[0].title }) : t('working')) : failed(r) ? (r.detail ?? t('failed')) : r.status}</span>}
                </li>
              })}
              {e.passed.map(p => <li key={`p${p.agent}`} className="tlv-tree__run is-passed" title={p.reason}>
                <span className="tlv-tree__node"><span className="tlv-glyph">·</span></span><s>@{p.agent}</s><span className="tlv-tree__what">{t('passed')}</span>
              </li>)}
              {vote && <li className="tlv-tree__run is-verdict">
                <span className="tlv-tree__node"><span className="tlv-glyph">⊢</span></span>
                <span>{vote.groups.length === 1 ? t('all agree') : t('{n} different answers', { n: vote.groups.length })}{vote.posted_by ? ` · ${t('posted @{agent}', { agent: vote.posted_by })}` : ''}</span>
              </li>}
            </ul>
          </li>
        </ul>
      </li>
    })}
  </ol>
}

/** F · Axis: real time runs down the rail. Each agent has its own thin lane
 *  beside it; a run forks off the rail at its message (through the warden's
 *  diamond when the warden routed it), runs down its lane for as long as it
 *  worked, and rejoins the rail where it answered. */
export function Axis({ events, text, device, now }: Ctx) {
  const t = useT()
  if (events.length === 0) return null
  const agents = [...new Set(events.flatMap(e => e.runs.map(name)))].sort()
  const RAIL = 42, LANE0 = 64, LANE_GAP = 17, CARD = LANE0 + LANE_GAP * agents.length + 8
  const lane = (a: string) => LANE0 + LANE_GAP * agents.indexOf(a)
  // Time → y, stretched where cards need room so none overlap.
  const PX_PER_MIN = 9
  const anchors: { t: number; y: number }[] = []
  let y = 30
  events.forEach((e, i) => {
    if (i > 0) y = Math.max(y, anchors[i - 1].y + (e.at - events[i - 1].at) / 60 * PX_PER_MIN)
    anchors.push({ t: e.at, y })
    y += 30 + 19 * (e.runs.length + (e.decided?.decision ? 1 : 0)) + (e.vote ? 19 : 0) + 14
  })
  const endT = now
  const last = anchors[anchors.length - 1]
  anchors.push({ t: Math.max(endT, last.t + 1), y: Math.max(y, last.y + (endT - last.t) / 60 * PX_PER_MIN) })
  const at = (time: number) => {
    if (time <= anchors[0].t) return anchors[0].y
    for (let i = 1; i < anchors.length; i++) {
      const a = anchors[i - 1], b = anchors[i]
      if (time <= b.t) return a.y + (b.y - a.y) * ((time - a.t) / Math.max(1, b.t - a.t))
    }
    return anchors[anchors.length - 1].y
  }
  const height = anchors[anchors.length - 1].y + 16
  const ticks: number[] = []
  for (let s = Math.ceil(events[0].at / 300) * 300; s < endT; s += 300) ticks.push(s)
  const ink = 'var(--fg-obsidian)', amber = 'var(--accent-amber)', slate = 'var(--fg-slate)'
  return <div className="tlv-axis" style={{ height }}>
    <div className="tlv-axis__lanes" style={{ left: LANE0 - 5 }}>
      {agents.map(a => <span key={a} style={{ left: lane(a) - LANE0 }} title={`@${a}`}>{a.slice(0, 2)}</span>)}
    </div>
    <svg className="tlv-axis__svg" width={CARD} height={height} aria-hidden="true">
      {agents.map(a => <line key={a} x1={lane(a)} x2={lane(a)} y1={22} y2={height} stroke={slate} strokeOpacity={0.25} strokeDasharray="1 3" />)}
      <line x1={RAIL} x2={RAIL} y1={22} y2={height} stroke={ink} />
      {ticks.map(s => <g key={s}>
        <line x1={RAIL - 4} x2={RAIL} y1={at(s)} y2={at(s)} stroke={ink} strokeOpacity={0.5} />
        {s % 900 === 0 && anchors.every(a => Math.abs(a.y - at(s)) > 14) && <text x={RAIL - 7} y={at(s) + 3} textAnchor="end" fontSize="8.5" fill={slate} fontFamily="var(--font-mono)">{clock(s)}</text>}
      </g>)}
      {events.map((e, i) => {
        const y0 = anchors[i].y
        const routed = !!e.decided?.decision
        const shadow = e.decided?.phase === 'shadow'
        const forkX = RAIL + 8
        return <g key={e.messageId}>
          {e.runs.map(r => {
            const x = lane(name(r))
            const ys = at(r.admitted_at ?? e.at)
            const ye = at(live(r) ? now : (r.updated_at ?? now))
            const color = failed(r) ? amber : ink
            const dash = r.status === 'pending' ? '2 3' : undefined
            return <g key={r.run_id}>
              <path d={`M${RAIL} ${y0} H${x - 3} Q${x} ${y0} ${x} ${Math.min(ys + 3, y0 + 3)} V${ye}`} fill="none" stroke={color} strokeWidth={r.status === 'running' ? 2 : 1.2} strokeDasharray={dash} />
              {r.status === 'completed' && <path d={`M${x} ${ye} V${ye} Q${x} ${ye + 3} ${x - 3} ${ye + 3} H${RAIL}`} fill="none" stroke={ink} strokeOpacity={0.55} />}
              {r.status === 'completed' && <rect x={RAIL - 2.5} y={ye + 0.5} width={5} height={5} fill={ink} />}
              {failed(r) && <text x={x} y={ye + 8} textAnchor="middle" fontSize="11" fill={amber}>×</text>}
              {r.status === 'running' && <circle cx={x} cy={ye} r={3} fill={ink}><animate attributeName="r" values="2;4;2" dur="1.6s" repeatCount="indefinite" /></circle>}
            </g>
          })}
          {routed && <rect x={forkX - 4} y={y0 - 4} width={8} height={8} transform={`rotate(45 ${forkX} ${y0})`} fill="var(--bg-alabaster, var(--surface-panel))" stroke={ink} strokeDasharray={shadow ? '2 1.5' : undefined} />}
          <rect x={RAIL - 4} y={y0 - 4} width={8} height={8} fill={e.runs.some(live) ? ink : 'var(--bg-alabaster, var(--surface-panel))'} stroke={ink} />
          <text x={RAIL - 8} y={y0 + 3} textAnchor="end" fontSize="9" fill={ink} fontFamily="var(--font-mono)">{clock(e.at)}</text>
        </g>
      })}
    </svg>
    {events.map((e, i) => {
      const d = e.decided?.decision
      const shadow = e.decided?.phase === 'shadow'
      const chosen = new Set(d?.choice.agents ?? [])
      const weighed = d?.p_agent ? Object.entries(d.p_agent).sort((a, b) => b[1] - a[1]).slice(0, 3) : []
      const vote = e.vote?.vote
      return <div key={e.messageId} className="tlv-axis__card" style={{ top: anchors[i].y - 8, left: CARD }}>
        <p className="tlv-axis__text">{text(e.messageId)}</p>
        {d && <p className={`tlv-axis__route${shadow ? ' is-shadow' : ''}`} title={d.reason}>
          <WardenIcon size={9} /><b>{SHORT[d.choice.mode ?? '']}{shadow ? ' · shadow' : ''}</b>
          {weighed.map(([a, p]) => <span key={a} className={chosen.has(a) ? 'is-chosen' : ''}>{a}<small>{p.toFixed(2).replace(/^0/, '')}</small></span>)}
        </p>}
        {e.runs.map(r => <p key={r.run_id} className={`tlv-axis__run is-${failed(r) ? 'failed' : r.status}`}>
          <Glyph run={r} /><strong>@{name(r)}</strong>
          <span>{r.status === 'pending' ? t('queued') : span((live(r) ? now : r.updated_at ?? now) - (r.admitted_at ?? e.at))}{failed(r) ? ` · ${t('failed')}` : ''}</span>
          <span className="tlv-axis__dev">{device(r)}</span>
        </p>)}
        {vote && <p className="tlv-axis__run"><span className="tlv-glyph">⊢</span><span>{vote.groups.length === 1 ? t('all agree') : t('split')} · {t('posted @{agent}', { agent: vote.posted_by ?? '' })}</span></p>}
      </div>
    })}
  </div>
}
