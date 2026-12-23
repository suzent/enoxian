import { useCallback, useEffect, useRef, useState } from 'react'
import { ArrowLeft, Lock, SendHorizontal } from 'lucide-react'
import { chatStream, getDm, getDmTargets, markDmRead, sendDm, setDmAccept } from '../api'
import { useApp } from '../context/AppContext'
import { conversationTitle, useDm } from '../context/DmContext'
import type { DmConversation, DmEndpoint, DmMessage } from '../types'
import { intlLocale, useT } from '../i18n'

function formatTime(ts: number) {
  const date = new Date(ts * 1000)
  const today = new Date()
  const sameDay = date.toDateString() === today.toDateString()
  return date.toLocaleString(intlLocale(), sameDay
    ? { hour: '2-digit', minute: '2-digit' }
    : { month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit' })
}

/** One private conversation, shown in place of the room. */
export default function DirectMessagePanel() {
  const t = useT()
  const { activeCircleId } = useApp()
  const { open, openDm, closeDm, refresh, me } = useDm()
  const [conversation, setConversation] = useState<DmConversation | null>(null)
  const [messages, setMessages] = useState<DmMessage[]>([])
  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const [refuses, setRefuses] = useState<boolean | null>(null)
  const listRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)

  const id = open && 'conversation' in open ? open.conversation : null
  const target: DmEndpoint | null = open && 'draft' in open ? open.draft : conversation?.with ?? null
  const mine = open && 'draft' in open ? true : conversation?.mine ?? true

  // The conversation on screen now: a response for any other one, from a
  // request started before the selection changed, is dropped.
  const shown = useRef<string | null>(null)
  shown.current = activeCircleId && id ? `${activeCircleId}/${id}` : null

  const load = useCallback(() => {
    if (!activeCircleId || !id) return
    const asked = `${activeCircleId}/${id}`
    getDm(activeCircleId, id)
      .then(data => {
        if (shown.current !== asked) return
        setConversation(data.conversation)
        setMessages(data.messages)
        if (data.conversation.unread > 0) {
          markDmRead(activeCircleId, id).then(refresh).catch(() => {})
        }
      })
      .catch(err => {
        if (shown.current === asked) setError(err instanceof Error ? err.message : String(err))
      })
  }, [activeCircleId, id, refresh])

  useEffect(() => {
    setConversation(null)
    setMessages([])
    setError(null)
    load()
    inputRef.current?.focus()
  }, [load])

  useEffect(() => {
    if (!activeCircleId || !id) return
    const es = chatStream(activeCircleId)
    es.addEventListener('message', e => {
      try {
        const data = JSON.parse((e as MessageEvent).data)
        if (data.type === 'direct_message' && data.conversation === id) load()
      } catch {}
    })
    return () => es.close()
  }, [activeCircleId, id, load])

  // Whether an agent of this device takes other people's messages: shown,
  // and changeable, only to its owner, here.
  const localAgent = target?.kind === 'agent' && target.here ? target.agent ?? null : null
  useEffect(() => {
    setRefuses(null)
    if (!activeCircleId || !localAgent) return
    getDmTargets(activeCircleId)
      .then(data => setRefuses(!!data.agents.find(a => a.here && a.agent === localAgent)?.refuses))
      .catch(() => {})
  }, [activeCircleId, localAgent])

  useEffect(() => {
    const list = listRef.current
    if (list) list.scrollTop = list.scrollHeight
  }, [messages])

  const send = async () => {
    const text = draft.trim()
    if (!text || sending || !activeCircleId || !target) return
    setSending(true)
    setError(null)
    try {
      const asked = shown.current
      const sent = await sendDm(activeCircleId, target.key, text)
      if (shown.current !== asked) return
      setDraft('')
      if (!id) openDm({ conversation: sent.conversation })
      else setMessages(prev => (prev.some(m => m.id === sent.message.id) ? prev : [...prev, sent.message]))
      refresh()
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    } finally {
      setSending(false)
      inputRef.current?.focus()
    }
  }

  const toggleAccept = async () => {
    if (!activeCircleId || !localAgent || refuses === null) return
    try {
      const result = await setDmAccept(activeCircleId, localAgent, refuses)
      setRefuses(result.refused.includes(localAgent))
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err))
    }
  }

  const title = open && 'draft' in open ? open.draft.label : conversation ? conversationTitle(conversation) : ''
  const isMe = (e: DmEndpoint) => (me ? e.key === me.key : e.here && e.kind === 'person')

  return (
    <main className="app-chat-panel chat-main sys-window dm-panel flex min-h-0 flex-col z-10 overflow-hidden">
      <header className="dm-panel__head">
        <button type="button" className="dm-panel__back" onClick={closeDm} aria-label={t('Back to the room')} title={t('Back to the room')}>
          <ArrowLeft size={14} aria-hidden="true" />
        </button>
        <div className="dm-panel__title">
          <span className="dm-panel__name"><Lock size={11} strokeWidth={2.25} aria-hidden="true" />{title}</span>
          <span className="dm-panel__sub">
            {mine
              ? t('Private. Only the two of you and the owners of these devices can read it.')
              : t("Your agent's private conversation. You can read it as its owner, but not write in it.")}
          </span>
        </div>
        {localAgent && refuses !== null && (
          <label className="dm-panel__accept" title={t('Your own messages always reach it.')}>
            <input type="checkbox" checked={!refuses} onChange={() => { void toggleAccept() }} />
            <span>{t('Others can write to it')}</span>
          </label>
        )}
      </header>

      <div ref={listRef} className="chat-message-list dm-panel__list" aria-live="polite">
        {messages.length === 0 && (
          <div className="chat-empty-state">
            <span>{t('PRIVATE')}</span>
            <strong>{target?.kind === 'agent'
              ? t('Say something only {name} will hear.', { name: target.label })
              : t('Nothing here yet.')}</strong>
          </div>
        )}
        {messages.map(m => (
          m.notice ? (
            <div key={m.id} className="dm-notice" role="status">
              <span>{m.text}</span>
              <time>{formatTime(m.ts)}</time>
            </div>
          ) : (
            <article key={m.id} className={`dm-message${isMe(m.from) ? ' dm-message--mine' : ''}${m.from.kind === 'agent' ? ' dm-message--agent' : ''}`}>
              <div className="dm-message__meta">
                <span className="dm-message__from">{isMe(m.from) ? t('You') : m.from.label}</span>
                <time dateTime={new Date(m.ts * 1000).toISOString()}>{formatTime(m.ts)}</time>
              </div>
              <div className="dm-message__text">{m.text}</div>
            </article>
          )
        ))}
      </div>

      {mine && (
        <form className="dm-composer" onSubmit={event => { event.preventDefault(); void send() }}>
          {error && <span className="dm-composer__error" role="alert">{error}</span>}
          <div className="dm-composer__box">
            <textarea
              ref={inputRef}
              rows={2}
              value={draft}
              placeholder={target ? t('Write to {name} privately', { name: target.label }) : ''}
              aria-label={t('Private message')}
              onChange={event => setDraft(event.target.value)}
              onKeyDown={event => {
                if (event.key === 'Enter' && !event.shiftKey && !event.nativeEvent.isComposing) {
                  event.preventDefault()
                  void send()
                }
              }}
            />
            <button type="submit" className="dm-composer__send" disabled={sending || !draft.trim()} aria-label={t('Send')} title={t('Send')}>
              <SendHorizontal size={15} aria-hidden="true" />
            </button>
          </div>
        </form>
      )}
      {!mine && error && <span className="dm-composer__error" role="alert">{error}</span>}
    </main>
  )
}
