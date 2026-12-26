import type { CSSProperties } from 'react'
import { resolveUserIdentity, userInitials } from '../lib/userIdentity'

export interface UserAvatarProps {
  /** Canonical owner handle used to resolve their ink. */
  owner: string
  /** Optional display fallback for the initial when `owner` is a placeholder or empty. */
  fallbackName?: string
  inkLight?: string
  inkDark?: string
  sortedOwners?: readonly string[]
  /** Pixel dimension (`30` chat gutter, `24` sidebar footer, `20` roster/mentions). */
  size?: number
  className?: string
}

/** A round tint in the person's own ink (light and dark pair) with their initial. */
export default function UserAvatar({ owner, fallbackName, inkLight, inkDark, sortedOwners, size = 30, className }: UserAvatarProps) {
  const ink = inkLight && inkDark ? { inkLight, inkDark } : resolveUserIdentity(owner || fallbackName || '', sortedOwners)
  return (
    <span
      className={`user-avatar user-avatar--round${className ? ` ${className}` : ''}`}
      style={{ '--user-ink': ink.inkLight, '--user-ink-dark': ink.inkDark, '--user-avatar-size': `${size}px` } as CSSProperties}
      aria-hidden="true"
    >
      <b>{userInitials(fallbackName || owner).slice(0, 1)}</b>
    </span>
  )
}
