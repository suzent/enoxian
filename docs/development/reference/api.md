# REST API Reference

The managed Enoxian daemon exposes a single HTTP server (default port `36521`). Routes are split
between daemon-level routes, device-local routes, and per-circle routes scoped
to a circle ID.

This API is the local daemon control plane for the CLI and web UI. It can read
and mutate circle state, so deployments should treat it as privileged local
infrastructure rather than as a public relay endpoint.

All request and response bodies are JSON. Errors return `{ "error": "<message>" }`.

---

## Daemon

### `GET /circles`

List all configured circles.

**Response `200`:**
```json
[
  { "circle_id": "8e563c41-...", "circle_name": "MyCircle", "disabled": false }
]
```

---

### `POST /shutdown`

Stop the daemon gracefully. All circles are cancelled and the HTTP server exits.

**Response `200`:**
```json
{ "status": "stopping" }
```

---

## Per-circle routes

All per-circle routes are prefixed with `/circles/<circle_id>`.

### `GET /circles/<id>/api/status`

Circle overview.

**Response `200`:**
```json
{
  "circle_id":   "8e563c41-f0ec-4225-9764-064f1fb04341",
  "circle_name": "MyCircle",
  "workspace":   "/home/user/enoxian/MyCircle",
  "agent_id":    "mymac-KRhAf4ug",
  "device_label": "mymac",
  "user_handle": "alice",
  "docs":        3,
  "upgrade_required": null,
  "conflicts":   [],
  "locks": [
    { "path": "src/main.rs", "agent_id": "mymac-KRhAf4ug", "peer_id": "12D3KooW...", "run_id": null,
      "expires_at": "2026-09-25T14:32:05Z", "taken_over_from": null }
  ],
  "p2p": {
    "peer_id": "12D3KooW...",
    "endpoint_id": "3b6a27bc...",
    "relays": ["https://relay.enoxian.com/", "..."],
    "home_relay": "https://relay.enoxian.com/",
    "direct_addrs": ["/ip4/192.168.1.10/udp/49822/quic-v1/p2p/12D3KooW..."],
    "force_relay": false,
    "recent_conn_errors": [{ "ts": "2026-09-25T14:30:12Z", "error": "..." }]
  }
}
```

`locks` lists every path currently held through `bind`, sorted by path.

`p2p` describes this Circle's Iroh endpoint:

| Field | Meaning |
|-------|---------|
| `peer_id` | This device's id in the Circle |
| `endpoint_id` | The same key in Iroh's text form |
| `relays` | Relay URLs the Circle uses: its `iroh_relays`, or the defaults when that is empty |
| `home_relay` | The relay this device is homed on, or `null` before it has one |
| `direct_addrs` | Direct addresses the endpoint has found, as multiaddrs ending in `/p2p/<peer_id>` |
| `force_relay` | Whether this Circle is limited to relay paths on this device |
| `recent_conn_errors` | Recent connection failures, newest first |

Daemons before 0.12 reported libp2p fields here (`listen_addrs`,
`external_addrs`, `relay_addrs`, `rendezvous_addrs`); they are gone.

`upgrade_required` is `null`, or `{ "min_version": "0.12.0", "server": "relay.enoxian.com" }`
when one of the Circle's bootstrap servers no longer serves this client version.

---

### `GET /circles/<id>/api/who`

Agent presence list.

**Response `200`:**
```json
[
  {
    "agent_id":    "mymac-KRhAf4ug",
    "status":      "online",
    "last_seen":   "2026-05-15T10:00:00Z",
    "current_file": null,
    "peer_id":     "12D3KooW...",
    "connections": [
      { "kind": "direct", "address": "/ip4/192.168.1.24/tcp/36521" }
    ]
  }
]
```

`status` is `online`, `idle`, or `offline`. Agents not seen in 90 seconds are considered stale.

---

## External agent identity

### `POST /circles/<id>/api/actors/register`

Issue a one-hour actor token from the local device. The local API bearer token
is still required for this request.

**Request:**
```json
{ "agent_id": "hermes", "managed_run": false }
```

`managed_run` (optional, default `false`) is set by `enox agent run`, which
launches the agent itself. Chat posts made with such a token are the agent's
(see below), each starting its own cascade, since no message woke the agent.

**Response `201`:**
```json
{
  "token": "enox_at_<opaque-secret>",
  "registration_id": "<uuid>",
  "agent_id": "hermes",
  "circle_id": "<circle-uuid>",
  "peer_id": "<local-peer-id>",
  "issued_at": "<RFC-3339>",
  "expires_at": "<RFC-3339>"
}
```

Registrations are in-memory and scoped to the Circle and local peer ID. A token
copied to another device is rejected. This mechanism does not isolate processes
or agent labels that share a device.

Mutating coordination requests may include `actor_token`. When present, the
daemon ignores caller-supplied actor fields and derives the agent label and
originating peer ID from the token.

A chat post (`POST /circles/<id>/api/chat`) made with a token the daemon issued
to one of its own agent runs, or registered with `managed_run`, is stored with
`author: "agent"` and a relay that extends the one that woke the run, as the
run's reply would be. Posts made with any other registered token, or without
one, are `author: "human"` and mint a new relay.

---

## Tasks

### `GET /circles/<id>/api/tasks`

List tasks, sorted by `created_at` ascending.

**Query parameters:**

| Param | Values | Description |
|-------|--------|-------------|
| `status` | `open` \| `claimed` \| `done` | Filter by status |

**Response `200`:**
```json
[
  {
    "task_id":     "4873c16e-...",
    "title":       "Write integration tests",
    "description": "Cover the lock arbitration logic",
    "status":      "open",
    "created_by":  "mymac-KRhAf4ug",
    "claimed_by":  null,
    "created_at":  "2026-05-15T10:00:00Z",
    "updated_at":  "2026-05-15T10:00:00Z"
  }
]
```

---

### `POST /circles/<id>/api/tasks`

Create a task.

**Request:**
```json
{
  "title":       "Write integration tests",
  "description": "Optional longer description",
  "created_by":  "mymac-KRhAf4ug"
}
```

| Field | Type | Required |
|-------|------|----------|
| `title` | string | yes |
| `description` | string | no |
| `created_by` | string | no (defaults to `"unknown"`) |

**Response `201`:**
```json
{ "task_id": "4873c16e-...", "status": "created" }
```

**Events emitted:** `task_created`

---

### `POST /circles/<id>/api/claim`

Claim an open task (`open → claimed`).

**Request:**
```json
{ "task_id": "4873c16e-...", "agent_id": "mymac-KRhAf4ug" }
```

**Response `200`:**
```json
{ "status": "claimed", "task_id": "4873c16e-..." }
```

Returns `409` when another actor or device already holds the claim; the error
names the current claimant. Claiming a task you already hold succeeds again.
A task that is `done` cannot be claimed (`409`).

Send `"takeover": true` to claim a task someone else holds — for a claimant
that went away and would otherwise hold it forever. The response and the
`task_claimed` event then carry `taken_over_from`, and the task records it in
`taken_over_from` / `taken_over_from_peer_id`:

```json
{ "status": "claimed", "task_id": "4873c16e-...", "taken_over_from": "linux-Ab3cDe4f" }
```

**Events emitted:** `task_claimed`

---

### `POST /circles/<id>/api/unclaim`

Return a task to the open pool (`claimed → open`). Only the actor and device
that claimed the task may unclaim it.

**Request:**
```json
{ "task_id": "4873c16e-...", "agent_id": "mymac-KRhAf4ug" }
```

**Response `200`:**
```json
{ "status": "open", "task_id": "4873c16e-..." }
```

Returns `403` when the actor or device does not own the claim, and `409` when
the task is not currently claimed.

**Events emitted:** `task_unclaimed`

---

### `POST /circles/<id>/api/done`

Mark a task done (`claimed → done`). Only the actor and device that claimed
the task may complete it: `403` otherwise, `409` when it is not claimed. Done
is final.

**Request:**
```json
{ "task_id": "4873c16e-...", "agent_id": "mymac-KRhAf4ug" }
```

**Response `200`:**
```json
{ "status": "done", "task_id": "4873c16e-..." }
```

**Events emitted:** `task_done`

---

## File Locks

### `POST /circles/<id>/api/bind`

Acquire an advisory file lock, or renew one you hold. File permissions are not
changed.

**Request:**
```json
{ "path": "src/main.rs", "agent_id": "mymac-KRhAf4ug", "ttl": 600, "takeover": false }
```

`path` is relative to the workspace, forward-slash normalized. `ttl` is the
lease in seconds — default 600, clamped to 30–3600. Binding a path you hold
renews its lease. `takeover: true` takes a path someone else holds; the
response and event then carry `taken_over_from`.

**Response `200`:**
```json
{ "status": "bound", "path": "src/main.rs", "agent_id": "mymac-KRhAf4ug",
  "expires_at": "2026-09-25T14:32:05Z" }
```

**Conflict `409`:**
```json
{ "error": "path is bound by linux-Ab3cDe4f (on bob/linux); use --takeover to take it over",
  "held_by": "linux-Ab3cDe4f (on bob/linux)", "expires_at": "2026-09-25T14:30:00Z" }
```

**Events emitted:** `lock_acquired`

---

### `POST /circles/<id>/api/release`

Release a file lock.

**Request:**
```json
{ "path": "src/main.rs", "agent_id": "mymac-KRhAf4ug" }
```

**Response `200`:**
```json
{ "status": "released", "path": "src/main.rs" }
```

**Events emitted:** `lock_released`

---

## Files

File endpoints are used by the local UI. Paths are relative to the workspace;
absolute paths and `..` segments are rejected.

| Method | Path | Purpose |
|--------|------|---------|
| `GET` | `/circles/<id>/api/files` | List tracked workspace files |
| `POST` | `/circles/<id>/api/files/create` | Create a file with optional `content` |
| `POST` | `/circles/<id>/api/files/rename` | Rename a file from `from` to `to` |
| `POST` | `/circles/<id>/api/files/delete` | Delete a file |

Two further per-circle routes are used by the local UI:

| Method | Path | Purpose |
|--------|------|---------|
| `GET`/`POST` | `/circles/<id>/api/connectivity` | Read the Circle's relays and `post_quantum` state, or set `force_relay` |
| `GET`/`POST` | `/circles/<id>/api/chat/activity` | Read or publish agent chat activity indicators |
| `GET` | `/circles/<id>/api/chat/executions` | Inspect local durable delivery status (paginated; optional `message_id` filter) |
| `GET` | `/circles/<id>/api/chat/engagement` | What the next mention-less message will do |
| `POST` | `/circles/<id>/api/chat/engagement/exit` | Dismiss the follow-up window |
| `POST` | `/circles/<id>/api/chat/relay/stop` | Halt a delegation cascade |
| `POST` | `/api/agent-config/engagement` | Change engagement settings globally or for one Circle |
| `POST` | `/circles/<id>/api/chat/attachments` | Upload an image to attach to a message |
| `GET` | `/circles/<id>/api/blobs/<hash>` | Fetch attachment bytes |
| `GET`/`POST` | `/circles/<id>/api/agent-cards` | List advertised agents and their cards; write a card template for one of this device's agents (`{"agent"}`) |
| `GET` | `/circles/<id>/api/warden/decisions` | This device's recent warden decisions here, newest first (`limit`, `message_id`) |
| `GET` | `/circles/<id>/api/warden/episodes` | Each warden decision joined with its runs, spend and outcomes (`since`; `format=jsonl` for one per line) |

---

## Chat

Chat messages are stored in a Yjs Y.Array in the control doc and replicated to all peers automatically.

### `GET /circles/<id>/api/chat`

Fetch chat history.

**Query parameters:**

| Param | Type | Description |
|-------|------|-------------|
| `since` | Unix timestamp (seconds) | Only return messages after this time |

**Response `200`:**
```json
[
  {
    "id":       "b3e4f1a2-...",
    "agent_id": "mymac-KRhAf4ug",
    "text":     "hello @bob can you check this?",
    "mentions": ["bob"],
    "ts":       1747308000,
    "author":   "human",
    "reply_to": null,
    "relay":    { "root": "b3e4f1a2-...", "root_peer": "12D3KooW...", "spent": 0, "path": [] }
  }
]
```

`author` is `human`, `agent` or `system` — the durable signal behind "only human
messages trigger an unaddressed turn". It defaults to `human` on messages from
peers predating the field. Neither `agent_id` (a display label a person may
share) nor `peer_id` (the device, which an agent and its user post from alike)
can answer this.

`reply_to` is the id of the message being replied to, routing the turn to
whichever agent posted it with no window and no recency guess.

`relay` is delegation provenance: the human message the cascade is rooted in,
the peer that posted it, how many agent turns the cascade has already cost, and
which agents are on this branch (innermost last). A human post has `spent: 0`
and an empty `path`; an agent's reply appends itself and increments `spent`.
It is absent on `system` posts and on messages from peers predating the field.

A reader must treat `spent` as a hint that can only *shrink* a budget: the
device that would run a mentioned agent enforces its own `max_relay_turns` and
keeps its own per-root count, so a forged chain buys nothing.

---

### `POST /circles/<id>/api/chat`

Post a message. `@mentions` in the text are parsed and each mentioned agent receives an `agent_mentioned` SSE event.

Posts through this route are human-authored: they mint a fresh delegation
budget and fire every mention. An agent's own reply is posted internally and
fires at most one mention, never itself, and only while its cascade's budget
holds — see [guide/agents.md](../../guide/agents.md).

**Request:**
```json
{ "text": "hello @bob", "agent_id": "mymac-KRhAf4ug" }
```

| Field | Type | Required |
|-------|------|----------|
| `text` | string | yes, unless `attachments` is non-empty |
| `agent_id` | string | no (defaults to `"unknown"`) |
| `attachments` | array | no — `{ "hash", "name" }` entries from the upload route below |
| `reply_to` | string | no — id of the message being replied to |

Each `hash` must name a blob already uploaded to this Circle; an unknown hash is
rejected with `400`. Only `hash` and `name` are honoured — type, size and pixel
dimensions are re-derived from the stored bytes, so a client cannot mislabel an
attachment. At most 10 attachments per message.

**Response `201`:**
```json
{ "id": "b3e4f1a2-..." }
```

**Events emitted:** `message_posted`, `agent_mentioned` (one per @mention that
is allowed to trigger — for a human post, all of them)

---

### `GET /circles/<id>/api/chat/executions`

Read recipient-local execution summaries without changing run state. Supports
`message_id`, `limit` (default 50, maximum 200), and `before` (the previous page's
`next_cursor`). Returns `peer_id`, `activated_at`, `runs`, and `next_cursor`.
Run states include `pending`, `running`, `completed`, `failed`, `interrupted`,
`cancelled`, and `expired`. A running run carries `activity` (otherwise `null`):
`started_at`, `last_activity_at`, `idle_secs`, `last_kind`, `open_tools` (each
`title`, `kind`, `status`, `since`) and `stopping`. Prompt bodies, executable
commands and credentials are not returned. This is local status, not a
cross-device delivery receipt.
See [Execution inbox](execution-inbox.md) for lifecycle and recovery.

### `GET /circles/<id>/api/chat/engagement`

What the next message will do if it names no agent. The composer uses this:
implicit routing that is invisible is a bug.

**Response `200`:**
```json
{
  "agent": "claude",
  "peer_id": "12D3KooW...",
  "message_id": "b3e4f1a2-...",
  "window_secs": 180
}
```

`agent` is `null` when nothing would be routed. `peer_id` is the device that ran
the reply, and that a follow-up must wake — a follow-up goes to the same
machine, not to whichever device configures an agent by that name.
`window_secs` is this device's `engagement_window_secs`; `0` means follow-up
routing is off.

---

### `POST /circles/<id>/api/chat/engagement/exit`

Dismiss the follow-up window — the composer's Esc. The next message needs a
mention again, until an agent replies to you afresh.

Recorded in the synced control doc rather than locally, because the device that
would route the follow-up is not necessarily this one. It records *which* reply
was dismissed, not just when: chat timestamps have one-second resolution, so a
dismissal and the reply that re-arms the window can share one.

**Response `200`:** `{ "ok": true }`

---

### `POST /circles/<id>/api/chat/relay/stop`

Halt a delegation cascade. Every *further* relayed turn is refused, on every
device; a turn already running is not interrupted (enoxian has no control that
cancels a running agent).

**Request:**
```json
{ "root": "b3e4f1a2-..." }
```

`root` is the cascade identifier, read off any message in it (`relay.root`). An
empty or missing `root` is rejected with `400`.

The stop is written to the synced control doc, so the device that would run the
next turn honours it wherever it is. Anyone in the Circle may stop a cascade.
Stops expire after an hour, long after any cascade could still be running.

**Response `200`:**
```json
{ "ok": true, "root": "b3e4f1a2-..." }
```

**Events emitted:** `relay_stopped`

---

### `POST /circles/<id>/api/chat/attachments`

Upload one image and get back the metadata to pass to `POST .../chat`. The body
is the raw file (not multipart); the display name goes in the `name` query
parameter.

```
POST /circles/<id>/api/chat/attachments?name=screenshot.png
Content-Type: application/octet-stream
<raw bytes>
```

**Response `201`:**
```json
{
  "hash": "735b7791...",
  "mime": "image/png",
  "name": "screenshot.png",
  "size": 35403,
  "width": 200,
  "height": 200
}
```

The type is determined by inspecting the bytes, not from `name` or the request
`Content-Type`. Only `image/png`, `image/jpeg`, `image/gif` and `image/webp` are
accepted — SVG is refused, since it can carry script. Maximum 10 MB
(`413` above that); a payload of any other type gets `415`.

Storage is content-addressed, so uploading identical bytes twice returns the
same hash and stores one copy.

---

### `GET /circles/<id>/api/blobs/<hash>`

Fetch attachment bytes. Requires the circle token like any other API route —
for `<img>` tags, pass it as `?token=`, since an image request cannot set an
`Authorization` header.

Responses are `nosniff`, carry a restrictive `Content-Security-Policy`, and are
immutably cacheable (the bytes for a hash can never change).

A `404` does not necessarily mean the attachment is gone: the message travels
through the CRDT immediately while the bytes follow over the sync stream, so a
blob may not have arrived from its origin peer yet. The request schedules a
fetch, and an `attachment_available` event fires once the bytes land — retry
then.

---

### `GET /circles/<id>/api/chat/stream`

SSE stream of chat events only (`message_posted` and `agent_mentioned`). Use this to follow chat without noise from file/task events.

See the Events section below for event shapes.

---

## Private messages

See [Private messages](direct-messages.md) for transport and trust. Endpoints are
objects with `kind` (`person` or `agent`), `key`, `label` and, for agents, the
device. A conversation is `{id, a, b, messages, read_through, unread}`.

### `GET /circles/<id>/api/dm`

`{me, conversations}`: who this device speaks as, and a summary of each conversation
it can read (ends, last message, unread count, whether `me` is one end).

### `POST /circles/<id>/api/dm`

```json
{ "to": "@owner/device/agent", "text": "...", "reply_to": null, "wait": 0, "actor_token": null }
```

Sends as the device owner, or as the agent of `actor_token`. `to` takes an
endpoint key (`agent:<peer>:<name>`, `person:<id>`), `@owner/device/agent`, a
unique agent name, or `@owner`. The response is `{message, conversation, answer}`;
with `wait` (seconds, up to 1800) `answer` holds the reply when one arrives in
time.

### `GET /circles/<id>/api/dm/targets`

Agents and people this device can write to, with `reachable` (`false` when the
device has no published DM key) and `here`.

### `GET /circles/<id>/api/dm/<conversation>`

One conversation with its messages.

### `POST /circles/<id>/api/dm/<conversation>/read`

Marks the conversation read through its last message.

### `GET|POST /circles/<id>/api/dm/settings`

`GET` returns `{"refused": [...]}`, the local agents that refuse others. `POST {"agent": "...", "accept": false}`
stops others from writing to that agent; its owner still can.

Changes emit a `direct_message` event with the `conversation` id on the chat
stream.

---

## Members

Member operations require an admin signature. The CLI handles signing automatically when `admin.key` is present.

### `GET /circles/<id>/members`

List all members.

**Response `200`:**
```json
[
  {
    "peer_id":   "12D3KooW...",
    "agent_id":  "mymac-KRhAf4ug",
    "role":      "admin",
    "added_at":  "2026-05-15T10:00:00Z",
    "signature": "<hex>"
  }
]
```

---

### `POST /circles/<id>/members`

Add a member. Requires a valid admin signature.

**Request:**
```json
{
  "peer_id":   "12D3KooW...",
  "agent_id":  "their-hostname",
  "role":      "member",
  "signature": "<hex signature of 'add:<peer_id>:<role>'>"
}
```

**Response `201`:**
```json
{ "status": "added" }
```

**Events emitted:** `member_added`

---

### `POST /circles/<id>/members/remove`

Remove a member. Requires a valid admin signature.

**Request:**
```json
{
  "peer_id":   "12D3KooW...",
  "signature": "<hex signature of 'remove:<peer_id>'>"
}
```

**Response `200`:**
```json
{ "status": "removed" }
```

**Events emitted:** `member_removed`

When the daemon holds `admin.key`, it also writes an admin-signed `out` record to
the `membership` map. Without `admin.key`, removing a device that was readmitted
is refused with `403`, since only a signed record can outrank the readmission.

---

### `POST /circles/<id>/members/readmit`

Lift a removal so the device can connect and ask to join again. Signed with this
daemon's `admin.key`; returns `403` without it.

**Request:**
```json
{ "peer_id": "12D3KooW..." }
```

**Response `200`:**
```json
{ "status": "readmitted", "peer_id": "12D3KooW...", "gen": 2 }
```

`status` is `not_removed`, and nothing is written, when the peer is not removed.
The device asks to join again when its daemon next starts, and is approved like
any joiner (`/members/approve`).

---

### `POST /circles/<id>/members/promote`

Promote a member to admin. Requires a valid admin signature.

**Request:**
```json
{
  "peer_id":   "12D3KooW...",
  "signature": "<hex signature of 'add:<peer_id>:admin'>"
}
```

**Response `200`:**
```json
{ "status": "promoted" }
```

---

### `GET /circles/<id>/members/pending`

List pending join requests.

---

### `POST /circles/<id>/members/approve`

Approve a pending member. Requires a valid admin signature.

**Request:**
```json
{
  "peer_id": "12D3KooW...",
  "role": "member",
  "owner": "alice",
  "signature": "<hex>"
}
```

---

### `POST /circles/<id>/members/reject`

Reject a pending member.

**Request:**
```json
{ "peer_id": "12D3KooW..." }
```

---

## Proposals

Proposal endpoints read and update the local proposal store in the workspace.
Proposal IDs can be full IDs or unambiguous prefixes.

### `GET /circles/<id>/api/proposals`

List proposals.

---

### `GET /circles/<id>/api/proposals/<proposal_id>`

Return proposal metadata plus per-file diffs.

---

### `POST /circles/<id>/api/proposals/<proposal_id>/accept`

Accept a legacy or explicitly staged pending proposal. Normal live-workspace
changes are recorded as accepted history immediately.

**Response `200`:**
```json
{ "status": "accepted", "proposal_id": "..." }
```

---

### `POST /circles/<id>/api/proposals/<proposal_id>/reject`

Reject a legacy or explicitly staged pending proposal and reverse-apply its
changes. Normal live-workspace changes use the revert endpoint instead.

---

### `POST /circles/<id>/api/proposals/<proposal_id>/revert`

Revert a previously accepted proposal.

---

## Circle Lifecycle

### `POST /circles/<id>/stop`

Stop a running circle (close its Iroh endpoint and cancel its tasks). The circle remains configured and can be restarted.

**Response `200`:**
```json
{ "status": "stopped" }
```

---

### `POST /circles/<id>/start`

Start a stopped or newly-enabled circle without restarting the daemon.

**Response `200`:**
```json
{ "status": "started" }
```

---

### `POST /circles/<id>/api/enable`

Enable a disabled circle and start it if possible.

**Response `200`:**
```json
{ "status": "enabled" }
```

---

### `POST /circles/<id>/api/disable`

Disable a circle and stop it.

**Response `200`:**
```json
{ "status": "disabled" }
```

---

### `POST /circles/<id>/api/leave`

Stop a circle and remove the local circle config directory.

**Response `200`:**
```json
{ "status": "left" }
```

---

### `POST /circles/<id>/api/invite`

Generate a 7-day invite for a circle.

**Response `200`:**
```json
{
  "invite_uri": "enoxian://s1/...",
  "long_invite_uri": "enoxian://v3/...",
  "short_note": null,
  "connectivity": {
    "direct_addr": "/ip4/203.0.113.7/udp/49822/quic-v1/p2p/12D3KooW...",
    "relays": ["https://relay.enoxian.com/"]
  }
}
```

`invite_uri` is the short link, or the self-contained one when it could not be
shortened; `short_note` then says why. `long_invite_uri` is always the
self-contained link. `connectivity.direct_addr` is the direct address embedded
in the invite (public, then Tailscale, then private), or `null` when the invite
carries only the device id and the joiner dials through the relays.
`connectivity.relays` lists the relays the joiner falls back on.

---

## Device-Local Routes

These routes are not scoped to a circle. They edit this machine's local
configuration and identity.

| Method | Path | Purpose |
|--------|------|---------|
| `GET` | `/api/identity` | Read device label, user handle, device and user public keys, and attestation status (`unlinked`, `valid`, `certified`, `legacy`, `invalid`), the Suzent link status (`suzent`), the roster this device keeps (`roster`: version, device count, profile name, and why this device may not change it), and whether another device removed it (`removed`) |
| `POST` | `/api/identity` | Set device label and/or user handle |
| `POST` | `/api/identity/create-user` | Create a user identity and return a mnemonic |
| `POST` | `/api/identity/link` | Link this device to a user identity |
| `POST` | `/api/identity/suzent` | Ask Suzent on this computer for a certificate now (`{replace?}`); the daemon also asks at start, every 10 minutes, and every 15 seconds while the user has yet to allow it in Suzent. See `src/suzent_link.rs` |
| `POST` | `/api/identity/local-join` | Suzent on this computer joins this device's identity: `{device_pubkey_hex, label, proof}`, `proof` signing `framed("suzent-local-join-request-v1", key)` with that key. Signs the key into the roster as `full` and answers `{status: "joined", handle, user_pubkey_hex, attestation_chain, roster}`, or `{status: "not_allowed", error}` |
| `GET` | `/api/agent-config` | Read local agent launch config |
| `POST` | `/api/agent-config/reaction` | Set mention reaction: `pull` or `push` |
| `POST` | `/api/agent-config/agents` | Add or replace an agent launcher |
| `POST` | `/api/agent-config/agents/remove` | Remove an agent launcher |
| `GET` | `/api/agent-config/discover` | Probe the machine for installed agent CLIs |
| `GET` | `/api/agent-plugins` | List built-in and installed agent plugins |
| `POST` | `/api/agent-plugins/{plugin_id}/install` | Install an agent plugin |
| `GET` | `/api/warden` | Warden mode, decider config (never the key), decider kinds, and the spec in force |
| `POST` | `/api/warden/config` | Set `decider`, `endpoint`, `model`, `key_env`, `timeout_secs` |
| `POST` | `/api/warden/key` | Set or remove (`null`) a decider's API key; write-only |
| `POST` | `/api/warden/spec` | Replace the spec with `{"toml"}`, validated first |
| `POST` | `/api/warden/spec/reset` | Return to the built-in spec |
| `POST` | `/api/warden/test` | Ask the configured decider about `{"text", "circle_id"?}`; runs nothing |
| `POST` | `/api/init` | Frontend helper for `enox init` |
| `POST` | `/api/enter` | Frontend helper for `enox enter` |

---

## Events

### `GET /circles/<id>/api/events`

SSE stream of all circle events. Keep the connection open to receive real-time updates.

**Response headers:**
```
Content-Type: text/event-stream
Cache-Control: no-cache
```

**Frame format:**
```
data: <json>\n\n
```

**Event types:**

| `type` | Fields | Trigger |
|--------|--------|---------|
| `file_updated` | `path` | A workspace file changed |
| `file_deleted` | `path` | A workspace file was deleted |
| `lock_acquired` | `path`, `agent_id`, `expires_at`, `taken_over_from`? | File lock acquired or renewed; `taken_over_from` is set on a takeover |
| `lock_violated` | `path`, `held_by`, `held_by_peer_id`, `edited_by_peer_id` | A bound path was edited from a device other than the holder's (raised on both devices) |
| `lock_released` | `path`, `agent_id` | File lock released |
| `task_created` | `task_id` | New task created |
| `task_claimed` | `task_id`, `agent_id`, `taken_over_from`? | Task claimed; `taken_over_from` is set when it was taken over |
| `task_claim_lost` | `task_id`, `agent_id`, `claimed_by`, `claimed_by_peer_id`, `taken_over` | Only on the device that lost: a claim it held was replaced by another claimant's when a peer's update synced. `taken_over` is true for a `--takeover`, false when two claims raced |
| `task_unclaimed` | `task_id`, `agent_id` | Task released back to open |
| `task_done` | `task_id` | Task marked done |
| `presence_changed` | `agent_id` | Agent presence updated |
| `member_added` | `peer_id` | Member added to circle |
| `member_removed` | `peer_id` | Member removed from circle |
| `member_pending` | `peer_id` | Member awaiting admission |
| `message_posted` | `message` | Chat message posted |
| `agent_mentioned` | `agent_id`, `message` | An agent was @mentioned in chat |
| `chat_activity_changed` | `activity` | Agent chat activity (`typing`/`seen`/`working`/`skipped`) changed. A `working` activity may carry `progress`: `started_at`, `last_activity_at`, `tool` (`kind`, `program`, `path`, `since`), `open_tools`, `plan_done`, `plan_total`, `plan_step` — a redacted summary of the agent's ACP updates that replicates to every member |
| `relay_stopped` | `root` | A delegation cascade was halted; no further relayed turns run |
| `engagement_changed` | `peer_id` | A peer dismissed its follow-up window |
| `attachment_available` | `hash` | Attachment bytes finished downloading from a peer |
| `proposal_created` | `proposal_id` | Workspace change captured as a proposal |
| `proposal_updated` | `proposal_id`, `status` | Proposal status changed |
| `workspace_event_appended` | event fields | An entry was appended to the workspace event log |

**`message` object shape:**
```json
{
  "id":       "b3e4f1a2-...",
  "agent_id": "mymac-KRhAf4ug",
  "text":     "hello @bob",
  "mentions": ["bob"],
  "ts":       1747308000
}
```

---

## WebSocket

### `GET /circles/<id>/ws/yjs`

Yjs sync WebSocket for collaborative document editing. Connect with a standard Yjs provider (e.g. `y-websocket`). See [protocol.md](protocol.md) for the sync protocol.

### Execution delivery and explicit retries

`GET /circles/{id}/api/chat/deliveries` returns recent replicated, sanitized run
receipts and the local peer ID. These are last-known recipient states, not presence.
The response also carries `activity`, this device's running runs' activity by run
id (see above); like `skips`, it is local and not replicated.
`POST /circles/{id}/api/chat/executions/{run_id}` accepts an `action` of `retry` or
`cancel`. Cancelling a pending run cancels it; cancelling a running one asks its
agent to stop (`{"status": "stopping"}`), and the run settles as `cancelled` once
the agent winds down or is ended 30 seconds later. A running run whose agent has
not started yet answers `409`; try again. Retry preserves the previous attempt.
Requests to mutate a remote run must go to its recipient device.

Chat reads support `after_id` and `limit` (1–200) for chronological history pages,
and `id=<message-id>` for one message in full, in whichever channel it is (`404`
when unknown). An agent prompt points at `id` for a background line it cut short.
New chat records include optional `thread_root` and explicit `reply_to`; neither
changes the ACP conversation key. Device-scoped engagement updates may include
`max_concurrent_runs` (1–32; restart the daemon after changing it).
