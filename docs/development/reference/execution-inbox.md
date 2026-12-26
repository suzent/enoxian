# Durable agent execution inbox

Each device owns an execution inbox for each Circle, separate from replicated chat
and separate from the agent's ACP conversation. Different agents can execute
concurrently; turns of one agent stay ordered, with ACP memory keyed by agent and Circle.

## Admission and reconnect

`execution_inbox.json` stores requests and lifecycle outcomes under the Circle's
local state directory. It is not replicated. A stable activation timestamp is
written the first time this version starts a Circle. Explicit mentions and replies
after that boundary can be admitted when received, even if the device restarted
or newer messages have already arrived. Reconciliation runs at startup, every five
seconds, and after an event-stream gap. Policy and the configured agent allowlist
remain local gates. A missing explicit reply parent is reconsidered after sync.

Chat retention still limits delivery of requests that have never reached this
device: another peer must retain and sync the message (currently up to 30 days and
10,000 persisted chat messages). Once admitted, the inbox retains the request
itself, independently of transcript retention. This is not a sender-side receipt
protocol; seeing a message in chat does not prove its recipient admitted it.

Historical messages before first activation are not automatically replayed. Existing
`handled_mentions.log` entries remain suppression evidence only: the old runtime
marked them before execution, so they cannot establish completion. Matching retained
messages are imported as `legacy_suppressed`, with an explicit retry action.

Reconciliation does not replay ambient observations or invent new recency follow-ups.
Ambient participation is offered only on messages at most ten minutes old when this
device first sees them, and an unaddressed turn left over from before a restart is
put back only within the same limit; its existing authorship, length and quiet-period gates still apply. Admitted
follow-ups are durable, but the current recency window is not an offline work inbox.
Explicit mentions or replies are the reliable form for offline requests.

## Lifecycle

- `pending`: saved before the worker is notified. Survives restart.
- `running`: saved immediately before invoking the agent.
- `completed`: the invocation and any text-reply publication returned successfully.
  This does not assert that the user's requested work passed independent review.
- `failed`: the invocation or reply publication failed; no automatic retry.
- `interrupted`: the daemon restarted with a run still marked running. An
  addressed, non-private run that started within `RESUME_WITHIN_SECS` (15
  minutes) is resumed once: a new `pending` attempt with `resumes` naming the
  cut-off run, not charged to the relay again, whose prompt says the first
  attempt was cut off and may have done part of the work. Anything else is not
  retried, because external effects may already have happened; an addressed run
  that is not resumed is announced in the room once. Unaddressed runs are left to
  the ambient drain, which offers the message again.
- `cancelled`: a chain stop, targeting change, or relay budget prevented execution;
  or the turn was stopped while running — by the user, or because an addressed
  request for the same agent took over an unaddressed turn. A stopped turn posts
  nothing and is not handed to another listener.
- `expired`: queue overflow displaced the request, or a pending ambient observation
  was discarded on restart.

Retry or cancel through the Agent delivery panel. Retry creates a new attempt and
retains the previous outcome; the UI asks the user to acknowledge possible duplicate
effects. Cancelling a pending attempt cancels it; cancelling a running one stops
its agent through ACP `session/cancel`, with 30 seconds to wind down before its
process is ended. Transcript replay never revives a terminal request.

For each agent, addressed requests run before unaddressed ones, oldest first
within each. Turns have no time limit.

Atomic snapshot replacement and file synchronization precede acknowledgement and
launch. A process-level file lock prevents two inbox owners from executing the same
Circle. A persistence error stops further execution until restart/recovery. A
corrupt or unsupported inbox is reported as an error and never silently reset.
Terminal dedup records and cancellation tombstones are retained; compaction needs a
future explicit retention protocol, not a timeout that could revive old work.

## Bounds and policy

The existing four-pending-turn limit per agent is retained; a 64-pending-turn limit
also bounds the whole Circle, with 256 pending requests across active device inboxes.
Per-agent/Circle overflow expires the oldest affected pending *unaddressed*
request. Only a queue holding nothing but addressed requests gives up one of those,
its oldest, and only for another addressed request; an unaddressed request arriving
at such a queue is the one that expires. Device overflow expires the new admission
with a visible reason. Recovery over the device limit is per Circle, in the order
Circles are opened: each keeps what the device limit has left, addressed requests
first, then oldest — which is not an ordering across Circles. Running requests are never
displaced. Pending jobs, terminal outcomes, and last-known remote receipts are shown
in the Agent delivery panel.

Jobs contain the source request, not a saved executable command or actor token.
The worker reloads policy and the command before launching. Pull mode or removal
from the allowlist pauses pending requests. A retargeted device cancels the request.
Only one resolved job per message/agent is admitted, even if two handles name it.

Relay budget charges are persisted atomically with admission. Duplicate delivery
does not spend again; restarting does not reset the local budget. Wire depth and
local per-root ceilings remain separate from a globally coordinated total.

Stop-chain decisions no longer expire after one hour. They are saved in durable
control state and applied before a queued turn launches, including root turns that
have not started. A busy control document defers launch until a later check. A stop
does not interrupt a process already running. All participating devices must run the
updated version to preserve the durable-stop guarantee across their restarts.

## Inspection

`GET /circles/<id>/api/chat/executions` returns this device's admission boundary and
run summaries, newest admission first. Query parameters:

- `message_id`: filter by originating chat message.
- `limit`: page size, default 50, clamped to 1–200.
- `before`: run ID returned as `next_cursor` to retrieve the next older page.

The response includes `peer_id`, `activated_at`, `runs`, and `next_cursor`. Each run
has `run_id`, `message_id`, `agent_id`, `status`, `detail`, `admitted_at`, `updated_at`,
`relay_root`, `reply_to`, `ambient`, `usage` when the agent reported any, and
`outcome` when there is something to say about what became of the run (both
below). It excludes prompt bodies, commands and
credentials. Reading status never opens the inbox for ownership or performs crash
recovery. This endpoint reports the receiving device's full local history.

`GET /circles/<id>/api/chat/deliveries` returns up to 100 recent sanitized receipts
from replicated control state, plus the local `peer_id`. Remote receipts are last
known states, not a live connectivity guarantee. Unreceived requests have no receipt.
Alongside the receipts it returns this device's own spend, never a peer's: `usage`,
keyed by run ID, for the listed runs, and `spend`, every run of the last two days
that reported usage (`run_id`, `ambient`, `updated_at`, `usage`), which the
activity panel totals by day.

### Usage

An ACP turn's `usage` is what its agent reported: from `usage_update` session
updates, `context_used` and `context_size` (tokens; `0` of `0` when none came) and
`cost` (`{amount, currency}`); from the `usage` of each `session/prompt` response,
`tokens` (`input`, `output`, `cached_read`, `cached_write`, `total`, summed over the
turn's prompts including a hold). A reported cost is the agent's figure, not a
bill. Agents report a running cost, and may interleave reports without one, so the
latest report that carried a cost is used. The spec calls it cumulative for the
session but does not say whether it survives the agent process, and the Claude
adapter's starts again when a session is reloaded in a new process. enoxian runs
one agent process per turn, so `cost` is the last cost reported after the prompt,
less any reported before it while the session loaded; never a figure carried over
from an earlier turn. A negative difference, or one across currencies, is omitted
rather than guessed. Usage is recorded by the driver on the
attempt that ran, whether it completed, failed or was stopped, survives restart, is cleared for a retry, and is never written
into the replicated receipt.

`POST /circles/<id>/api/chat/executions/<run-id>` accepts `{"action":"retry"}` or
`{"action":"cancel"}`. Mutations use the owning inbox, persist before acknowledgement,
and apply only on the recipient device. Launch-time policy and stop checks still apply.

### Outcome

A run's `outcome` is derived when the page is listed, from what this device can
see afterwards, rather than stored with the run:

- `proposals`: each proposal the run produced (its `session_id` is the run ID),
  with its `id`, current `status` (`pending`, `accepted`, `rejected`,
  `reverted`, ...) and number of `changed_paths`. The status is this device's
  proposal store, which includes decisions synced from other devices. A
  proposal removed by garbage collection drops out.
- `called_after_pass`: on an unaddressed turn that passed, set when no agent
  answered the message and the same person then called an agent by name, in
  reply to it or in its thread, within ten minutes. The same person means the
  same owner on the member list, so a call from their other device counts; a
  device the list does not know matches only itself. A new top-level message is
  not matched, since nothing ties it to the one that passed. It carries the calling
  `message_id`, the `agents` called, and `after_secs`. This is often a missed
  answer, but is reported as the observation it is.

Outcomes are this device's own and are not part of the replicated receipt or the
activity panel's `deliveries` poll.

## Parallel execution and attribution

`max_concurrent_runs` in `agents.toml` defaults to 4 (range 1–32); set 1 for serial
operation. The device settings UI exposes this limit. Restart the daemon after
changing it. FIFO daemon permits coordinate Circles, and OS slot leases also cover
manual launches. Each agent/Circle additionally has an exclusive OS conversation
lease. Independent runs have separate `managed_runs/<run-id>.json` records and
`ENOXIAN_RUN_ID`; chat-triggered actor tokens carry the same identity.

Native ACP writes journal before/after blobs and run identity before proposal
processing. Each operation produces its own proposal, retaining intervening edits
and pending review for ambient work. Write capture and proposal commits are ordered
across local processes. Unmediated shell/editor changes remain unknown; timestamps
are never sufficient to assign a verified writer. Mixed interactive/native paths
are conservatively treated as unknown for their unevidenced portion.

Locks use canonical workspace paths and run/device ownership. Local check/acquire
is one control transaction. Native daemon hooks reject another run's lock and show
lock-wait detail; completed runs release only their own locks. Independent clients
must still follow the cooperative lock protocol. A rename requires coordinating
both paths; a path lock is not an inode lease or OS-user isolation. Partitioned peers
cannot obtain globally linearizable ownership from a CRDT alone.

Run records retain child PIDs; surviving processes prevent overlapping recovery.
Unix agents have dedicated process groups for cleanup; Windows uses process lookup
and tree termination. Legacy singleton metadata is preserved, but the old format
has no PID to establish survival. PID reuse can conservatively delay recovery.
Exactly-once external effects and automatic retry after uncertain execution are
not promised.

## Conversation context

New messages carry defaulted `thread_root`; generated answers set `reply_to` to the
trigger. These fields route/display context and never create new ACP conversations.
The default recency window is now zero; explicitly configured values are preserved.

Context delivery advances only through the page actually supplied to the agent,
never to its outgoing reply. Remaining room history is retrieved through
`GET /circles/<id>/api/chat?after_id=<message-id>&limit=100`. Start without `after_id`
for older history. Explicit ancestors are included separately.

A resumed session is shown only what it has not been shown: lines at or before
its cursor, its own posts, and lines an earlier turn already carried ahead of the
cursor are left out, and put back if the resume fails. Each background line is
cut to 800 characters, keeping both ends, with `GET /circles/<id>/api/chat?id=<message-id>`
for the rest; the request itself is never cut. Each block of history has its own
heading, and an empty block prints none. A failed ACP resume
is identified in the next prompt with fresh room context and history retrieval
instructions; missing private provider memory is not presented as preserved.



### Recovery, context, and retention

The execution supervisor observes worker failures and retries ownership after a
five-second backoff. A failed inbox commit pauses execution, exposes an unavailable
storage error through the delivery API, and forces owner recovery before more
work can launch. The recovered snapshot treats uncertain running work as
interrupted; only the once-only resumption above replays any of it.

Waiting for cross-process device capacity observes Circle shutdown cancellation
and has a 30-second deadline. Automatic turns return to Pending with a waiting
status when no process was launched; manual launches report the timeout. These
checks do not implicitly cancel an agent process that is already executing.

A prompt includes the next 12-message catch-up page, up to 12 latest room messages,
and up to 12 lines around an older trigger (deduplicated), plus explicit ancestors.
Only the contiguous catch-up page advances the cursor. Omitted gaps remain
retrievable; the latest room context does not imply those gaps were delivered.

Replicated receipts retain active runs plus the newest 100 terminal receipts per
device, for at most 30 days. Each device prunes only its own receipts and does not
republish older terminal entries. Local inbox history remains durable deduplication
evidence. Finished run records whose writes were captured are pruned after 30 days
or beyond the newest 1,000; open and unconsumed records are preserved.

Corrupt managed-run records are deliberately not skipped: a missing child PID
could hide a surviving process, and missing ambient metadata could incorrectly
auto-accept its writes. Errors identify the affected file and instruct the operator
to verify the agent has stopped and restore the record from backup. This remains a
fail-closed condition for the affected Circle, not an automatic deletion or reset.


### Listening selection and activity

Selection among agents that scry the room rotates least-recently-offered agents rather than using
fixed configuration order. `ambient_responders` (1–32, default 1) sets the number
of listeners considered per human message, bounded by eligible agents.
`ambient_rotate_count` (default false) cycles that count from one up to the limit.
Both settings support Circle overrides. Selection counts offers, including PASS,
and uses durable inbox history so restarts and duplicate events do not reset it.
Unselected listeners wait for a later message; selected work uses the normal queue.
Explicit mentions and reply threads continue to choose their own recipients.

The sidebar activity panel separates current requests, unsuccessful runs and
recent history, and hides legacy imports. A completed ambient PASS records “No reply needed”. Malformed
legacy `~ambient:` agent names are normalized without replaying old observations;
old ambient retries that were stuck Pending are cancelled, and legacy ambient
observations must be requested again with a fresh message.
