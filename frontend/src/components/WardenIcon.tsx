/**
 * Enoxian Warden mark — an architectural scrying eye / sentinel diamond
 * echoing the split monolith's central iris (`logo.svg`) and Seraphic astrolabe.
 * Drawn in `currentColor` with `aria-hidden="true"` so accessible labels stay clean.
 */
export default function WardenIcon({ size = 12, className }: { size?: number; className?: string }) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      className={`warden-icon${className ? ` ${className}` : ''}`}
      aria-hidden="true"
    >
      <path
        d="M1.5 8 8 3 14.5 8 8 13Z"
        stroke="currentColor"
        strokeWidth="1.35"
        strokeLinejoin="miter"
      />
      <path
        d="M8 1.2V3M8 13v1.8"
        stroke="currentColor"
        strokeWidth="1.25"
        strokeLinecap="square"
      />
      <circle cx="8" cy="8" r="1.75" fill="currentColor" />
    </svg>
  )
}
