import type { Circle, Status, Presence, ChatMessage, Attachment, ChatActivity, EngagementView, Channel, Task, Member, PendingEntry, Proposal, ProposalDetail, AgentConfigView, DiscoveredAgent, AgentPlugin, ConnectivitySettings, InviteConnectivity, WardenMode, DmEndpoint, DmConversation, DmMessage, DmTarget } from './types'
import { t } from './i18n'

const api = (circleId: string) => `/circles/${circleId}/api`

// The daemon injects the local API token into the served HTML as
// window.__ENOX_TOKEN__. Every API call presents it; WebSocket/EventSource
// (which cannot set headers) append it as ?token=.
const TOKEN: string = (window as unknown as { __ENOX_TOKEN__?: string }).__ENOX_TOKEN__ ?? ''
const REQUEST_TIMEOUT_MS = 10_000
// Invite operations can resolve bootstrap addresses (2 × 5s) and contact a relay (15s).
const INVITE_TIMEOUT_MS = 45_000

function authHeaders(extra?: Record<string, string>): Record<string, string> {
  return TOKEN ? { Authorization: `Bearer ${TOKEN}`, ...extra } : { ...extra }
}

/** Append the token as a query param for WS/SSE URLs that can't send headers. */
export function withToken(url: string): string {
  if (!TOKEN) return url
  return url + (url.includes('?') ? '&' : '?') + 'token=' + encodeURIComponent(TOKEN)
}

/** An HTTP failure that kept the status and the daemon's error `code`.
 *
 *  Throwing a bare `Error(data.error)` loses both, which left callers unable
 *  to tell a transient refusal from a permanent one — every failure looked
 *  equally final. */
export class ApiError extends Error {
  constructor(message: string, readonly status: number, readonly code?: string) {
    super(message)
    this.name = 'ApiError'
  }
}

/** How many times a `circle_busy` refusal is retried before giving up. */
const BUSY_RETRIES = 3

const sleep = (ms: number) => new Promise(resolve => window.setTimeout(resolve, ms))

async function request<T>(url: string, init: RequestInit, attempt = 0, timeoutMs = REQUEST_TIMEOUT_MS): Promise<T> {
  const controller = new AbortController()
  const timeout = window.setTimeout(() => controller.abort(), timeoutMs)
  let res: Response
  let data: unknown
  let unreadable: unknown
  try {
    res = await fetch(url, { ...init, signal: controller.signal })
    // The body is read under the same deadline. Headers can arrive and the
    // body still stall, and a caller waiting on it would then wait forever.
    try {
      data = await res.json()
    } catch (error) {
      if (error instanceof DOMException && error.name === 'AbortError') throw error
      unreadable = error
    }
  } catch (error) {
    if (error instanceof DOMException && error.name === 'AbortError') {
      throw new Error(t('Enoxian is taking too long to respond. Try again in a moment.'))
    }
    throw error
  } finally {
    window.clearTimeout(timeout)
  }
  if (!res.ok) {
    let msg = `${res.status} ${url}`
    let code: string | undefined
    const body = data as { error?: string; code?: string } | null | undefined
    if (body?.error) msg = body.error
    if (body?.code) code = body.code

    // `circle_busy` means the daemon could not open a transaction on the
    // control document, so it refused *before* changing anything. That makes
    // it the one failure worth retrying automatically even on a POST: there is
    // no half-applied write to duplicate, and the daemon says so itself with a
    // Retry-After header. Contention lasts a moment; a message lost to it is
    // the user's, and permanent.
    if (code === 'circle_busy' && attempt < BUSY_RETRIES) {
      const after = Number(res.headers.get('Retry-After')) || 1
      await sleep(Math.min(after * 1000, 2000) * (attempt + 1))
      return request<T>(url, init, attempt + 1, timeoutMs)
    }
    throw new ApiError(msg, res.status, code)
  }
  if (unreadable !== undefined) throw unreadable
  return data as T
}

async function get<T>(url: string): Promise<T> {
  return request<T>(url, { headers: authHeaders() })
}

async function post<T>(url: string, body: unknown, timeoutMs = REQUEST_TIMEOUT_MS): Promise<T> {
  return request<T>(url, {
    method: 'POST',
    headers: authHeaders({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
  }, 0, timeoutMs)
}

async function patch<T>(url: string, body: unknown): Promise<T> {
  return request<T>(url, {
    method: 'PATCH',
    headers: authHeaders({ 'Content-Type': 'application/json' }),
    body: JSON.stringify(body),
  })
}


/** The Circles on this device. The one only the user's own devices are in
 *  comes first, under a readable name instead of its `~devices-…` id. */
export const getCircles = async () => {
  const circles = await get<Circle[]>('/circles')
  return circles
    .map(c => c.personal ? { ...c, circle_name: t('My constellation') } : c)
    .sort((a, b) => Number(!!b.personal) - Number(!!a.personal))
}
// Device-level (not circle-scoped): how this device reacts to chat mentions.
export const getAgentConfigFor = (circleId?: string | null) =>
  get<AgentConfigView>(`/api/agent-config${circleId ? `?circle_id=${encodeURIComponent(circleId)}` : ''}`)
export const getAgentConfig = () => get<AgentConfigView>('/api/agent-config')
// Probe well-known agents for local install status (read-only; runs nothing).
export const discoverAgents = () =>
  get<{ agents: DiscoveredAgent[] }>('/api/agent-config/discover')
export const getAgentPlugins = () =>
  get<{ plugins: AgentPlugin[]; registry?: { url: string; fetched_at: string | null } }>('/api/agent-plugins')
export interface InstallPluginOptions {
  /** Registry plugins: mention under this handle instead of the default. */
  handle?: string
  /** Registry plugins installed here: move to the registry's current version. */
  upgrade?: boolean
  /** Accept a prebuilt release whose publisher gave no checksum. */
  allow_unverified?: boolean
}
export const installAgentPlugin = (pluginId: string, options: InstallPluginOptions = {}) =>
  post<{ ok: boolean; plugin: string; command: string[] }>(`/api/agent-plugins/${encodeURIComponent(pluginId)}/install`, options)
export const uninstallAgentPlugin = (pluginId: string) =>
  post<{ ok: boolean; plugin: string }>(`/api/agent-plugins/${encodeURIComponent(pluginId)}/uninstall`, {})
/** Which ACP Registry icon each agent handle (lowercased) shows. */
export const getAgentIcons = () =>
  get<{ icons: Record<string, string> }>('/api/agent-icons')
/** A registry entry's SVG icon, as cached by this device. The token rides as
 *  a query param because a CSS mask cannot send an Authorization header. */
export const agentIconUrl = (id: string) =>
  withToken(`/api/agent-icons/${encodeURIComponent(id)}.svg`)
export const refreshAgentRegistry = () =>
  post<{ ok: boolean; fetched_at: string | null }>('/api/agent-registry/refresh', {})
export const setAgentReaction = (reaction: 'push' | 'pull') =>
  post('/api/agent-config/reaction', { reaction })
/** Change engagement settings in one scope.
 *
 *  Omit `circle_id` for the global settings. At Circle scope an explicit `null`
 *  clears the override so the setting inherits again — which is why this takes
 *  `T | null` rather than `T | undefined`. */
export const setEngagement = (patch: {
  ambient_responders?: number | null
  ambient_rotate_count?: boolean | null
  max_concurrent_runs?: number
  circle_id?: string
  reaction?: 'push' | 'pull' | null
  engagement_window_secs?: number | null
  ambient?: string[] | null
  max_relay_turns?: number | null
  warden_mode?: WardenMode | null
  /** Device scope only: which recommended settings this device answered. */
  recommended_seen?: number
}) => post<{ ok: boolean }>('/api/agent-config/engagement', patch)
export const addAgent = (name: string, driver: string, command: string[], working_dir?: string) =>
  post('/api/agent-config/agents', { name, driver, command, working_dir })
export const removeAgent = (name: string) =>
  post('/api/agent-config/agents/remove', { name })
export const getStatus = (id: string) => get<Status>(`${api(id)}/status`)
export const getConnectivitySettings = (id: string) =>
  get<ConnectivitySettings>(`${api(id)}/connectivity`)
export const setForceRelay = (id: string, forceRelay: boolean) =>
  post<{ force_relay: boolean; active: boolean; restarted: boolean }>(
    `${api(id)}/connectivity`, { force_relay: forceRelay },
  )
export const getWho = (id: string) => get<Presence[]>(`${api(id)}/who`)
/** Query string selecting a channel; empty for `#general`. */
const channelQuery = (channel?: string | null) =>
  channel ? `?channel=${encodeURIComponent(channel)}` : ''

/** One channel's transcript; `channel` is an id, null/undefined for `#general`. */
export const getChat = (id: string, since?: number, channel?: string | null) => {
  const params = new URLSearchParams()
  if (since) params.set('since', String(since))
  if (channel) params.set('channel', channel)
  const qs = params.toString()
  return get<ChatMessage[]>(`${api(id)}/chat${qs ? `?${qs}` : ''}`)
}
export const postChat = (
  id: string,
  text: string,
  agentId: string,
  attachments: { hash: string; name: string }[] = [],
  replyTo?: string | null,
  channel?: string | null,
) => post(`${api(id)}/chat`, {
  text, agent_id: agentId, attachments, reply_to: replyTo ?? null,
  ...(channel ? { channel } : {}),
})

/** Every channel, `#general` (id null) first. */
// Private messages: this device's copy of its conversations.
export const getDms = (id: string) =>
  get<{ me: DmEndpoint; conversations: DmConversation[] }>(`${api(id)}/dm`)
export const getDm = (id: string, conversation: string) =>
  get<{ conversation: DmConversation; messages: DmMessage[] }>(`${api(id)}/dm/${encodeURIComponent(conversation)}`)
export const sendDm = (id: string, to: string, text: string, replyTo?: string) =>
  post<{ message: DmMessage; conversation: string }>(`${api(id)}/dm`, { to, text, reply_to: replyTo })
export const markDmRead = (id: string, conversation: string) =>
  post<{ ok: boolean }>(`${api(id)}/dm/${encodeURIComponent(conversation)}/read`, {})
export const getDmTargets = (id: string) =>
  get<{ agents: DmTarget[]; people: DmTarget[] }>(`${api(id)}/dm/targets`)
/** Let an agent on this device take, or refuse, other people's private
 *  messages. Its owner's always reach it. */
export const setDmAccept = (id: string, agent: string, accept: boolean) =>
  post<{ refused: string[] }>(`${api(id)}/dm/settings`, { agent, accept })
export const getChannels = (id: string) => get<Channel[]>(`${api(id)}/channels`)
export const createChannel = (id: string, name: string, purpose: string, agentId: string) =>
  post<Channel>(`${api(id)}/channels`, { name, purpose, agent_id: agentId })
export const updateChannel = (
  id: string,
  channel: string,
  change: { name?: string; purpose?: string; archived?: boolean },
) => patch<Channel>(`${api(id)}/channels/${encodeURIComponent(channel)}`, change)

/** Largest upload the daemon will accept. Mirrors MAX_ATTACHMENT_BYTES. */
export const MAX_ATTACHMENT_BYTES = 10 * 1024 * 1024

/** Blob bytes URL. The token rides as a query param because <img> cannot send
 *  an Authorization header. */
export const blobUrl = (id: string, hash: string) =>
  withToken(`${api(id)}/blobs/${hash}`)

/** Upload one attachment, reporting progress as a 0..1 fraction.
 *
 *  Uses XMLHttpRequest rather than fetch: fetch cannot report *upload*
 *  progress without a duplex request stream, which is not broadly supported.
 *  Also bypasses the shared `request` helper, since an upload sends a raw body
 *  and can legitimately outlast the 10s JSON timeout.
 *
 *  `signal` lets the caller cancel an in-flight upload. */
export function uploadAttachment(
  id: string,
  file: File,
  onProgress?: (fraction: number) => void,
  signal?: AbortSignal,
): Promise<Attachment> {
  const url = `${api(id)}/chat/attachments?name=${encodeURIComponent(file.name)}`
  return new Promise<Attachment>((resolve, reject) => {
    const xhr = new XMLHttpRequest()
    xhr.open('POST', url)
    for (const [k, v] of Object.entries(authHeaders({ 'Content-Type': 'application/octet-stream' }))) {
      xhr.setRequestHeader(k, v)
    }

    xhr.upload.onprogress = e => {
      // Without a total we cannot show a fraction; the caller falls back to an
      // indeterminate state rather than inventing a number.
      if (e.lengthComputable && e.total > 0) onProgress?.(e.loaded / e.total)
    }
    // The bytes are on the wire but the daemon still has to hash and sniff
    // them, so hold just below complete until the response actually lands.
    xhr.upload.onload = () => onProgress?.(0.99)

    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        try {
          onProgress?.(1)
          resolve(JSON.parse(xhr.responseText))
        } catch {
          reject(new Error('Malformed upload response'))
        }
        return
      }
      let msg = t('Upload failed ({status})', { status: xhr.status })
      try {
        const data = JSON.parse(xhr.responseText)
        if (data.error) msg = data.error
      } catch {}
      reject(new Error(msg))
    }
    xhr.onerror = () => reject(new Error(t('Upload failed — is the daemon running?')))
    xhr.ontimeout = () => reject(new Error(t('Upload timed out')))
    xhr.onabort = () => reject(new DOMException('Upload cancelled', 'AbortError'))

    if (signal) {
      if (signal.aborted) {
        xhr.abort()
        return
      }
      signal.addEventListener('abort', () => xhr.abort(), { once: true })
    }
    xhr.send(file)
  })
}
export const getChatActivity = (id: string) =>
  get<ChatActivity[]>(`${api(id)}/chat/activity`)
export const setChatTyping = (id: string, actorId: string, typing: boolean, channel?: string | null) =>
  post<{ok: boolean}>(`${api(id)}/chat/activity`, { actor_id: actorId, typing, ...(channel ? { channel } : {}) })
/** What the next mention-less message will do: route to an agent, or nothing. */
export const getEngagement = (id: string, channel?: string | null) =>
  get<EngagementView>(`${api(id)}/chat/engagement${channelQuery(channel)}`)
/** Dismiss the follow-up window — the composer's Esc. */
export const exitEngagement = (id: string, channel?: string | null) =>
  post<{ ok: boolean }>(`${api(id)}/chat/engagement/exit${channelQuery(channel)}`, {})

/** Halt a delegation cascade: no further relayed turns run, on any device.
 *  `root` comes off any message in the cascade (`msg.relay.root`). */
export const stopRelay = (id: string, root: string) =>
  post<{ok: boolean, root: string}>(`${api(id)}/chat/relay/stop`, { root })
export const getTasks = (id: string) => get<Task[]>(`${api(id)}/tasks`)
export const createTask = (
  id: string,
  title: string,
  description: string,
  agentId: string,
  parentTaskId?: string | null,
) =>
  post(`${api(id)}/tasks`, {
    title,
    description,
    created_by: agentId,
    ...(parentTaskId ? { parent_task_id: parentTaskId } : {}),
  })
export const claimTask = (id: string, taskId: string, agentId: string, takeover = false) =>
  post(`${api(id)}/claim`, { task_id: taskId, agent_id: agentId, ...(takeover ? { takeover: true } : {}) })
export const unclaimTask = (id: string, taskId: string, agentId: string, force = false) =>
  post(`${api(id)}/unclaim`, { task_id: taskId, agent_id: agentId, ...(force ? { force: true } : {}) })
export const assignTask = (
  id: string,
  taskId: string,
  assignee: string | null,
  assigneePeerId: string | null,
  actorId: string,
  channel?: string | null,
) =>
  post(`${api(id)}/assign`, {
    task_id: taskId,
    assignee,
    assignee_peer_id: assigneePeerId,
    agent_id: actorId,
    ...(channel ? { channel } : {}),
  })
export const doneTask = (id: string, taskId: string, agentId: string) =>
  post(`${api(id)}/done`, { task_id: taskId, agent_id: agentId })
export const reopenTask = (id: string, taskId: string, agentId: string) =>
  post(`${api(id)}/reopen`, { task_id: taskId, agent_id: agentId })
export const getFiles = (id: string) => get<string[]>(`${api(id)}/files`)
export const workspaceFileUrl = (id: string, path: string) =>
  withToken(`${api(id)}/files/raw?path=${encodeURIComponent(path)}`)
export const uploadWorkspaceFile = (id: string, path: string, bytes: ArrayBuffer | Uint8Array) =>
  request<{status: string, path: string}>(
    `${api(id)}/files/upload?path=${encodeURIComponent(path)}`,
    {
      method: 'POST',
      headers: authHeaders({ 'Content-Type': 'application/octet-stream' }),
      body: bytes instanceof Uint8Array ? bytes.slice().buffer : bytes,
    },
  )
export const createFile = (id: string, path: string, content = '') =>
  post<{status: string, path: string}>(`${api(id)}/files/create`, { path, content })
export const renameFile = (id: string, from: string, to: string) =>
  post<{status: string, from: string, to: string}>(`${api(id)}/files/rename`, { from, to })
export const deleteFile = (id: string, path: string) =>
  post<{status: string, path: string}>(`${api(id)}/files/delete`, { path })

// ── Proposals (M14) ──────────────────────────────────────────────────────────
export const getProposals = (id: string) => get<Proposal[]>(`${api(id)}/proposals`)
export const getProposalDetail = (id: string, proposalId: string) =>
  get<ProposalDetail>(`${api(id)}/proposals/${proposalId}`)
export const acceptProposal = (id: string, proposalId: string) =>
  post<{status: string}>(`${api(id)}/proposals/${proposalId}/accept`, {})
export const rejectProposal = (id: string, proposalId: string) =>
  post<{status: string}>(`${api(id)}/proposals/${proposalId}/reject`, {})
export const revertProposal = (id: string, proposalId: string) =>
  post<{status: string}>(`${api(id)}/proposals/${proposalId}/revert`, {})

// ── Member management (M11) ──────────────────────────────────────────────────
export const getMembers = (id: string) => get<Member[]>(`/circles/${id}/members`)
export const getPending = (id: string) => get<PendingEntry[]>(`/circles/${id}/members/pending`)
export const approveMember = (id: string, peerId: string, role: string, owner: string, adminSig: string) =>
  post<{status: string}>(`/circles/${id}/members/approve`, { peer_id: peerId, role, owner, admin_signature: adminSig })
export const rejectMember = (id: string, peerId: string, adminSig: string) =>
  post<{status: string}>(`/circles/${id}/members/reject`, { peer_id: peerId, admin_signature: adminSig })
export const removeMember = (id: string, peerId: string, adminSig: string) =>
  post<{status: string}>(`/circles/${id}/members/remove`, { peer_id: peerId, admin_signature: adminSig })

export const initCircle = (name: string, owner?: string, joinPolicy?: string, dir?: string) =>
  post<{status: string, circle_id?: string}>('/api/init', { name, owner, join_policy: joinPolicy, dir })
export const enterCircle = (target: string, owner?: string, secret?: string, peer?: string, dir?: string) =>
  post<{status: string, circle_id?: string}>('/api/enter', { target, owner, secret, peer, dir }, INVITE_TIMEOUT_MS)
export const inviteCircle = (id: string) =>
  post<{invite_uri: string, long_invite_uri?: string, short_note?: string | null, connectivity: InviteConnectivity}>(`${api(id)}/invite`, {}, INVITE_TIMEOUT_MS)
export const enableCircle = (id: string) =>
  post<{status: string}>(`${api(id)}/enable`, {})
export const disableCircle = (id: string) =>
  post<{status: string}>(`${api(id)}/disable`, {})
// An admin hands its key to another member before leaving, which waits on
// that member's reply — longer than an ordinary request.
// `deleteFiles` also moves this device's copy of the workspace to the trash.
export const leaveCircle = (id: string, opts: { deleteFiles?: boolean } = {}) =>
  post<{status: string, admin_handed_to?: string | null, files?: 'trashed' | 'missing' | null, files_error?: string | null}>(
    `${api(id)}/leave`, opts.deleteFiles ? { delete_files: true } : {}, INVITE_TIMEOUT_MS)

interface SharedStreamEntry {
  source: EventSource
  refs: number
}

const sharedStreams = new Map<string, SharedStreamEntry>()

/** Share one `/api/events` EventSource per circle across AppContext, ChatPanel,
 *  and RightPanel. Without sharing, each browser tab holds 3 permanent HTTP/1.1
 *  SSE sockets, so opening just 2 tabs saturates Chromium's 6-connection-per-origin
 *  limit and causes every POST (/api/chat, /api/tasks) to hang until timeout. */
function subscribeCircleStream(circleId: string): EventSource {
  let entry = sharedStreams.get(circleId)
  if (!entry || entry.source.readyState === EventSource.CLOSED) {
    entry = {
      source: new EventSource(withToken(`${api(circleId)}/events`)),
      refs: 0,
    }
    sharedStreams.set(circleId, entry)
  }
  entry.refs += 1
  const { source } = entry

  let closed = false
  const listeners: Array<{ type: string; listener: EventListenerOrEventListenerObject; options?: boolean | AddEventListenerOptions }> = []
  let onopenHandler: ((this: EventSource, ev: Event) => unknown) | null = null
  let onerrorHandler: ((this: EventSource, ev: Event) => unknown) | null = null
  let onmessageHandler: ((this: EventSource, ev: MessageEvent) => unknown) | null = null

  const proxy = {
    get url() { return source.url },
    get withCredentials() { return source.withCredentials },
    get readyState() { return closed ? EventSource.CLOSED : source.readyState },
    CONNECTING: EventSource.CONNECTING,
    OPEN: EventSource.OPEN,
    CLOSED: EventSource.CLOSED,
    get onopen() { return onopenHandler },
    set onopen(fn: ((this: EventSource, ev: Event) => unknown) | null) {
      if (onopenHandler) source.removeEventListener('open', onopenHandler as EventListener)
      onopenHandler = fn
      if (fn && !closed) {
        source.addEventListener('open', fn as EventListener)
        if (source.readyState === EventSource.OPEN) {
          queueMicrotask(() => {
            if (!closed && onopenHandler === fn) fn.call(proxy as unknown as EventSource, new Event('open'))
          })
        }
      }
    },
    get onerror() { return onerrorHandler },
    set onerror(fn: ((this: EventSource, ev: Event) => unknown) | null) {
      if (onerrorHandler) source.removeEventListener('error', onerrorHandler as EventListener)
      onerrorHandler = fn
      if (fn && !closed) source.addEventListener('error', fn as EventListener)
    },
    get onmessage() { return onmessageHandler },
    set onmessage(fn: ((this: EventSource, ev: MessageEvent) => unknown) | null) {
      if (onmessageHandler) source.removeEventListener('message', onmessageHandler as EventListener)
      onmessageHandler = fn
      if (fn && !closed) source.addEventListener('message', fn as EventListener)
    },
    addEventListener(type: string, listener: EventListenerOrEventListenerObject, options?: boolean | AddEventListenerOptions) {
      if (closed) return
      listeners.push({ type, listener, options })
      source.addEventListener(type, listener, options)
    },
    removeEventListener(type: string, listener: EventListenerOrEventListenerObject, options?: boolean | EventListenerOptions) {
      source.removeEventListener(type, listener, options)
    },
    dispatchEvent(event: Event) {
      return source.dispatchEvent(event)
    },
    close() {
      if (closed) return
      closed = true
      if (onopenHandler) source.removeEventListener('open', onopenHandler as EventListener)
      if (onerrorHandler) source.removeEventListener('error', onerrorHandler as EventListener)
      if (onmessageHandler) source.removeEventListener('message', onmessageHandler as EventListener)
      onopenHandler = null
      onerrorHandler = null
      onmessageHandler = null
      for (const { type, listener, options } of listeners) {
        source.removeEventListener(type, listener, options)
      }
      listeners.length = 0
      const current = sharedStreams.get(circleId)
      if (current && current.source === source) {
        current.refs -= 1
        if (current.refs <= 0) {
          sharedStreams.delete(circleId)
          source.close()
        }
      }
    },
  }

  return proxy as unknown as EventSource
}

export function chatStream(circleId: string): EventSource {
  return subscribeCircleStream(circleId)
}

export function eventStream(circleId: string): EventSource {
  return subscribeCircleStream(circleId)
}

// ── Identity (global, no circle required) ────────────────────────────────────

export interface IdentityInfo {
  device_label: string
  user_handle: string | null
  has_user_key: boolean
  /** The user's public key, shared with Suzent once linked; draws the avatar. */
  user_pubkey_hex?: string | null
  /** Where things stand with Suzent on this computer, as last seen. */
  suzent?: { state: string; message?: string } | null
  /** The identity's roster, once this device keeps one. */
  roster?: { version: number; devices: number; profile_name?: string | null; post_quantum?: boolean } | null
  /** Which build stream `enox update` follows. Read-only: switching channels
   *  is an update, not a preference. */
  update_channel?: string
}

export const getIdentity = () => get<IdentityInfo>('/api/identity')

export const setIdentity = (body: { device_label?: string; user_handle?: string }) =>
  post<{ status: string }>('/api/identity', body)

export const linkDevice = (handle: string, mnemonic: string) =>
  post<{ status: string; user_handle: string; circle_id?: string | null }>('/api/identity/link', { handle, mnemonic })

/** One of the user's devices, from the roster this device keeps. */
export interface MyDevice {
  device_key: string
  fingerprint: string
  name: string
  /** full, chat or read */
  preset: string
  can_link: boolean
  this_device: boolean
  online: boolean
  last_seen: string | null
  /** Circles here that the device is in. */
  circles: string[]
  /** Circles this device offered it that it has not taken yet. */
  pending_circles: string[]
  /** It shares a Circle with this device and can take an offer. */
  reachable: boolean
}

export interface MyDevices {
  devices: MyDevice[]
  circles: { id: string; name: string; personal?: boolean }[]
}

export const getMyDevices = () => get<MyDevices>('/api/identity/devices')

export const offerCircleToDevice = (device_key: string, circle_id: string) =>
  post<{ status: string; circles: number }>('/api/identity/devices/offer', { device_key, circle_id })

export const cancelDeviceOffer = (device_key: string, circle_id: string) =>
  post<{ status: string; removed: number }>('/api/identity/devices/offer/cancel', { device_key, circle_id })

export const createUserIdentity = (user_handle: string) =>
  post<{ status: string; handle: string; mnemonic: string; circle_id?: string | null; note: string }>(
    '/api/identity/create-user', { user_handle }
  )

export const ensureConstellation = () =>
  post<{ circle_id?: string | null }>('/api/identity/constellation', {})

// ─────────────────────────────────────────────────────────────────────────────

export function wsYjsUrl(circleId: string, filePath: string): string {
  const proto = location.protocol === 'https:' ? 'wss' : 'ws'
  return withToken(`${proto}://${location.host}/circles/${circleId}/ws/yjs?path=${encodeURIComponent(filePath)}`)
}

export const getExecutions = (id: string) => get<{
  verified_at?: Record<string, number>
  local_backends?: Record<string, 'online' | 'offline'>
  peer_id?: string
  runs: import('./types').ExecutionRun[]
  /** The message each listed run or skip answers; absent from older daemons. */
  sources?: Record<string, import('./types').RunSource>
  activity?: Record<string, import('./types').RunActivity>
  usage?: Record<string, import('./types').RunUsage>
  spend?: import('./types').RunSpend[]
  readiness?: import('./types').Readiness
  skips?: import('./types').AdmissionSkip[]
}>(`${api(id)}/chat/deliveries`)
export interface AgentCard {
  handle: string
  owner: string
  device: string
  agent: string
  path: string
  local: boolean
  exists: boolean
  summary: string
}
export const getAgentCards = (id: string) => get<{ cards: AgentCard[] }>(`${api(id)}/agent-cards`)
export interface WardenField { label: string; default?: string | null; secret: boolean }
export interface WardenKind {
  id: string
  name: string
  description: string
  protocol: 'rules' | 'systemone' | 'decisions' | 'openai_chat' | 'openai_responses' | 'anthropic_messages' | 'gemini'
  endpoint?: string | null
  model?: string | null
  needs_key: boolean
  /** Where to get a key for this decider. */
  key_url?: string | null
  builtin: boolean
  fields: Record<string, WardenField>
  key_hint?: string | null
}
export interface WardenConfig {
  decider: string
  endpoint?: string | null
  model?: string | null
  key_env?: string | null
  timeout_secs: number
  agent_messages?: boolean
}
export interface WardenDecision {
  choice: { admit: boolean; mode?: 'single' | 'room' | 'vote' | null; listeners: number; max_listeners: number; agents: string[] }
  decider: string
  spec_version: string
  p_admit?: number
  p_success?: Record<string, number>
  scores?: Record<string, number>
  p_agent?: Record<string, number>
  reason: string
  fallback?: string
  cost_usd?: number
  latency_ms?: number
  input_tokens?: number
  cached_tokens?: number
}
export interface WardenRecord {
  ts: number
  message_id: string
  phase: 'shadow' | 'act' | 'sampled' | 'vote'
  decision?: WardenDecision
  executed?: { by: string; agents: string[] }
  vote?: {
    ballots: { agent: string; conclusion?: string; result: string }[]
    groups: string[][]
    judged_by: string
    action: string
    posted_by?: string
    added?: string
  }
}
export interface WardenView {
  mode: WardenMode
  config: WardenConfig
  problem?: string | null
  kinds: WardenKind[]
  spec_toml: string
  spec: { version: string; modes: string[]; admit_threshold: number; lambda: number; [key: string]: unknown }
  spec_source: { kind: 'default' | 'file' | 'invalid'; error?: string }
  spec_path?: string
}
export const getWarden = () => get<WardenView>('/api/warden')
export const getWardenModels = (decider?: string, endpoint?: string | null) => {
  const params = new URLSearchParams()
  if (decider) params.set('decider', decider)
  if (endpoint) params.set('endpoint', endpoint)
  const q = params.toString()
  return get<{ models: string[] }>(`/api/warden/models${q ? `?${q}` : ''}`)
}
export const setWardenConfig = (patch: Partial<WardenConfig>) =>
  post<{ ok: boolean; config: WardenConfig }>('/api/warden/config', patch)
export const setWardenKey = (decider: string, api_key: string | null) =>
  post<{ key_hint: string | null }>('/api/warden/key', { decider, api_key })
export const setWardenSpec = (toml: string, modes?: string[]) => post<{ spec: unknown }>('/api/warden/spec', { toml, modes })
export const resetWardenSpec = () => post<{ spec: unknown }>('/api/warden/spec/reset', {})
export const testWarden = (text: string, circle_id?: string | null, from_agent = false) =>
  post<{ decision: WardenDecision; questions: string[]; input: string }>('/api/warden/test', { text, circle_id, from_agent }, 30_000)
export const getWardenDecisions = (id: string, limit = 50) =>
  get<{ mode: WardenMode; records: WardenRecord[] }>(`${api(id)}/warden/decisions?limit=${limit}`)
export const updateExecution = (id: string, run: string, action: 'retry' | 'cancel') => post(`${api(id)}/chat/executions/${encodeURIComponent(run)}`, { action })


export interface AgentAuthMethod { id: string; name: string; kind: string; available: boolean }
export interface AgentAuthState {
  status: 'unknown' | 'checking' | 'auth_required' | 'authenticating' | 'terminal' | 'verifying' | 'ready' | 'failed' | 'cancelled'
  methods: AgentAuthMethod[]
  error: string | null
  /** Where to finish a browser sign-in, while the agent waits for it. */
  link?: string | null
}
export const getAgentAuth = () => get<Record<string, AgentAuthState>>('/api/agent-auth')
export const startAgentAuth = (id: string, action: 'probe' | 'login', methodId?: string, circleId?: string | null) =>
  post<AgentAuthState>(`/api/agent-auth/${encodeURIComponent(id)}`, { action, method_id: methodId || null, circle_id: circleId ?? null })
export const cancelAgentAuth = (id: string) => request<{ ok: boolean }>(`/api/agent-auth/${encodeURIComponent(id)}`, {
  method: 'DELETE', headers: authHeaders(),
})
