import CreateCircleForm from './CreateCircleForm'
import { Fragment, useState, useEffect, useRef, useCallback } from 'react'
import type { Channel } from '../types'
import { Settings, Plus, LogIn, X } from 'lucide-react'
import { useApp } from '../context/AppContext'
import { useChannels } from '../context/ChannelContext'
import { useDm } from '../context/DmContext'
import DirectList from './DirectList'
import ChannelList from './ChannelList'
import { prefetchTranscript } from '../lib/prefetchTranscript'
import { initCircle, enterCircle, getIdentity, type IdentityInfo } from '../api'
import { shortenAgentId } from '../lib/displayName'
import { joinedCircleName } from '../lib/circleName'
import DeviceSettings from './DeviceSettings'
import ThemeToggle from './ThemeToggle'
import type { RitualMode } from './RitualTransition'
import { prefersCalm } from '../lib/halftone'
import RippleText from './ui/RippleText'
import AsciiReel, { ASCII_LOCK_CHEVRON } from './AsciiReel'
import UserAvatar from './UserAvatar'
import { DialogBackdrop, DialogHead } from './ui/Dialog'
import HalftoneButton from './ui/HalftoneButton'
import IdentityAvatar from './identity/IdentityAvatar'
import { identityName } from '../lib/identityName'
import { OPEN_CIRCLE_MODAL, type CircleModalKind } from '../lib/circleModal'
import { useT } from '../i18n'

interface Props {
  onRitual?: (mode: RitualMode, label: string | undefined, circleId: string) => void
  /** Called after opening a channel, so a drawer can close. */
  onNavigate?: () => void
}

type Modal = 'init' | 'enter' | null

/** The channel list as one circle's drawer last showed it. */
interface ShownChannels {
  circleId: string
  channels: Channel[]
  channel: string | null
}

const noop = async () => {}
/** No channel id is this, so no channel row shows as open while the home page is. */
const HOME = '\u0000home'

export default function CircleSidebar({ onRitual, onNavigate }: Props) {
  const t = useT()
  const { circles, activeCircleId, setActiveCircleId, reloadCircles, status } = useApp()
  const { channels, channel, unread, selectChannel, createChannel, archiveChannel, renameChannel, home, openHome } = useChannels()
  const { open: openDm, closeDm } = useDm()
  const activeCircle = circles.find(circle => circle.circle_id === activeCircleId)

  const [modal, setModal] = useState<Modal>(null)
  useEffect(() => {
    const onOpenModal = (event: Event) => {
      const kind = (event as CustomEvent<CircleModalKind>).detail
      if (kind === 'init' || kind === 'enter') {
        setError('')
        setModal(kind)
      }
    }
    window.addEventListener(OPEN_CIRCLE_MODAL, onOpenModal)
    return () => window.removeEventListener(OPEN_CIRCLE_MODAL, onOpenModal)
  }, [])
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [initName, setInitName] = useState('')
  const [initOwner, setInitOwner] = useState('')
  const [enterTarget, setEnterTarget] = useState('')
  const [enterOwner, setEnterOwner] = useState('')
  const [error, setError] = useState('')
  const [identity, setIdentity] = useState<IdentityInfo | null>(null)

  useEffect(() => {
    let cancelled = false
    getIdentity()
      .then(identity => {
        if (cancelled) return
        setIdentity(identity)
        if (identity.user_handle) {
          setInitOwner(owner => owner || identity.user_handle || '')
          setEnterOwner(owner => owner || identity.user_handle || '')
        }
      })
      .catch(() => {})
    return () => { cancelled = true }
  }, [])

  // Channel drawers open and close with a height animation. The drawer a circle
  // is leaving keeps its last list on screen until it has folded away, rather
  // than emptying in one frame and pushing every row below it up.
  const [creatingFor, setCreatingFor] = useState<string | null>(null)
  if (creatingFor && creatingFor !== activeCircleId) setCreatingFor(null)
  const showing: ShownChannels | null = activeCircleId && !activeCircle?.disabled && (channels.length > 0 || creatingFor === activeCircleId)
    ? { circleId: activeCircleId, channels, channel }
    : null
  const [shown, setShown] = useState<ShownChannels | null>(null)
  const [closing, setClosing] = useState<ShownChannels | null>(null)
  if (showing?.circleId !== shown?.circleId) {
    if (shown) setClosing(shown)
    setShown(showing)
  } else if (showing && shown && (showing.channels !== shown.channels || showing.channel !== shown.channel)) {
    setShown(showing)
  }
  const closingId = closing && closing.circleId !== showing?.circleId ? closing.circleId : null
  useEffect(() => {
    if (!closingId) return
    // Fallback for when no transition runs (reduced motion, hidden drawer).
    const timer = window.setTimeout(() => setClosing(null), 320)
    return () => window.clearTimeout(timer)
  }, [closingId])

  const rowRefMap = useRef<Map<string, HTMLButtonElement>>(new Map())
  const highlightRef = useRef<HTMLDivElement | null>(null)
  const highlightTop = useRef<number | null>(null)
  const listRef = useRef<HTMLDivElement | null>(null)
  // Slide the highlight bar on active change. The glyph confirmation animation
  // is CSS-driven so the selected glyph always remains visible in its row.
  useEffect(() => {
    const hl = highlightRef.current
    const list = listRef.current
    if (!hl || !list) return
    const row = activeCircleId ? rowRefMap.current.get(activeCircleId) : null
    if (!row) { hl.style.opacity = '0'; return }
    const listRect = list.getBoundingClientRect()
    const rowRect = row.getBoundingClientRect()
    let top = rowRect.top - listRect.top + list.scrollTop
    // A drawer folding away above the row is about to lift it: aim for where
    // the row ends up, so the highlight and the rows arrive together.
    const folding = list.querySelector<HTMLElement>('.channel-drawer.is-closing')
    if (folding && folding.compareDocumentPosition(row) & Node.DOCUMENT_POSITION_FOLLOWING) {
      // Folded, a drawer is as tall as its inner's padding less its -4px reach.
      const inner = folding.firstElementChild
      const padding = inner && getComputedStyle(inner)
      const foldedHeight = padding ? parseFloat(padding.paddingTop) + parseFloat(padding.paddingBottom) - 4 : 0
      top -= folding.getBoundingClientRect().height - foldedHeight
    }
    // The ink bar stretches towards the new row and lands with the card.
    const last = highlightTop.current
    highlightTop.current = top
    if (last !== null && Math.abs(last - top) > 1 && hl.firstElementChild?.animate && !prefersCalm()) {
      const pull = Math.min(2.4, 1 + Math.abs(top - last) / 90)
      const lead = `${top > last ? 'top' : 'bottom'} center`
      hl.firstElementChild.animate(
        [{ transform: 'none', transformOrigin: lead }, { transform: `scaleY(${pull})`, transformOrigin: lead, offset: 0.35 }, { transform: 'none', transformOrigin: lead }],
        { duration: 280, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
      )
    }
    hl.style.opacity = '1'
    hl.style.transform = `translate3d(0, ${top}px, 0)`
    hl.style.height = `${rowRect.height}px`
  }, [activeCircleId, circles])

  const switchCircle = useCallback((targetId: string) => {
    if (targetId === activeCircleId) return
    setActiveCircleId(targetId)
  }, [activeCircleId, setActiveCircleId])

  const userLabel = identityName(identity) ?? undefined
  const deviceLabel = identity?.device_label?.trim()
  const localIdentityLabel = [userLabel, deviceLabel].filter(Boolean).join('@')
    || (status?.agent_id ? shortenAgentId(status.agent_id) : t('DEVICE SETTINGS'))
  const avatarOwner = userLabel || (status?.agent_id ? shortenAgentId(status.agent_id) : '')

  // Modal handlers
  const handleInit = async () => {
    setError('')
    try {
      const res = await initCircle(initName, initOwner || undefined, 'auto')
      await reloadCircles()
      if (res.circle_id) setActiveCircleId(res.circle_id)
      setModal(null)
      if (res.circle_id) onRitual?.('init', initName, res.circle_id)
      setInitName(''); setInitOwner('')
    } catch (err: any) { setError(err.message) }
  }

  const handleEnter = async (e: React.FormEvent) => {
    e.preventDefault(); setError('')
    try {
      const res = await enterCircle(enterTarget.trim(), enterOwner || undefined)
      await reloadCircles()
      if (res.circle_id) setActiveCircleId(res.circle_id)
      setModal(null)
      if (res.circle_id) onRitual?.('enter', await joinedCircleName(res.circle_id), res.circle_id)
      setEnterTarget(''); setEnterOwner('')
    } catch (err: any) { setError(err.message) }
  }

  return (
    <>
      <aside className="app-circles-sidebar sys-window flex flex-col z-10 overflow-hidden font-mono">
        <div className="section-header">
          <span className="circle-sidebar-brand">
            enoxian
            <span>
              CIRCLES
              <span className="circle-list-count">{String(circles.filter(c => !c.personal).length).padStart(2, '0')}</span>
            </span>
          </span>
          <ThemeToggle className="circle-sidebar-theme" />
        </div>

        <div ref={listRef} className="circle-list">
          {/* Sliding active highlight — moves between rows via CSS transition */}
          <div
            ref={highlightRef}
            className={`circle-list-highlight${activeCircle?.disabled ? ' circle-list-highlight--void' : ''}`}
            style={{ opacity: 0 }}
          ><span /></div>

          {circles.length === 0 && (
            <div className="text-[10px] text-slate p-2">{t('NO CIRCLES')}</div>
          )}
          {circles.map(circle => {
            const isActive = circle.circle_id === activeCircleId
            // Ordinals count the user's Circles; the constellation is not one of them.
            const index = circles.filter(c => !c.personal).indexOf(circle)
            return (
              <Fragment key={circle.circle_id}>
              <div className="circle-title-row">
                <button
                  ref={el => { if (el) rowRefMap.current.set(circle.circle_id, el); else rowRefMap.current.delete(circle.circle_id) }}
                  onClick={() => switchCircle(circle.circle_id)}
                  // Start loading the transcript while the pointer is on its
                  // way to the click, so the switch shows messages at once.
                  onPointerEnter={() => { if (!isActive && !circle.personal && !circle.disabled) void prefetchTranscript(circle.circle_id) }}
                  onFocus={() => { if (!isActive && !circle.personal && !circle.disabled) void prefetchTranscript(circle.circle_id) }}
                  className={`circle-row${isActive ? ' circle-row-active' : ''}${circle.disabled ? ' circle-row--void' : ''}${circle.personal ? ' circle-row--constellation' : ''}`}
                  aria-current={isActive ? 'true' : undefined}
                >
                  {circle.personal ? (
                    <span className="circle-row__mark" aria-hidden="true">
                      <svg className="circle-row__constellation-icon" viewBox="0 0 18 18" width="18" height="18" fill="none" shapeRendering="crispEdges">
                        <rect x="8" y="8" width="2" height="2" fill="currentColor" />
                        <rect x="8" y="5" width="2" height="2" fill="currentColor" opacity="0.45" />
                        <rect x="8" y="11" width="2" height="2" fill="currentColor" opacity="0.45" />
                        <rect x="5" y="8" width="2" height="2" fill="currentColor" opacity="0.45" />
                        <rect x="11" y="8" width="2" height="2" fill="currentColor" opacity="0.45" />
                        <rect x="2" y="12" width="2" height="2" fill="currentColor" opacity="0.8" />
                        <rect x="14" y="4" width="2" height="2" fill="currentColor" opacity="0.8" />
                        <rect x="4" y="3" width="1" height="1" fill="currentColor" opacity="0.45" />
                        <rect x="13" y="13" width="1" height="1" fill="currentColor" opacity="0.45" />
                        <rect x="5" y="11" width="1" height="1" fill="currentColor" opacity="0.3" />
                        <rect x="12" y="6" width="1" height="1" fill="currentColor" opacity="0.3" />
                      </svg>
                    </span>
                  ) : (
                    <span className="circle-row__ordinal" aria-hidden="true">
                      {String(index + 1).padStart(2, '0')}
                    </span>
                  )}
                  <div className="circle-row__copy">
                    <span className="circle-row__name" title={circle.circle_name}><RippleText text={circle.circle_name} active={isActive} /></span>
                    {circle.personal && <span className="circle-row__caption">{t('Only your devices')}</span>}
                    {/* Enabled is the norm; only spell out the exception. */}
                    {circle.disabled && <span className="circle-row__state void">{t('DISABLED')}</span>}
                  </div>
                  <span className="circle-row__marker" aria-hidden="true">
                    {circle.disabled ? '×' : isActive ? <AsciiReel key={circle.circle_id} frames={ASCII_LOCK_CHEVRON} mode="once" /> : ''}
                  </span>
                </button>
                {!circle.disabled && (
                  <button
                    type="button"
                    className="circle-title-row__add"
                    aria-label={t('New channel in {circle}', { circle: circle.circle_name })}
                    aria-expanded={creatingFor === circle.circle_id}
                    title={t('New channel')}
                    onClick={() => {
                      switchCircle(circle.circle_id)
                      setCreatingFor(circle.circle_id)
                    }}
                  >
                    <Plus size={14} aria-hidden="true" />
                  </button>
                )}
              </div>
              {(() => {
                const open = showing?.circleId === circle.circle_id
                const folding = !open && closingId === circle.circle_id
                return (
                  <div
                    className={`channel-drawer${open ? ' is-open' : ''}${folding ? ' is-closing' : ''}`}
                    inert={!open}
                    onTransitionEnd={event => {
                      if (folding && event.target === event.currentTarget) setClosing(null)
                    }}
                  >
                    <div className="channel-drawer__inner">
                      {open && (
                        <ChannelList
                          channels={channels}
                          current={openDm ? undefined : home ? HOME : channel}
                          home={circle.personal ? { open: home, onOpen: () => { openHome(); closeDm(); onNavigate?.() } } : undefined}
                          unread={unread}
                          onSelect={id => { selectChannel(id); closeDm(); onNavigate?.() }}
                          onCreate={async (name, purpose) => { await createChannel(name, purpose); onNavigate?.() }}
                          onCloseCreate={creatingFor === circle.circle_id
                            ? () => setCreatingFor(current => current === circle.circle_id ? null : current)
                            : undefined}
                          onArchive={archiveChannel}
                          onRename={renameChannel}
                        />
                      )}
                      {open && <DirectList circleId={circle.circle_id} onNavigate={onNavigate} />}
                      {folding && closing && (
                        <ChannelList
                          channels={closing.channels}
                          current={closing.channel}
                          unread={{}}
                          onSelect={() => {}}
                          onCreate={noop}
                          onArchive={noop}
                          onRename={noop}
                        />
                      )}
                    </div>
                  </div>
                )
              })()}
              </Fragment>
            )
          })}
        </div>

        <div className="circle-sidebar-actions">
          <button type="button" onClick={() => { setModal('init'); setError('') }}>
            <Plus size={13} strokeWidth={2} aria-hidden="true" />{t('NEW')}
          </button>
          <button type="button" onClick={() => { setModal('enter'); setError('') }}>
            <LogIn size={13} strokeWidth={2} aria-hidden="true" />{t('ENTER')}
          </button>
        </div>

        <button
          className="circle-sidebar-settings"
          onClick={() => setSettingsOpen(true)}
          title={t('Global settings for {name}', { name: localIdentityLabel })}
          aria-label={t('Open global settings')}
        >
          {identity?.user_pubkey_hex ? (
            <IdentityAvatar userKey={identity.user_pubkey_hex} size={28} className="circle-sidebar-settings__avatar" />
          ) : avatarOwner ? (
            <UserAvatar
              owner={avatarOwner}
              fallbackName={avatarOwner}
              size={24}
              className="circle-sidebar-settings__avatar"
            />
          ) : (
            <Settings size={16} strokeWidth={1.75} aria-hidden="true" />
          )}
          <span className="circle-sidebar-settings__identity">
            <strong>{userLabel || localIdentityLabel}</strong>
            <small>{userLabel && deviceLabel ? deviceLabel : t('GLOBAL SETTINGS')}</small>
          </span>
          <Settings size={13} strokeWidth={1.75} className="circle-sidebar-settings__gear" aria-hidden="true" />
        </button>
      </aside>

      {settingsOpen && <DeviceSettings onClose={() => {
        setSettingsOpen(false)
        getIdentity().then(setIdentity).catch(() => {})
      }} />}

      {modal && (
        <DialogBackdrop>
          <div className="ritual-panel sys-window">
            <DialogHead mark="new" />
            <button onClick={() => setModal(null)} className="ritual-panel__close" aria-label={t('Close')}><X size={16} /></button>

            {modal === 'init' && (
              <CreateCircleForm
                name={initName}
                onNameChange={setInitName}
                onCreate={handleInit}
                onBack={() => setModal(null)}
                error={error}
                nameRequired
              />
            )}

            {modal === 'enter' && (
              <form onSubmit={handleEnter} className="ritual-panel__form">
                <div className="ritual-panel__header">{t('ENTER THE CIRCLE')}</div>
                <div className="ritual-panel__body">
                  <div className="ritual-divider" />
                  <label className="ritual-field ritual-field--top">
                    <span className="ritual-label">{t('INVITE LINK')}</span>
                    <textarea
                      className="ritual-input ritual-input--textarea ritual-input--uri"
                      required
                      value={enterTarget}
                      onChange={e => setEnterTarget(e.target.value.trim())}
                      onPaste={e => { e.preventDefault(); setEnterTarget(e.clipboardData.getData('text').trim()) }}
                      placeholder={t('PASTE URI')}
                      autoFocus
                    />
                  </label>
                  {error && <div className="ritual-error">{error}</div>}
                  <div className="ritual-actions">
                    <HalftoneButton type="submit" className="ritual-btn ritual-btn--primary">{t('JOIN')}</HalftoneButton>
                    <button type="button" onClick={() => setModal(null)} className="ritual-btn ritual-btn--secondary">{t('BACK')}</button>
                  </div>
                </div>
              </form>
            )}
          </div>
        </DialogBackdrop>
      )}
    </>
  )
}
