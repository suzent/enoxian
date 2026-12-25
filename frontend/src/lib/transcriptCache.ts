import type { ChatMessage, Member, Presence } from '../types'

/** The last transcript seen for each Circle and channel, kept for this page
 *  load. Switching Circles shows it at once and then fetches only what is
 *  newer, instead of a blank transcript until the whole history arrives.
 *  Hovering a Circle in the sidebar fills it ahead of the click (see
 *  prefetchTranscript.ts). Kept free of the API module so tests can clear it. */
export interface CachedTranscript {
  messages: ChatMessage[]
  members?: Member[]
  presence?: Presence[]
  at: number
}

const MAX_ENTRIES = 16
const entries = new Map<string, CachedTranscript>()

export const transcriptKey = (circleId: string, channel: string | null | undefined) => `${circleId}#${channel ?? ''}`

export function readTranscript(circleId: string, channel: string | null | undefined): CachedTranscript | undefined {
  return entries.get(transcriptKey(circleId, channel))
}

export function storeTranscript(circleId: string, channel: string | null | undefined, patch: Partial<Omit<CachedTranscript, 'at'>>) {
  const key = transcriptKey(circleId, channel)
  const prev = entries.get(key)
  entries.delete(key) // re-insert so the Map's order is least recently used first
  entries.set(key, { messages: [], ...prev, ...patch, at: Date.now() })
  while (entries.size > MAX_ENTRIES) entries.delete(entries.keys().next().value as string)
}

/** For tests. */
export function clearTranscripts() {
  entries.clear()
}
