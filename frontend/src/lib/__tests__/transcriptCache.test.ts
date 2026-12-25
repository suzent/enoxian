import { beforeEach, describe, expect, it, vi } from 'vitest'

const getChat = vi.fn()
vi.mock('../../api', () => ({ getChat: (...args: unknown[]) => getChat(...args) }))
const { clearTranscripts, readTranscript, storeTranscript } = await import('../transcriptCache')
const { prefetchTranscript } = await import('../prefetchTranscript')

const msg = (id: string, ts: number) => ({ id, ts, text: id }) as never

describe('transcript cache', () => {
  beforeEach(() => { clearTranscripts(); getChat.mockReset() })

  it('keeps each Circle and channel apart', () => {
    storeTranscript('a', null, { messages: [msg('1', 1)] })
    storeTranscript('a', 'design', { messages: [msg('2', 2)] })
    expect(readTranscript('a', null)?.messages.map(m => (m as { id: string }).id)).toEqual(['1'])
    expect(readTranscript('a', 'design')?.messages.map(m => (m as { id: string }).id)).toEqual(['2'])
    expect(readTranscript('b', null)).toBeUndefined()
  })

  it('prefetches once while fresh, sharing a request already running', async () => {
    getChat.mockResolvedValue([msg('1', 1)])
    await Promise.all([prefetchTranscript('a'), prefetchTranscript('a')])
    await prefetchTranscript('a')
    expect(getChat).toHaveBeenCalledTimes(1)
    expect(readTranscript('a', null)?.messages).toHaveLength(1)
  })

  it('forgets the least recently used Circle past its limit', () => {
    for (let i = 0; i < 17; i++) storeTranscript(`c${i}`, null, { messages: [] })
    expect(readTranscript('c0', null)).toBeUndefined()
    expect(readTranscript('c16', null)).toBeDefined()
  })
})
