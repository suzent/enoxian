import { useEffect, useRef, useState } from 'react'
import { celestialDigest } from './celestialAvatar'
import { drawIdentityMark } from '../../lib/identityMark'

interface Props {
  /** The user's public key, hex. The same key picks the same body as Suzent's avatar. */
  userKey: string
  size?: number
  className?: string
  label?: string
}

/**
 * A person's mark: the celestial body Suzent's avatar draws for this key, in
 * the dotted ink Circle marks use. Re-inks when the theme changes.
 */
export default function IdentityAvatar({ userKey, size = 36, className = '', label }: Props) {
  const ref = useRef<HTMLCanvasElement>(null)
  const [digest, setDigest] = useState<Uint8Array | null>(null)
  const [theme, setTheme] = useState(0)
  const [hovered, setHovered] = useState(false)
  const turn = useRef(0)

  useEffect(() => {
    let cancelled = false
    if (!globalThis.crypto?.subtle) return
    void celestialDigest(userKey.trim().toLowerCase())
      .then(next => { if (!cancelled) setDigest(next) }).catch(() => {})
    return () => { cancelled = true }
  }, [userKey])

  // The ink is a theme token, so redraw when the theme or system scheme flips.
  useEffect(() => {
    const bump = () => setTheme(n => n + 1)
    const observer = new MutationObserver(bump)
    observer.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] })
    const media = window.matchMedia?.('(prefers-color-scheme: dark)')
    media?.addEventListener?.('change', bump)
    return () => { observer.disconnect(); media?.removeEventListener?.('change', bump) }
  }, [])

  // Like a Circle mark, it moves only while pointed at, then eases back to rest;
  // idle and reduced-motion marks are drawn once, with no loop.
  useEffect(() => {
    const canvas = ref.current
    const ctx = canvas?.getContext('2d')
    if (!canvas || !ctx || !digest) return
    const still = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
    const dpr = Math.min(window.devicePixelRatio || 1, 2)
    canvas.width = canvas.height = Math.round(size * dpr)
    const color = getComputedStyle(canvas).color || '#0a0a0a'
    let raf = 0, last = 0
    const draw = (now: number) => {
      const delta = last ? Math.min((now - last) / 1000, .1) : 0
      last = now
      if (still) turn.current = 0
      else if (hovered) turn.current += delta * 1.1
      else turn.current *= Math.exp(-delta * 6)
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
      ctx.clearRect(0, 0, size, size)
      drawIdentityMark(ctx, size / 2, size / 2, size / 2, digest, color, turn.current)
      if (!still && (hovered || Math.abs(turn.current) > .002)) raf = requestAnimationFrame(draw)
      else if (!hovered) turn.current = 0
    }
    raf = requestAnimationFrame(draw)
    return () => cancelAnimationFrame(raf)
  }, [digest, size, theme, hovered])

  return (
    <span className={`identity-avatar ${className}`} style={{ width: size, height: size }}
      role={label ? 'img' : undefined} aria-label={label} aria-hidden={label ? undefined : true}
      onPointerEnter={() => setHovered(true)} onPointerLeave={() => setHovered(false)}>
      <canvas ref={ref} style={{ width: size, height: size }} />
    </span>
  )
}
