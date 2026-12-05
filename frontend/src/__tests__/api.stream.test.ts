import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { chatStream, eventStream } from '../api'

class FakeEventSource {
  static readonly CONNECTING = 0
  static readonly OPEN = 1
  static readonly CLOSED = 2
  static instances: FakeEventSource[] = []

  readonly url: string
  readonly withCredentials = false
  readyState = FakeEventSource.CONNECTING
  closed = false
  private listeners = new Map<string, Set<EventListener>>()

  constructor(url: string) {
    this.url = url
    FakeEventSource.instances.push(this)
  }

  addEventListener(type: string, listener: EventListener) {
    const set = this.listeners.get(type) ?? new Set()
    set.add(listener)
    this.listeners.set(type, set)
  }

  removeEventListener(type: string, listener: EventListener) {
    this.listeners.get(type)?.delete(listener)
  }

  emit(type: string, event: Event) {
    if (type === 'open') this.readyState = FakeEventSource.OPEN
    for (const fn of [...(this.listeners.get(type) ?? [])]) {
      fn(event)
    }
  }

  close() {
    this.closed = true
    this.readyState = FakeEventSource.CLOSED
  }
}

describe('shared circle SSE stream', () => {
  const originalEventSource = globalThis.EventSource

  beforeEach(() => {
    FakeEventSource.instances = []
    ;(globalThis as unknown as { EventSource: unknown }).EventSource = FakeEventSource
  })

  afterEach(() => {
    ;(globalThis as unknown as { EventSource: unknown }).EventSource = originalEventSource
  })

  it('multiplexes AppContext, RightPanel, and ChatPanel onto one EventSource per circle', async () => {
    const s1 = eventStream('circle-1')
    const s2 = eventStream('circle-1')
    const s3 = chatStream('circle-1')

    expect(FakeEventSource.instances).toHaveLength(1)
    expect(FakeEventSource.instances[0].url).toContain('/circles/circle-1/api/events')

    const seen: string[] = []
    s1.addEventListener('message', (e: MessageEvent) => seen.push(`s1:${e.data}`))
    s2.addEventListener('message', (e: MessageEvent) => seen.push(`s2:${e.data}`))
    s3.addEventListener('message', (e: MessageEvent) => seen.push(`s3:${e.data}`))
    const onOpen = vi.fn()
    s3.onopen = onOpen

    FakeEventSource.instances[0].emit('open', new Event('open'))
    FakeEventSource.instances[0].emit('message', new MessageEvent('message', { data: 'hello' }))

    expect(onOpen).toHaveBeenCalledTimes(1)
    expect(seen).toEqual(['s1:hello', 's2:hello', 's3:hello'])

    // Closing two subscribers keeps the underlying socket open for the third.
    s1.close()
    s2.close()
    expect(FakeEventSource.instances[0].closed).toBe(false)

    seen.length = 0
    FakeEventSource.instances[0].emit('message', new MessageEvent('message', { data: 'after' }))
    expect(seen).toEqual(['s3:after'])

    // Closing the final subscriber closes the underlying EventSource.
    s3.close()
    expect(FakeEventSource.instances[0].closed).toBe(true)
  })

  it('notifies onopen for a late subscriber joining an already-open shared stream', async () => {
    const first = eventStream('circle-2')
    FakeEventSource.instances[0].emit('open', new Event('open'))

    const late = chatStream('circle-2')
    const onOpen = vi.fn()
    late.onopen = onOpen

    await Promise.resolve()
    expect(onOpen).toHaveBeenCalledTimes(1)

    first.close()
    late.close()
    expect(FakeEventSource.instances[0].closed).toBe(true)
  })
})
