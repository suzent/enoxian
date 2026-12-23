import { createContext, useCallback, useContext, useEffect, useMemo, useState, type ReactNode } from 'react'
import { chatStream, getDms } from '../api'
import type { DmConversation, DmEndpoint, DmTarget } from '../types'
import { useApp } from './AppContext'

/** What the main view shows instead of the room: a conversation this device
 *  has, or a new one with someone nobody here has written to yet. */
export type DmView = { conversation: string } | { draft: DmTarget }

interface DmContextValue {
  /** The active circle's private conversations, most recent first. */
  conversations: DmConversation[]
  /** The person at this device. */
  me: DmEndpoint | null
  open: DmView | null
  /** Show a conversation (or start one) in place of the room. */
  openDm: (view: DmView) => void
  /** Back to the room. */
  closeDm: () => void
  refresh: () => void
}

const DmContext = createContext<DmContextValue>({
  conversations: [],
  me: null,
  open: null,
  openDm: () => {},
  closeDm: () => {},
  refresh: () => {},
})

/** Private messages for the active circle: the list for the sidebar, and
 *  which conversation (if any) the main view shows. Kept fresh by the
 *  circle's event stream, which says only that a conversation changed. */
export function DmProvider({ children }: { children: ReactNode }) {
  const { activeCircleId } = useApp()
  const [conversations, setConversations] = useState<DmConversation[]>([])
  const [me, setMe] = useState<DmEndpoint | null>(null)
  const [open, setOpen] = useState<DmView | null>(null)
  const [tick, setTick] = useState(0)

  const refresh = useCallback(() => setTick(n => n + 1), [])

  useEffect(() => {
    setConversations([])
    setOpen(null)
  }, [activeCircleId])

  useEffect(() => {
    if (!activeCircleId) return
    let cancelled = false
    getDms(activeCircleId)
      .then(data => {
        if (cancelled) return
        setConversations(data.conversations)
        setMe(data.me)
      })
      .catch(() => {})
    return () => { cancelled = true }
  }, [activeCircleId, tick])

  useEffect(() => {
    if (!activeCircleId) return
    const es = chatStream(activeCircleId)
    es.addEventListener('message', e => {
      try {
        const data = JSON.parse((e as MessageEvent).data)
        if (data.type === 'direct_message') refresh()
      } catch {}
    })
    // The stream can miss an event while it reconnects.
    const poll = window.setInterval(refresh, 30_000)
    return () => {
      es.close()
      window.clearInterval(poll)
    }
  }, [activeCircleId, refresh])

  const openDm = useCallback((view: DmView) => setOpen(view), [])
  const closeDm = useCallback(() => setOpen(null), [])

  const value = useMemo(
    () => ({ conversations, me, open, openDm, closeDm, refresh }),
    [conversations, me, open, openDm, closeDm, refresh],
  )
  return <DmContext.Provider value={value}>{children}</DmContext.Provider>
}

export function useDm() {
  return useContext(DmContext)
}

/** How to name a conversation in a list: who it is with, or for one of your
 *  agents' conversations, both ends. */
export function conversationTitle(c: DmConversation): string {
  if (c.with) return c.with.label
  return [c.a?.label, c.b?.label].filter(Boolean).join(' ↔ ')
}

/** The same, short enough for the sidebar: names only, the device apart. */
export function conversationShort(c: DmConversation): { name: string; device?: string } {
  if (c.with) return { name: c.with.short ?? c.with.label, device: c.with.device }
  return { name: [c.a?.short, c.b?.short].filter(Boolean).join(' ↔ ') }
}
