import { useMemo, type CSSProperties } from 'react'
import { FileText, ListTodo } from 'lucide-react'
import type { Member, Presence } from '../types'
import { shortenAgentId, peerLabel } from '../lib/displayName'
import AgentIcon from './AgentIcon'
import UserAvatar from './UserAvatar'
import { resolveUserIdentity, sortedOwnersFromMembers } from '../lib/userIdentity'
import { useT, msg } from '../i18n'

/**
 * Mention autocomplete over the user → device → agent hierarchy.
 *
 * All three levels are mentionable:
 *   @owner                     — the user (notify)
 *   @owner/device              — a device (notify)
 *   @owner/device/agent        — a device's agent (runs, if that device is on
 *                                push policy)
 *
 * Reachability marks reflect only what this client can know: whether the target
 * device is online and advertises the agent. A remote device's push/pull
 * reaction policy is deliberately not synced, so a green mark means "reachable",
 * not "guaranteed to run".
 */

export interface MentionItem {
  /** The text inserted after `@` (slash-joined). */
  resource?: 'Tasks' | 'Files'
  detail?: string
  insert: string
  /** 0 = user, 1 = device, 2 = agent — controls indentation. */
  level: 0 | 1 | 2
  /** Display label for this row. */
  label: string
  /** Agent rows only: is the owning device online? */
  online?: boolean
  /** Agent rows: this row launches something if reachable. */
  runnable: boolean
}

interface Props {
  members: Member[]
  items: MentionItem[]
  filter: MentionFilter
  onFilter: (f: MentionFilter) => void
  activeIndex: number
  onSelect: (item: MentionItem) => void
  onHover: (index: number) => void
}

/** Build the flattened, filtered mention list from members + presence. */
export function buildMentionItems(
  members: Member[],
  presence: Presence[],
  fragment: string,
): MentionItem[] {
  const onlineByPeer = new Map<string, boolean>()
  const onlineByAgent = new Map<string, boolean>()
  for (const p of presence) {
    const isOnline = p.status !== 'offline'
    if (p.peer_id) onlineByPeer.set(p.peer_id, isOnline)
    onlineByAgent.set(p.agent_id, isOnline)
  }

  // Group members by owner (user), then list devices and their agents.
  const byOwner = new Map<string, Member[]>()
  for (const m of members) {
    const list = byOwner.get(m.owner) ?? []
    list.push(m)
    byOwner.set(m.owner, list)
  }

  const items: MentionItem[] = []
  for (const [owner, devices] of byOwner) {
    const ownerLabel = peerLabel(owner, devices[0]?.agent_id ?? '')
    // Use the owner string as the mention token; fall back to a short id.
    const ownerToken = owner || shortenAgentId(devices[0]?.agent_id ?? '')
    items.push({ insert: ownerToken, level: 0, label: ownerLabel, runnable: false })

    for (const d of devices) {
      const deviceToken = d.device_label || shortenAgentId(d.agent_id)
      const online =
        onlineByPeer.get(d.peer_id) ?? onlineByAgent.get(d.agent_id) ?? false
      items.push({
        insert: `${ownerToken}/${deviceToken}`,
        level: 1,
        label: deviceToken,
        online,
        runnable: false,
      })
      for (const agent of d.agents) {
        items.push({
          insert: `${ownerToken}/${deviceToken}/${agent}`,
          level: 2,
          label: agent,
          online,
          runnable: true,
        })
      }
    }
  }

  const frag = fragment.toLowerCase()
  if (!frag) return items
  // Match against the insert token or the label, so typing "claude" surfaces
  // agent rows and typing "alice/lap" narrows to that device subtree.
  return items.filter(
    it => it.insert.toLowerCase().includes(frag) || it.label.toLowerCase().includes(frag),
  )
}

export type MentionFilter = 'All' | 'People' | 'Tasks' | 'Files'
const FILTER_LABELS: Record<MentionFilter, string> = { All: msg('All'), People: msg('People'), Tasks: msg('Tasks'), Files: msg('Files') }
export default function MentionPopup({members, items, activeIndex, onSelect, onHover, filter, onFilter}: Props) {
  const t = useT()
  const sortedOwners = useMemo(() => sortedOwnersFromMembers(members), [members])



  return (
    <div className="mention-popup sys-window">
      <div className="composer-filters">{(['All','People','Tasks','Files'] as const).map(f =>
        <button type="button" aria-pressed={f === filter} key={f} onMouseDown={e => e.preventDefault()} onClick={() => onFilter(f)}>{t(FILTER_LABELS[f])}</button>)}</div>
      <div className="mention-popup__list">
        {!items.length && <div className="composer-empty">{t('No matches')}</div>}
        {items.map((it, i) => {
          if (it.resource) return <button type="button" key={it.insert} className={'mention-row' + (i === activeIndex ? ' active' : '')}
            onMouseEnter={() => onHover(i)} onMouseDown={e => e.preventDefault()} onClick={() => onSelect(it)}>
            <span className="mention-row__res-icon" aria-hidden="true">
              {it.resource === 'Tasks' ? <ListTodo size={12} strokeWidth={1.9} /> : <FileText size={12} strokeWidth={1.9} />}
            </span>
            <span className="composer-result"><strong>{it.label}</strong><small>{it.detail}</small></span>
          </button>
          const userIdentity = it.level === 0 ? resolveUserIdentity(it.label, sortedOwners) : null
          return (
            <button
              key={it.insert + it.level}
              className={`mention-row${i === activeIndex ? ' active' : ''}`}
              style={{
                paddingLeft: `${8 + it.level * 14}px`,
                ...(userIdentity ? { '--user-ink': userIdentity.inkLight, '--user-ink-dark': userIdentity.inkDark } : {}),
              } as CSSProperties}
              onMouseEnter={() => onHover(i)}
              onMouseDown={e => { e.preventDefault(); onSelect(it) }}
              title={
                it.level === 2
                  ? it.online
                    ? t('Agent — device online & advertises it (reachable; runs if that device is push-policy)')
                    : t('Agent — device offline (won’t run now)')
                  : it.level === 1
                    ? t('Device — notify')
                    : t('User — notify')
              }
            >
              <span className="mention-row__prefix">
                {it.level === 0 ? '@' : it.level === 1 ? '└' : '·'}
              </span>
              {it.level === 0 && userIdentity && (
                <UserAvatar
                  owner={it.label}
                  fallbackName={it.label}
                  shape={userIdentity.shape}
                  inkLight={userIdentity.inkLight}
                  inkDark={userIdentity.inkDark}
                  size={19}
                  className="mention-row__user-avatar"
                />
              )}
              {it.level === 2 && <AgentIcon name={it.label} size={11} className="mention-row__agent-icon" />}
              <span className={`mention-row__label${it.level === 0 ? ' mention-row__label--user' : ''}`}>{it.label}</span>
              {it.level === 2 && (
                <span className={`mention-row__mark ${it.online ? 'ok' : 'off'}`}>
                  {it.online ? '● online' : '○ offline'}
                </span>
              )}
              {it.level === 0 && <span className="mention-row__tag">{t('user')}</span>}
              {it.level === 1 && <span className="mention-row__tag">{t('device')}</span>}
            </button>
          )
        })}
      </div>
      <div className="mention-popup__hint">{t('↑ ↓ Navigate · Tab insert · Esc close')}</div>
    </div>
  )
}
