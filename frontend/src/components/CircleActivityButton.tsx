import { useState } from 'react'
import { circleFamily } from '../lib/circleIdentity'
import CircleGlyph from './CircleGlyph'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'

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
  const family = circleFamily(circleId)
  const [focused, setFocused] = useState(false)
  const active = !voided && (working > 0 || typing > 0)
  const label = voided ? 'DISABLED' : working > 0 ? `${working} WORKING` : typing > 0 ? `${typing} TYPING` : 'Activity'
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
      <button
      type="button"
      className={`circle-activity-button${active ? ' is-active' : ''}${selected ? ' is-selected' : ''}`}
      aria-pressed={selected}
      onClick={() => { onRead?.(); onOpen() }}
      onFocus={() => setFocused(true)}
      onBlur={() => setFocused(false)}
      aria-label={`View activity for ${name}`}
      title="Open agent activity"
    >
      {active
        ? <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
        : <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.6" aria-hidden="true"><path d="M2 12h5l3-7 4 14 3-7h5" /></svg>}
      <span className="circle-activity-button__label">{label}</span>
    </button>
    <span className="sr-only" role="status">{unread ? 'New messages' : ''}</span>
    </div>
  )
}
