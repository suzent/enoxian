import { useEffect, useState } from 'react'
import { Lock, Plus, X } from 'lucide-react'
import { getDmTargets } from '../api'
import { conversationShort, conversationTitle, useDm } from '../context/DmContext'
import type { DmTarget } from '../types'
import { useT } from '../i18n'

interface Props {
  circleId: string
  /** Called after a conversation opens, e.g. to close a mobile drawer. */
  onNavigate?: () => void
}

/** The active circle's private conversations, under its channels in the
 *  sidebar, and a way to start one. */
export default function DirectList({ circleId, onNavigate }: Props) {
  const t = useT()
  const { conversations, open, openDm } = useDm()
  const [picking, setPicking] = useState(false)
  const [targets, setTargets] = useState<DmTarget[] | null>(null)
  const [error, setError] = useState<string | null>(null)

  useEffect(() => {
    if (!picking) return
    let cancelled = false
    setError(null)
    getDmTargets(circleId)
      // A person writes to agents; people reach each other in the room.
      .then(data => { if (!cancelled) setTargets(data.agents) })
      .catch(err => { if (!cancelled) setError(err instanceof Error ? err.message : String(err)) })
    return () => { cancelled = true }
  }, [picking, circleId])

  const current = open && 'conversation' in open ? open.conversation : null

  const start = (target: DmTarget) => {
    const existing = conversations.find(c => c.mine && c.with?.key === target.key)
    openDm(existing ? { conversation: existing.id } : { draft: target })
    setPicking(false)
    onNavigate?.()
  }

  return (
    <div className="dm-list">
      <div className="dm-list__head">
        <span>{t('Private')}</span>
        <button
          type="button"
          className="dm-list__add"
          aria-label={t('New private message')}
          aria-expanded={picking}
          title={t('New private message')}
          onClick={() => setPicking(p => !p)}
        >
          {picking ? <X size={12} aria-hidden="true" /> : <Plus size={12} aria-hidden="true" />}
        </button>
      </div>

      {picking && (
        <div className="dm-picker" role="listbox" aria-label={t('Who to write to')}>
          {error && <span className="dm-picker__note" role="alert">{error}</span>}
          {!error && targets === null && <span className="dm-picker__note">{t('Loading…')}</span>}
          {targets?.length === 0 && <span className="dm-picker__note">{t('No agents in this circle yet.')}</span>}
          {targets?.map(target => (
            <button
              key={target.key}
              type="button"
              role="option"
              aria-selected={false}
              className="dm-picker__option"
              disabled={!target.reachable}
              title={target.reachable ? undefined : t("Their device can't receive private messages yet: it needs a newer enoxian and an identity.")}
              onClick={() => start(target)}
            >
              <span className="dm-picker__kind" aria-hidden="true">{target.kind === 'agent' ? '@' : '·'}</span>
              <span className="dm-picker__name">
                {target.short ?? target.label}
                {target.device && !target.here && <span className="dm-row__device">{target.device}</span>}
              </span>
              {target.here && <span className="dm-picker__tag">{t('this device')}</span>}
            </button>
          ))}
        </div>
      )}

      <ul className="channel-list__items" aria-label={t('Private conversations')}>
        {conversations.map(c => {
          const selected = c.id === current
          const count = selected ? 0 : c.unread
          const short = conversationShort(c)
          return (
            <li key={c.id} className={`channel-row dm-row${selected ? ' is-current' : ''}${count > 0 ? ' has-unread' : ''}${c.mine ? '' : ' is-watching'}`}>
              <button
                type="button"
                className="channel-row__select"
                aria-current={selected ? 'true' : undefined}
                title={c.mine ? conversationTitle(c) : `${conversationTitle(c)} · ${t("Your agent's private conversation. You can read it as its owner.")}`}
                onClick={() => { openDm({ conversation: c.id }); onNavigate?.() }}
              >
                <span className="channel-row__hash" aria-hidden="true"><Lock size={9} strokeWidth={2.25} /></span>
                <span className="channel-row__name">
                  {short.name}
                  {short.device && <span className="dm-row__device">{short.device}</span>}
                </span>
                {count > 0 && <span className="channel-row__count" aria-label={t('{n} unread', { n: count })}>{count > 99 ? '99+' : count}</span>}
              </button>
            </li>
          )
        })}
      </ul>
    </div>
  )
}
