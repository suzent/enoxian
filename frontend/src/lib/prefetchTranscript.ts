import { getChat } from '../api'
import { readTranscript, storeTranscript, transcriptKey } from './transcriptCache'

const PREFETCH_FRESH_MS = 30_000
const inFlight = new Map<string, Promise<void>>()

/** Fetch a transcript into the cache unless a fresh copy is already there. */
export function prefetchTranscript(circleId: string, channel: string | null = null): Promise<void> {
  const key = transcriptKey(circleId, channel)
  const cached = readTranscript(circleId, channel)
  if (cached && Date.now() - cached.at < PREFETCH_FRESH_MS) return Promise.resolve()
  const running = inFlight.get(key)
  if (running) return running
  const job = getChat(circleId, undefined, channel)
    .then(messages => {
      const now = readTranscript(circleId, channel)
      if (!now || now.messages.length <= messages.length) storeTranscript(circleId, channel, { messages })
    })
    .catch(() => {})
    .finally(() => { inFlight.delete(key) })
  inFlight.set(key, job)
  return job
}

/** The prefetch still running for this transcript, if any. */
export function pendingTranscript(circleId: string, channel: string | null | undefined): Promise<void> | undefined {
  return inFlight.get(transcriptKey(circleId, channel))
}
