import { useEffect, useState } from 'react'
import { celestialDigest, celestialSvg } from './celestialAvatar'

interface Props {
  /** The user's public key, hex. The same key draws the same avatar in Suzent. */
  userKey: string
  size?: number
  className?: string
  label?: string
}

/** The generated star-chart avatar for a user key, as Suzent draws it. */
export default function IdentityAvatar({ userKey, size = 36, className = '', label }: Props) {
  const [src, setSrc] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    if (!globalThis.crypto?.subtle) return
    void celestialDigest(userKey.trim().toLowerCase()).then(digest => {
      if (!cancelled) setSrc(`data:image/svg+xml;utf8,${encodeURIComponent(celestialSvg(digest))}`)
    }).catch(() => {})
    return () => { cancelled = true }
  }, [userKey])

  return (
    <span className={`identity-avatar ${className}`} style={{ width: size, height: size }}
      role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}>
      {src && <img src={src} alt="" width={size} height={size} />}
    </span>
  )
}
