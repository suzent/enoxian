import type { CSSProperties } from 'react'
import { resolveUserIdentity, userInitials, type UserShape } from '../lib/userIdentity'

export interface UserAvatarProps {
  /** Canonical owner handle used to deterministically resolve `(shape, ink)`. */
  owner: string
  /** Optional display fallback for initials when `owner` is a placeholder or empty. */
  fallbackName?: string
  shape?: UserShape
  inkLight?: string
  inkDark?: string
  sortedOwners?: readonly string[]
  /** Pixel dimension (`30` chat gutter, `24` sidebar footer, `20` roster/mentions). */
  size?: number
  className?: string
}

/**
 * Shaped geometric contour avatar (`Option B`):
 * - Outer silhouette encodes the user's deterministic `UserShape` (`10` shapes;
 *   solid variants carry a `10%` mineral-ink wash, hollow variants use a paper
 *   fill with a crisp architectural dashed contour).
 * - Palette uses the user's deterministic `MineralInk` (`9` paired light/dark inks).
 * - Center monogram shows `1–2` uppercase/CJK initials (`SU`, `NS`, `池`).
 */
export default function UserAvatar({
  owner,
  fallbackName,
  shape: shapeProp,
  inkLight: inkLightProp,
  inkDark: inkDarkProp,
  sortedOwners,
  size = 30,
  className,
}: UserAvatarProps) {
  const resolved = shapeProp && inkLightProp && inkDarkProp
    ? { shape: shapeProp, inkLight: inkLightProp, inkDark: inkDarkProp }
    : resolveUserIdentity(owner || fallbackName || '', sortedOwners)

  const { shape, inkLight, inkDark } = resolved
  const initials = userInitials(fallbackName || owner)
  const isHollow = shape.endsWith('-hollow')
  const textOffsetClass = shape === 'triangle-up'
    ? ' user-avatar__initials--tri-up'
    : shape === 'triangle-down'
      ? ' user-avatar__initials--tri-down'
      : ''

  return (
    <span
      className={`user-avatar${isHollow ? ' user-avatar--hollow' : ''}${className ? ` ${className}` : ''}`}
      data-shape={shape}
      style={{
        '--user-ink': inkLight,
        '--user-ink-dark': inkDark,
        '--user-avatar-size': `${size}px`,
      } as CSSProperties}
      aria-hidden="true"
    >
      <svg
        viewBox="0 0 32 32"
        fill="none"
        className="user-avatar__frame"
      >
        {shape === 'diamond' && (
          <path d="M16 1.8 30.2 16 16 30.2 1.8 16Z" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} strokeLinejoin="round" />
        )}
        {shape === 'triangle-up' && (
          <path d="M14.2 2.4h3.6L30.4 27.6H1.6Z" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} strokeLinejoin="round" />
        )}
        {shape === 'square' && (
          <rect x="3.5" y="3.5" width="25" height="25" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} />
        )}
        {shape === 'circle' && (
          <circle cx="16" cy="16" r="13.2" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} />
        )}
        {shape === 'triangle-down' && (
          <path d="M1.6 4.4h28.8L17.8 29.6h-3.6Z" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} strokeLinejoin="round" />
        )}
        {shape === 'diamond-hollow' && (
          <path d="M16 2 30 16 16 30 2 16Z" className="user-avatar__hollow-fill" stroke="currentColor" strokeWidth={1.55} strokeDasharray="3.2 2" strokeLinejoin="round" />
        )}
        {shape === 'square-hollow' && (
          <rect x="3.8" y="3.8" width="24.4" height="24.4" className="user-avatar__hollow-fill" stroke="currentColor" strokeWidth={1.55} strokeDasharray="3.2 2" />
        )}
        {shape === 'circle-hollow' && (
          <circle cx="16" cy="16" r="13" className="user-avatar__hollow-fill" stroke="currentColor" strokeWidth={1.55} strokeDasharray="3.2 2" />
        )}
        {shape === 'cross' && (
          <path d="M9.6 2.5h12.8v7.1h7.1v12.8h-7.1v7.1H9.6v-7.1H2.5V9.6h7.1Z" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} strokeLinejoin="round" />
        )}
        {shape === 'hexagon' && (
          <path d="M16 2 28.5 9.2v13.6L16 30 3.5 22.8V9.2Z" fill="currentColor" fillOpacity={0.1} stroke="currentColor" strokeWidth={1.55} strokeLinejoin="round" />
        )}
      </svg>
      <span className={`user-avatar__initials${textOffsetClass}`}>{initials}</span>
    </span>
  )
}
