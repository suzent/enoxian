import { useEffect, useState } from 'react'
import { Bot } from 'lucide-react'
import * as api from '../api'

/**
 * An agent's logo from the ACP Registry (or built-in binary icons like Suzent),
 * falling back to the generic bot when it has none.
 *
 * Registry icons are single-colour SVGs drawn in `currentColor`. As an `<img>`
 * that colour cannot reach them (they render black whatever the theme), so the
 * icon is a CSS mask over a `currentColor` box: it takes the text colour of
 * wherever it sits, like the lucide icons around it. The SVG is never put into
 * the page as markup.
 */

let index: Promise<Record<string, string>> | null = null
/** Per registry id: whether its icon loaded. A mask whose image fails hides
 *  the box entirely, so an icon is shown only once it is known to load. */
const loaded = new Map<string, Promise<boolean>>()

export function resolveAgentIconUrl(id: string): string {
  try {
    if (typeof api.agentIconUrl === 'function') return api.agentIconUrl(id)
  } catch {
    // Partial `vi.mock('../../api')` in unit tests throws on unmocked exports.
  }
  return `/api/agent-icons/${encodeURIComponent(id)}.svg`
}

/**
 * Extract the bare agent handle from chat/routing labels such as:
 * `@Claude`, `suzent on macbook-pro`, `suzy/macbook-pro/claude`,
 * `@codex · jessair`, `~ambient:suzent`, or `suzent (on suzy/jessair)`.
 */
export function normalizeAgentHandle(name: string): string {
  const rhs = name.includes('›') ? name.split('›').pop()! : name
  const cleaned = rhs
    .trim()
    .replace(/^@/, '')
    .replace(/^~ambient:/, '')
    .replace(/\s*\(on\s+.+\)$/i, '')
    .replace(/\s+on\s+.+$/i, '')
    .replace(/\s*·\s*.+$/, '')
    .trim()
  const slashParts = cleaned.split('/').filter(Boolean)
  const bare = slashParts.length > 0 ? slashParts[slashParts.length - 1] : cleaned
  return bare.split(':')[0].trim().toLowerCase()
}

function iconIndex(): Promise<Record<string, string>> {
  let fetchIcons: typeof api.getAgentIcons | undefined
  try {
    if (typeof api.getAgentIcons === 'function') fetchIcons = api.getAgentIcons
  } catch {
    return Promise.resolve({})
  }
  if (!fetchIcons) return Promise.resolve({})
  index ??= fetchIcons().then(r => r.icons ?? {}, () => {
    // An older daemon, or none yet: bots for now, and ask again in a minute
    // rather than on every icon that mounts.
    window.setTimeout(() => { index = null }, 60_000)
    return {}
  })
  return index
}

function preload(id: string): Promise<boolean> {
  let done = loaded.get(id)
  if (!done) {
    done = new Promise<boolean>(resolve => {
      const img = new Image()
      img.onload = () => resolve(true)
      img.onerror = () => { loaded.delete(id); resolve(false) }
      img.src = resolveAgentIconUrl(id)
    })
    loaded.set(id, done)
  }
  return done
}

/** Which registry id `name` shows, once known; `id` skips the lookup. */
export function useAgentIconId(name: string, id?: string): string | null {
  const [shown, setShown] = useState<string | null>(null)
  useEffect(() => {
    let live = true
    const key = normalizeAgentHandle(name)
    const pick = id
      ? Promise.resolve(id)
      : key
        ? iconIndex().then(icons => icons[key] ?? null)
        : Promise.resolve(null)
    pick
      .then(found => (found ? preload(found).then(ok => (ok ? found : null)) : null))
      .then(found => { if (live) setShown(found) })
    return () => { live = false }
  }, [name, id])
  return shown
}

export default function AgentIcon({ name, id, size = 12, className }: {
  /** The agent's chat handle, with or without `@` or device suffix. */
  name: string
  /** A registry entry id, when the caller already knows it. */
  id?: string
  size?: number
  className?: string
}) {
  const icon = useAgentIconId(name, id)
  if (!icon) return <Bot size={size} className={className} aria-hidden="true" />
  const url = `url("${resolveAgentIconUrl(icon)}")`
  return (
    <span
      className={`agent-icon${className ? ` ${className}` : ''}`}
      aria-hidden="true"
      data-icon={icon}
      style={{ width: size, height: size, maskImage: url, WebkitMaskImage: url }}
    />
  )
}
