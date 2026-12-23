export interface Circle {
  circle_id: string
  circle_name: string
  /** Only the user's own devices are in it; it carries invites between them. */
  personal?: boolean
  disabled?: boolean
  /** What leaving with "delete files" would remove on this device. */
  workspace?: CircleWorkspace
}

export interface CircleWorkspace {
  path: string
  /** Directly under ~/enoxian/, where Enoxian makes workspaces. */
  managed: boolean
  /** Already gone: nothing to delete. */
  missing: boolean
  /** Why the folder may not be deleted, if it may not. */
  refused: string | null
}

export interface Status {
  circle_id: string
  circle_name: string
  agent_id: string
  workspace: string
  docs: number
  removed: boolean
  upgrade_required?: UpgradeNotice | null
}

export interface UpgradeNotice {
  min_version: string
  server: string
}

/** What a fresh invite carries for reaching this device. */
export interface InviteConnectivity {
  /** A direct address hint, when this device has one. */
  direct_addr: string | null
  /** The relays the joiner falls back on. */
  relays: string[]
}

export interface ConnectivitySettings {
  force_relay: boolean
  active: boolean
  /** The Iroh relays this Circle falls back on when no direct path opens. */
  relays: string[]
  /** Whether this Circle's content keys resist a quantum computer; absent
   *  while the Circle is stopped on this device. */
  post_quantum?: PqStatus | null
}

/** Where moving a Circle's group to the post-quantum suite stands. */
export type PqStatus =
  | { state: 'post_quantum' }
  | { state: 'no_group' }
  /** `waiting_for`: members still on an enoxian without post-quantum keys. */
  | { state: 'classical'; waiting_for: string[] }

export interface Member {
  ambient_agents?: string[]
  peer_id: string
  owner: string
  agent_id: string
  device_label: string
  agents: string[]
  role: 'admin' | 'member'
}

export interface PendingEntry {
  automatic?: boolean
  approval_error?: string | null
  /** Runs an Enoxian too old for this quantum-resistant Circle; approve once it updates. */
  needs_update?: boolean
  peer_id: string
  owner: string
  agent_id: string
  device_label: string
  agents: string[]
  requested_at: number
}

export interface Presence {
  agent_id: string
  status: 'online' | 'idle' | 'offline'
  last_seen: string
  current_file: string | null
  peer_id: string
  connections: PeerConnection[]
}

export interface PeerConnection {
  kind: 'lan' | 'tailscale' | 'public' | 'relay'
  address: string
}

/** A blob referenced by a chat message. Bytes live in the content-addressed
 *  store and are fetched over the sync stream; only this metadata is in CRDT. */
export interface Attachment {
  hash: string
  mime: string
  name: string
  size: number
  /** Intrinsic pixel size, when the server could read it from the header.
   *  Used to reserve layout space so the transcript doesn't jump on load. */
  width?: number
  height?: number
}

/** Delegation provenance. Present from the daemon that posted the message;
 *  absent on system posts and on messages from peers predating the field. */
export interface Relay {
  /** Id of the human message this cascade is rooted in. */
  root: string
  /** Peer that posted that human message. */
  root_peer?: string
  /** Agent turns the cascade has cost so far. */
  spent: number
  /** Agents on this branch, innermost last. A human post has none; a reply
   *  from an agent ends with that agent, so the one before it is who asked. */
  path?: string[]
}

export interface ChatMessage {
  thread_root?: string | null
  id: string
  agent_id: string
  text: string
  mentions: string[]
  ts: number
  /** Peer that posted the message. Disambiguates agent replies, whose agent_id
   *  is a bare name several devices may share. Empty from older peers. */
  peer_id?: string
  /** Absent on messages from peers predating attachment support. */
  attachments?: Attachment[]
  /** Delegation provenance; absent on system posts and older peers. */
  relay?: Relay
  /** Who wrote this. Defaults to 'human' for messages from older peers. */
  author?: 'human' | 'agent' | 'system'
  /** The message this replies to — explicit addressing, no timer. */
  reply_to?: string | null
  /** Topic channel id; absent/null is `#general`. */
  channel?: string | null
}

/** A topic channel, as `GET /channels` lists it. `#general` has id null. */
export interface Channel {
  id: string | null
  name: string
  purpose: string
  created_by: string
  created_at: number
  archived: boolean
  /** Present on the list endpoint only. */
  message_count?: number
  last_message_id?: string | null
  last_ts?: number | null
}

export interface Proposal {
  id: string
  circle_id: string
  base_snapshot: string
  result_snapshot: string
  changed_paths: string[]
  status: 'pending' | 'accepted' | 'synced' | 'conflicted' | 'rejected' | 'reverted'
  source: string
  actor_id: string | null
  actor_hint: string | null
  confidence: string
  origin_peer_id: string
  origin_device: string
  /** Agents that relayed this work, innermost last, excluding the actor that
   *  wrote the files. `["claude"]` with actor_id "codex" = a person asked
   *  claude, claude asked codex. Empty or absent for direct work. */
  relay_path?: string[]
  created_at: string
}

export interface ProposalFileDiff {
  path: string
  change: 'added' | 'removed' | 'modified'
  before: string | null
  after: string | null
  binary: boolean
}

export interface ProposalDetail extends Proposal {
  files: ProposalFileDiff[]
}

export interface Task {
  task_id: string
  title: string
  description?: string
  parent_task_id?: string | null
  status: 'open' | 'claimed' | 'done'
  created_by: string
  created_by_peer_id?: string
  claimed_by?: string | null
  claimed_by_peer_id?: string | null
  assigned_by?: string | null
  assigned_by_peer_id?: string | null
  unclaimed_by?: string | null
  unclaimed_by_peer_id?: string | null
  completed_by?: string | null
  completed_by_peer_id?: string | null
  taken_over_from?: string | null
  taken_over_from_peer_id?: string | null
  created_at: string
  updated_at: string
}

// Read-only view of this device's ~/.enoxian/agents.toml — how it reacts to
// chat @mentions. Editing stays file-only (the `push` reaction is the toggle
// that lets a mention run a local process).
export interface AgentSummary {
  name: string
  driver: string
  command: string[]
  working_dir: string | null
  // Whether command[0] resolves on this machine's PATH right now.
  installed: boolean
  status: 'ready' | 'missing' | 'runtime_download'
  // Live local backend reachability for daemon-backed ACP agents (e.g. Suzent).
  backend_status?: 'online' | 'offline'
}

export interface AgentPluginRegistryInfo {
  name: string
  license: string
  repository?: string
  website?: string
  icon?: string
}

export interface AgentPlugin {
  id: string
  agent: string
  /** Empty for a native plugin, which pins no version. */
  version: string
  driver: 'acp' | 'argv'
  /** 'npm' for a pinned adapter Enoxian installs, 'native' for a CLI that speaks ACP itself,
   *  'binary' for a prebuilt release, 'uvx' for a pinned Python package installed with uv. */
  kind: 'npm' | 'native' | 'binary' | 'uvx'
  /** False for a native plugin, which never uses Node. */
  requires_node: boolean
  /** Whether this plugin needs `uv`, and whether it is on PATH. */
  requires_uv?: boolean
  uv_installed?: boolean
  /** 'builtin', 'local' (a manifest in ~/.enoxian/plugins) or 'registry' (the ACP Registry). */
  origin?: 'builtin' | 'local' | 'registry'
  /** Display name, license and links for a registry plugin. */
  registry?: AgentPluginRegistryInfo | null
  /** The registry's current version, when it differs from the installed one. */
  update_version?: string | null
  /** For an update that is a prebuilt release: whether its publisher gave a checksum. */
  update_verified?: boolean | null
  /** For a prebuilt release: whether its publisher gave a checksum. */
  verified?: boolean | null
  env?: Record<string, string>
  /** Where to get the CLI when a native plugin is missing. */
  install_url: string
  package: string
  about: string
  source: string
  state: 'missing' | 'installing' | 'broken' | 'ready'
  configured: boolean
  legacy_configured: boolean
  executable: string
  node_runtime_installed: boolean
  node_runtime_version: string | null
  runtime_program: string | null
  runtime_installed: boolean | null
  runtime_login_command: string | null
}

export interface ChatActivity {
  activity_id: string
  actor_id: string
  peer_id: string
  kind: 'typing' | 'seen' | 'working' | 'skipped'
  /** Why, for 'skipped' — e.g. "relay budget spent". */
  detail?: string | null
  message_id: string | null
  /** Topic channel this happens in; absent/null is `#general` (and what an
   *  older device's activity reads as). For an agent turn, the channel of the
   *  message that woke it. */
  channel?: string | null
  /** Task ID this live turn is bound to, when known. */
  task_id?: string | null
  updated_at: number
  expires_at: number
  /** What a running turn is doing, for 'working' only. Absent from older
   *  devices. See `RunProgress` in `src/control/mod.rs`. */
  progress?: RunProgress | null
}

/** One open ACP tool call, reduced to what may leave the running device. */
export interface ToolProgress {
  /** ACP ToolKind: read, edit, delete, move, search, execute, think, fetch, switch_mode, other. */
  kind: string
  /** For execute, the program's name only. */
  program?: string | null
  /** A location inside the workspace, relative to it. */
  path?: string | null
  since: number
}

/** A running turn's progress as the room sees it. */
export interface RunProgress {
  started_at: number
  last_activity_at?: number | null
  tool?: ToolProgress | null
  open_tools: number
  plan_done: number
  plan_total: number
  plan_step?: string | null
}

/** The follow-up window for this device, from `GET /api/chat/engagement`. */
export interface EngagementView {
  /** Agent the next mention-less message routes to, or null if none. */
  agent: string | null
  /** Device that ran the reply, and that a follow-up must wake. */
  peer_id?: string
  /** The agent reply this was resolved from. */
  message_id?: string
  /** Seconds the window lasts; 0 means follow-up routing is off. */
  window_secs: number
}

/** Settings with every question answered, for one scope. */
export interface SettingsView {
  ambient_responders?: number
  ambient_rotate_count?: boolean
  /** How many of the most recent messages still get a turn when this device
   *  comes back to a room that moved on. The rest are marked read without one. */
  ambient_backlog_tail?: number
  /** Listeners a message may burn through before this device gives up on it. */
  ambient_max_attempts?: number
  reaction: 'push' | 'pull'
  /** Seconds an agent stays in conversation with whoever it replied to, so a
   *  follow-up needs no mention. 0 disables follow-up routing. */
  engagement_window_secs: number
  /** Agents that read every human message here, by name. */
  ambient: string[]
  /** Ceiling on agent turns in one delegation chain. */
  max_relay_turns: number
  /** Whether the warden decides who answers unaddressed messages. */
  warden_mode?: WardenMode
}

export type WardenMode = 'off' | 'shadow' | 'act'

/** What one Circle sets for itself. An absent field inherits the global value. */
export interface CircleOverrides {
  ambient_responders?: number
  ambient_rotate_count?: boolean
  ambient_backlog_tail?: number
  ambient_max_attempts?: number
  reaction?: 'push' | 'pull'
  engagement_window_secs?: number
  ambient?: string[]
  max_relay_turns?: number
  warden_mode?: WardenMode
}

/** How one Circle addresses this device, from its roster. */
export interface AddressedAs {
  owner: string
  device_label: string
}

export interface CircleSettingsView {
  circle_id: string
  /** Present once this device has a roster entry in that Circle. */
  addressed_as?: AddressedAs | null
  overrides: CircleOverrides
  /** Global with the overrides applied — what actually happens here. */
  effective: SettingsView
}

export interface AgentConfigView {
  max_concurrent_runs?: number
  reaction: 'push' | 'pull'
  /** Applies everywhere unless a Circle overrides it. */
  global_settings: SettingsView
  /** The active Circle's settings, when one was asked for. */
  circle: CircleSettingsView | null
  config_path: string
  configured: boolean
  agents: AgentSummary[]
  /** Which recommended settings this device has answered, applied or not. 0: never asked. */
  recommended_seen?: number
}

// A well-known agent candidate the backend probed for on this machine.
export interface DiscoveredAgent {
  name: string
  driver: 'acp' | 'argv'
  command: string[]
  about: string
  installed: boolean
  configured: boolean
}

/** Why this device did not act on a message. Local diagnostics: never synced,
 *  never vouched for by a peer, and dropped when the daemon restarts. */
export interface AdmissionSkip {
  message_id: string
  /** Absent when the decision was about the message rather than one agent. */
  agent?: string | null
  reason: string
  /** Times this same decision was re-derived — "still true", not "happened again". */
  count: number
  first_at: number
  last_at: number
}

/** What this device would do with an unaddressed message right now. */
export interface Readiness {
  reaction: 'push' | 'pull'
  ambient: string[]
  ambient_responders: number
  engagement_window_secs: number
  ambient_backlog_tail: number
  ambient_max_attempts: number
  /** Listed as scrying the room but not configured as an agent here, so inert. */
  ambient_unconfigured: string[]
}

/** What a turn running on this device is doing. Reported, never acted on:
 *  ACP has no heartbeat, and a long tool call is work, not a hang. */
export interface RunActivity {
  started_at: number
  last_activity_at?: number | null
  idle_secs: number
  last_kind?: string | null
  last_file?: string | null
  open_tools: { title: string; kind?: string | null; status: string; since: number }[]
  recent_tools?: { title: string; kind?: string | null; status: string; duration_secs: number; finished_at: number }[]
  plan?: { content: string; status: string }[]
  stopping: boolean
}

/** What a turn on this device used, as its agent reported it over ACP
 *  (`usage_update`, and the prompt response's `usage`). Never estimated;
 *  absent when the agent said nothing. A cost is the agent's figure, not a
 *  bill: on a subscription it may be the API-price equivalent. */
export interface RunUsage {
  context_used: number
  context_size: number
  /** What the turn's prompts used, when the agent reports it. */
  tokens?: { input: number; output: number; cached_read: number; cached_write: number; total: number }
  /** What the turn cost, when the agent reports it. */
  cost?: { amount: number; currency: string }
}

/** One of this device's runs from the last two days, for the daily total. */
export interface RunSpend {
  run_id: string
  ambient: boolean
  updated_at: number
  usage: RunUsage
}

export interface ExecutionRun {
  admitted_at?: number
  updated_at?: number
  peer_id?: string
  run_id: string
  message_id: string
  agent_id: string
  status: 'pending' | 'running' | 'completed' | 'failed' | 'cancelled' | 'expired' | 'interrupted' | 'legacy_suppressed'
  detail?: string | null
  ambient: boolean
  /** How the turn came to run. Absent on receipts from older peers. */
  routed_by?: 'mention' | 'rotation' | 'warden'
  /** Every agent this device offered the same message to, together. */
  co_listeners?: string[]
  /** What the warden decided, when it assigned the turn. */
  warden?: RunWardenNote
}

/** Where a run's message was posted, and how it starts — for runs woken in a
 *  channel other than the open one, whose messages the viewer does not hold. */
export interface RunSource {
  /** Topic channel id; null is `#general`. */
  channel: string | null
  /** The message text, cut to its first 200 characters. */
  text: string
}

export interface RunWardenNote {
  mode: 'single' | 'room' | 'vote'
  decider?: string
  reason?: string
  /** The decider's calibrated confidence in this run's agent, 0..1. */
  confidence?: number
  latency_ms?: number
  /** The configured decider failed and the rules decided instead. */
  fallback?: boolean
}

// ── Private messages (`/api/dm`) ─────────────────────────────────────────────

/** One end of a private conversation: a person, or one agent on one device. */
export interface DmEndpoint {
  kind: 'person' | 'agent'
  /** person: `user:<fingerprint>` or `peer:<peer id>` */
  id?: string
  name?: string
  /** agent: the device it runs on, and its name there */
  peer?: string
  agent?: string
  key: string
  label: string
  /** Its own name: the person's, or the agent's without its device. */
  short: string
  /** For an agent: `owner/device` it runs on. */
  device?: string
  /** The person at this device, or an agent on it. */
  here: boolean
}

export interface DmMessage {
  id: string
  conversation: string
  from: DmEndpoint
  to: DmEndpoint
  text: string
  ts: number
  reply_to?: string | null
  /** Something enoxian says about the conversation (a refusal, a failure). */
  notice: boolean
}

export interface DmConversation {
  id: string
  a: DmEndpoint | null
  b: DmEndpoint | null
  /** The other end when the person here is one of them. */
  with: DmEndpoint | null
  /** False for a conversation between one of this person's agents and
   *  someone else, which they can read as the agent's owner but not join. */
  mine: boolean
  unread: number
  count: number
  last: DmMessage | null
}

/** Someone a private message can go to. */
export interface DmTarget extends DmEndpoint {
  /** Whether their device can receive one (new enough, with an identity). */
  reachable: boolean
  /** For an agent on this device: whether it refuses other people's. */
  refuses?: boolean
}
