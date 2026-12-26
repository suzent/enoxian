import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState, type ReactNode } from 'react'
import type { Channel } from '../types'
import { createChannel as apiCreateChannel, getChannels, updateChannel } from '../api'
import { useApp } from './AppContext'

/** Stable key for a channel id; `#general` has id null. */
export const channelKey = (id: string | null | undefined) => id ?? ''

const NO_CHANNELS: Channel[] = []

interface ChannelContextValue {
  /** The active circle's channels, `#general` first. Empty until loaded. */
  channels: Channel[]
  /** The channel open in the active circle; null is `#general`. */
  channel: string | null
  /** Messages in channels this viewer has not opened, by `channelKey`. */
  unread: Record<string, number>
  selectChannel: (id: string | null) => void
  createChannel: (name: string, purpose: string) => Promise<void>
  archiveChannel: (id: string) => Promise<void>
  /** Rename a channel; rejects with the daemon's reason (taken, invalid). */
  renameChannel: (id: string, name: string) => Promise<void>
  refreshChannels: () => void
  /** Count a message that arrived in a channel other than the open one. */
  noteUnread: (channel: string | null | undefined) => void
  /** True while My constellation shows its home page instead of a channel. */
  home: boolean
  /** Show My constellation's home page; opening a channel leaves it. Takes its id while another Circle is open. */
  openHome: (circleId?: string) => void
}

const ChannelContext = createContext<ChannelContextValue>({
  channels: [],
  channel: null,
  unread: {},
  selectChannel: () => {},
  createChannel: async () => {},
  archiveChannel: async () => {},
  renameChannel: async () => {},
  refreshChannels: () => {},
  noteUnread: () => {},
  home: false,
  openHome: () => {},
})

/** The active circle's channels and which one is open. The chat panel owns
 *  the chat stream and reports other channels' messages through `noteUnread`;
 *  the sidebar lists the channels and switches between them. */
export function ChannelProvider({ children }: { children: ReactNode }) {
  const { activeCircleId, status, circles } = useApp()
  // The channel open in each circle, kept per circle so switching circles
  // never pairs one circle's channel with another.
  const [channelByCircle, setChannelByCircle] = useState<Record<string, string | null>>({})
  // Kept per circle, like the open channel: switching circles then never shows
  // the previous circle's channels under the new one, and switching back shows
  // the cached list at once while it refreshes.
  const [channelsByCircle, setChannelsByCircle] = useState<Record<string, Channel[]>>({})
  const channels = (activeCircleId && channelsByCircle[activeCircleId]) || NO_CHANNELS
  const [unread, setUnread] = useState<Record<string, number>>({})
  const channel = (activeCircleId && channelByCircle[activeCircleId]) || null
  const channelRef = useRef(channel)
  channelRef.current = channel
  // My constellation opens on its home page until a channel is picked.
  const [homeByCircle, setHomeByCircle] = useState<Record<string, boolean>>({})
  const personal = !!circles.find(c => c.circle_id === activeCircleId)?.personal
  const home = personal && !!activeCircleId && (homeByCircle[activeCircleId] ?? true)
  const homeRef = useRef(home)
  homeRef.current = home

  const refreshRef = useRef<() => void>(() => {})
  useEffect(() => {
    setUnread({})
    if (!activeCircleId) return
    let cancelled = false
    const refresh = () => {
      getChannels(activeCircleId)
        .then(list => { if (!cancelled) setChannelsByCircle(prev => ({ ...prev, [activeCircleId]: list })) })
        .catch(() => {})
    }
    refreshRef.current = refresh
    refresh()
    return () => {
      cancelled = true
      refreshRef.current = () => {}
    }
  }, [activeCircleId])

  const refreshChannels = useCallback(() => refreshRef.current(), [])

  const selectChannel = useCallback((id: string | null) => {
    if (!activeCircleId) return
    setChannelByCircle(prev => ({ ...prev, [activeCircleId]: id }))
    setHomeByCircle(prev => (prev[activeCircleId] === false ? prev : { ...prev, [activeCircleId]: false }))
    setUnread(prev => {
      const key = channelKey(id)
      if (!prev[key]) return prev
      const next = { ...prev }
      delete next[key]
      return next
    })
  }, [activeCircleId])

  const createChannel = useCallback(async (name: string, purpose: string) => {
    if (!activeCircleId) return
    const created = await apiCreateChannel(activeCircleId, name, purpose, status?.agent_id ?? '')
    refreshRef.current()
    selectChannel(created.id)
  }, [activeCircleId, status?.agent_id, selectChannel])

  const archiveChannel = useCallback(async (id: string) => {
    if (!activeCircleId) return
    await updateChannel(activeCircleId, id, { archived: true })
    refreshRef.current()
    if (channelRef.current === id) selectChannel(null)
  }, [activeCircleId, selectChannel])

  const renameChannel = useCallback(async (id: string, name: string) => {
    if (!activeCircleId) return
    const renamed = await updateChannel(activeCircleId, id, { name })
    // Show the new name at once; the refresh confirms it.
    setChannelsByCircle(prev => ({
      ...prev,
      [activeCircleId]: (prev[activeCircleId] ?? []).map(c => (c.id === id ? { ...c, name: renamed.name } : c)),
    }))
    refreshRef.current()
  }, [activeCircleId])

  const noteUnread = useCallback((id: string | null | undefined) => {
    const key = channelKey(id)
    if (!homeRef.current && key === channelKey(channelRef.current)) return
    setUnread(prev => ({ ...prev, [key]: (prev[key] ?? 0) + 1 }))
  }, [])

  const openHome = useCallback((circleId = activeCircleId ?? undefined) => {
    if (!circleId) return
    setHomeByCircle(prev => ({ ...prev, [circleId]: true }))
  }, [activeCircleId])

  const value = useMemo(() => ({
    channels, channel, unread, selectChannel, createChannel, archiveChannel, renameChannel, refreshChannels, noteUnread, home, openHome,
  }), [channels, channel, unread, selectChannel, createChannel, archiveChannel, renameChannel, refreshChannels, noteUnread, home, openHome])

  return <ChannelContext.Provider value={value}>{children}</ChannelContext.Provider>
}

export const useChannels = () => useContext(ChannelContext)
