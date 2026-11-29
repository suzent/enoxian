import type { UserShape } from '../lib/userIdentity'

/**
 * Crisp 9×9 inline geometric sigil for a user identity, rendered in `currentColor`
 * so light/dark mineral ink CSS variables apply cleanly across platforms without
 * OS Unicode glyph metric differences.
 */
export default function UserSigil({ shape, size = 9, className }: {
  shape: UserShape
  size?: number
  className?: string
}) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 10 10"
      fill="none"
      className={`user-sigil${className ? ` ${className}` : ''}`}
      data-shape={shape}
      aria-hidden="true"
    >
      {shape === 'diamond' && <path d="M5 0.8 9.2 5 5 9.2 0.8 5Z" fill="currentColor" />}
      {shape === 'triangle-up' && <path d="M5 1.1 9.1 8.6H0.9Z" fill="currentColor" />}
      {shape === 'square' && <rect x="1.5" y="1.5" width="7" height="7" fill="currentColor" />}
      {shape === 'circle' && <circle cx="5" cy="5" r="3.7" fill="currentColor" />}
      {shape === 'triangle-down' && <path d="M0.9 1.4H9.1L5 8.9Z" fill="currentColor" />}
      {shape === 'diamond-hollow' && <path d="M5 1.3 8.7 5 5 8.7 1.3 5Z" stroke="currentColor" strokeWidth="1.45" />}
      {shape === 'square-hollow' && <rect x="1.8" y="1.8" width="6.4" height="6.4" stroke="currentColor" strokeWidth="1.45" />}
      {shape === 'circle-hollow' && <circle cx="5" cy="5" r="3.3" stroke="currentColor" strokeWidth="1.45" />}
      {shape === 'cross' && <path d="M3.8 1.2h2.4v2.6h2.6v2.4H6.2v2.6H3.8V6.2H1.2V3.8h2.6Z" fill="currentColor" />}
      {shape === 'hexagon' && <path d="M5 0.9 8.7 3v4L5 9.1 1.3 7V3Z" fill="currentColor" />}
    </svg>
  )
}
