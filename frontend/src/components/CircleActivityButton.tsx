import { useState } from 'react'
import { circleFamily } from '../lib/circleIdentity'
import CircleGlyph from './CircleGlyph'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import HalftoneButton from './ui/HalftoneButton'
import { useT } from '../i18n'

interface Props {
  circleId?: string
  unread?: boolean
  onRead?: () => void
  name: string
  size: number
  working: number
  typing: number
  voided?: boolean
  selected?: boolean
  onOpen: () => void
  /** The open channel, shown after the name; omitted for #general. */
  channel?: { name: string; purpose?: string } | null
}

/** A quiet identity mark that becomes a shortcut to real Circle activity. */
export default function CircleActivityButton({ name, circleId=name, unread, onRead, size, working, typing, voided, selected, onOpen, channel }: Props) {
  const t = useT()
  const family = circleFamily(circleId)
  const [focused, setFocused] = useState(false)
  const active = !voided && (working > 0 || typing > 0)
  const label = voided ? t('DISABLED') : working > 0 ? t('{n} WORKING', { n: working }) : typing > 0 ? t('{n} TYPING', { n: typing }) : t('Activity')
  return (
    <div className="circle-identity-control">
      <span data-circle-dock aria-hidden="true">
        <CircleGlyph circleId={circleId} family={family} unread={unread} name={name} size={size} voided={voided} active={active} engaged={focused} />
      </span>
      <span className="circle-activity-button__name" title={channel ? `${name} / #${channel.name}${channel.purpose ? ` — ${channel.purpose}` : ''}` : name}>
        {name}
        {channel && (
          <span className="active-channel">
            <span className="active-channel__slash" aria-hidden="true">/</span>
            #{channel.name}
            {channel.purpose && <span className="active-channel__purpose">{channel.purpose}</span>}
          </span>
        )}
      </span>
      <HalftoneButton
      frame
      dots={active}
      className={`circle-activity-button${active ? ' is-active' : ''}${selected ? ' is-selected' : ''}`}
      aria-pressed={selected}
      onClick={() => { onRead?.(); onOpen() }}
      // Keyboard focus animates the mark like hover does. A mouse click also
      // focuses the button, and the mark kept animating until focus moved.
      onFocus={event => setFocused(event.currentTarget.matches(':focus-visible'))}
      onBlur={() => setFocused(false)}
      aria-label={t('View activity for {name}', { name })}
      title={t('Open agent activity')}
    >
      {active
        ? <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
        : <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M2 12h5l3-7 4 14 3-7h5" /></svg>}
      <span className="circle-activity-button__label">{label}</span>
    </HalftoneButton>
    <span className="sr-only" role="status">{unread ? t('New messages') : ''}</span>
    </div>
  )
}
