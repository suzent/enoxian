import { useState } from 'react'
import { Archive, Check, Pencil, X } from 'lucide-react'
import type { Channel } from '../types'
import { channelKey } from '../context/ChannelContext'
import RippleText from './ui/RippleText'
import AsciiReel, { ASCII_LOCK_HASH } from './AsciiReel'
import { useT } from '../i18n'

interface Props {
  channels: Channel[]
  /** The open channel; `undefined` when none is (a private conversation is). */
  current: string | null | undefined
  /** Messages in each channel this viewer has not opened, by `channelKey`. */
  unread: Record<string, number>
  onSelect: (id: string | null) => void
  onCreate: (name: string, purpose: string) => Promise<void>
  onCloseCreate?: () => void
  onArchive: (id: string) => Promise<void>
  onRename: (id: string, name: string) => Promise<void>
  /** My constellation's home page, listed above the channels. */
  home?: { open: boolean; onOpen: () => void }
}

const errorText = (err: unknown) => (err instanceof Error ? err.message : String(err))

/** The active circle's topic channels, nested under its row in the sidebar.
 *  `#general` always comes first and cannot be renamed or archived. */
export default function ChannelList({ channels, current, unread, onSelect, onCreate, onCloseCreate, onArchive, onRename, home }: Props) {
  const t = useT()
  const [name, setName] = useState('')
  const [error, setError] = useState<string | null>(null)
  const [busy, setBusy] = useState(false)
  // The channel being renamed in place, and its draft name.
  const [renaming, setRenaming] = useState<{ id: string; value: string; error: string | null } | null>(null)
  // An archived channel stays listed only while it is open.
  const listed = channels.filter(c => !c.archived || c.id === current)

  const close = () => {
    onCloseCreate?.()
    setName('')
    setError(null)
  }

  const submit = async () => {
    if (!name.trim() || busy) return
    setBusy(true)
    setError(null)
    try {
      await onCreate(name.trim(), '')
      close()
    } catch (err) {
      setError(errorText(err))
    } finally {
      setBusy(false)
    }
  }

  const startRename = (c: Channel) => {
    if (c.id === null || c.archived) return
    setRenaming({ id: c.id, value: c.name, error: null })
  }

  const commitRename = async (original: string) => {
    if (!renaming || busy) return
    const next = renaming.value.trim().replace(/^#/, '')
    if (!next || next === original) { setRenaming(null); return }
    setBusy(true)
    try {
      await onRename(renaming.id, next)
      setRenaming(null)
    } catch (err) {
      setRenaming(r => (r ? { ...r, error: errorText(err) } : r))
    } finally {
      setBusy(false)
    }
  }

  return (
    <div className="channel-list">
      <ul className="channel-list__items" aria-label={t('Channels')}>
        {home && (
          <li className={`channel-row channel-row--home${home.open ? ' is-current' : ''}`}>
            <button
              type="button"
              className="channel-row__select"
              aria-current={home.open ? 'true' : undefined}
              onClick={home.onOpen}
            >
              <span className="channel-row__hash" aria-hidden="true">✧</span>
              <span className="channel-row__name">{t('Star map')}</span>
            </button>
          </li>
        )}
        {listed.map(c => {
          const key = channelKey(c.id)
          const selected = c.id === current
          const count = selected ? 0 : unread[key] ?? 0
          const editable = c.id !== null && !c.archived
          if (renaming && renaming.id === c.id) {
            return (
              <li key={key} className="channel-row is-renaming">
                <form
                  className="channel-rename"
                  onSubmit={event => { event.preventDefault(); void commitRename(c.name) }}
                >
                  <span className="channel-row__hash" aria-hidden="true">#</span>
                  <input
                    autoFocus
                    aria-label={t('Rename #{name}', { name: c.name })}
                    value={renaming.value}
                    maxLength={33}
                    spellCheck={false}
                    onFocus={event => event.currentTarget.select()}
                    onChange={event => setRenaming({ ...renaming, value: event.target.value, error: null })}
                    onKeyDown={event => { if (event.key === 'Escape') { event.preventDefault(); setRenaming(null) } }}
                    onBlur={() => { if (!busy) setRenaming(null) }}
                  />
                  <span className="channel-rename__hint" aria-hidden="true">↵</span>
                </form>
                {renaming.error && <span className="channel-rename__error" role="alert">{renaming.error}</span>}
              </li>
            )
          }
          return (
            <li key={key || 'general'} className={`channel-row${selected ? ' is-current' : ''}${count > 0 ? ' has-unread' : ''}${c.archived ? ' is-archived' : ''}${editable ? ' is-editable' : ''}`}>
              <button
                type="button"
                className="channel-row__select"
                aria-current={selected ? 'true' : undefined}
                title={c.purpose || undefined}
                onClick={() => onSelect(c.id)}
                onDoubleClick={() => startRename(c)}
              >
                <span className="channel-row__hash" aria-hidden="true">
                  {selected ? <AsciiReel key={key || 'general'} frames={ASCII_LOCK_HASH} mode="once" durationMs={160} /> : '#'}
                </span>
                <span className="channel-row__name"><RippleText text={c.name} active={selected} arriving /></span>
                {c.archived && <span className="channel-row__tag">{t('archived')}</span>}
                {count > 0 && <span className="channel-row__count" aria-label={`${count} unread`}>{count > 99 ? '99+' : count}</span>}
              </button>
              {editable && (
                <span className="channel-row__tools">
                  <button
                    type="button"
                    aria-label={t('Rename #{name}', { name: c.name })}
                    title={t('Rename')}
                    onClick={() => startRename(c)}
                  >
                    <Pencil size={11} strokeWidth={1.75} aria-hidden="true" />
                  </button>
                  <button
                    type="button"
                    aria-label={t('Archive #{name}', { name: c.name })}
                    title={t('Archive')}
                    onClick={() => { void onArchive(c.id!).catch(() => {}) }}
                  >
                    <Archive size={11} strokeWidth={1.75} aria-hidden="true" />
                  </button>
                </span>
              )}
            </li>
          )
        })}
      </ul>

      {onCloseCreate && (
        <form
          className="channel-form"
          onSubmit={event => { event.preventDefault(); void submit() }}
          onKeyDown={event => { if (event.key === 'Escape') close() }}
        >
          <label className="channel-form__name">
            <span aria-hidden="true">#</span>
            <input
              autoFocus
              aria-label={t('Channel name')}
              placeholder={t('name')}
              value={name}
              maxLength={33}
              spellCheck={false}
              onChange={event => setName(event.target.value)}
            />
          </label>
          <div className="channel-form__actions">
            <button type="button" className="channel-form__cancel" aria-label={t('Cancel')} title={t('Cancel')} onClick={close}>
              <X size={13} aria-hidden="true" />
            </button>
            <button type="submit" className="channel-form__create" aria-label={t('Create')} title={t('Create channel')} disabled={busy || !name.trim()}>
              <Check size={13} aria-hidden="true" />
            </button>
          </div>
          {error && <span className="channel-form__error" role="alert">{error}</span>}
        </form>
      )}
    </div>
  )
}
