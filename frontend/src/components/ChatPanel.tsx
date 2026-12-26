import './composer.css'
import { wardenModes } from '../lib/wardenModes'
import type { RightPanelTab } from './RightPanel'
import { createPortal } from 'react-dom'
import { Users, Laptop, FileText, FileArchive, FileCode2, FileSpreadsheet, Film, Music, File as FileGeneric, X, Download, Info, Square, ListTodo, FolderOpen, Plus, AtSign, ArrowUp, Paperclip, Link2, Unlink2 } from 'lucide-react'
import ExecutionStatus from './ExecutionStatus'
import { insertByTime } from '../lib/messageOrder'
import { readTranscript, storeTranscript } from '../lib/transcriptCache'
import { pendingTranscript } from '../lib/prefetchTranscript'
import { Fragment, memo, startTransition, useState, useEffect, useLayoutEffect, useRef, useCallback, useMemo, type ReactNode } from 'react'
import type { Attachment, ChatActivity, ChatMessage, EngagementView, ExecutionRun, Member, Presence } from '../types'
import { getTasks, getFiles, getChat, postChat, chatStream, getChatActivity, getExecutions, setChatTyping, getMembers, getWho, uploadAttachment, blobUrl, stopRelay, getEngagement, exitEngagement, getAgentConfigFor, updateExecution, MAX_ATTACHMENT_BYTES } from '../api'
import RoutingStrip, { deriveRouting, isRoutingNotice, type Routing } from './RoutingStrip'
import { channelKey, useChannels } from '../context/ChannelContext'
import { useApp } from '../context/AppContext'
import { shortenAgentId, peerLabel } from '../lib/displayName'
import CircleActivityButton from './CircleActivityButton'
import { prefersCalm } from '../lib/halftone'
import AsciiReel, { ASCII_BRAILLE_SPINNER } from './AsciiReel'
import AgentAvatar from './AgentAvatar'
import AgentIcon from './AgentIcon'
import UserAvatar from './UserAvatar'
import { setCirclePeople } from '../lib/circlePeople'
import { resolveUserIdentity, sortedOwnersFromMembers, userInitials } from '../lib/userIdentity'
import MentionPopup, { buildMentionItems, type MentionItem, type MentionFilter } from './MentionPopup'
import MentionInput, { draftText, type DraftNode, type MentionInputHandle } from './MentionInput'
import Lightbox from './Lightbox'
import ResourceReference from './ResourceReference'
import { renderChatMarkdown } from '../lib/markdown'
import { describeProgress } from '../lib/runProgress'
import { splitVoteNote } from '../lib/voteNote'
import { useT, tx, intlLocale, t as translate } from '../i18n'

// Backfill retry budget: ~0.5s + 1s + 1.5s + 2s before giving up and telling
// the user, rather than rendering an empty transcript as if it were loaded.
const CATCH_UP_MAX_ATTEMPTS = 5
const CATCH_UP_BACKOFF_MS = 500

interface Props {
  onOpenCircleDetails?: (tab: RightPanelTab) => void
  activeDetail?: RightPanelTab | null
  onActivityNavigate?: () => void
  activityContainer?: HTMLDivElement | null
  onMessage?: () => void
  variant?: 'rail' | 'main'
  hideActiveCircleGlyph?: boolean
  /** Shown instead of the messages and composer, such as My constellation's
   *  home. The chat stays mounted underneath, so unread counts keep working. */
  home?: ReactNode
}

/** A message body. Markdown, because agents post structured output — lists,
 *  code blocks, tables — and a wall of raw syntax is unreadable in a bubble.
 *
 *  Parsing is cached by text across mounts: switching circles or channels
 *  mounts every bubble afresh, and re-parsing a long scrollback each time
 *  stalls the switch (and the sidebar animating beside it).
 */
function resourceText(kind: 'task' | 'file', id: string, label: string) {
  const cleanLabel = label.replace(/[@\x60\r\n]/g, ' ')
  return String.fromCharCode(96) + 'enox-ref:' + kind + ':' + encodeURIComponent(id) + ' ' + cleanLabel + String.fromCharCode(96)
}

const MARKDOWN_CACHE_LIMIT = 2000
const markdownCache = new Map<string, string>()
function cachedChatMarkdown(text: string, mentions: string[]): string {
  const key = `${mentions.join('\u0000')}\u0001${text}`
  const hit = markdownCache.get(key)
  if (hit !== undefined) return hit
  let html = renderChatMarkdown(text, mentions)
  if (text.includes('enox-ref:')) {
    const template = document.createElement('template')
    template.innerHTML = html
    for (const code of template.content.querySelectorAll('code')) {
      if (code.closest('pre')) continue
      const match = /^enox-ref:(task|file):([^\s]+) (.+)$/.exec(code.textContent || '')
      if (!match) continue
      const button = document.createElement('button')
      button.type = 'button'
      button.className = 'composer-reference'
      button.dataset.reference = match[1] + ':' + match[2]
      button.textContent = (match[1] === 'task' ? '☑ ' : '▤ ') + match[3]
      code.replaceWith(button)
    }
    html = template.innerHTML
  }
  if (markdownCache.size >= MARKDOWN_CACHE_LIMIT) {
    // Drop the oldest entry; Map iterates in insertion order.
    markdownCache.delete(markdownCache.keys().next().value!)
  }
  markdownCache.set(key, html)
  return html
}

function MessageText({ text, mentions }: { text: string; mentions: string[] }) {
  const html = useMemo(() => cachedChatMarkdown(text, mentions), [text, mentions])
  const [selected, setSelected] = useState<string | null>(null)
  return <>
    <div className="chat-message__text markdown-preview markdown-preview--chat" onClick={e => {
      const button = e.target instanceof Element ? e.target.closest<HTMLButtonElement>('button[data-reference]') : null
      if (button?.dataset.reference) setSelected(button.dataset.reference)
    }} dangerouslySetInnerHTML={{ __html: html }} />
    {selected && <ResourceReference reference={selected} onClose={() => setSelected(null)} />}
  </>
}

// Building an Intl formatter is slow (toLocaleTimeString builds one per call,
// three per bubble), so keep one per locale and format.
const formatters = new Map<string, Intl.DateTimeFormat>()
function formatter(kind: string, options: Intl.DateTimeFormatOptions) {
  const locale = intlLocale()
  const key = `${locale}|${kind}`
  let f = formatters.get(key)
  if (!f) { f = new Intl.DateTimeFormat(locale, options); formatters.set(key, f) }
  return f
}

function formatTime(ts: number) {
  return formatter('time', { hour: '2-digit', minute: '2-digit' }).format(ts * 1000)
}

/** The hover time in the 38px avatar gutter: 24-hour HH:MM, which fits on one
 *  line in every locale ("07:39 PM" wrapped). The full time is in its title. */
function formatGutterTime(ts: number) {
  return formatter('gutter', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' }).format(ts * 1000)
}

function formatFullTimestamp(ts: number) {
  return formatter('full', {
    weekday: 'short',
    year: 'numeric',
    month: 'short',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  }).format(ts * 1000)
}

function calendarDay(ts: number) {
  const date = new Date(ts * 1000)
  return `${date.getFullYear()}-${date.getMonth()}-${date.getDate()}`
}

function formatDateLabel(ts: number) {
  const date = new Date(ts * 1000)
  const today = new Date()
  const yesterday = new Date(today)
  yesterday.setDate(today.getDate() - 1)

  if (calendarDay(ts) === calendarDay(today.getTime() / 1000)) return translate('Today')
  if (calendarDay(ts) === calendarDay(yesterday.getTime() / 1000)) return translate('Yesterday')

  return date.toLocaleDateString(intlLocale(), {
    weekday: 'long',
    month: 'short',
    day: 'numeric',
    ...(date.getFullYear() !== today.getFullYear() ? { year: 'numeric' as const } : {}),
  })
}

export interface SenderLabel {
  user: string    // "you" or owner name
  owner: string   // underlying owner name even when user === "you"
  device: string | null  // device label when distinct from owner
  agent: string | null   // shown when a registered agent (not device primary) is speaking
}

/** The agent that delegated to the one posting this message, if any.
 *
 *  Provenance has to be visible: a reply nobody asked for reads as the Circle
 *  talking to itself unless you can see who asked. */
function relayDelegator(msg: ChatMessage): string | null {
  const path = msg.relay?.path
  if (!path || path.length < 2) return null
  return path[path.length - 2] ?? null
}

/** A handle as a mention chip shows it: `@agent · device`, or `@agent`. */
export function chipLabel(handle: string): string {
  const parts = handle.split('/')
  return parts.length === 3 ? `@${parts[2]} · ${parts[1]}` : `@${handle}`
}

/** Did `parent` name `agent` — as `@agent` or a handle ending in it? */
function namesAgent(parent: ChatMessage, agent: string): boolean {
  return (parent.mentions ?? []).some(m => m === agent || m.endsWith(`/${agent}`))
}

/** One line of a message for a reply quote: its first line of text, with a
 *  handle shortened the way a mention chip shows it and inline Markdown syntax
 *  stripped while preserving literal contents inside backtick code spans. */
export function quoteLine(text: string): string {
  const first = text.split('\n').map(line => line.trim()).find(Boolean) ?? ''
  const codeSpans: string[] = []
  const masked = first.replace(/`([^`]+)`/g, (_match, inner: string) => {
    const idx = codeSpans.push(inner) - 1
    return `\u0000CODE${idx}\u0000`
  })
  const stripped = masked
    .replace(/@[\w.-]+\/[\w.-]+\/([\w.-]+)/g, '@$1')
    .replace(/^(?:>\s*|#{1,6}\s+)/, '')
    .replace(/!\[([^\]]*)\]\([^)]*\)/g, '$1')
    .replace(/\[([^\]]+)\]\([^)]*\)/g, '$1')
    .replace(/\*\*(.+?)\*\*/g, '$1')
    .replace(/(^|[\s(])__([^\s_](?:(?!__)[^\n])*?[^\s_]|[^\s_])__(?=$|[\s),!?:;]|\.(?![\p{L}\p{N}_]))/gu, '$1$2')
    .replace(/~~(.+?)~~/g, '$1')
    .replace(/(^|[\s(])\*(\S(?:.*?\S)?)\*(?=$|[\s).,!?:;])/g, '$1$2')
  return stripped.replace(/\u0000CODE(\d+)\u0000/g, (_m, i: string) => codeSpans[Number(i)] ?? '')
}

/** Does a reply need a quote of what it answers? Not when it sits right below
 *  it, or below it among other answers to the same message: position already
 *  says what it is answering. */
export function needsQuote(messages: ChatMessage[], index: number): boolean {
  const reply = messages[index]
  if (!reply?.reply_to) return false
  const parent = messages.findIndex(m => m.id === reply.reply_to)
  if (parent < 0 || parent >= index) return true
  return !messages.slice(parent + 1, index).every(m => m.reply_to === reply.reply_to)
}

/** What to tell the user when a send fails.
 *
 *  The daemon's own wording is better than a generic line whenever it has one
 *  — "Circle state is busy syncing" tells the user to retry; "Message failed
 *  to send" implies something is broken. */
function sendErrorText(error: unknown): string {
  const detail = error instanceof Error ? error.message.trim() : ''
  return detail ? translate('Not sent — {error}', { error: detail }) : translate('Message failed to send.')
}

export function senderInitial(label: SenderLabel) {
  const raw = (label.owner && label.owner !== 'you' ? label.owner : label.user) || label.device || ''
  return userInitials(raw)
}

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`
  if (n < 1024 * 1024) return `${Math.round(n / 1024)} KB`
  return `${(n / (1024 * 1024)).toFixed(1)} MB`
}

function stagedFileMeta(att: Attachment) {
  const dot = att.name.lastIndexOf('.')
  const ext = dot > 0 && dot < att.name.length - 1 ? att.name.slice(dot + 1).toLowerCase() : ''
  const label = ext ? ext.slice(0, 6).toUpperCase() : 'FILE'
  let Icon = FileGeneric
  if (['zip', 'tar', 'gz', 'tgz', '7z', 'rar', 'bz2', 'xz'].includes(ext)) Icon = FileArchive
  else if (['ts', 'tsx', 'js', 'jsx', 'mjs', 'cjs', 'py', 'rs', 'go', 'c', 'cpp', 'h', 'java', 'json', 'yaml', 'yml', 'toml', 'sh', 'html', 'css', 'sql', 'tex', 'bib'].includes(ext)) Icon = FileCode2
  else if (['csv', 'tsv', 'xls', 'xlsx'].includes(ext)) Icon = FileSpreadsheet
  else if (att.mime.startsWith('video/') || ['mp4', 'mov', 'webm', 'mkv'].includes(ext)) Icon = Film
  else if (att.mime.startsWith('audio/') || ['mp3', 'wav', 'ogg', 'm4a', 'flac'].includes(ext)) Icon = Music
  else if (['pdf', 'md', 'txt', 'doc', 'docx', 'rtf', 'log'].includes(ext) || att.mime.startsWith('text/')) Icon = FileText
  const sub = att.size > 0 ? `${label} · ${formatBytes(att.size)}` : label
  return { Icon, sub }
}

interface AttachmentImageProps {
  circleId: string
  att: Attachment
  /** Opens the in-app viewer. Plain clicks only — modified clicks fall through
   *  to the href so "open in new tab" still works. */
  onOpen: () => void
  /** Bumped when the daemon reports this blob finished downloading, which
   *  re-requests a URL that previously 404'd. */
  nonce: number
}

/** One image in the transcript.
 *
 *  The bytes may not have arrived yet — a peer posts the message through the
 *  CRDT immediately, while the blob travels separately over the sync stream.
 *  So a miss is an expected transient state, not an error: we show a
 *  placeholder sized from the stored dimensions and swap in the image when the
 *  `attachment_available` event bumps `nonce`. */
function AttachmentImage({ circleId, att, nonce, onOpen }: AttachmentImageProps) {
  const t = useT()
  const [failed, setFailed] = useState(false)
  useEffect(() => { setFailed(false) }, [nonce])

  // Reserve the real aspect ratio up front so arriving images don't reflow the
  // transcript under the reader.
  const ratio = att.width && att.height ? `${att.width} / ${att.height}` : undefined
  const href = blobUrl(circleId, att.hash)
  const versionedHref = `${href}${href.includes('?') ? '&' : '?'}v=${nonce}`

  if (att.mime.startsWith('video/')) {
    return (
      <div className="chat-media-attachment chat-media-attachment--video">
        <video
          controls
          preload="metadata"
          src={versionedHref}
          aria-label={att.name}
          onError={() => setFailed(true)}
        />
        <div className="chat-media-attachment__meta">
          <span title={att.name}><strong>{att.name}</strong> · {formatBytes(att.size)}</span>
          <a href={href} download={att.name} aria-label={t('Download {name}', { name: att.name })}>
            <Download size={14} aria-hidden="true" />
          </a>
        </div>
      </div>
    )
  }

  if (att.mime.startsWith('audio/')) {
    return (
      <div className="chat-media-attachment chat-media-attachment--audio">
        <div className="chat-media-attachment__meta">
          <span title={att.name}><strong>{att.name}</strong> · {formatBytes(att.size)}</span>
          <a href={href} download={att.name} aria-label={t('Download {name}', { name: att.name })}>
            <Download size={14} aria-hidden="true" />
          </a>
        </div>
        <audio
          controls
          preload="metadata"
          src={versionedHref}
          aria-label={att.name}
          onError={() => setFailed(true)}
        />
      </div>
    )
  }

  if (att.mime === 'application/pdf') {
    return (
      <div className="chat-file-attachment chat-file-attachment--pdf">
        <FileText size={22} aria-hidden="true" />
        <span>
          <strong>{att.name}</strong>
          <small>{formatBytes(att.size)} · PDF</small>
        </span>
        <button type="button" className="enox-btn chat-file-attachment__preview" onClick={onOpen}>
          {t('PREVIEW')}
        </button>
        <a href={href} download={att.name} aria-label={t('Download {name}', { name: att.name })}>
          <Download size={15} aria-hidden="true" />
        </a>
      </div>
    )
  }

  if (!att.mime.startsWith('image/')) return <a className="chat-file-attachment" href={href} download={att.name}>
    <FileText size={22} aria-hidden="true" /><span><strong>{att.name}</strong><small>{formatBytes(att.size)} · {t('Download')}</small></span><Download size={15} aria-hidden="true" />
  </a>

  if (failed) {
    return (
      <div className="chat-attachment chat-attachment--pending" style={{ aspectRatio: ratio }} role="img" aria-label={t('{name} — not downloaded yet', { name: att.name })}>
        <span className="chat-attachment__pending-label">
          {t('Waiting for image…')}
          <small>{att.name} · {formatBytes(att.size)}</small>
        </span>
      </div>
    )
  }

  return (
    <a
      className="chat-attachment"
      href={blobUrl(circleId, att.hash)}
      target="_blank"
      rel="noreferrer noopener"
      style={{ aspectRatio: ratio }}
      onClick={e => {
        // Let cmd/ctrl/shift/middle-click do what the browser normally does.
        if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) return
        e.preventDefault()
        onOpen()
      }}
    >
      <img
        src={`${blobUrl(circleId, att.hash)}&v=${nonce}`}
        alt={att.name}
        width={att.width}
        height={att.height}
        loading="lazy"
        decoding="async"
        onError={() => setFailed(true)}
      />
    </a>
  )
}

interface BubbleProps {
  msg: ChatMessage
  isMine: boolean  // true for all devices owned by self
  isThisDevice: boolean  // true only for the current device
  label: SenderLabel
  userInkLight: string
  userInkDark: string
  showSender: boolean
  circleId: string
  blobNonces: Record<string, number>
  onOpenImage: (hash: string) => void
  replyParent?: ChatMessage
  /** Who wrote `replyParent`, as the transcript names them. */
  replyParentName?: string
  /** Quote what this replies to; false when it sits right under it. */
  showQuote: boolean
  onJumpTo?: (id: string) => void
  onReply?: (msg: ChatMessage) => void
}

function BubbleView({ msg, isMine, isThisDevice, label, userInkLight, userInkDark, showSender, circleId, blobNonces, onOpenImage, onReply, replyParent, replyParentName, showQuote, onJumpTo }: BubbleProps) {
  const t = useT()
  if (msg.agent_id === 'system') {
    const cleanText = msg.text.replace(/`enox-ref:task:[^\s`]+\s+([^`]+)`/g, '☑ $1')
    return (
      <div className="chat-system-event" role="status" aria-label={t('System notice')}>
        <span className="chat-system-event__icon" aria-hidden="true">
          <Info size={14} strokeWidth={1.75} />
        </span>
        <span className="chat-system-event__text">{cleanText}</span>
        <time className="chat-system-event__time" dateTime={new Date(msg.ts * 1000).toISOString()} title={formatFullTimestamp(msg.ts)}>
          {formatTime(msg.ts)}
        </time>
      </div>
    )
  }

  const isAgent = !!label.agent
  // Who handed this agent the job, if anyone. The relay path ends with the
  // agent that posted, so the one before it is the delegator. A turn a person
  // asked for directly has nothing before it, and shows no chip.
  const delegatedBy = relayDelegator(msg)
  // Handed over means the agent before named this one. Without that, the room's
  // warden chose this agent to follow on from it, which "via" would misreport.
  // A parent that has not synced yet keeps the older reading.
  const handedOver = !!delegatedBy && (!replyParent || namesAgent(replyParent, msg.agent_id))
  const timestamp = formatTime(msg.ts)
  const fullTimestamp = formatFullTimestamp(msg.ts)
  // A blind vote's answer carries a verdict enoxian added after the agent's
  // turn ended. Rendered as a footnote, because in the body it reads as the
  // agent narrating its own vote — and it sits below the `ANSWER:` line the
  // reply was asked to end with.
  const { body: bodyText, note: voteNote } = isAgent
    ? splitVoteNote(msg.text)
    : { body: msg.text, note: undefined }

  return (
    <article
      id={`chat-message-${msg.id}`}
      className={`chat-message${msg.reply_to ? ' chat-message--reply' : ''}${isMine ? ' chat-message--mine' : ''}${isThisDevice ? ' chat-message--current' : ''}${isAgent ? ' chat-message--agent' : ''}${showSender ? '' : ' chat-message--continued'}`}
    >
      {msg.reply_to && showQuote && (
        <a
          className="chat-message__parent"
          href={`#chat-message-${msg.reply_to}`}
          onClick={event => {
            if (!onJumpTo || !replyParent) return
            event.preventDefault()
            onJumpTo(msg.reply_to!)
          }}
        >
          <span className="chat-message__parent-elbow" aria-hidden="true" />
          <span className="chat-message__parent-content">
            {replyParent && replyParentName && (
              <span className="chat-message__parent-label">{replyParentName}:</span>
            )}
            <span className={`chat-message__parent-preview${replyParent ? '' : ' chat-message__parent-preview--pending'}`}>
              {replyParent ? quoteLine(replyParent.text) : t('Waiting for the message this replies to')}
            </span>
          </span>
        </a>
      )}
      <div className="chat-message__gutter" aria-hidden="true">
        {showSender
          ? isAgent ? (
            <AgentAvatar identity={label.agent!} />
          ) : (
            <UserAvatar
              owner={(label.owner && label.owner !== 'you' ? label.owner : label.user) || label.device || ''}
              fallbackName={(label.owner && label.owner !== 'you' ? label.owner : label.user) || label.device || ''}
              inkLight={userInkLight}
              inkDark={userInkDark}
              size={30}
              className="chat-message__user-avatar"
            />
          )
          : <time className="chat-message__gutter-time" dateTime={new Date(msg.ts * 1000).toISOString()} title={fullTimestamp}>{formatGutterTime(msg.ts)}</time>}
      </div>
      <div className="chat-message__body">
        {showSender && (
          <header
            className="chat-message__sender"
            style={{ '--user-ink': userInkLight, '--user-ink-dark': userInkDark } as React.CSSProperties}
          >
            <span
              className="chat-message__host"
              title={isMine
                ? label.device ? t('Your device ({device})', { device: label.device }) : t('Your device')
                : label.device ? t('{owner} on {device}', { owner: label.owner, device: label.device }) : label.owner}
            >
              <span className={`chat-message__user${label.agent ? '' : ' chat-message__user--primary'}`}>{label.owner}</span>
              {label.device && (
                <>
                  <span className="chat-message__at">@</span>
                  <span className="chat-message__device">{label.device}</span>
                </>
              )}
            </span>
            {label.agent && (
              <>
                <span className="chat-message__sep" aria-hidden="true">›</span>
                <span className="chat-message__owner" title={t('Owned by {owner}', { owner: label.owner })}>{label.agent}</span>
              </>
            )}
            {delegatedBy && (handedOver ? (
              <span className="chat-message__via" title={t('Delegated by @{agent}. Nobody typed this request.', { agent: delegatedBy })}>
                {t('via @{agent}', { agent: delegatedBy })}
              </span>
            ) : (
              <span className="chat-message__via" title={t("The room's warden chose this agent to follow on from {agent}. Nobody typed this request.", { agent: delegatedBy })}>
                {t('after {agent}', { agent: delegatedBy })}
              </span>
            ))}
            <time className="chat-message__time" dateTime={new Date(msg.ts * 1000).toISOString()} title={fullTimestamp} aria-label={fullTimestamp}>
              {timestamp}
            </time>
            {isAgent && onReply && (
              // Explicit addressing: pointing at a reply beats guessing from
              // recency, and is the only thing that works when two agents are
              // mid-conversation with you.
              <button
                type="button"
                className="chat-message__reply"
                onClick={() => onReply(msg)}
                title={t('Reply to @{agent} — routes there with no mention', { agent: label.agent ?? '' })}
              >
                {t('reply')}
              </button>
            )}
          </header>
        )}
        {bodyText.trim() && <MessageText text={bodyText} mentions={msg.mentions} />}
        {voteNote && (
          <p
            className="chat-message__vote"
            title={t('Enoxian compared the independent answers and selected this one.')}
          >
            <span className="chat-message__vote-label">{t(wardenModes.vote.label)}</span>
            <span className="chat-message__vote-text">{voteNote}</span>
          </p>
        )}
        {!!msg.attachments?.length && (
          <div className="chat-message__attachments">
            {msg.attachments.map(att => (
              <AttachmentImage
                key={att.hash}
                circleId={circleId}
                att={att}
                nonce={blobNonces[att.hash] ?? 0}
                onOpen={() => onOpenImage(att.hash)}
              />
            ))}
          </div>
        )}
      </div>
    </article>
  )
}

/** A message composed but not yet sent, held for one circle. */
interface Draft {
  nodes: DraftNode[]
  attachments: Attachment[]
}

const EMPTY_DRAFT: Draft = { nodes: [], attachments: [] }

// The chain's brake: a whole link at rest, the same link broken while the
// stop is hovered or focused, so the mark says what this is and previews
// what pressing it does (see .chat-chain__glyph).
function ChainGlyph() {
  return (
    <span className="chat-chain__glyph" aria-hidden="true">
      <Link2 size={13} strokeWidth={1.75} className="chat-chain__glyph-whole" />
      <Unlink2 size={13} strokeWidth={1.75} className="chat-chain__glyph-broken" />
    </span>
  )
}

/** Most names an activity strip group lists. Past this a row of names is
 *  harder to read than a number, so the group just counts them. */
const ACTIVITY_NAMES_SHOWN = 3

function activityVerb(kind: ChatActivity['kind'], count: number, terse: boolean) {
  if (kind === 'working') return terse ? translate('working') : count > 1 ? translate('are working…') : translate('is working…')
  if (kind === 'typing') return terse ? translate('typing') : count > 1 ? translate('are typing…') : translate('is typing…')
  if (kind === 'skipped') return terse ? translate('skipped') : translate('did not run')
  return ''
}

/** How terse the activity strip gets, step by step, to stay on one line. */
const ACTIVITY_COUNTED = 1
const ACTIVITY_TERSE = 2
const ACTIVITY_NO_SEEN = 3
const ACTIVITY_NO_TYPING = 4

/** Bubbles skip re-rendering unless their own props change. Without this, every
 *  roster poll, typing tick and receipt re-rendered the whole scrollback. The
 *  sender label is rebuilt on each render, so it is compared by value. */
const Bubble = memo(BubbleView, (prev, next) => {
  for (const key of Object.keys(next) as (keyof BubbleProps)[]) {
    if (key === 'label') continue
    if (prev[key] !== next[key]) return false
  }
  return prev.label.user === next.label.user
    && prev.label.owner === next.label.owner
    && prev.label.device === next.label.device
    && prev.label.agent === next.label.agent
    && Object.keys(prev).length === Object.keys(next).length
})

/** Bubbles mounted when a transcript opens, before the scrollback follows. */
const INITIAL_BUBBLES = 40
/** Line widths (%) of the placeholder messages shown while a transcript loads. */
const LOADING_ROWS = [[72, 38], [88], [54, 80, 30], [64]]
/** Past the switch animation; then a few at a time, so no single frame runs long. */
const SCROLLBACK_DELAY_MS = 360, SCROLLBACK_STEP = 30, SCROLLBACK_STEP_MS = 40

export default function ChatPanel({ activeDetail, onOpenCircleDetails, activityContainer, onActivityNavigate, onMessage, variant = 'rail', hideActiveCircleGlyph = false, home }: Props) {
  const t = useT()
  const { activeCircleId, circles, status } = useApp()
  const activeCircle = circles.find(c => c.circle_id === activeCircleId)
  const [unread, setUnread] = useState(false)
  const selfAgentRef = useRef(status?.agent_id)
  // Which upgrade notice was dismissed, as `<circle>:<min version>`, so a newer
  // minimum or another Circle's notice still shows.
  const [dismissedUpgrade, setDismissedUpgrade] = useState<string | null>(null)
  const upgrade = status?.upgrade_required
  const upgradeKey = upgrade ? `${status?.circle_id}:${upgrade.min_version}` : null
  selfAgentRef.current = status?.agent_id
  // The open channel (null = #general). The sidebar lists and switches them;
  // this panel loads, streams and posts into the open one.
  const { channel, channels, noteUnread, refreshChannels, home: showingHome, openHome } = useChannels()
  // While a home page covers the chat, its messages are not being read.
  const homeRef = useRef(!!home || showingHome)
  homeRef.current = !!home || showingHome
  const openChannel = channels.find(c => c.id === channel)
  const [messages, setMessages] = useState<ChatMessage[]>([])
  /** Which transcript `messages` belongs to; behind by one render while switching. */
  const [messagesOf, setMessagesOf] = useState<string | null>(null)
  const [chatLoaded, setChatLoaded] = useState(false)
  const [chatError, setChatError] = useState<string | null>(null)
  const [members, setMembers] = useState<Member[]>([])
  const [presence, setPresence] = useState<Presence[]>([])
  // What the transcript shows right now, read when leaving a Circle (see the
  // chat effect's cleanup); assigned during render so it is never behind.
  const transcriptRef = useRef({ loaded: false, messages: [] as ChatMessage[], members: [] as Member[], presence: [] as Presence[] })
  transcriptRef.current = { loaded: chatLoaded, messages, members, presence }
  const [activities, setActivities] = useState<Record<string, ChatActivity>>({})
  // Every device's execution receipts, by run id: who each message was routed
  // to and how each turn went. Drives the routing strip under a message.
  const [receipts, setReceipts] = useState<Record<string, ExecutionRun>>({})
  const [activityClock, setActivityClock] = useState(() => Math.floor(Date.now() / 1000))
  // What the next message will do if it names no agent. Implicit routing that
  // is invisible is a bug, so the composer says so before you press Enter.
  const [engagement, setEngagement] = useState<EngagementView | null>(null)
  // Plaintext value of the input, mirrored from MentionInput for send.
  const [input, setInput] = useState('')
  // The active `@fragment` under the caret (drives the popup), or null.
  const [fragment, setFragment] = useState<string | null>(null)
  const [mentionIndex, setMentionIndex] = useState(0)
  // True once the user has navigated the popup with arrows — only then does
  // Enter accept a suggestion instead of sending the message.
  const [mentionActive, setMentionActive] = useState(false)
  // Attachments uploaded and awaiting send with the next message.
  const [pending, setPending] = useState<Attachment[]>([])
  // filename -> 0..1. An entry exists only while that file is uploading.
  const [uploads, setUploads] = useState<Record<string, number>>({})
  const [attachError, setAttachError] = useState<string | null>(null)
  const uploadScope = useRef(new AbortController())
  useEffect(() => {
    const controller = new AbortController()
    uploadScope.current = controller
    setUploads({})
    return () => controller.abort()
  }, [activeCircleId, activeCircle?.disabled])
  // Per-hash counter bumped when the daemon finishes fetching a blob, so an
  // image that 404'd on first render retries.
  const [blobNonces, setBlobNonces] = useState<Record<string, number>>({})
  const [dragging, setDragging] = useState(false)
  // Hash of the image open in the viewer, or null when it is closed.
  const [lightboxHash, setLightboxHash] = useState<string | null>(null)
  const fileInputRef = useRef<HTMLInputElement>(null)
  const inputRef = useRef<MentionInputHandle>(null)
  const messageListRef = useRef<HTMLDivElement>(null)
  const bottomRef = useRef<HTMLDivElement>(null)
  const hydratingChatRef = useRef(false)
  const seenRef = useRef(new Set<string>())
  const latestTsRef = useRef<number | null>(null)
  const typingLastSentRef = useRef(0)
  const typingClearRef = useRef<ReturnType<typeof setTimeout> | null>(null)
  // Last plaintext the composer reported, so a report that merely repeats the
  // current contents can be told apart from someone actually typing.
  const lastTypedTextRef = useRef('')
  // Unsent composer contents, one entry per (circle, channel). The panel stays
  // mounted across a circle or channel switch, so without this a half-written
  // message and any staged image would follow you into the next one — and
  // send there.
  const draftKey = activeCircleId ? `${activeCircleId}#${channelKey(channel)}` : null
  const draftsRef = useRef<Record<string, Draft>>({})
  // The (circle, channel) the composer's current contents belong to. Only the
  // switch effect below moves it, so every write attributes to the right place
  // even when it lands in the same commit as a switch.
  const draftCircleRef = useRef<string | null>(draftKey)

  const writeDraft = useCallback((patch: Partial<Draft>) => {
    const id = draftCircleRef.current
    if (!id) return
    draftsRef.current[id] = { ...(draftsRef.current[id] ?? EMPTY_DRAFT), ...patch }
  }, [])

  // Staged attachments change through several paths (upload, send, failed
  // send), so mirror them into the draft from one place rather than each.
  useEffect(() => { writeDraft({ attachments: pending }) }, [pending, writeDraft])

  // Park the outgoing draft and bring back the incoming one. The
  // outgoing draft is already stored — every edit above writes it as it
  // happens — so this only has to swap what the composer is showing.
  useEffect(() => {
    if (draftCircleRef.current === draftKey) return
    draftCircleRef.current = draftKey
    const draft = (draftKey && draftsRef.current[draftKey]) || EMPTY_DRAFT
    const text = draftText(draft.nodes)
    inputRef.current?.restore(draft.nodes)
    setInput(text)
    setPending(draft.attachments)
    setFragment(null)
    setMentionActive(false)
    setMentionIndex(0)
    setAttachError(null)
    // A restore is not a keystroke: keep the typing indicator out of it.
    lastTypedTextRef.current = text
  }, [draftKey])

  const ingestActivity = useCallback((activity: ChatActivity) => {
    setActivities(prev => {
      if (activity.expires_at <= Math.floor(Date.now() / 1000)) {
        if (!(activity.activity_id in prev)) return prev
        const next = { ...prev }
        delete next[activity.activity_id]
        return next
      }
      return { ...prev, [activity.activity_id]: activity }
    })
  }, [])

  const addMsg = useCallback((msg: ChatMessage) => {
    if (seenRef.current.has(msg.id)) return
    seenRef.current.add(msg.id)
    latestTsRef.current = Math.max(latestTsRef.current ?? msg.ts, msg.ts)
    setMessages(prev => insertByTime(prev, msg))
    onMessage?.()
  }, [onMessage])

  useEffect(() => {
    if (!activeCircleId) return
    let cancelled = false
    hydratingChatRef.current = true
    seenRef.current.clear()
    latestTsRef.current = null
    setUnread(false)
    setMessagesOf(`${activeCircleId}|${channelKey(channel)}`)
    // Show the last transcript seen here (or one fetched when the pointer went
    // over this Circle) straight away; the catch-up below asks only for what
    // is newer. Without one, the transcript shows a loading line until it lands.
    const cached = readTranscript(activeCircleId, channel)
    if (cached && cached.messages.length > 0) {
      for (const msg of cached.messages) seenRef.current.add(msg.id)
      latestTsRef.current = cached.messages[cached.messages.length - 1].ts
      setMessages(cached.messages)
      setChatLoaded(true)
      window.requestAnimationFrame(() => {
        const list = messageListRef.current
        if (!cancelled && list) list.scrollTo({ top: list.scrollHeight, behavior: 'auto' })
      })
    } else {
      setMessages([])
      setChatLoaded(false)
      // A prefetch from hovering the Circle may land before our own request.
      void pendingTranscript(activeCircleId, channel)?.then(() => {
        const landed = readTranscript(activeCircleId, channel)
        if (cancelled || !landed || latestTsRef.current !== null) return
        landed.messages.forEach(addMsg)
        finishCatchUp()
      })
    }
    setChatError(null)
    setMembers(cached?.members ?? [])
    setPresence(cached?.presence ?? [])
    setActivities({})
    setReceipts({})

    // The stream carries every receipt change from here on; this fills in what
    // happened before it opened, and again after a reconnect.
    // A snapshot can be older than an event the stream delivered while it was
    // in flight, so runs the stream touched in that window keep their streamed
    // copy. Each request watches its own window.
    const streamedDuring = new Set<Set<string>>()
    const refreshReceipts = () => {
      const touched = new Set<string>()
      streamedDuring.add(touched)
      getExecutions(activeCircleId)
        .then(page => {
          if (cancelled) return
          setReceipts(prev => {
            const next = { ...prev }
            for (const run of page.runs ?? []) {
              if (!touched.has(run.run_id)) next[run.run_id] = run
            }
            return next
          })
        })
        .catch(() => {})
        .finally(() => { streamedDuring.delete(touched) })
    }

    const refreshRoster = () => {
      getMembers(activeCircleId).then(m => { if (!cancelled) setMembers(m) }).catch(() => {})
      getWho(activeCircleId).then(p => { if (!cancelled) setPresence(p) }).catch(() => {})
    }
    refreshRoster()
    getChatActivity(activeCircleId)
      .then(items => { if (!cancelled) items.forEach(ingestActivity) })
      .catch(() => {})

    // This is the only backfill path — there is no chat poll, and the SSE
    // stream stays healthy — so a swallowed failure here used to leave an empty
    // transcript marked as loaded, with nothing to correct it short of a page
    // reload. The daemon answers 503 circle_busy whenever the control doc is
    // locked, which is common right after load. Retry, and never claim the
    // transcript is loaded on a request that failed.
    let catchUpTimer: number | undefined
    let catchUpAttempts = 0

    const finishCatchUp = () => {
      if (cancelled) return
      window.requestAnimationFrame(() => {
        if (cancelled) return
        const list = messageListRef.current
        if (list) list.scrollTo({ top: list.scrollHeight, behavior: 'auto' })
        hydratingChatRef.current = false
        setChatLoaded(true)
      })
    }

    const catchUp = () => {
      const since = latestTsRef.current === null ? undefined : Math.max(0, latestTsRef.current - 1)
      getChat(activeCircleId, since, channel)
        .then(msgs => {
          if (cancelled) return
          catchUpAttempts = 0
          setChatError(null)
          msgs.forEach(addMsg)
          finishCatchUp()
        })
        .catch((err: unknown) => {
          if (cancelled) return
          catchUpAttempts += 1
          if (catchUpAttempts >= CATCH_UP_MAX_ATTEMPTS) {
            const msg = err instanceof Error ? err.message : String(err)
            setChatError(msg)
            return
          }
          catchUpTimer = window.setTimeout(catchUp, CATCH_UP_BACKOFF_MS * catchUpAttempts)
        })
    }

    const es = chatStream(activeCircleId)
    es.onopen = () => { catchUp(); refreshReceipts() }
    es.addEventListener('message', e => {
      try {
        const data = JSON.parse(e.data)
        if (data.type === 'message_posted') {
          if (channelKey(data.message.channel) !== channelKey(channel)) {
            if (data.message.agent_id !== selfAgentRef.current) noteUnread(data.message.channel)
            return
          }
          if (homeRef.current && data.message.agent_id !== selfAgentRef.current && !seenRef.current.has(data.message.id)) noteUnread(data.message.channel)
          const list = messageListRef.current
          const isTaskAssignNotice = data.message.agent_id === 'system' && typeof data.message.text === 'string' && data.message.text.includes('enox-ref:task:')
          const reading = !homeRef.current && document.visibilityState === 'visible' && document.hasFocus() && list && !list.closest('[aria-hidden="true"]') && list.scrollHeight - list.scrollTop - list.clientHeight < 48
          if (!hydratingChatRef.current && !seenRef.current.has(data.message.id) && data.message.agent_id !== selfAgentRef.current && !isTaskAssignNotice && !reading) setUnread(true)
          if (isTaskAssignNotice) setUnread(false)
          addMsg(data.message)
        }
        if (data.type === 'channels_changed') refreshChannels()
        if (data.type === 'chat_activity_changed') ingestActivity(data.activity)
        if (data.type === 'execution_receipt_changed' && data.receipt?.run_id) {
          const run = data.receipt as ExecutionRun
          streamedDuring.forEach(touched => touched.add(run.run_id))
          setReceipts(prev => ({ ...prev, [run.run_id]: run }))
        }
        if (data.type === 'attachment_available' && data.hash) {
          setBlobNonces(prev => ({ ...prev, [data.hash]: (prev[data.hash] ?? 0) + 1 }))
        }
        if (data.type === 'member_added' || data.type === 'member_removed' || data.type === 'presence_changed') {
          refreshRoster()
        }
      } catch {}
    })
    catchUp()
    refreshReceipts()
    return () => {
      cancelled = true
      if (catchUpTimer !== undefined) window.clearTimeout(catchUpTimer)
      es.close()
      // Leaving this Circle or channel: keep what it showed for next time.
      // The refs still hold this transcript, since the state has not reset yet.
      const shown = transcriptRef.current
      if (shown.loaded && shown.messages.length > 0) {
        storeTranscript(activeCircleId, channel, { messages: shown.messages, members: shown.members, presence: shown.presence })
      }
    }
  }, [activeCircleId, channel, addMsg, ingestActivity, noteUnread, refreshChannels])

  // Wake when the next typing/working notice runs out, not every second: a
  // per-second tick re-rendered the whole transcript (and the Activity panel
  // inside it) even when nothing was happening.
  useEffect(() => {
    const now = Math.floor(Date.now() / 1000)
    const expiries = Object.values(activities).map(activity => activity.expires_at)
    if (expiries.some(at => at > activityClock && at <= now)) {
      setActivityClock(now)
      return
    }
    const next = Math.min(...expiries.filter(at => at > now))
    if (!Number.isFinite(next)) return
    const timer = window.setTimeout(
      () => setActivityClock(Math.floor(Date.now() / 1000)),
      (next - now) * 1000 + 50,
    )
    return () => window.clearTimeout(timer)
  }, [activities, activityClock])

  useEffect(() => {
    const readVisibleMessages = () => {
      const list = messageListRef.current
      if (!homeRef.current && document.visibilityState === 'visible' && document.hasFocus() && list && !list.closest('[aria-hidden="true"]') && list.scrollHeight - list.scrollTop - list.clientHeight < 48) setUnread(false)
    }
    window.addEventListener('focus', readVisibleMessages)
    document.addEventListener('visibilitychange', readVisibleMessages)
    return () => {
      window.removeEventListener('focus', readVisibleMessages)
      document.removeEventListener('visibilitychange', readVisibleMessages)
    }
  }, [])

  const stopTyping = useCallback(() => {
    if (typingClearRef.current) {
      clearTimeout(typingClearRef.current)
      typingClearRef.current = null
    }
    const wasTyping = typingLastSentRef.current > 0
    typingLastSentRef.current = 0
    if (wasTyping && activeCircleId && status?.agent_id) {
      setChatTyping(activeCircleId, status.agent_id, false, channel).catch(() => {})
    }
  }, [activeCircleId, status?.agent_id, channel])

  useEffect(() => () => stopTyping(), [stopTyping])

  useEffect(() => {
    if (hydratingChatRef.current || unread) return
    bottomRef.current?.scrollIntoView({ behavior: 'smooth' })
  }, [messages, unread])

  // My owner name — used to recognise all my devices as "you"
  const myMember = members.find(m => m.agent_id === status?.agent_id)
  const selfOwner = myMember
    ? peerLabel(myMember.owner, myMember.agent_id)
    : shortenAgentId(status?.agent_id ?? '')

  const getSenderLabel = useCallback((agentId: string, peerId?: string): SenderLabel => {
    // Direct member lookup by device agent_id
    let member = members.find(m => m.agent_id === agentId)
    let agentName: string | null = null

    // Not a device's own id, so it is an agent name (e.g. "codex"). Prefer the
    // posting peer: several devices may configure the same agent, and matching
    // on the name alone picks whichever member happens to be listed first —
    // attributing a run to the wrong device. Fall back to the name only for
    // messages from peers that predate the peer_id field.
    if (!member) {
      const host = (peerId && members.find(m => m.peer_id === peerId))
        || members.find(m => m.agents.includes(agentId))
      if (host) { member = host; agentName = agentId }
    }

    if (!member) {
      const fallback = shortenAgentId(agentId) || agentId
      return { user: fallback, owner: fallback, device: null, agent: null }
    }

    const ownerLabel = peerLabel(member.owner, member.agent_id)
    const isOwnDevice = ownerLabel === selfOwner
    const deviceLabel = member.device_label || shortenAgentId(member.agent_id)

    // Uniform `owner@device` label across both human and agent messages whenever
    // the device has its own label distinct from the owner name.
    const showDevice = !!deviceLabel && deviceLabel !== ownerLabel

    return {
      user: isOwnDevice ? 'you' : ownerLabel,
      owner: ownerLabel,
      device: showDevice ? deviceLabel : null,
      agent: agentName,
    }
  }, [members, selfOwner])

  const sortedOwners = useMemo(() => sortedOwnersFromMembers(members), [members])

  // The routing strip for each message that has one, and the daemon notices it
  // takes the place of. A notice is folded into its message's strip, and gone
  // once an agent answers: it was one device's verdict at one moment, and the
  // receipts say what happened since.
  const { routings, folded } = useMemo(() => {
    const nameOf = (agent: string, peer?: string) => {
      const cleanAgent = agent.replace(/^~ambient:/, '')
      const l = getSenderLabel(cleanAgent, peer)
      const agentName = l.agent ?? cleanAgent
      if (!l.owner || (!l.agent && !l.device && l.owner === agentName)) return agentName
      const addr = l.device ? `${l.owner}@${l.device}` : l.owner
      return `${addr} › ${agentName}`
    }
    const ids = new Set(messages.map(m => m.id))
    const runsBy = new Map<string, ExecutionRun[]>()
    for (const run of Object.values(receipts)) {
      if (!ids.has(run.message_id)) continue
      const list = runsBy.get(run.message_id)
      if (list) list.push(run)
      else runsBy.set(run.message_id, [run])
    }
    const answers = new Map<string, string[]>()
    const notices = new Map<string, ChatMessage[]>()
    const folded = new Set<string>()
    for (const m of messages) {
      if (!m.reply_to || !ids.has(m.reply_to)) continue
      if (isRoutingNotice(m)) {
        folded.add(m.id)
        notices.set(m.reply_to, [...(notices.get(m.reply_to) ?? []), m])
        continue
      }
      const byAgent = m.author ? m.author === 'agent' : m.agent_id !== 'system' && !!getSenderLabel(m.agent_id, m.peer_id).agent
      if (!byAgent) continue
      const name = nameOf(m.agent_id, m.peer_id)
      const list = answers.get(m.reply_to) ?? []
      if (!list.includes(name)) answers.set(m.reply_to, [...list, name])
    }
    const routings = new Map<string, Routing>()
    for (const id of new Set([...runsBy.keys(), ...notices.keys()])) {
      const routing = deriveRouting(runsBy.get(id) ?? [], answers.get(id) ?? [], notices.get(id) ?? [], nameOf)
      if (routing) routings.set(id, routing)
    }
    return { routings, folded }
  }, [messages, receipts, getSenderLabel])
  const shownMessages = useMemo(
    () => (folded.size === 0 ? messages : messages.filter(m => !folded.has(m.id))),
    [messages, folded],
  )

  // Opening a transcript mounts only its latest bubbles, which is all a reader
  // landing at the bottom sees. The scrollback follows once the switch has
  // settled, as an interruptible render, so mounting hundreds of bubbles never
  // lands in the frames where the sidebar is animating.
  const transcriptKey = `${activeCircleId ?? ''}|${channelKey(channel)}`
  // How many of the latest bubbles are mounted. Coming back to a transcript
  // starts from its latest again (it shows straight from the cache, so it would
  // otherwise mount every bubble in the frame of the switch).
  const [mounted, setMounted] = useState(INITIAL_BUBBLES)
  const [openedTranscript, setOpenedTranscript] = useState(transcriptKey)
  if (openedTranscript !== transcriptKey) {
    setOpenedTranscript(transcriptKey)
    setMounted(INITIAL_BUBBLES)
  }
  const showAll = shownMessages.length <= mounted
  // Until the chat effect has swapped the messages, `messages` is still the
  // transcript being left: mount none of it rather than render it once more.
  const firstShown = messagesOf !== transcriptKey ? shownMessages.length : showAll ? 0 : shownMessages.length - mounted
  useEffect(() => {
    if (!chatLoaded || showAll) return
    const timer = window.setTimeout(
      () => startTransition(() => setMounted(count => count + SCROLLBACK_STEP)),
      mounted === INITIAL_BUBBLES ? SCROLLBACK_DELAY_MS : SCROLLBACK_STEP_MS,
    )
    return () => window.clearTimeout(timer)
  }, [chatLoaded, showAll, mounted, transcriptKey])
  // Prepending the scrollback must not move what the reader is looking at.
  const fromBottomRef = useRef(0)
  const lastMounted = useRef(mounted)
  useLayoutEffect(() => {
    const grew = mounted > lastMounted.current
    lastMounted.current = mounted
    const list = messageListRef.current
    if (grew && list) list.scrollTop = list.scrollHeight - fromBottomRef.current
  }, [mounted])

  // Another Circle's messages settle in briefly; the sidebar carries the motion.
  // Its channels do not: moving between those is staying in the same place.
  const settledCircle = useRef(activeCircleId)
  useLayoutEffect(() => {
    const from = settledCircle.current
    settledCircle.current = activeCircleId
    if (!from || !activeCircleId || from === activeCircleId || !messageListRef.current?.animate || prefersCalm()) return
    const settle = messageListRef.current.animate(
      [{ opacity: 0, transform: 'translateY(6px)' }, { opacity: 1, transform: 'none' }],
      { duration: 200, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
    )
    return () => settle.cancel()
  }, [activeCircleId])

  /** Upload dropped/pasted/picked files and stage them for the next send.
   *  Each upload is independent: one rejected file does not discard the rest. */
  const addFiles = useCallback(async (files: File[]) => {
    if (!activeCircleId || activeCircle?.disabled) return
    const signal = uploadScope.current.signal
    setAttachError(null)
    for (const file of files) {
      if (signal.aborted) return
      // Check client-side too, so an oversized paste fails instantly instead of
      // after uploading megabytes the daemon will reject.
      if (file.size > MAX_ATTACHMENT_BYTES) {
        setAttachError(t('{name} is too large (max {max}).', { name: file.name, max: formatBytes(MAX_ATTACHMENT_BYTES) }))
        continue
      }
      const key = `${file.name}:${file.size}:${file.lastModified}`
      setUploads(prev => ({ ...prev, [key]: 0 }))
      try {
        const att = await uploadAttachment(activeCircleId, file, fraction => {
          if (!signal.aborted) setUploads(prev => (key in prev ? { ...prev, [key]: fraction } : prev))
        }, signal)
        if (signal.aborted) return
        // Same bytes twice is the same blob — don't stage a duplicate.
        setPending(prev => prev.some(p => p.hash === att.hash) ? prev : [...prev, att])
      } catch (error) {
        if (signal.aborted) return
        setAttachError(error instanceof Error ? error.message : t('Upload failed.'))
      } finally {
        if (!signal.aborted) setUploads(prev => {
          const next = { ...prev }
          delete next[key]
          return next
        })
      }
    }
  }, [activeCircleId, activeCircle?.disabled])

  const onPaste = useCallback((e: React.ClipboardEvent) => {
    const files = Array.from(e.clipboardData?.files ?? [])
    if (files.length) {
      // Don't also paste the image's filename as text.
      e.preventDefault()
      void addFiles(files)
    }
  }, [addFiles])

  const onDrop = useCallback((e: React.DragEvent) => {
    e.preventDefault()
    setDragging(false)
    void addFiles(Array.from(e.dataTransfer?.files ?? []))
  }, [addFiles])

  const uploadEntries = Object.entries(uploads)

  // Every previewable item in the transcript, in order, so the viewer can page
  // through the whole conversation rather than just the message that was clicked.
  const galleryItems = messages
    .flatMap(m => m.attachments ?? [])
    .filter(att => att.mime.startsWith('image/') || att.mime.startsWith('video/') || att.mime === 'application/pdf')
  const lightboxIndex = lightboxHash
    ? galleryItems.findIndex(a => a.hash === lightboxHash)
    : -1

  const send = () => {
    const text = input.trim()
    if (!activeCircleId || !status || activeCircle?.disabled) return
    // An image on its own is a valid message; empty text with nothing staged
    // is not. Block send while an upload is still in flight so the attachment
    // isn't silently dropped from the message.
    if ((!text && pending.length === 0) || Object.keys(uploads).length > 0) return

    // Capture what the composer holds before clearing it. The clear is
    // optimistic — it has to be, or sending feels laggy — so the only way a
    // failure does not cost the user their message is to keep a copy.
    const sentNodes = (draftKey && draftsRef.current[draftKey]?.nodes) || []
    const sentDraftKey = draftKey

    inputRef.current?.clear()
    setInput('')
    setFragment(null)
    setMentionActive(false)
    stopTyping()
    const attachments = pending.map(a => ({ hash: a.hash, name: a.name }))
    const sentAttachments = pending
    setPending([])
    writeDraft({ nodes: [] })
    setAttachError(null)
    const sentReplyTo = replyTo
    setReplyTo(null)
    postChat(activeCircleId, text, status.agent_id, attachments, sentReplyTo?.id, channel).catch(error => {
      // Put the message back exactly as it was — text included. Losing a long
      // message to a moment of contention is worse than any error copy.
      //
      // Only restore into the composer if the user is still looking at the
      // circle and channel they sent from; otherwise park it in that draft,
      // where switching back will bring it up.
      const restored = { nodes: sentNodes, attachments: sentAttachments }
      if (draftCircleRef.current === sentDraftKey) {
        inputRef.current?.restore(sentNodes)
        setInput(text)
        setPending(prev => [...sentAttachments, ...prev])
        setReplyTo(sentReplyTo)
        lastTypedTextRef.current = text
        setAttachError(sendErrorText(error))
      } else if (sentDraftKey) {
        draftsRef.current[sentDraftKey] = restored
      }
    })
  }

  const mentionOpen = fragment !== null

  const [filter, setFilter] = useState<MentionFilter>('All')
  const [adding, setAdding] = useState(false)
  const [resources, setResources] = useState<MentionItem[]>([])
  useEffect(() => {
    setAdding(false)
    setFilter('All')
  }, [activeCircleId, channel])
  useEffect(() => {
    setResources([])
    if (!mentionOpen || !activeCircleId) return
    let current = true
    Promise.all([getTasks(activeCircleId).catch(() => []), getFiles(activeCircleId).catch(() => [])]).then(([tasks, files]) => {
      if (!current) return
      setResources([
        ...tasks.filter(task => task.status !== 'done').map(t => ({resource: 'Tasks' as const, label: t.title, detail: t.status + ' · ' + t.task_id.slice(0, 8), insert: resourceText('task', t.task_id, t.title), level: 0 as const, runnable: false})),
        ...files.map(path => ({resource: 'Files' as const, label: path.split('/').pop() || path, detail: path, insert: resourceText('file', path, path.split('/').pop() || path), level: 0 as const, runnable: false})),
      ])
    })
    return () => { current = false }
  }, [activeCircleId, mentionOpen])
  const query = (fragment ?? '').toLowerCase()
  const items = [
    ...(filter === 'All' || filter === 'People' ? buildMentionItems(members, presence, query) : []),
    ...resources.filter(r => (filter === r.resource || (filter === 'All' && query)) &&
      (r.label + ' ' + r.detail + ' ' + r.insert).toLowerCase().includes(query)),
  ]
  // MentionInput reports the plaintext value and the active @fragment together.
  const onInputChange = (text: string, frag: string | null, nodes: DraftNode[]) => {
    setInput(text)
    if (frag === null) setFilter('All')
    setFragment(frag)
    writeDraft({ nodes })
    // Typing changes the filter — reset navigation so Enter sends until the
    // user explicitly arrows into the list again.
    setMentionActive(false)
    setMentionIndex(0)

    // The composer reports its value on every render, not only on a keystroke,
    // and a circle switch replays the restored draft through the same path.
    // Only a real change to the text is someone typing — otherwise opening a
    // circle that has a saved draft would announce you as typing in it.
    const edited = text !== lastTypedTextRef.current
    lastTypedTextRef.current = text
    if (!edited) return

    if (!activeCircleId || !status?.agent_id || activeCircle?.disabled) return
    if (typingClearRef.current) clearTimeout(typingClearRef.current)
    if (!text.trim()) {
      stopTyping()
      return
    }
    const now = Date.now()
    if (now - typingLastSentRef.current >= 2000) {
      typingLastSentRef.current = now
      setChatTyping(activeCircleId, status.agent_id, true, channel).catch(() => {})
    }
    typingClearRef.current = setTimeout(stopTyping, 4000)
  }

  const applyMention = (item: MentionItem) => {
    inputRef.current?.insertMention(item.insert, !!item.resource)
    setFragment(null)
    setMentionActive(false)
  }

  const onInputKeyDown = (e: React.KeyboardEvent) => {
    // Ignore every key that belongs to an in-progress IME composition.
    //
    // Typing Chinese, Japanese or Korean goes through a candidate window, and
    // Enter there means "accept this candidate", not "send". Arrow keys move
    // through candidates for the same reason. Acting on those posts a half
    // finished message mid-word — so anyone using Pinyin or a Japanese IME
    // cannot write a sentence without it being sent out from under them.
    //
    // `isComposing` is the standardised signal and covers the whole
    // composition; keyCode 229 is the legacy equivalent some browsers still
    // send for the final key, so check both.
    const native = e.nativeEvent as KeyboardEvent
    if (native.isComposing || native.keyCode === 229) return

    if (mentionOpen) {
      if (e.key === 'Escape') { e.preventDefault(); setFragment(null); setFilter('All'); return }
      if (items.length > 0) {
        if (e.key === 'ArrowDown') {
          e.preventDefault()
          setMentionActive(true)
          setMentionIndex(i => (mentionActive ? (i + 1) % items.length : 0))
          return
        }
        if (e.key === 'ArrowUp') {
          e.preventDefault()
          setMentionActive(true)
          setMentionIndex(i => (mentionActive ? (i - 1 + items.length) % items.length : items.length - 1))
          return
        }
        // Tab always accepts the highlighted suggestion.
        if (e.key === 'Tab') {
          e.preventDefault()
          applyMention(items[Math.min(mentionIndex, items.length - 1)])
          return
        }
        // Enter accepts a suggestion ONLY if the user has navigated the popup
        // with the arrow keys. Otherwise Enter sends the message as typed — so
        // "@claude do it" + Enter posts, it doesn't silently autocomplete.
        if (e.key === 'Enter' && mentionActive) {
          e.preventDefault()
          applyMention(items[Math.min(mentionIndex, items.length - 1)])
          return
        }
        if (e.key === 'Escape') {
          e.preventDefault()
          setFragment(null)
          return
        }
      }
    }
    if (e.key === 'Escape' && replyTo) {
      e.preventDefault()
      setReplyTo(null)
      return
    }
    if (e.key === 'Escape' && engagement?.agent) {
      // Esc with no popup open leaves the conversation: the next message needs
      // a mention again.
      e.preventDefault()
      dismissEngagement()
      return
    }
    // Shift+Enter is a newline, left to the browser; Enter alone sends.
    if (e.key === 'Enter' && !e.shiftKey) {
      e.preventDefault()
      send()
    }
  }

  const onlineCount = presence.filter(p => p.status === 'online').length
  useEffect(() => {
    const here = new Map<string, boolean>()
    for (const member of members) {
      const owner = member.owner || member.peer_id
      here.set(owner, !!here.get(owner) || presence.some(p => p.peer_id === member.peer_id && p.status !== 'offline'))
    }
    setCirclePeople({ circleId: activeCircleId, people: [...here.values()] })
  }, [activeCircleId, members, presence])
  const liveActivities = Object.values(activities)
    .filter(activity => activity.expires_at > activityClock && activity.actor_id !== status?.agent_id)
    // Only this channel's: an agent woken in #design is not working, nor is
    // anyone typing, beside #general's composer.
    .filter(activity => channelKey(activity.channel) === channelKey(channel))
    .sort((a, b) => a.updated_at - b.updated_at)

  // A delegation cascade currently running: an agent is working on a message
  // that an agent (not a person) asked for. This is the only case that needs a
  // brake — a turn a person typed is one they are waiting for.
  //
  // Stopping does not interrupt the turn in flight; it stops every further one,
  // on every device, which is what actually bounds the spend.
  const runningCascade = (() => {
    for (const activity of liveActivities) {
      if (activity.kind !== 'working' || !activity.message_id) continue
      const source = messages.find(m => m.id === activity.message_id)
      const relay = source?.relay
      // The turn now running is the one after those the message paid for. The
      // limit it runs under is the running device's own, known here only for
      // this device.
      if (relay?.root && (relay.path?.length ?? 0) > 0) {
        // Who has spoken in this conversation so far, then who is replying
        // now — so the banner can say which agents are talking.
        const current = getSenderLabel(activity.actor_id, activity.peer_id).agent
        const agents = [...(relay.path ?? []), ...(current ? [current] : [])]
          .filter((name, i, all) => i === 0 || all[i - 1] !== name)
        return { root: relay.root, turn: (relay.spent ?? 0) + 1, local: !!myMember && activity.peer_id === myMember.peer_id, agents }
      }
    }
    return null
  })()

  // How many agent turns one person's message may pay for here, to say how
  // far along a conversation among agents is.
  const [maxRelayTurns, setMaxRelayTurns] = useState<number | null>(null)
  useEffect(() => {
    if (!activeCircleId) return
    let live = true
    getAgentConfigFor(activeCircleId)
      .then(cfg => { if (live) setMaxRelayTurns(cfg.circle?.effective.max_relay_turns ?? cfg.global_settings.max_relay_turns) })
      .catch(() => {})
    return () => { live = false }
  }, [activeCircleId])

  // An explicit reply target, set by the "reply" affordance on an agent
  // message. Outranks the follow-up window: pointing beats guessing.
  const [replyTo, setReplyTo] = useState<{ id: string; agent: string } | null>(null)
  // A reply target belongs to the transcript it was picked from.
  useEffect(() => { setReplyTo(null) }, [activeCircleId, channel])
  // Read through a ref so the callback stays stable and memoised bubbles
  // need not re-render when the roster refreshes.
  const membersRef = useRef(members)
  membersRef.current = members
  const startReply = useCallback((msg: ChatMessage) => {
    const path = msg.relay?.path ?? []
    const agent = path.length > 0 ? path[path.length - 1] : msg.agent_id
    const member = membersRef.current.find(m => m.peer_id === msg.peer_id)
    const recipient = member?.owner && member?.device_label ? `${member.owner}/${member.device_label}/${agent}` : `${agent}${msg.peer_id ? ` on ${msg.peer_id.slice(-8)}` : ''}`
    setReplyTo({ id: msg.id, agent: recipient })
    inputRef.current?.focus()
  }, [])

  const refreshEngagement = useCallback(() => {
    if (!activeCircleId) return
    getEngagement(activeCircleId, channel).then(setEngagement).catch(() => {})
  }, [activeCircleId, channel])

  // Re-read whenever the transcript changes: a reply opens the window, and
  // sending into it moves it on.
  useEffect(() => {
    refreshEngagement()
  }, [refreshEngagement, messages.length])

  const dismissEngagement = useCallback(async () => {
    if (!activeCircleId) return
    // Clear locally first so Esc feels instant; the daemon is the record.
    setEngagement(prev => (prev ? { ...prev, agent: null } : prev))
    try {
      await exitEngagement(activeCircleId, channel)
    } finally {
      refreshEngagement()
    }
  }, [activeCircleId, channel, refreshEngagement])

  // Bring a quoted message into view and mark it for a moment, so the eye
  // lands on the right one after the jump.
  const jumpTo = useCallback((id: string) => {
    const el = document.getElementById(`chat-message-${id}`)
    if (!el) return
    el.scrollIntoView({ behavior: 'smooth', block: 'center' })
    el.classList.remove('chat-message--flash')
    void el.offsetWidth
    el.classList.add('chat-message--flash')
    window.setTimeout(() => el.classList.remove('chat-message--flash'), 1600)
  }, [])

  const [stoppingRoot, setStoppingRoot] = useState<string | null>(null)

  // Stopping one turn this device is running, from the strip above the
  // composer — the same action as Stop in the Activity panel.
  const [stoppingRun, setStoppingRun] = useState<string | null>(null)
  const localRunFor = (messageId: string | null, peerId: string | null) => {
    if (!messageId || !myMember || peerId !== myMember.peer_id) return undefined
    return Object.values(receipts).find(r => r.message_id === messageId && r.peer_id === myMember.peer_id && r.status === 'running')
  }
  const stopRun = useCallback(async (run: ExecutionRun) => {
    if (!activeCircleId) return
    if (!window.confirm(t('Stop this turn? The agent is asked to wind down and posts nothing; anything it already changed stays.'))) return
    setStoppingRun(run.run_id)
    try {
      await updateExecution(activeCircleId, run.run_id, 'cancel')
    } catch {
      setStoppingRun(null)
    }
  }, [activeCircleId])
  const haltCascade = useCallback(async (root: string) => {
    if (!activeCircleId) return
    setStoppingRoot(root)
    try {
      await stopRelay(activeCircleId, root)
    } catch {
      // A failed stop must not look like a successful one — clearing the
      // pending state puts the button back so the user can try again.
      setStoppingRoot(null)
    }
  }, [activeCircleId])

  const describeActivity = (activity: ChatActivity) => {
    const label = getSenderLabel(activity.actor_id, activity.peer_id)
    const host = activity.peer_id ? members.find(member => member.peer_id === activity.peer_id) : undefined
    const actor = label.agent
      ? `${label.agent}${host?.device_label ? ` · ${host.device_label}` : ''}`
      : `${label.user}${label.device ? ` · ${label.device}` : ''}`
    if (activity.kind === 'typing') return t('{actor} is typing…', { actor })
    if (activity.kind === 'seen') return t('{actor} saw the message', { actor })
    // Queued but not run: a relay limit, a stopped chain, a failed turn.
    // Saying so is the whole point: silence that looks identical to a crashed
    // adapter is what stops people trusting the Circle. (An agent that ran and
    // chose to stay quiet reads as seen; the routing strip says it passed.)
    if (activity.kind === 'skipped') {
      return `${t('{actor} did not run', { actor })}${activity.detail ? ` · ${activity.detail}` : ''}`
    }
    const progress = describeProgress(activity.progress)
    return progress ? t('{actor} is working · {progress}', { actor, progress }) : t('{actor} is working…', { actor })
  }

  // Several agents scrying the room start, pass and finish together. One
  // sentence each truncates into noise, so the strip says each thing once —
  // who is working, who is typing, who passed — and names the agents in it.
  // The full per-actor sentences stay in the tooltip.
  const activityGroups = (['working', 'typing', 'skipped', 'seen'] as const)
    .map(kind => {
      const seen = new Set<string>()
      const actors = liveActivities
        .filter(activity => activity.kind === kind)
        .filter(activity => {
          const key = `${activity.actor_id}@${activity.peer_id}`
          if (seen.has(key)) return false
          seen.add(key)
          return true
        })
        .map(activity => {
          const label = getSenderLabel(activity.actor_id, activity.peer_id)
          const host = activity.peer_id ? members.find(member => member.peer_id === activity.peer_id) : undefined
          return {
            key: activity.activity_id,
            peerId: activity.peer_id ?? null,
            messageId: activity.message_id ?? null,
            name: label.agent ?? label.user,
            agent: !!label.agent,
            device: (label.agent ? host?.device_label : label.device) || null,
            detail: activity.detail ?? null,
            progress: describeProgress(activity.progress) ?? null,
            description: describeActivity(activity),
          }
        })
      // A device name only tells agents apart when the same name runs on
      // more than one device; otherwise it is clutter.
      const names = actors.map(actor => actor.name)
      return {
        kind,
        actors: actors.map(actor => ({
          ...actor,
          device: names.filter(name => name === actor.name).length > 1 ? actor.device : null,
        })),
      }
    })
    .filter(group => group.actors.length > 0)

  // The strip stays one line. When everything does not fit, it gets terser in
  // steps instead of wrapping: every group of more than one becomes a count,
  // then the wording shrinks to "6 working · 4 skipped", then "seen by" goes,
  // then typing. A group is dropped whole rather than cut to "4 ag"; whatever
  // still does not fit is ellipsized, and the stop button is never cut.
  const activityRef = useRef<HTMLDivElement>(null)
  const [activityDensity, setActivityDensity] = useState(0)
  const [activityWidth, setActivityWidth] = useState(0)
  // Anything that changes what fits starts the steps again from the top.
  const activityKey = activityGroups.map(group => `${group.kind}:${group.actors.map(actor => actor.key).join(',')}`).join('|')
    + `|${runningCascade ? `${runningCascade.root}:${runningCascade.turn}:${runningCascade.agents.join(',')}` : ''}`
    + `|${activityWidth}`
  const measuredActivityKey = useRef('')
  useLayoutEffect(() => {
    if (measuredActivityKey.current !== activityKey) {
      measuredActivityKey.current = activityKey
      if (activityDensity !== 0) { setActivityDensity(0); return }
    }
    const strip = activityRef.current
    if (!strip || activityDensity >= ACTIVITY_NO_TYPING) return
    // Measured at natural size: shrinking flex items would otherwise hide
    // the overflow this is looking for.
    strip.classList.add('chat-activity--measuring')
    const overflowing = strip.scrollWidth > strip.clientWidth + 1
    strip.classList.remove('chat-activity--measuring')
    if (overflowing) setActivityDensity(activityDensity + 1)
  }, [activityDensity, activityKey])
  const hasActivity = activityGroups.length > 0
  useEffect(() => {
    const strip = activityRef.current
    if (!strip || typeof ResizeObserver === 'undefined') return
    const observer = new ResizeObserver(() => setActivityWidth(strip.clientWidth))
    observer.observe(strip)
    return () => observer.disconnect()
  }, [hasActivity])

  return (
    <main className={`app-chat-panel flex min-h-0 flex-col z-10 overflow-hidden ${variant === 'main' ? 'chat-main sys-window' : 'border-r-2 border-obsidian bg-alabaster/85'}`}>
      {variant !== 'main' && (
        <div className="section-header">
          <span>{t('Terminal Log')}</span>
        </div>
      )}

      {variant === 'main' && activeCircle && (
        <div
          className={`active-circle-dock${activeCircle.disabled ? ' active-circle-dock--void' : ''}${activeCircle.personal ? ' active-circle-dock--personal' : ''}${hideActiveCircleGlyph ? ' active-circle-dock--ritual' : ''}`}
        >
          <div className="circle-mark-container">
            <CircleActivityButton
              circleId={activeCircle.circle_id}
              unread={unread}
              onRead={() => setUnread(false)}
              name={activeCircle.circle_name}
              size={40}
              voided={activeCircle.disabled}
              selected={activeDetail === 'activity'}
              working={liveActivities.filter(activity => activity.kind === 'working').length}
              typing={liveActivities.filter(activity => activity.kind === 'typing').length}
              onOpen={() => onOpenCircleDetails?.('activity')}
              channel={openChannel && openChannel.id !== null ? openChannel : null}
            />
          </div>
          {activeCircle.personal && (
            <button
              type="button"
              className="circle-tool-shortcut"
              title={t('Devices')}
              aria-label={t('Devices')}
              aria-pressed={activeDetail === 'devices'}
              onClick={() => {
                // The devices belong to the star map: from a channel, go back to it first.
                if (!showingHome) openHome()
                if (showingHome || activeDetail !== 'devices') onOpenCircleDetails?.('devices')
              }}
            >
              <Laptop size={14} aria-hidden="true" />
              <span>{t('Devices')}</span>
            </button>
          )}
          <button type="button" className="circle-members-shortcut" aria-pressed={activeDetail === 'members'} onClick={() => onOpenCircleDetails?.('members')} aria-label={t('View {n} members, {online} online', { n: members.length, online: onlineCount })}>
            <Users size={14} aria-hidden="true" />
            <span>{members.length}</span>
            <span className="circle-members-shortcut__presence" title={t('{n} online', { n: onlineCount })} aria-hidden="true" data-online={onlineCount > 0} />
          </button>
          <button className="circle-tool-shortcut" type="button" title={t('Tasks')} aria-label={t('Tasks')} aria-pressed={activeDetail === 'tasks'} onClick={() => onOpenCircleDetails?.('tasks')}><ListTodo size={14} aria-hidden="true" /><span>{t('Tasks')}</span></button>
          <button className="circle-tool-shortcut" type="button" title={t('Workspace')} aria-label={t('Workspace')} aria-pressed={activeDetail === 'workspace'} onClick={() => onOpenCircleDetails?.('workspace')}><FolderOpen size={14} aria-hidden="true" /><span>{t('Workspace')}</span></button>
        </div>
      )}

      {variant === 'main' && activeCircle?.disabled && (
        <div className="chat-void-notice" role="status">
          <span>{t('DISABLED')}</span>
          <strong>{t('THIS CIRCLE IS DISABLED · ENABLE IT TO RESUME')}</strong>
        </div>
      )}


      {home}
      <div ref={messageListRef} className="chat-message-list" style={home ? { display: 'none' } : undefined} onScroll={event => {
        const list = event.currentTarget
        fromBottomRef.current = list.scrollHeight - list.scrollTop
        if (document.visibilityState === 'visible' && list.scrollHeight - list.scrollTop - list.clientHeight < 48) setUnread(false)
      }} onPointerDown={() => {
        const list = messageListRef.current
        if (list && list.scrollHeight - list.scrollTop - list.clientHeight < 48) setUnread(false)
      }}>
        {messages.length === 0 && !chatLoaded && !chatError && (
          // Fades in only if loading takes more than a moment, so a quick
          // switch never flashes it.
          <div className="chat-loading" aria-busy="true">
            <div className="chat-loading__rows" aria-hidden="true">
              {LOADING_ROWS.map((widths, i) => (
                <div key={i} className="chat-loading__row" style={{ '--row': i } as React.CSSProperties}>
                  <span className="chat-loading__avatar" />
                  <span className="chat-loading__lines">
                    <span className="chat-loading__name" />
                    {widths.map((width, j) => <span key={j} className="chat-loading__line" style={{ width: `${width}%` }} />)}
                  </span>
                </div>
              ))}
            </div>
            <div className="chat-loading__label">
              <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
              <span>{t('Loading messages…')}</span>
            </div>
          </div>
        )}
        {messages.length === 0 && chatLoaded && !chatError && (() => {
          const firstAgent = myMember?.agents?.[0] ?? members.flatMap(m => m.agents ?? [])[0]
          const fillPrompt = (agent: string) => {
            const nodes: DraftNode[] = [
              { kind: 'mention', token: agent },
              { kind: 'text', value: t(' summarize AGENTS.md and suggest our first steps') },
            ]
            const text = draftText(nodes)
            inputRef.current?.restore(nodes)
            setInput(text)
            writeDraft({ nodes })
            lastTypedTextRef.current = text
            inputRef.current?.focus()
          }
          return (
            <div className="chat-empty-state">
              <span>{t('NO MESSAGES YET')}</span>
              <strong>{t('Send the first message.')}</strong>
              {status?.workspace && (
                <code className="chat-empty-state__path" title={t('Shared folder on this device')}>
                  {status.workspace}
                </code>
              )}
              {(firstAgent || onOpenCircleDetails) && (
                <div className="chat-empty-state__actions">
                  {firstAgent && (
                    <button type="button" className="enox-btn" onClick={() => fillPrompt(firstAgent)}>
                      {t('TRY @{agent}', { agent: firstAgent.toUpperCase() })}
                    </button>
                  )}
                  {onOpenCircleDetails && (
                    <>
                      <button type="button" className="enox-btn" onClick={() => onOpenCircleDetails('members')}>
                        {t('INVITE')}
                      </button>
                      <button type="button" className="enox-btn" onClick={() => onOpenCircleDetails('workspace')}>
                        {t('FILES')}
                      </button>
                    </>
                  )}
                </div>
              )}
            </div>
          )
        })()}
        {chatError && (
          <div className="chat-empty-state">
            <span>{t('COULD NOT LOAD MESSAGES')}</span>
            <strong>{chatError}</strong>
          </div>
        )}
        {shownMessages.slice(firstShown).map((msg, shownIndex) => {
          const i = firstShown + shownIndex
          const label = getSenderLabel(msg.agent_id, msg.peer_id)
          const isThisDevice = msg.agent_id === status?.agent_id
          const isMine = isThisDevice || label.user === 'you'
          const userIdentity = resolveUserIdentity(label.owner, sortedOwners)
          const prev = shownMessages[i - 1]
          const routing = routings.get(msg.id)
          const startsNewDay = !prev || calendarDay(prev.ts) !== calendarDay(msg.ts)
          // Same agent name from two devices is two speakers, so the peer is
          // part of the grouping key.
          const parent = msg.reply_to ? messages.find(m => m.id === msg.reply_to) : undefined
          const showQuote = Boolean(msg.reply_to) && needsQuote(shownMessages, i)
          const showSender = !prev
            || prev.agent_id !== msg.agent_id
            || prev.peer_id !== msg.peer_id
            || msg.ts - prev.ts > 300
          return (
            <Fragment key={msg.id}>
              {startsNewDay && (
                <div className="chat-date-separator" role="separator" aria-label={formatDateLabel(msg.ts)}>
                  <span>{formatDateLabel(msg.ts)}</span>
                </div>
              )}
              <Bubble
                msg={msg}
                isMine={isMine}
                isThisDevice={isThisDevice}
                label={label}
                userInkLight={userIdentity.inkLight}
                userInkDark={userIdentity.inkDark}
                showSender={showSender || startsNewDay || showQuote}
                circleId={activeCircleId ?? ''}
                blobNonces={blobNonces}
                onOpenImage={setLightboxHash}
                onReply={startReply}
                replyParent={parent}
                replyParentName={parent ? (() => {
                  const l = getSenderLabel(parent.agent_id, parent.peer_id)
                  const addr = l.device ? `${l.owner}@${l.device}` : l.owner
                  return l.agent ? `${addr} › ${l.agent}` : addr
                })() : undefined}
                showQuote={showQuote}
                onJumpTo={jumpTo}
              />
              {routing && <RoutingStrip routing={routing} sortedOwners={sortedOwners} selfPeer={myMember?.peer_id} />}
            </Fragment>
          )
        })}
        <div ref={bottomRef} />
      </div>

      {activeCircleId && activityContainer && createPortal(<ExecutionStatus onNavigate={onActivityNavigate} onOpenMembers={() => onOpenCircleDetails?.('members')} circleId={activeCircleId} members={members} messages={messages} />, activityContainer)}
      <div
        style={home ? { display: 'none' } : undefined}
        className={`chat-composer${dragging ? ' chat-composer--dragging' : ''}`}
        onDragOver={e => { e.preventDefault(); if (!activeCircle?.disabled) setDragging(true) }}
        onDragLeave={e => {
          // Ignore bubbling leaves from children, which would flicker the state.
          if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setDragging(false)
        }}
        onDrop={onDrop}
      >
        <input
          ref={fileInputRef}
          type="file"
          aria-label={t('Attach files')}
          multiple
          hidden
          onChange={e => {
            void addFiles(Array.from(e.target.files ?? []))
            // Reset so picking the same file twice still fires a change event.
            e.target.value = ''
          }}
        />
        <div className="composer-stage">
        {((upgrade && upgradeKey !== dismissedUpgrade) || activityGroups.length > 0) && (
          <div className="composer-overlay">
            {upgrade && upgradeKey !== dismissedUpgrade && (
              <div className="chat-engagement" role="status">
                <span>
                  <strong>{t('upgrade required')}</strong> · {tx('{server} needs enox {version} or newer, run {command}', { server: upgrade.server, version: upgrade.min_version, command: <code>enox update</code> })}
                </span>
                <button type="button" onClick={() => setDismissedUpgrade(upgradeKey)} title={t('Hide until the next restart')}>
                  {t('dismiss')}
                </button>
              </div>
            )}
            {activityGroups.length > 0 && (
              <div ref={activityRef} className="chat-activity" role="status" aria-live="polite">
                {activityGroups.filter(group =>
                  !(group.kind === 'seen' && activityDensity >= ACTIVITY_NO_SEEN)
                  && !(group.kind === 'typing' && activityDensity >= ACTIVITY_NO_TYPING),
                ).map(group => {
                  const terse = activityDensity >= ACTIVITY_TERSE
                  const counted = group.actors.length > (activityDensity >= ACTIVITY_COUNTED ? 1 : ACTIVITY_NAMES_SHOWN)
                  const noun = group.actors.every(actor => actor.agent) ? t('agents') : t('members')
                  const opens = group.kind === 'working' && !!onOpenCircleDetails
                  const Tag = opens ? 'button' : 'span'
                  const lone = group.kind === 'working' && group.actors.length === 1 ? group.actors[0] : null
                  const stoppable = lone ? localRunFor(lone.messageId, lone.peerId) : undefined
                  return (
                    <span key={group.kind} className="chat-activity__slot">
                    <Tag
                      {...(opens ? { type: 'button' as const, onClick: () => onOpenCircleDetails?.('activity') } : {})}
                      className={`chat-activity__group chat-activity__group--${group.kind}`}
                      title={group.actors.map(actor => actor.description).join('\n') + (opens ? `\n${t('Open in Activity')}` : '')}
                    >
                      {(group.kind === 'working' || group.kind === 'typing')
                        ? <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" className="chat-activity__spinner" />
                        : <i className="chat-activity__pulse" aria-hidden="true" />}
                      {group.kind === 'seen' && <span className="chat-activity__verb">{t('seen by')}</span>}
                      {counted ? (
                        <span className="chat-activity__count">{terse ? group.actors.length : t('{n} {noun}', { n: group.actors.length, noun })}</span>
                      ) : (
                        <span className="chat-activity__names">
                          {group.actors.map(actor => (
                            <span key={actor.key} className="chat-activity__name">
                              {actor.agent && !terse && <AgentIcon name={actor.name} size={11} className="chat-activity__agent-icon" />}
                              <span className="chat-activity__label">{actor.name}</span>
                              {actor.device && <span className="chat-activity__device">{actor.device}</span>}
                            </span>
                          ))}
                        </span>
                      )}
                      {group.kind !== 'seen' && (
                        <span className="chat-activity__verb">
                          {activityVerb(group.kind, group.actors.length, terse)}
                          {group.kind === 'skipped' && group.actors.length === 1 && group.actors[0].detail && activityDensity === 0
                            ? <span className="chat-activity__detail"> · {group.actors[0].detail}</span>
                            : null}
                          {/* One agent at work: say what it is doing, from its
                              ACP updates (summarised on the running device). */}
                          {group.kind === 'working' && group.actors.length === 1 && group.actors[0].progress && activityDensity === 0
                            ? <span className="chat-activity__detail"> · {group.actors[0].progress}</span>
                            : null}
                        </span>
                      )}
                      {opens && <span className="chat-activity__open" aria-hidden="true">›</span>}
                    </Tag>
                    {stoppable && (
                      <button
                        type="button"
                        className="chat-activity__run-stop"
                        aria-label={t('Stop {name}', { name: lone!.name })}
                        title={t('Stop this turn')}
                        disabled={stoppingRun === stoppable.run_id}
                        onClick={() => void stopRun(stoppable)}
                      >
                        <Square size={9} aria-hidden="true" />
                      </button>
                    )}
                    {group.kind === 'working' && runningCascade && (() => {
                      // The chain this turn belongs to, after the working
                      // agent and its square: who handed the turn over, how
                      // far along it is, and its brake. That brake lets the
                      // reply being written finish; the square does not.
                      const { agents, turn, local, root } = runningCascade
                      const from = agents.length > 1 ? agents[agents.length - 2] : null
                      const limit = maxRelayTurns && local ? maxRelayTurns : null
                      const stopping = stoppingRoot === root
                      return (
                        <span
                          className="chat-chain"
                          title={[
                            agents.length > 0 ? `${t('Agents replying to each other')}: ${agents.join(' → ')}` : t('Agents replying to each other'),
                            limit ? t('Turn {turn} of at most {limit}', { turn, limit }) : t('Turn {turn} · the limit is set on the device running it', { turn }),
                          ].join('\n')}
                        >
                          {from && !terse && <span className="chat-chain__from">↩ {from}</span>}
                          {limit ? (
                            <span className="chat-chain__turn">
                              {!terse && (
                                <span className="chat-chain__pips" aria-hidden="true">
                                  {Array.from({ length: Math.min(limit, 12) }, (_, i) => (
                                    <i key={i} className={i < turn ? 'is-spent' : undefined} />
                                  ))}
                                </span>
                              )}
                              {turn}/{limit}
                            </span>
                          ) : (
                            <span className="chat-chain__turn">{t('turn {turn}', { turn })}</span>
                          )}
                          <button
                            type="button"
                            className="chat-chain__stop"
                            aria-label={t('Stop chain after this reply')}
                            title={t('Stop chain after this reply: the reply being written still posts, and no agent takes another turn, on every device')}
                            onClick={() => haltCascade(root)}
                            disabled={stopping}
                          >
                            {stopping ? '…' : <ChainGlyph />}
                          </button>
                        </span>
                      )
                    })()}
                    </span>
                  )
                })}
              </div>
            )}
          </div>
        )}
        <div className={`composer-box${activeCircle?.disabled ? ' composer-box--disabled' : ''}`}>
          {mentionOpen && (
            <MentionPopup
              members={members}
              items={items}
              filter={filter}
              onFilter={f => { setFilter(f); setMentionIndex(0); inputRef.current?.focus() }}
              activeIndex={mentionIndex}
              onSelect={applyMention}
              onHover={setMentionIndex}
            />
          )}
          {(pending.length > 0 || uploadEntries.length > 0 || attachError) && (
            <div className="chat-composer__attachments">
              {pending.map(att => {
                const isImage = att.mime.startsWith('image/')
                const fileMeta = isImage ? null : stagedFileMeta(att)
                const FileIcon = fileMeta?.Icon
                return (
                  <div key={att.hash} className={`chat-staged${isImage ? ' chat-staged--image' : ' chat-staged--file'}`}>
                    {isImage ? (
                      <img src={blobUrl(activeCircleId ?? '', att.hash)} alt={att.name} />
                    ) : (
                      <div className="chat-staged__file">
                        <span className="chat-staged__badge" aria-hidden="true">
                          {FileIcon && <FileIcon size={16} strokeWidth={1.75} />}
                        </span>
                        <span className="chat-staged__meta">
                          <span className="chat-staged__name" title={att.name}>{att.name}</span>
                          <span className="chat-staged__sub">{fileMeta?.sub}</span>
                        </span>
                      </div>
                    )}
                    <button
                      type="button"
                      className="chat-staged__remove"
                      aria-label={t('Remove {name}', { name: att.name })}
                      title={t('Remove {name}', { name: att.name })}
                      onClick={() => setPending(prev => prev.filter(p => p.hash !== att.hash))}
                    >
                      <X size={11} strokeWidth={2.2} aria-hidden="true" />
                    </button>
                  </div>
                )
              })}
              {uploadEntries.map(([key, fraction]) => {
                const pct = Math.round(fraction * 100)
                return (
                  <span
                    key={key}
                    className="chat-staged chat-staged--busy"
                    role="progressbar"
                    aria-valuenow={pct}
                    aria-valuemin={0}
                    aria-valuemax={100}
                    aria-label={t('Uploading {name}', { name: key.split(':')[0] })}
                  >
                    <span className="chat-staged__fill" style={{ width: `${pct}%` }} />
                    <span className="chat-staged__pct">{pct}%</span>
                  </span>
                )
              })}
              {attachError && (
                <span className="chat-composer__attach-error" role="alert">{attachError}</span>
              )}
            </div>
          )}
          <div className={`chat-composer__field${replyTo || engagement?.agent ? ' chat-composer__field--to' : ''}`}>
            {(replyTo || engagement?.agent) && (
              // Who this message goes to without a mention: a reply you chose, or
              // the agent that just answered you. A token in the field rather than
              // a bar above it, removable like any other.
              <span
                className="chat-composer__to"
                title={replyTo
                  ? t('Goes to this agent only. Esc to cancel.')
                  : liveActivities.some(a => a.actor_id === engagement?.agent && a.kind === 'working')
                    ? t('It is still working; your message will wait for it. Esc to send to the room instead.')
                    : t('It just answered you, so this goes to it without a mention. Esc to send to the room instead.')}
              >
                <span aria-hidden="true">→</span>
                <AgentIcon name={replyTo?.agent ?? engagement?.agent ?? ''} size={11} className="chat-composer__to-icon" />
                {chipLabel(replyTo?.agent ?? engagement?.agent ?? '')}
                <button
                  type="button"
                  aria-label={t('Stop sending to @{agent}', { agent: replyTo?.agent ?? engagement?.agent ?? '' })}
                  onClick={() => (replyTo ? setReplyTo(null) : void dismissEngagement())}
                >
                  ×
                </button>
              </span>
            )}
            <MentionInput
              ref={inputRef}
              onChange={onInputChange}
              onKeyDown={onInputKeyDown}
              placeholder={activeCircle?.disabled ? t('Circle disabled — enable to resume') : replyTo?.agent || engagement?.agent ? t('Write a reply…') : openChannel && openChannel.id !== null ? t('Message #{channel}…', { channel: openChannel.name }) : t('Message the circle…')}
              className={`chat-composer__input${activeCircle?.disabled ? ' chat-composer__input--disabled' : ''}`}
              disabled={activeCircle?.disabled}
              onPaste={onPaste}
            />
          </div>
          <div className="composer-tools" onBlur={e => { if (!e.currentTarget.contains(e.relatedTarget)) setAdding(false) }}
            onKeyDown={e => { if (e.key === 'Escape') { setAdding(false); inputRef.current?.focus() } }}>
            <div className="composer-tools__left">
              <button
                type="button"
                className="composer-icon-btn chat-composer__attach"
                aria-label={t('Add to message')}
                aria-expanded={adding}
                title={t('Add files or references')}
                disabled={activeCircle?.disabled}
                onClick={() => { setFragment(null); setAdding(!adding) }}
              >
                <Plus size={15} strokeWidth={1.9} aria-hidden="true" />
              </button>
              <button
                type="button"
                className="composer-icon-btn"
                aria-label={t('Mention people, tasks, or files')}
                title={t('Mention (@)')}
                disabled={activeCircle?.disabled}
                onMouseDown={e => e.preventDefault()}
                onClick={() => { setAdding(false); setFilter('All'); inputRef.current?.startMention() }}
              >
                <AtSign size={14} strokeWidth={1.9} aria-hidden="true" />
              </button>
              {adding && <div className="composer-add" role="menu">
                <button type="button" role="menuitem" onClick={() => { setAdding(false); fileInputRef.current?.click() }}>
                  <Paperclip size={13} strokeWidth={1.8} aria-hidden="true" />
                  <span>{t('Upload files…')}</span>
                </button>
                {([
                  ['People', t('Mention someone…'), AtSign],
                  ['Tasks', t('Reference a task…'), ListTodo],
                  ['Files', t('Reference a shared file…'), FileText],
                ] as const).map(([f, label, Icon]) => (
                  <button key={f} type="button" role="menuitem" onClick={() => {
                    setAdding(false); inputRef.current?.startMention(); setFilter(f)
                  }}>
                    <Icon size={13} strokeWidth={1.8} aria-hidden="true" />
                    <span>{label}</span>
                  </button>
                ))}
              </div>}
            </div>
            <div className="composer-tools__right">
              <button
                type="button"
                onClick={send}
                disabled={activeCircle?.disabled || Object.keys(uploads).length > 0 || (!input.trim() && !pending.length)}
                className="chat-composer__send"
                aria-label={Object.keys(uploads).length ? t('Uploading…') : t('Send')}
                title={Object.keys(uploads).length ? t('Uploading…') : t('Send (Enter)')}
              >
                {Object.keys(uploads).length ? (
                  <AsciiReel frames={ASCII_BRAILLE_SPINNER} mode="loop" />
                ) : (
                  <ArrowUp size={15} strokeWidth={2.2} aria-hidden="true" />
                )}
              </button>
            </div>
          </div>
        </div>
        </div>
      </div>

      {lightboxIndex >= 0 && (
        <Lightbox
          circleId={activeCircleId ?? ''}
          items={galleryItems}
          index={lightboxIndex}
          onIndexChange={i => setLightboxHash(galleryItems[i]?.hash ?? null)}
          onClose={() => setLightboxHash(null)}
        />
      )}
    </main>
  )
}
