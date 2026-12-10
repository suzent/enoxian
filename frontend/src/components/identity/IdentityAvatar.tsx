import { useEffect, useState } from 'react'
import { celestialDigest, celestialSvg } from './celestialAvatar'

interface Props {
  /** The user's public key, hex. The same key draws the same avatar in Suzent. */
  userKey: string
  size?: number
  className?: string
  label?: string
}

const SUZENT_INK = '#111111'
const SUZENT_CARD = '#FFFDF8'
const SUZENT_ACCENTS = ['#FFE666', '#0066FF', '#A8E6A3', '#FF6B6B', '#C9B8FF']

/**
 * Suzent's drawing in enoxian's ink: the same body, angles and stars, with its
 * colours swapped for theme tokens so it reads as enoxian and follows dark mode.
 */
export function inkCelestialSvg(svg: string): string {
  const swap = (text: string, from: string, to: string) => text.split(from).join(to)
  let out = swap(swap(svg, SUZENT_INK, 'var(--fg-obsidian)'), SUZENT_CARD, 'var(--surface-panel)')
  for (const accent of SUZENT_ACCENTS) out = swap(out, accent, 'var(--surface-panel)')
  return out
}

/** The star-chart avatar for a user key: Suzent's drawing, in enoxian's ink. */
export default function IdentityAvatar({ userKey, size = 36, className = '', label }: Props) {
  const [svg, setSvg] = useState<string | null>(null)

  useEffect(() => {
    let cancelled = false
    if (!globalThis.crypto?.subtle) return
    void celestialDigest(userKey.trim().toLowerCase()).then(digest => {
      // Generated here from a key, never from text a peer wrote.
      if (!cancelled) setSvg(inkCelestialSvg(celestialSvg(digest)))
    }).catch(() => {})
    return () => { cancelled = true }
  }, [userKey])

  return (
    <span className={`identity-avatar ${className}`} style={{ width: size, height: size }}
      role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}
      dangerouslySetInnerHTML={svg ? { __html: svg } : undefined} />
  )
}
