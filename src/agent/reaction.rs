//! Local reaction loop: turn chat mentions into agent runs, per this device's
//! own policy.
//!
//! The network side is just chat. An `@mention` is an ordinary replicated
//! message; no remote member can *command* execution here. This loop is the
//! per-device reaction over that stream:
//!
//! - **pull** (default): do nothing. An agent is expected to read chat and
//!   self-trigger. The loop still runs but launches nothing.
//! - **push**: when a mention names an agent in this device's allowlist,
//!   launch it through the local execution layer (argv or ACP).
//!
//! The allowlist (`agents.toml`) is the gate: a mention of an agent this device
//! does not configure is ignored. Files produced by an allowed run are already
//! live in the workspace and are recorded as accepted, revertible history.

use super::config::{AgentConfig, Reaction};
use super::driver::{self, Initiator};
use super::mention::Mention;
use crate::control::{ChatActivity, ChatActivityKind, CircleEvent, Relay};
use crate::proposal::store::ProposalStore;
use crate::state::AppState;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// How long the drain waits for a burst to finish before deciding.
const DRAIN_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(750);

/// The longest a steady stream of messages can hold the drain off.
const DRAIN_DEBOUNCE_CAP: std::time::Duration = std::time::Duration::from_secs(3);

/// How often this device checks its agents' cards against what it knows.
const CARDS_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// Parked far enough out that an idle Circle never wakes for it; the reconcile
/// tick is the real heartbeat.
const DRAIN_IDLE: std::time::Duration = std::time::Duration::from_secs(3600);

pub fn spawn_reaction(state: AppState, token: CancellationToken) {
    tokio::spawn(async move {
        loop {
            match run(state.clone(), token.clone()).await {
                Ok(()) => break,
                Err(error) => tracing::warn!("[agent] reaction loop unavailable: {error:#}"),
            }
            // A previous Circle instance may still be finishing a process and
            // holding inbox ownership after disable/re-enable. Retry acquisition
            // without resetting history or starting a second owner.
            tokio::select! {
                _ = token.cancelled() => break,
                _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => {},
            }
        }
    });
}

async fn run(state: AppState, token: CancellationToken) -> anyhow::Result<()> {
    let mut events = state.events.subscribe();
    let handled = super::handled::HandledMentions::load(&state.circle_dir);
    // `Inbox::open` waits out a departing owner's fork window, so it can block
    // for up to a second. Keep that off a runtime worker: the supervisor above
    // already retries every five seconds, so a real conflict costs nothing here.
    let circle_dir = state.circle_dir.clone();
    let inbox = std::sync::Arc::new(
        tokio::task::spawn_blocking(move || {
            super::inbox::Inbox::open(&circle_dir, chrono::Utc::now().timestamp())
        })
        .await??,
    );
    // Before the worker starts: work recovered from before a restart can go
    // back to Pending without passing an admission that would set this.
    inbox.set_per_agent_limit(AgentConfig::load().max_queued_per_agent);
    *state.execution_inbox.write().unwrap() = Some(std::sync::Arc::downgrade(&inbox));
    // Someone asked, the restart took the turn, and it is too old (or was
    // itself a resumption) to pick up again: without this the room waits on
    // a reply that is not coming, with nothing to say so but Agent activity.
    for request in inbox.take_unresumed() {
        announce_failure(
            &state,
            &request,
            "the daemon on this device restarted while it was working",
        );
    }
    // Seeded from the current transcript on first run, so switching a Circle to
    // this build decides its whole history as pre-activation rather than
    // collapsing years of chat into a turn nobody asked for.
    let ledger = super::ledger::AmbientLedger::load(
        &state.circle_dir,
        &state
            .all_messages()
            .into_iter()
            .map(|m| m.id)
            .collect::<Vec<_>>(),
        chrono::Utc::now().timestamp(),
    );
    let wake = state.execution_wake.clone();
    let worker_token = token.child_token();
    let _cancel_worker = worker_token.clone().drop_guard();
    let mut worker = spawn_run_worker(state.clone(), inbox.clone(), wake.clone(), worker_token);
    // Only the follow-up window still distinguishes a live post from a replayed
    // one. Ambient used to as well, on the author's clock; see `ledger`.
    let live_since = chrono::Utc::now().timestamp() - 2;
    let mut reconcile = tokio::time::interval(std::time::Duration::from_secs(5));
    reconcile.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    // A burst of messages resolves as one set rather than as N races, so three
    // lines typed in four seconds produce one turn on the last of them instead
    // of two deaths on the length floor and one turn with no idea the other two
    // were part of the same thought (§2.2). The cap bounds how long a steady
    // stream of chatter can hold the drain off.
    let mut dirty_since: Option<tokio::time::Instant> = None;
    let debounce = tokio::time::sleep(DRAIN_IDLE);
    tokio::pin!(debounce);
    // A decision the drain left a message waiting for is ready.
    let warden_ready = state.warden.ready.clone();
    // Keeps this device's agents' cards in the shared folder current: written
    // once, then only their facts (what model, where, whether it reads the
    // room) as those change. The first tick is at once.
    let mut cards = tokio::time::interval(CARDS_EVERY);
    cards.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            _ = token.cancelled() => break,
            _ = warden_ready.notified() => {
                drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &AgentConfig::load()).await;
            }
            result = &mut worker => {
                result??;
                // The worker only returns `Ok` when its token was cancelled, and
                // on shutdown that is the correct thing to have happened. Both
                // this branch and `token.cancelled()` above become ready in the
                // same instant then, and `select!` picks between them at
                // random — so without this check a clean stop logs
                // "stopped unexpectedly; recovering owner" about half the time,
                // which reads exactly like the fault it is not.
                if token.is_cancelled() {
                    return Ok(());
                }
                anyhow::bail!("execution worker stopped unexpectedly; recovering owner");
            },
            _ = reconcile.tick() => {
                if let Err(error) = crate::proposal::runs::release_finished_locks(&state) { tracing::debug!("lock cleanup deferred: {error}"); }
                reconcile_requests(&state, &handled, &inbox, &ledger, &wake);
                // The heartbeat drain. Covers a daemon that starts holding a
                // backlog and then hears nothing, which no event would wake.
                dirty_since = None;
                drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &AgentConfig::load()).await;
            }
            _ = cards.tick() => {
                for path in super::cards::ensure(&state, &AgentConfig::load()).await {
                    tracing::info!("[cards] wrote {path}");
                }
            }
            _ = &mut debounce, if dirty_since.is_some() => {
                dirty_since = None;
                debounce.as_mut().reset(tokio::time::Instant::now() + DRAIN_IDLE);
                drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &AgentConfig::load()).await;
            }
            evt = events.recv() => match evt {
                Ok(CircleEvent::MessagePosted { message }) => {
                    let cfg = AgentConfig::load();
                    admit_message(&state, &handled, &inbox, &ledger, &wake, &cfg, &message,
                        message.ts >= live_since);
                    let started = *dirty_since.get_or_insert_with(tokio::time::Instant::now);
                    let now = tokio::time::Instant::now();
                    debounce.as_mut().reset((now + DRAIN_DEBOUNCE).min(started + DRAIN_DEBOUNCE_CAP));
                }
                Ok(CircleEvent::RelayStopped { root }) => {
                    for entry in inbox.entries().into_iter().filter(|e| e.status == super::inbox::Status::Pending && e.request.relay.as_ref().is_some_and(|r| r.root == root)) {
                        inbox.transition(&entry.run_id, super::inbox::Status::Pending, super::inbox::Status::Cancelled,
                            Some("chain stopped".into()), chrono::Utc::now().timestamp())?;
                    }
                    wake.notify_one();
                }
                // MessagePosted is the single admission path. AgentMentioned
                // is also emitted for the same message and must not fan out a
                // second time, especially when a peer replays the transcript.
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("[agent] reaction stream lagged by {n}; reconciling inbox");
                    reconcile_requests(&state, &handled, &inbox, &ledger, &wake);
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
        }
        anyhow::ensure!(
            inbox.is_healthy(),
            "execution inbox unavailable; recovering owner"
        );
    }
    Ok(())
}

fn reconcile_requests(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
) {
    reconcile_requests_with_config(state, handled, inbox, ledger, wake, &AgentConfig::load());
}

fn reconcile_requests_with_config(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
) {
    let transcript = state.all_messages();
    let by_id: std::collections::HashMap<&str, &crate::control::ChatMessage> =
        transcript.iter().map(|m| (m.id.as_str(), m)).collect();
    for (message_id, mention_key) in handled.entries() {
        let Some(&message) = by_id.get(message_id.as_str()) else {
            continue;
        };
        let ambient = mention_key.starts_with("~ambient:");
        let target = mention_key
            .strip_prefix("~ambient:")
            .unwrap_or(&mention_key);
        let Some(mention) = Mention::parse(target) else {
            continue;
        };
        let Some((agent, scope)) = mention.agent_target() else {
            continue;
        };
        if scope.is_some_and(|(owner, device)| !targets_this_device(state, owner, device)) {
            continue;
        }
        let request = super::inbox::Request {
            agent: agent.to_string(),
            mention_key: mention_key.clone(),
            message: message.clone(),
            task: strip_mention(&message.text, &mention_key),
            relay: message.relay.clone(),
            implicit: false,
            ambient,
            // A legacy marker records that a turn happened, not who else saw it.
            co_listeners: Vec::new(),
            warden: None,
            dm: None,
        };
        if let Err(error) = inbox.record_suppressed(request, message.ts) {
            tracing::warn!("legacy inbox import failed: {error}");
        }
    }
    let mut history = transcript.clone();
    history.sort_by(|a, b| a.ts.cmp(&b.ts).then(a.id.cmp(&b.id)));
    for message in &history {
        // Reconciliation delivers explicit work, never stale room observations
        // or recency guesses newly invented by later transcript changes.
        if !message.mentions.is_empty() || message.reply_to.is_some() {
            admit_message_in(
                state,
                handled,
                inbox,
                ledger,
                wake,
                cfg,
                message,
                false,
                Some(&transcript),
            );
        }
    }
    let _ = crate::api::execution::publish(state, inbox);
    wake.notify_one();
}

fn message_author_scope(state: &AppState, peer: &str) -> Option<(String, String)> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let raw = {
        let txn = state.control.try_transact().ok()?;
        let members = txn.get_map(crate::control::MEMBER_LIST_KEY)?;
        match members.get(&txn, peer) {
            Some(Out::Any(Any::String(raw))) => vec![raw],
            _ => members
                .iter(&txn)
                .filter_map(|(_, value)| match value {
                    Out::Any(Any::String(raw)) => Some(raw),
                    _ => None,
                })
                .collect(),
        }
    };
    raw.into_iter().find_map(|raw| {
        let member: crate::control::MemberEntry = serde_json::from_str(&raw).ok()?;
        (member.peer_id == peer).then_some((member.owner, member.device_label))
    })
}

#[allow(clippy::too_many_arguments)]
fn admit_message(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    message: &crate::control::ChatMessage,
    live: bool,
) {
    admit_message_in(
        state, handled, inbox, ledger, wake, cfg, message, live, None,
    );
}

#[allow(clippy::too_many_arguments)]
fn admit_message_in(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    message: &crate::control::ChatMessage,
    live: bool,
    transcript: Option<&[crate::control::ChatMessage]>,
) {
    // Was this already in the room when this device started listening? Asked of
    // the ledger rather than by comparing the author's clock against ours
    // (§2.4). The old `message.ts < inbox.activated_at()` did not just lose
    // ambient turns: a peer whose clock sat behind this device's activation
    // had its *addressed mentions* dropped here, silently, for as long as the
    // Circle existed.
    let task_assignment_notice = message.author == crate::control::Author::System
        && !message.mentions.is_empty()
        && crate::control::extract_task_ref_id(&message.text).is_some();
    if ledger.predates_activation(&message.id)
        || (message.author == crate::control::Author::System && !task_assignment_notice)
    {
        return;
    }
    let agent_reply = message.author == crate::control::Author::Agent
        || message
            .relay
            .as_ref()
            .and_then(super::relay::poster)
            .is_some();
    let mentions = if agent_reply {
        // The author's scope is taken from its peer, not this receiving device.
        // Never allow a missing relay on an agent-authored message to mint work.
        if message
            .relay
            .as_ref()
            .and_then(super::relay::poster)
            .is_none()
        {
            return;
        }
        let writer = message_author_scope(state, &message.peer_id);
        super::relay::triggerable_mentions(
            message,
            super::relay::RELAY_TURNS_CEILING,
            writer
                .as_ref()
                .map(|(owner, device)| (owner.as_str(), device.as_str())),
        )
    } else {
        message.mentions.clone()
    };
    for body in mentions {
        let Some(mention) = Mention::parse(&body) else {
            continue;
        };
        let Some((agent, scope)) = mention.agent_target() else {
            continue;
        };
        if scope.is_some_and(|(owner, device)| !targets_this_device(state, owner, device)) {
            continue;
        }
        dispatch(
            state,
            handled,
            inbox,
            wake,
            cfg,
            DispatchRequest {
                agent,
                mention_key: &body,
                task: strip_mention(&message.text, &body),
                message,
                relay: message.relay.clone().or_else(|| {
                    task_assignment_notice
                        .then(|| super::relay::mint(&message.id, &message.peer_id))
                }),
                implicit: false,
                ambient: false,
                co_listeners: Vec::new(),
                warden: None,
                addressed_here: scope.is_some(),
            },
        );
    }
    if task_assignment_notice {
        return;
    }
    let engagement = if live || message.reply_to.is_some() {
        match transcript {
            Some(all) => resolve_followup_in(all, state, message, cfg),
            None => resolve_followup(state, message, cfg),
        }
    } else {
        None
    };
    // Ambient no longer happens here. It is decided by `drain_ambient` over the
    // set of messages this device has never decided about, which is why the two
    // wall-clock gates that used to stand at this point are gone (§1.2).
    if !ambient_route_allowed(message, engagement.as_ref())
        && message.author == crate::control::Author::Human
        && engagement.is_none()
        && !mentions_an_agent(message)
        && !cfg.resolved(&state.circle_id).ambient.is_empty()
    {
        // The one route that still drops a message with nobody claiming it: a
        // reply pointing at something no agent posted resolves to no engagement
        // and is not offered to the room either (§6).
        note(
            state,
            &message.id,
            None,
            "this replies to a message no agent posted, so no agent was routed",
        );
    }
    if let Some(engagement) = engagement.filter(|e| e.peer_id == state.peer_id) {
        dispatch(
            state,
            handled,
            inbox,
            wake,
            cfg,
            DispatchRequest {
                agent: &engagement.agent,
                mention_key: &super::engagement::dedup_key(&engagement.agent),
                task: message.text.clone(),
                message,
                relay: Some(super::relay::mint(&message.id, &message.peer_id)),
                implicit: true,
                ambient: false,
                co_listeners: Vec::new(),
                warden: None,
                addressed_here: true,
            },
        );
    }
}

/// Everything needed to decide whether a turn runs, from either entry path:
/// an explicit mention, or a follow-up routed by the engagement window.
struct DispatchRequest<'a> {
    /// The resolved agent name.
    agent: &'a str,
    /// Durable-dedup key. The mention body for an explicit mention; a
    /// synthetic `@agent` for a follow-up, which has no mention to key on.
    mention_key: &'a str,
    task: String,
    message: &'a crate::control::ChatMessage,
    relay: Option<Relay>,
    /// True when routed by the engagement window rather than addressed.
    implicit: bool,
    /// True when nobody addressed this agent at all — it is being offered the
    /// room's conversation and may decline (§2).
    ambient: bool,
    /// Every agent offered this same message, when `ambient` — this one
    /// included. Passed into the prompt so a listener knows it is not alone.
    co_listeners: Vec<String>,
    /// What the warden asked of this turn, when it chose the listener.
    warden: Option<super::warden::Assignment>,
    /// Is this dispatch unambiguously meant for *this* device?
    ///
    /// True for a device-scoped mention, a follow-up, and an ambient offer.
    /// False for a bare `@claude`, which fans out to every device: a machine
    /// that does not configure `claude` is not at fault for ignoring it, and
    /// recording a diagnostic for that would bury the real ones.
    addressed_here: bool,
}

/// The shared gate: allowlist, delegation budget, dedup, then enqueue.
fn dispatch(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    req: DispatchRequest<'_>,
) {
    let settings = cfg.resolved(&state.circle_id);
    // Both of these are ordinary and silent, and between them they explain most
    // reports of "the agent wasn't triggered" — so say why, locally (§4.2).
    if settings.reaction != Reaction::Push {
        if req.addressed_here {
            note(
                state,
                &req.message.id,
                Some(req.agent),
                "this device is set to pull, so it launches nothing on its own",
            );
        }
        return;
    }
    if cfg.resolve(req.agent).is_none() {
        if req.addressed_here {
            note(
                state,
                &req.message.id,
                Some(req.agent),
                "no agent by this name is configured on this device",
            );
        }
        return;
    }
    // Imported markers suppress replay but are never called completed jobs.
    if handled.contains(&req.message.id, req.mention_key) {
        return;
    }
    let request = super::inbox::Request {
        agent: req.agent.to_string(),
        mention_key: req.mention_key.to_string(),
        message: req.message.clone(),
        task: req.task,
        relay: req.relay,
        implicit: req.implicit,
        ambient: req.ambient,
        co_listeners: req.co_listeners,
        warden: req.warden,
        dm: None,
    };
    if request.delegated()
        && request.message.peer_id == state.peer_id
        && request.relay.as_ref().and_then(super::relay::poster) == Some(req.agent)
    {
        return;
    }
    inbox.set_per_agent_limit(cfg.max_queued_per_agent);
    match inbox.admit(
        request,
        settings.max_relay_turns,
        chrono::Utc::now().timestamp(),
    ) {
        Ok(super::inbox::Admission::Duplicate) => {}
        Ok(super::inbox::Admission::Rejected(entry)) => {
            publish_relay_skipped(
                state,
                &entry.request.agent,
                &entry.request.message.id,
                entry.detail.as_deref().unwrap_or("not admitted"),
            );
        }
        Ok(super::inbox::Admission::Accepted { entry, displaced }) => {
            // It ran after all; an earlier "nobody was eligible" must not sit
            // in the panel beside the turn that superseded it.
            state.admission_log.clear_message(&entry.request.message.id);
            publish_agent_activity(
                state,
                &entry.request.agent,
                &entry.request.message.id,
                ChatActivityKind::Seen,
                true,
            );
            for dropped in displaced {
                publish_relay_skipped(
                    state,
                    &dropped.request.agent,
                    &dropped.request.message.id,
                    dropped
                        .detail
                        .as_deref()
                        .unwrap_or("queue capacity exceeded"),
                );
            }
            wake.notify_one();
        }
        Err(error) => {
            tracing::error!("[agent] could not persist request: {error:#}");
            publish_relay_skipped(
                state,
                req.agent,
                &req.message.id,
                "execution inbox could not be saved",
            );
        }
    }
}

/// Probe any daemon-backed ambient listeners (such as Suzent) before `drain_ambient`
/// filters listeners for retries, the warden, and scry rotation.
///
/// Only probes when there is actually undecided or reopened work, so an idle
/// Circle issues zero loopback requests.
async fn drain_ambient_live(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
) -> usize {
    let settings = cfg.resolved(&state.circle_id);
    let listeners: Vec<String> = settings
        .ambient
        .iter()
        .filter_map(|name| {
            cfg.agents
                .keys()
                .find(|configured| configured.eq_ignore_ascii_case(name))
                .cloned()
        })
        .collect();
    let has_probeable = listeners.iter().any(|name| {
        cfg.resolve(name)
            .and_then(super::health::backend_probe_url)
            .is_some()
    });
    if has_probeable && has_ambient_work(state, inbox, ledger) {
        super::health::refresh_readiness(cfg, &listeners, chrono::Utc::now().timestamp()).await;
    }
    drain_ambient(state, handled, inbox, ledger, wake, cfg)
}

fn has_ambient_work(
    state: &AppState,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
) -> bool {
    let history = state.all_messages();
    let entries = inbox.entries();
    history
        .iter()
        .any(|message| match ledger.decision(&message.id) {
            None => true,
            Some(super::ledger::Decision::Offered) => {
                unanswered_attempts(&entries, &message.id).is_some()
            }
            Some(_) => false,
        })
}

/// Decide every message this device has not yet decided about (§2.2).
///
/// Ambient admission used to run once per `MessagePosted` event, gated on the
/// message being under thirty seconds old by the *author's* clock. Draining
/// instead of reacting is what makes the invariant in [`super::ledger`]
/// expressible: eligibility is "never decided here", which no clock can get
/// wrong, and a burst of messages resolves as one set rather than as N
/// independent races.
///
/// Returns the number of messages decided, for the caller's logging.
fn drain_ambient(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
) -> usize {
    use super::ledger::Decision;
    let now = chrono::Utc::now().timestamp();
    let history = state.all_messages();
    // CRDT insertion order, which every peer agrees on and which involves no
    // clock at all. Deliberately not `ts` order: sorting a backlog by the
    // authors' clocks is the same mistake one layer down.
    let entries = inbox.entries();
    let mut undecided: Vec<&crate::control::ChatMessage> = Vec::new();
    // A message whose every attempt failed is not answered, and the ledger
    // saying `offered` does not make it so. It rejoins the candidates — but
    // separately from never-seen messages, because it has already won a tail
    // slot once and must not have to win another (§3.2).
    let mut reopened: Vec<&crate::control::ChatMessage> = Vec::new();
    for message in history.iter() {
        match ledger.decision(&message.id) {
            None => undecided.push(message),
            Some(super::ledger::Decision::Offered) => {
                if unanswered_attempts(&entries, &message.id).is_some() {
                    reopened.push(message);
                }
            }
            Some(_) => {}
        }
    }
    if undecided.is_empty() && reopened.is_empty() {
        return 0;
    }
    // Asked of every candidate now, so that one held back below (its parent has
    // not synced, someone has claimed it) is judged by when it arrived.
    let late: std::collections::HashSet<&str> = undecided
        .iter()
        .chain(&reopened)
        .filter(|m| ledger.is_late(&m.id, m.ts, now))
        .map(|m| m.id.as_str())
        .collect();
    // Which agents read the room *here*. An agent can be ambient in a working
    // Circle and silent in a social one, so the answer is per Circle.
    let settings = cfg.resolved(&state.circle_id);
    // Resolve to the spelling `[agents.*]` uses, not the one the ambient list
    // happens to be written in. `is_ambient` has always compared without regard
    // to case while this filter did not, so `ambient = ["Claude"]` against
    // `[agents.claude]` was silently inert — and everything downstream, from
    // `cfg.resolve` to the `~ambient:` dedup key, still wants the exact key (§6).
    let listeners: Vec<String> = settings
        .ambient
        .iter()
        .filter_map(|name| {
            cfg.agents
                .keys()
                .find(|configured| configured.eq_ignore_ascii_case(name))
                .cloned()
        })
        .collect();
    // Agents that are broken on this device sit the room out (see `health`):
    // rotation, the warden and the retries below all choose from what is left.
    let (listeners, left_out): (Vec<String>, Vec<(String, super::health::Problem)>) = {
        let mut usable = Vec::new();
        let mut out = Vec::new();
        for name in listeners {
            match super::health::left_out(&name, now) {
                Some(problem) => out.push((name, problem)),
                None => usable.push(name),
            }
        }
        (usable, out)
    };
    // Said only when it left a message with nobody: a message another agent
    // took is explained by that run, and its notes are cleared when it runs.
    let explain_left_out = |message_id: &str| {
        for (name, problem) in &left_out {
            note(
                state,
                message_id,
                Some(name),
                &format!("left out: {}", problem.reason()),
            );
        }
    };
    if listeners.is_empty() && !left_out.is_empty() {
        // Everyone who reads this room is broken here. Settled rather than
        // held: answering hours-old messages once someone signs in would be
        // stranger than having missed them, and they can be retried by hand.
        let reason = match left_out.len() {
            1 => "the only agent reading this room is unavailable on this device",
            _ => "every agent reading this room is unavailable on this device",
        };
        // Like having no listener at all: new messages are recorded as
        // passed over, and failed ones waiting for another try are settled.
        for message in &undecided {
            ledger.record(&message.id, Decision::Skipped(reason.into()), now);
            explain_left_out(&message.id);
        }
        for message in &reopened {
            ledger.settle(&message.id, Decision::Skipped(reason.into()), now);
            explain_left_out(&message.id);
            note(state, &message.id, None, reason);
        }
        return undecided.len() + reopened.len();
    }
    if listeners.is_empty() {
        // Nobody is listening, so nothing is undecided in any meaningful sense.
        // Recording them keeps the drain O(new messages) instead of rescanning
        // the whole transcript forever, and turning a listener on later should
        // not retroactively answer everything said while none was configured.
        for message in &undecided {
            ledger.record(&message.id, Decision::NoListener, now);
        }
        return undecided.len();
    }
    // Retry the failures before spending anything on new messages: a message
    // the room is still waiting on outranks one nobody has looked at yet.
    let max_attempts = settings.ambient_max_attempts.max(1);
    for message in &reopened {
        let Some(state_of) = unanswered_attempts(&entries, &message.id) else {
            continue;
        };
        // Left over from before this device went away: the moment has passed.
        if late.contains(message.id.as_str()) {
            ledger.settle(&message.id, Decision::Skipped(TOO_LATE.into()), now);
            note(state, &message.id, None, TOO_LATE);
            continue;
        }
        // Two separate ceilings, because they bound two different things: how
        // many agents may burn a real turn on one message, and how many times a
        // restart may put back a turn that never ran.
        // A restart expires a whole round at once, so the requeue ceiling is
        // measured in rounds: one listener or four, three restarts is three.
        let round = listeners.len().max(1);
        let spent = match (
            state_of.executed >= max_attempts,
            state_of.expired >= EXPIRED_REQUEUE_LIMIT * round,
        ) {
            (true, _) => Some("every attempt failed"),
            (_, true) => Some("this device kept restarting before it could run"),
            _ => None,
        };
        if let Some(reason) = spent {
            ledger.settle(&message.id, Decision::Skipped(reason.into()), now);
            note(state, &message.id, None, reason);
            announce_unanswered(state, &message.id, reason);
            continue;
        }
        // The author was never offered its own message, so it would look
        // untried here: leave it out, as the first offer did, or a failure by
        // the agent it went to hands the message back to the one who wrote it.
        let untried: Vec<String> = not_the_author(state, &listeners, message)
            .into_iter()
            .filter(|name| {
                !state_of
                    .offered
                    .iter()
                    .any(|t| t.eq_ignore_ascii_case(name))
            })
            .collect();
        if !untried.is_empty() {
            offer_to_listeners(
                state, handled, inbox, ledger, wake, cfg, &untried, message, now,
            );
            continue;
        }
        // Everyone has had a go. One case is still worth another: a turn that
        // expired without ever starting — a daemon restart while it queued —
        // was not an attempt by that agent at anything, so offering it again is
        // not a retry. The inbox dedups on (message, agent), so this has to go
        // through `retry` rather than a fresh admission.
        // All of them, not the first: the listeners were admitted together and
        // the restart took the whole round, so putting one back would quietly
        // demote a room configured for two responders to one.
        let mut requeued = 0;
        inbox.set_per_agent_limit(cfg.max_queued_per_agent);
        for run_id in &state_of.never_started {
            // Not an agent left out here: its turn did not start because it
            // is broken, and putting it back would only refuse it again.
            let listening = entries.iter().any(|e| {
                &e.run_id == run_id
                    && listeners
                        .iter()
                        .any(|l| l.eq_ignore_ascii_case(&e.request.agent))
            });
            if !listening {
                continue;
            }
            match inbox.retry(run_id, settings.max_relay_turns, now) {
                Ok(_) => requeued += 1,
                Err(error) => tracing::debug!("[agent] could not requeue {run_id}: {error}"),
            }
        }
        if requeued > 0 {
            tracing::info!(
                "[agent] put {requeued} turn(s) back for {} after a restart",
                message.id
            );
            wake.notify_one();
            continue;
        }
        let reason = "every agent reading this room tried and could not answer";
        ledger.settle(&message.id, Decision::Skipped(reason.into()), now);
        note(state, &message.id, None, reason);
        announce_unanswered(state, &message.id, reason);
    }

    // With the warden on, its spec sets the soft gates — the length floor and
    // the quiet window — which are guesses at what is worth a turn rather than
    // invariants. Off, they stay where scry has always had them.
    let warden_mode = settings.warden_mode;
    let spec = match warden_mode {
        super::warden::WardenMode::Off => super::warden::spec::WardenSpec::default(),
        _ => super::warden::spec::WardenSpec::load().0,
    };
    let min_chars = match warden_mode {
        super::warden::WardenMode::Off => super::ambient::MIN_AMBIENT_CHARS,
        _ => spec.gates.min_chars,
    };
    // Every new message is the warden's to decide, an agent's included, when
    // this device allows it. The cascade budget bounds what that can cost.
    let agents_too = warden_mode != super::warden::WardenMode::Off && cfg.warden.agent_messages;
    // The cheap gates run before the tail is chosen, so a message they turn
    // away (an empty one, or one under a floor the warden spec sets) does not
    // spend a backlog's one turn.
    // Computed once per drain rather than per message: a backlog can be
    // hundreds of candidates, and both read the whole control doc.
    let answered: std::collections::HashSet<&str> = history
        .iter()
        .filter(|m| m.author == crate::control::Author::Agent)
        .filter_map(|m| m.reply_to.as_deref())
        .collect();
    let claims = super::claims::live_claims(
        &crate::api::chat::live_activities(state, now).unwrap_or_default(),
    );
    let roster = super::label::Roster::load(state);
    let mut eligible: Vec<&crate::control::ChatMessage> = Vec::new();
    for message in undecided {
        // Is this part of an exchange somebody is already having with an agent?
        // The check used to sit on the admission path, which is where ambient
        // used to be decided; moving the decision here without it let an
        // explicit reply wake a listener *as well as* the agent it was aimed at.
        match addressing(&history, state, message, cfg) {
            // Somebody is already talking to an agent; the room is not invited.
            Addressing::ToAnAgent => {
                ledger.record(
                    &message.id,
                    Decision::Skipped("part of an exchange with an agent".into()),
                    now,
                );
                continue;
            }
            // The message it replies to has not synced. It may turn out to be
            // an agent's, so deciding now would be a guess. Leaving it
            // undecided means the next drain looks again — which is the whole
            // point of deciding from a ledger rather than from a clock.
            Addressing::Unknown => continue,
            Addressing::ToTheRoom => {}
        }
        // An agent's message spends its cascade: once the human message at its
        // root has paid for `max_relay_turns` agent turns, it ends here.
        if agents_too
            && message.author == crate::control::Author::Agent
            && !message
                .relay
                .as_ref()
                .is_some_and(|r| super::relay::has_budget(r, settings.max_relay_turns))
        {
            let reason = "the agents' turns for this conversation are spent";
            ledger.record(&message.id, Decision::Skipped(reason.into()), now);
            note(state, &message.id, None, reason);
            continue;
        }
        match super::ambient::skip_reason_with(
            message,
            mentions_an_agent(message),
            min_chars,
            agents_too,
        ) {
            Some(reason) => {
                ledger.record(&message.id, Decision::Skipped(reason.into()), now);
                // A sample of what the length floor turns away, put to the
                // warden anyway, so the floor itself can be measured. Recorded
                // only; nothing runs.
                if reason == super::ambient::TOO_SHORT
                    && warden_mode != super::warden::WardenMode::Off
                    && super::warden::sampled(&message.id, spec.gates.sample_skipped)
                {
                    state.warden.observe(
                        state.circle_dir.clone(),
                        &cfg.warden,
                        &spec,
                        super::warden::features(
                            state,
                            &in_channel(&history, message.channel.as_deref()),
                            message,
                            &listeners,
                            settings.ambient_responders,
                        ),
                        super::warden::log::Phase::Sampled,
                        None,
                    );
                }
                // Only for messages a person wrote, or an agent's the warden
                // considers. "not human-authored" fires on every agent reply
                // otherwise, and nobody has ever wondered why their agent did
                // not answer itself.
                if message.author == crate::control::Author::Human || agents_too {
                    note(state, &message.id, None, reason);
                }
            }
            None => {
                if late.contains(message.id.as_str()) {
                    ledger.record(&message.id, Decision::Skipped(TOO_LATE.into()), now);
                    note(state, &message.id, None, TOO_LATE);
                    continue;
                }
                // Already answered: settled below, once it has taken its place
                // in the tail. Leaving it out here would hand its turn to an
                // older message the room has moved on from.
                if answered.contains(message.id.as_str()) {
                    eligible.push(message);
                    continue;
                }
                // Claimed by someone this device did not offer it to. Left
                // undecided rather than settled: a claim expires on its own,
                // and if the claimer never answers, the message has to become
                // offerable again rather than be written off.
                if let Some(claim) =
                    super::claims::blocking(&claims, &message.id, &state.peer_id, &listeners)
                {
                    note(
                        state,
                        &message.id,
                        None,
                        &format!(
                            "{} is already working on it",
                            roster.agent(&claim.agent, &claim.peer_id)
                        ),
                    );
                    continue;
                }
                eligible.push(message);
            }
        }
    }
    // Collapse to the tail, never discard it: of the messages still fresh
    // enough to answer, the most recent is read (§2.3).
    //
    // Per channel: `history` lists `#general` before every other channel
    // regardless of time, so one tail over all of it would let a busy topic
    // channel push `#general`'s latest question into the backlog. Within a
    // channel the order is CRDT order, which is what the tail wants.
    let (eligible, backlog) = backlog_tail_per_channel(eligible, settings.ambient_backlog_tail);
    let collapsed = backlog.len();
    for message in backlog {
        ledger.record(&message.id, Decision::Backlog, now);
        note(
            state,
            &message.id,
            None,
            "part of a backlog; only its most recent messages were read",
        );
    }
    let mut decided = collapsed + eligible.len() + reopened.len();
    for message in eligible {
        // Undecided here but already answered means someone else did it —
        // another device, or a turn addressed to an agent. This device has
        // nothing to add, and saying so settles it.
        if answered.contains(message.id.as_str()) {
            ledger.record(
                &message.id,
                Decision::Skipped("another agent answered".into()),
                now,
            );
            continue;
        }
        // The warden judges a message by its own channel: who spoke recently
        // there, and what was said. Another channel's lines would make an
        // agent that just answered in `#ops` look busy for `#design`.
        let history = in_channel(&history, message.channel.as_deref());
        match warden_mode {
            super::warden::WardenMode::Off => {
                offer_to_listeners(
                    state, handled, inbox, ledger, wake, cfg, &listeners, message, now,
                );
            }
            // Rotation never answered an agent, so in shadow there is nothing
            // to run beside the warden: its choice is recorded, and that is all.
            super::warden::WardenMode::Shadow
                if message.author == crate::control::Author::Agent =>
            {
                let candidates = available_listeners(
                    handled,
                    inbox,
                    &history,
                    &not_the_author(state, &listeners, message),
                    message,
                    now,
                    spec.gates.quiet_secs,
                );
                state.warden.observe(
                    state.circle_dir.clone(),
                    &cfg.warden,
                    &spec,
                    super::warden::features(
                        state,
                        &history,
                        message,
                        &candidates,
                        settings.ambient_responders,
                    ),
                    super::warden::log::Phase::Shadow,
                    Some(super::warden::log::Executed {
                        by: "nobody".into(),
                        agents: Vec::new(),
                    }),
                );
                ledger.record(
                    &message.id,
                    Decision::Skipped("in shadow the warden only records agent messages".into()),
                    now,
                );
            }
            super::warden::WardenMode::Shadow => {
                // What the warden would have been choosing from, read before
                // rotation offers it to anyone.
                let candidates = available_listeners(
                    handled,
                    inbox,
                    &history,
                    &listeners,
                    message,
                    now,
                    spec.gates.quiet_secs,
                );
                let features = super::warden::features(
                    state,
                    &history,
                    message,
                    &candidates,
                    settings.ambient_responders,
                );
                let selected = offer_to_listeners(
                    state, handled, inbox, ledger, wake, cfg, &listeners, message, now,
                );
                state.warden.observe(
                    state.circle_dir.clone(),
                    &cfg.warden,
                    &spec,
                    features,
                    super::warden::log::Phase::Shadow,
                    Some(super::warden::log::Executed {
                        by: if selected.is_empty() {
                            "nobody"
                        } else {
                            "rotation"
                        }
                        .into(),
                        agents: selected,
                    }),
                );
            }
            super::warden::WardenMode::Act => {
                if !warden_offer(
                    state,
                    handled,
                    inbox,
                    ledger,
                    wake,
                    cfg,
                    &not_the_author(state, &listeners, message),
                    message,
                    &history,
                    &spec,
                    now,
                ) {
                    decided -= 1;
                }
            }
        }
    }
    decided
}

/// What happened to a message this device offered, when the room is still
/// waiting on it.
///
/// `None` means the message is settled and must not be reopened:
///
/// - `Completed` — answered, including a PASS, which is a considered answer.
/// - `Pending` / `Running` — not finished failing yet.
/// - `Cancelled` — a deliberate withdrawal, not a failure. "Another agent
///   answered first", "cascade stopped" and "ambient participation disabled"
///   are all decisions, and retrying a decision would undo it.
struct Unanswered {
    /// Every agent with an entry for this message, in admission order —
    /// whether it ran or expired before it could.
    ///
    /// This is what a fresh offer must skip, and the reason is mechanical
    /// rather than principled: the inbox dedups on `(message, agent)`, so
    /// re-admitting one of these is silently dropped. Putting an agent back
    /// goes through `Inbox::retry`, not a new admission.
    offered: Vec<String>,
    /// Runs that actually executed and did not produce an answer.
    ///
    /// This is what `ambient_max_attempts` bounds, and it deliberately excludes
    /// runs that expired without starting. Counting every entry instead made
    /// the budget unspendable the moment `ambient_responders` reached it: two
    /// listeners offered in the opening round are two entries, so one restart
    /// left `2 >= 2` and the message was settled as "every attempt failed"
    /// having never run at all.
    executed: usize,
    /// Runs that expired without ever starting.
    ///
    /// Distinct from a failure: nothing was tried, so offering the same agent
    /// again is not a retry of anything. Bounded separately by
    /// [`EXPIRED_REQUEUE_LIMIT`] — a daemon restarting in a loop expires the
    /// requeue it just made, which without a cap of its own is forever.
    ///
    /// `Interrupted` is deliberately not here — that run was executing, may
    /// have done visible work, and the inbox already records its retry as
    /// suppressed.
    expired: usize,
    /// Every run that expired before starting, so all of them can be put back.
    ///
    /// All, not the first: `ambient_responders` listeners are admitted together
    /// and a restart expires the whole round, so requeueing one silently
    /// demotes a room configured for two responders to one.
    never_started: Vec<String>,
}

/// How many rounds of turns killed before they started may be put back.
///
/// Not user-facing: it bounds a pathology (a daemon restart loop), not a
/// policy. Three is enough to survive an upgrade or a crash-restart without
/// letting a machine that cannot stay up requeue the same turn indefinitely.
///
/// Counted in rounds rather than runs, because a round is `ambient_responders`
/// entries wide — against a flat run count, two listeners would exhaust three
/// restarts' worth of tolerance in one and a half.
const EXPIRED_REQUEUE_LIMIT: usize = 3;

const TOO_LATE: &str = "already old when this device saw it, and addressed to no agent";

fn unanswered_attempts(entries: &[super::inbox::Entry], message_id: &str) -> Option<Unanswered> {
    use super::inbox::Status;
    let mut out = Unanswered {
        offered: Vec::new(),
        executed: 0,
        expired: 0,
        never_started: Vec::new(),
    };
    for entry in entries
        .iter()
        .filter(|e| e.request.ambient && e.request.message.id == message_id)
    {
        match entry.status {
            Status::Completed | Status::Pending | Status::Running | Status::Cancelled => {
                return None
            }
            status => {
                match status {
                    Status::Expired => {
                        out.expired += 1;
                        out.never_started.push(entry.run_id.clone());
                    }
                    // Ran, and produced no answer. Only these spend the budget.
                    _ => out.executed += 1,
                }
                if !out
                    .offered
                    .iter()
                    .any(|a| a.eq_ignore_ascii_case(&entry.request.agent))
                {
                    out.offered.push(entry.request.agent.clone());
                }
            }
        }
    }
    (out.executed + out.expired > 0).then_some(out)
}

/// `listeners` without the agent that posted `message`, when it runs here: an
/// agent is never the one asked to answer itself.
fn not_the_author(
    state: &AppState,
    listeners: &[String],
    message: &crate::control::ChatMessage,
) -> Vec<String> {
    let mine = message.author == crate::control::Author::Agent && message.peer_id == state.peer_id;
    listeners
        .iter()
        .filter(|l| !(mine && l.eq_ignore_ascii_case(&message.agent_id)))
        .cloned()
        .collect()
}

/// Listeners free to take `message`, least recently offered first.
///
/// Leaves out an agent that spoke here within `quiet_secs` — it has just had
/// its say — and one this device already offered the message to.
///
/// The quiet window applies to a person's message only. An agent's message is
/// a reply in a conversation among agents, and in it the other agent has
/// always "just spoken": with two listeners, the only one who could answer is
/// the one whose message this one answered, seconds earlier, so the window
/// ended every such conversation after one hand-off. What bounds a
/// conversation among agents is the relay budget charged to the person's
/// message at its root, checked before this.
#[allow(clippy::too_many_arguments)]
fn available_listeners(
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    history: &[crate::control::ChatMessage],
    listeners: &[String],
    message: &crate::control::ChatMessage,
    now: i64,
    quiet_secs: i64,
) -> Vec<String> {
    let quiet_applies = message.author != crate::control::Author::Agent;
    let previous = inbox.entries();
    let mut available: Vec<String> = listeners
        .iter()
        // `now` is this device's clock deciding about its own recent past —
        // "did this agent just speak here" — rather than a comparison against
        // the author's.
        .filter(|agent| {
            !quiet_applies || !super::ambient::spoke_within(history, agent, now, quiet_secs)
        })
        .filter(|agent| !handled.contains(&message.id, &format!("~ambient:{agent}")))
        .cloned()
        .collect();
    // Least recently offered first, so slow providers and PASS count as turns.
    // Stable ties preserve the configured order only for never-offered agents.
    available.sort_by_key(|agent| {
        previous
            .iter()
            .rposition(|e| e.request.ambient && e.request.agent == *agent)
    });
    available
}

/// Settle a message every listener is too recently vocal to take.
fn all_listeners_quiet(
    state: &AppState,
    ledger: &super::ledger::AmbientLedger,
    message: &crate::control::ChatMessage,
    listeners: usize,
    now: i64,
) {
    ledger.record(
        &message.id,
        super::ledger::Decision::Skipped("every listener had just spoken".into()),
        now,
    );
    note(
        state,
        &message.id,
        None,
        match listeners {
            1 => "the only agent reading this room had just spoken",
            _ => "every agent reading this room had just spoken",
        },
    );
}

/// Offer one eligible message to this device's listeners, in rotation.
///
/// Returns who was offered it.
#[allow(clippy::too_many_arguments)]
fn offer_to_listeners(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    listeners: &[String],
    message: &crate::control::ChatMessage,
    now: i64,
) -> Vec<String> {
    let settings = cfg.resolved(&state.circle_id);
    let history = state.channel_transcript(message.channel.as_deref());
    let available = available_listeners(
        handled,
        inbox,
        &history,
        listeners,
        message,
        now,
        super::ambient::AMBIENT_QUIET_SECS,
    );
    if available.is_empty() {
        all_listeners_quiet(state, ledger, message, listeners.len(), now);
        return Vec::new();
    }
    let max = settings.ambient_responders.min(available.len());
    // How many listeners this particular message gets, when the count is set
    // to vary. Derived from the message id rather than from a running count of
    // past offers: the inbox that count came from is trimmed and rebuilt across
    // restarts, so the "cycle" the setting promises was not reproducible and
    // the same message could be answered by a different number of agents
    // depending on when the daemon last started (§6).
    let count = if settings.ambient_rotate_count && max > 0 {
        1 + (fnv1a(&message.id) as usize) % max
    } else {
        max
    };
    let selected: Vec<String> = available.into_iter().take(count).collect();
    offer_selected(
        state, handled, inbox, ledger, wake, cfg, message, now, &selected, None,
    );
    selected
}

/// Offer `message` to exactly `selected`, together.
///
/// The ledger entry is written before any dispatch, so a panic or a crash
/// between the two costs the room one turn rather than replaying the selection
/// on the next drain. The selection is fixed before dispatching any of it:
/// each listener's prompt names the others.
#[allow(clippy::too_many_arguments)]
fn offer_selected(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    message: &crate::control::ChatMessage,
    now: i64,
    selected: &[String],
    warden: Option<super::warden::Assignment>,
) {
    ledger.record(&message.id, super::ledger::Decision::Offered, now);
    for agent in selected {
        dispatch(
            state,
            handled,
            inbox,
            wake,
            cfg,
            DispatchRequest {
                agent,
                mention_key: &format!("~ambient:{agent}"),
                task: message.text.clone(),
                message,
                // An ambient turn is rooted in the human message it reads, so a
                // hand-off from it spends that message's budget (§3.8). One
                // woken by an agent's message carries that message's cascade
                // on, and is charged to it.
                relay: Some(
                    message
                        .relay
                        .clone()
                        .filter(|r| super::relay::poster(r).is_some())
                        .unwrap_or_else(|| super::relay::mint(&message.id, &message.peer_id)),
                ),
                implicit: false,
                ambient: true,
                co_listeners: selected.to_vec(),
                warden: warden.clone(),
                addressed_here: true,
            },
        );
    }
}

/// Offer one eligible message as the warden decides.
///
/// Returns `false` when the decision is not ready yet: the message is left
/// undecided, and the drain that runs when the decider answers takes it up.
#[allow(clippy::too_many_arguments)]
fn warden_offer(
    state: &AppState,
    handled: &super::handled::HandledMentions,
    inbox: &super::inbox::Inbox,
    ledger: &super::ledger::AmbientLedger,
    wake: &tokio::sync::Notify,
    cfg: &AgentConfig,
    listeners: &[String],
    message: &crate::control::ChatMessage,
    history: &[crate::control::ChatMessage],
    spec: &super::warden::spec::WardenSpec,
    now: i64,
) -> bool {
    use super::warden::log;
    let settings = cfg.resolved(&state.circle_id);
    let available = available_listeners(
        handled,
        inbox,
        history,
        listeners,
        message,
        now,
        spec.gates.quiet_secs,
    );
    if available.is_empty() {
        all_listeners_quiet(state, ledger, message, listeners.len(), now);
        return true;
    }
    let features = super::warden::features(
        state,
        history,
        message,
        &available,
        settings.ambient_responders,
    );
    let Some(decision) = state.warden.decision_for(&cfg.warden, spec, &features) else {
        note(state, &message.id, None, "waiting for the warden to decide");
        return false;
    };
    // Decided: "waiting" is no longer a reason anything did not run.
    state.admission_log.clear_message(&message.id);
    let choice = decision.choice.clone();
    let selected: Vec<String> = match (choice.admit, choice.mode) {
        (true, Some(_)) => choice
            .agents
            .iter()
            .take(choice.listeners)
            .cloned()
            .collect(),
        _ => Vec::new(),
    };
    let reason = decision.reason.clone();
    let fell_back = decision.fallback.clone();
    let warden_note = super::warden::Note::from_decision(&decision, &choice.agents);
    log::append(
        &state.circle_dir,
        &log::Record {
            ts: now,
            message_id: message.id.clone(),
            phase: log::Phase::Act,
            features: Some(features),
            decision: Some(decision),
            executed: Some(log::Executed {
                by: if selected.is_empty() {
                    "nobody"
                } else {
                    "warden"
                }
                .into(),
                agents: selected.clone(),
            }),
            vote: None,
        },
    );
    let Some(mode) = choice.mode.filter(|_| !selected.is_empty()) else {
        // A decider that timed out or could not be reached leaves the call to
        // the built-in rules, which are stricter. Say so: otherwise a skip
        // caused by a broken decider reads as the decider's own judgement.
        let reason = match fell_back {
            Some(why) => format!(
                "the warden's decider was not used ({why}), and its built-in rules judged \
                 no agent needs to answer: {reason}"
            ),
            None => format!("the warden judged no agent needs to answer: {reason}"),
        };
        ledger.record(
            &message.id,
            super::ledger::Decision::Skipped(reason.clone()),
            now,
        );
        note(state, &message.id, None, &reason);
        return true;
    };
    offer_selected(
        state,
        handled,
        inbox,
        ledger,
        wake,
        cfg,
        message,
        now,
        &selected,
        Some(super::warden::Assignment {
            note: Some(warden_note),
            ..vote_pool(
                mode,
                choice.max_listeners,
                choice.agents,
                listeners,
                settings.ambient_responders,
                spec,
            )
        }),
    );
    true
}

/// What a warden-assigned turn carries, with a vote's tie-breakers.
///
/// The quiet window keeps an agent that just spoke from opening a message, so
/// the warden chooses the first voters without it. A tie-breaking voter is
/// different: its answer is blind, and it posts only when it sides with an
/// earlier voter, whose answer is the one posted. So a vote may grow into the
/// quiet listeners too, after everyone the warden ranked.
fn vote_pool(
    mode: super::warden::spec::ModeKind,
    max: usize,
    ranked: Vec<String>,
    listeners: &[String],
    ceiling: usize,
    spec: &super::warden::spec::WardenSpec,
) -> super::warden::Assignment {
    let mut pool = ranked;
    for listener in listeners {
        if !pool.iter().any(|p| p.eq_ignore_ascii_case(listener)) {
            pool.push(listener.clone());
        }
    }
    let max = match mode {
        super::warden::spec::ModeKind::Vote => max.max(spec.vote.max.min(ceiling).min(pool.len())),
        _ => max,
    };
    super::warden::Assignment {
        mode,
        max,
        pool,
        note: None,
    }
}

/// FNV-1a over the message id.
///
/// Wanted for one thing only: a stable number per message, agreed on by any
/// device and any daemon run. `DefaultHasher` is explicitly not stable across
/// releases, and nothing here needs collision resistance.
fn fnv1a(text: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in text.as_bytes() {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x1000_0000_01b3);
    }
    hash
}

/// Does this message address an agent (rather than a person or nobody)?
fn mentions_an_agent(message: &crate::control::ChatMessage) -> bool {
    message.mentions.iter().any(|m| {
        Mention::parse(m)
            .and_then(|parsed| parsed.agent_target().map(|_| ()))
            .is_some()
    })
}

/// Who a message that names no agent is talking to.
enum Addressing {
    /// Nobody in particular: the room may be offered it.
    ToTheRoom,
    /// An agent, by mention or by replying to one of its posts.
    ToAnAgent,
    /// It replies to a message this device has not received yet, so there is
    /// no way to tell which of the above it is.
    Unknown,
}

/// Classify a message for the drain.
///
/// Replying to a *person* used to land here as addressed and be dropped by both
/// routes — no engagement resolves from a human's post, and ambient refused
/// anything carrying a `reply_to` at all — so quoting a colleague to ask "does
/// anyone know how this works?" guaranteed no agent would ever see it (§6). A
/// reply to a person is still a message in a room that names no agent, and the
/// cheap gates apply to it like any other.
fn addressing(
    history: &[crate::control::ChatMessage],
    state: &AppState,
    message: &crate::control::ChatMessage,
    cfg: &AgentConfig,
) -> Addressing {
    // Follow-ups are a person's conversation with an agent. An agent's own
    // message replying to another agent is the room's conversation going on,
    // which is the warden's to judge, not an exchange to stay out of.
    if message.author != crate::control::Author::Agent
        && resolve_followup_in(history, state, message, cfg).is_some()
    {
        return Addressing::ToAnAgent;
    }
    match &message.reply_to {
        None => Addressing::ToTheRoom,
        // Present, and it resolved to no agent above, so it is a person's.
        Some(parent) if history.iter().any(|m| &m.id == parent) => Addressing::ToTheRoom,
        Some(_) => Addressing::Unknown,
    }
}

/// Decide ambient eligibility before device filtering: a remote target is
/// still an addressed conversation. An unresolved explicit reply must not
/// silently become an invitation to unrelated ambient agents.
fn ambient_route_allowed(
    message: &crate::control::ChatMessage,
    engagement: Option<&super::engagement::Engagement>,
) -> bool {
    message.reply_to.is_none() && engagement.is_none() && !mentions_an_agent(message)
}

/// Split ambient candidates into the ones read and the ones left as backlog,
/// keeping the last `tail` of each channel. Both keep their input order.
fn backlog_tail_per_channel(
    eligible: Vec<&crate::control::ChatMessage>,
    tail: usize,
) -> (
    Vec<&crate::control::ChatMessage>,
    Vec<&crate::control::ChatMessage>,
) {
    let mut kept: std::collections::HashMap<Option<&str>, usize> = Default::default();
    let mut read = vec![false; eligible.len()];
    for (i, message) in eligible.iter().enumerate().rev() {
        let count = kept.entry(message.channel.as_deref()).or_default();
        if *count < tail {
            *count += 1;
            read[i] = true;
        }
    }
    let mut carried = Vec::new();
    let mut backlog = Vec::new();
    for (message, read) in eligible.into_iter().zip(read) {
        if read {
            carried.push(message);
        } else {
            backlog.push(message);
        }
    }
    (carried, backlog)
}

/// The lines of one channel, in order, from a transcript spanning several.
fn in_channel(
    all: &[crate::control::ChatMessage],
    channel: Option<&str>,
) -> Vec<crate::control::ChatMessage> {
    all.iter()
        .filter(|m| m.channel.as_deref() == channel)
        .cloned()
        .collect()
}

/// Resolve a follow-up for a message that named no agent, including remote
/// targets. The caller filters execution to the target device after deciding
/// whether the message belongs to an addressed conversation.
fn resolve_followup(
    state: &AppState,
    message: &crate::control::ChatMessage,
    cfg: &AgentConfig,
) -> Option<super::engagement::Engagement> {
    resolve_followup_in(
        &state.channel_transcript(message.channel.as_deref()),
        state,
        message,
        cfg,
    )
}

/// As [`resolve_followup`], over a transcript the caller already holds.
///
/// The drain resolves this for every candidate message, and re-reading the
/// control doc once per message would make a backlog quadratic.
fn resolve_followup_in(
    all: &[crate::control::ChatMessage],
    state: &AppState,
    message: &crate::control::ChatMessage,
    cfg: &AgentConfig,
) -> Option<super::engagement::Engagement> {
    if !super::engagement::is_followup_candidate(message, mentions_an_agent(message)) {
        return None;
    }
    // A follow-up continues a conversation in its own channel only.
    let mut history = in_channel(all, message.channel.as_deref());
    // An explicit reply-to wins outright: the user pointed at a message, which
    // is addressing, so no window and no recency guess applies (§1.4).
    if let Some(reply_to) = &message.reply_to {
        return super::engagement::resolve_reply_to(&history, reply_to);
    }
    // Only history preceding this message may establish a recency target.
    // Keep same-second ordering from the transcript rather than dropping valid
    // rapid replies or consulting later agent answers during reconciliation.
    if let Some(index) = history.iter().position(|m| m.id == message.id) {
        history.truncate(index);
    }
    history.retain(|m| m.ts <= message.ts);
    super::engagement::resolve(
        &history,
        &message.peer_id,
        message.ts,
        cfg.resolved(&state.circle_id).followup_window_secs(),
        state.engagement_dismissed(&message.peer_id).as_ref(),
    )
}

/// A FIFO device permit bounds provider processes across all Circles. Each
/// Circle offers at most one candidate per agent; the conversation lease also
/// covers manual CLI launches. Configuration changes resize on daemon restart.
fn device_permits() -> &'static std::sync::Arc<tokio::sync::Semaphore> {
    static POOL: std::sync::OnceLock<std::sync::Arc<tokio::sync::Semaphore>> =
        std::sync::OnceLock::new();
    POOL.get_or_init(|| {
        std::sync::Arc::new(tokio::sync::Semaphore::new(
            AgentConfig::load().max_concurrent_runs.clamp(1, 32),
        ))
    })
}

/// An addressed request waiting on an agent busy with an unaddressed turn
/// takes over: the aside is asked to stop, and the request runs next in the
/// same conversation (`run_next_cancellable` runs addressed work first). This
/// is what a time limit on unaddressed turns used to be for, without cutting
/// off one that nothing is waiting behind.
/// One conversation: an agent in one channel (`None` is `#general`). An agent
/// runs at most one turn per lane at a time, and lanes run independently, so
/// an agent can answer in two channels at once.
type Lane = (String, Option<String>);

fn lane_of(request: &super::inbox::Request) -> Lane {
    (request.agent.clone(), request.message.channel.clone())
}

fn preempt_for_addressed(
    state: &AppState,
    request: &super::inbox::Request,
    active: &std::collections::HashSet<Lane>,
) -> bool {
    !request.ambient
        && active.contains(&lane_of(request))
        && state
            .live_runs
            .preempt_ambient(&request.agent, request.message.channel.as_deref())
}

fn spawn_run_worker(
    state: AppState,
    inbox: std::sync::Arc<super::inbox::Inbox>,
    wake: std::sync::Arc<tokio::sync::Notify>,
    token: CancellationToken,
) -> tokio::task::JoinHandle<anyhow::Result<()>> {
    tokio::spawn(async move {
        let mut failure = None;
        let mut active = std::collections::HashSet::new();
        let mut tasks = tokio::task::JoinSet::new();
        let mut paused = std::collections::HashSet::new();
        loop {
            if token.is_cancelled() {
                break;
            }
            for entry in inbox
                .entries()
                .into_iter()
                .filter(|e| e.status == super::inbox::Status::Pending)
            {
                preempt_for_addressed(&state, &entry.request, &active);
                let lane = lane_of(&entry.request);
                if paused.contains(&lane) || !active.insert(lane.clone()) {
                    continue;
                }
                let state = state.clone();
                let inbox = inbox.clone();
                let cancel = token.clone();
                tasks.spawn(async move {
                    let result = async {
                        let _permit = tokio::select! {
                            _ = cancel.cancelled() => return Ok(false),
                            permit = device_permits().clone().acquire_owned() => permit?,
                        };
                        // Policy and chain stops are checked after acquiring the
                        // permit, immediately before the durable running claim.
                        run_next_cancellable(
                            &state,
                            &inbox,
                            &AgentConfig::load(),
                            Some(&lane.0),
                            Some(lane.1.as_deref()),
                            &cancel,
                        )
                        .await
                    }
                    .await;
                    (lane, result)
                });
            }
            tokio::select! {
                _ = token.cancelled() => break,
                _ = wake.notified() => { paused.clear(); },
                joined = tasks.join_next(), if !tasks.is_empty() => {
                    match joined {
                        Some(Ok((lane, Ok(progress)))) => {
                            active.remove(&lane);
                            // Whatever a waiting request was owed from this
                            // turn, it has now: the agent is free.
                            state.live_runs.clear_waiting(&lane.0, lane.1.as_deref());
                            if !progress { paused.insert(lane); }
                        },
                        Some(Ok(((agent, _), Err(error)))) => {
                            tracing::error!("[agent] execution worker {agent} stopped: {error:#}");
                            failure = Some(error);
                            token.cancel();
                            break;
                        },
                        Some(Err(error)) => { failure = Some(error.into()); token.cancel(); break; },
                        None => {},
                    }
                }
            }
        }
        // Disable/stop-chain never implicitly kills an already running turn.
        while tasks.join_next().await.is_some() {}
        match failure {
            Some(error) => Err(error),
            None => Ok(()),
        }
    })
}

#[cfg(test)]
async fn run_next_with_config(
    state: &AppState,
    inbox: &super::inbox::Inbox,
    cfg: &AgentConfig,
) -> anyhow::Result<bool> {
    run_next_for_agent(state, inbox, cfg, None).await
}

#[cfg(test)]
async fn run_next_for_agent(
    state: &AppState,
    inbox: &super::inbox::Inbox,
    cfg: &AgentConfig,
    agent: Option<&str>,
) -> anyhow::Result<bool> {
    run_next_cancellable(state, inbox, cfg, agent, None, &CancellationToken::new()).await
}

async fn run_next_cancellable(
    state: &AppState,
    inbox: &super::inbox::Inbox,
    cfg: &AgentConfig,
    agent: Option<&str>,
    channel: Option<Option<&str>>,
    cancel: &CancellationToken,
) -> anyhow::Result<bool> {
    use super::inbox::Status;
    if ProposalStore::open(&state.workspace)?
        .baseline_id()
        .is_none()
    {
        return Ok(false);
    }
    let mut pending: Vec<_> = inbox
        .entries()
        .into_iter()
        .filter(|e| {
            e.status == Status::Pending
                && agent.is_none_or(|a| e.request.agent == a)
                && channel.is_none_or(|c| e.request.message.channel.as_deref() == c)
        })
        .collect();
    // Addressed work before unaddressed, oldest first within each: a request
    // that stopped an ambient turn to go first must not queue behind another.
    pending.sort_by_key(|e| e.request.ambient);
    for entry in pending {
        let request = &entry.request;
        let ended = ended_here(inbox, &request.message.id);
        let rejection = match launch_rejection(state, request, cfg, &ended) {
            Ok(reason) => reason,
            Err(_) => continue, // Unknown stop state is retried, never treated as permission.
        };
        if let Some(reason) = rejection {
            inbox.transition(
                &entry.run_id,
                Status::Pending,
                Status::Cancelled,
                Some(reason.into()),
                chrono::Utc::now().timestamp(),
            )?;
            publish_relay_skipped(state, &request.agent, &request.message.id, reason);
            continue;
        }
        if cfg.resolved(&state.circle_id).reaction != Reaction::Push {
            continue;
        }
        let Some(cmd) = cfg.resolve(&request.agent) else {
            continue;
        };
        // An unaddressed turn for an agent that is broken here launches only
        // as its one probe. For daemon-backed agents (such as Suzent), verify
        // the local backend is reachable before spawning the ACP process.
        if request.ambient {
            let now = chrono::Utc::now().timestamp();
            let blocked = match super::health::probe_backend(&request.agent, cmd, now, false).await
            {
                Err(problem) => Some(problem),
                Ok(()) => super::health::may_launch(&request.agent, &entry.run_id, now).err(),
            };
            if let Some(problem) = blocked {
                let reason = format!("left out: {}", problem.reason());
                inbox.transition(
                    &entry.run_id,
                    Status::Pending,
                    Status::Expired,
                    Some(reason.clone()),
                    now,
                )?;
                note(state, &request.message.id, Some(&request.agent), &reason);
                continue;
            }
        } else {
            let now = chrono::Utc::now().timestamp();
            if let Err(problem) = super::health::probe_backend(&request.agent, cmd, now, true).await
            {
                let reason = format!(
                    "Cannot connect to {} (backend is not running on this device). Start it and try again.",
                    request.agent
                );
                if !inbox.transition(&entry.run_id, Status::Pending, Status::Running, None, now)? {
                    continue;
                }
                tracing::warn!(
                    "[agent] run {} skipped before launch ({}): {reason}",
                    entry.run_id,
                    problem.reason()
                );
                publish_relay_skipped(state, &request.agent, &request.message.id, &reason);
                announce_failure(state, request, &reason);
                if let Some(dm) = &request.dm {
                    crate::dm::deliver::failed(state, dm, &request.agent, &reason);
                }
                inbox.transition(
                    &entry.run_id,
                    Status::Running,
                    Status::Failed,
                    Some(reason),
                    now,
                )?;
                let _ = crate::api::execution::publish(state, inbox);
                return Ok(true);
            }
        }
        if !inbox.transition(
            &entry.run_id,
            Status::Pending,
            Status::Running,
            None,
            chrono::Utc::now().timestamp(),
        )? {
            continue;
        }
        // A turn for an agent that was left out is its probe.
        super::health::starting(&request.agent, chrono::Utc::now().timestamp());
        let _ = crate::api::execution::publish(state, inbox);
        // A private delivery is admitted only through this device's own API,
        // whatever name it is given as said by.
        let initiator = if let Some(dm) = &request.dm {
            // A private message carries its own trust, decided when it was
            // admitted from who sent it and from where.
            crate::dm::deliver::initiator(dm.trust)
        } else if request.ambient {
            Initiator::Ambient
        } else if super::private::is_private(&request.message.id)
            || attributed_local(state, &request.message)
        {
            Initiator::Local
        } else {
            Initiator::RemoteMember
        };
        // Who is asking, named so it cannot be mistaken for a namesake. For a
        // delegated turn this is another agent, and "REQUEST from claude" does
        // not say which claude — possibly one with the reader's own name.
        let sender = super::label::Roster::load(state).speaker(&request.message);
        let result = react(
            state,
            Turn {
                run_id: &entry.run_id,
                agent_id: &request.agent,
                cmd,
                task: &request.task,
                sender: &sender,
                message_id: &request.message.id,
                initiator,
                relay: request.relay.clone(),
                ambient: request.ambient,
                co_listeners: &request.co_listeners,
                warden: request.warden.as_ref(),
                channel: request.message.channel.as_deref(),
                resumed: entry.resumes.is_some(),
                dm: request.dm.as_ref(),
                dm_origin: request
                    .dm
                    .as_ref()
                    .map(|_| super::provenance::describe(state, &request.message)),
            },
            cancel,
        )
        .await;
        let (status, detail) = match result {
            Ok(detail) => {
                super::health::recovered(&request.agent);
                (Status::Completed, detail)
            }
            Err(error) if error.is::<crate::proposal::runs::ConversationBusy>() => (
                Status::Pending,
                Some("waiting for the previous conversation turn".into()),
            ),
            Err(error) if error.is::<crate::proposal::runs::DeviceCapacityUnavailable>() => (
                Status::Pending,
                Some("waiting for device capacity; no process launched".into()),
            ),
            // Stopped, not failed: not announced, and not handed to another
            // listener (a cancelled ambient run settles its message).
            Err(error) if error.is::<super::liveness::TurnStopped>() => {
                (Status::Cancelled, Some(error.to_string()))
            }
            Err(error) => {
                let reason = concise_error(&error);
                tracing::warn!("[agent] run {} failed: {error:#}", entry.run_id);
                // A failure that is the agent's, not the message's, keeps it
                // out of the room's listeners until it works again.
                if let Some(problem) = super::health::classify(&error) {
                    tracing::warn!(
                        "[agent] {} {}; leaving it out of the listeners",
                        request.agent,
                        problem.reason()
                    );
                    super::health::failed(&request.agent, problem, chrono::Utc::now().timestamp());
                }
                publish_relay_skipped(state, &request.agent, &request.message.id, &reason);
                (Status::Failed, Some(reason))
            }
        };
        // An unaddressed turn's failure is not the end of the message: the
        // next drain hands it to another listener. `drain_ambient` announces
        // if and when it runs out of them.
        if status == Status::Failed {
            if let Some(dm) = &request.dm {
                crate::dm::deliver::failed(
                    state,
                    dm,
                    &request.agent,
                    detail.as_deref().unwrap_or("no reason was reported"),
                );
            }
        }
        if status == Status::Failed && !request.ambient {
            announce_failure(
                state,
                request,
                detail.as_deref().unwrap_or("no reason was reported"),
            );
        }
        inbox.transition(
            &entry.run_id,
            Status::Running,
            status,
            detail,
            chrono::Utc::now().timestamp(),
        )?;
        // However a voter's turn ended, its round may now be complete.
        if status != Status::Pending
            && request
                .warden
                .as_ref()
                .is_some_and(|a| a.mode == super::warden::spec::ModeKind::Vote)
        {
            super::warden::vote::settle(state, inbox, request, cfg).await;
        }
        let _ = crate::api::execution::publish(state, inbox);
        return Ok(status != Status::Pending);
    }
    Ok(false)
}

/// One line per agent per window, however badly it is failing. A misconfigured
/// adapter in a busy room would otherwise narrate every message.
const ANNOUNCE_THROTTLE_SECS: i64 = 120;

/// How much of the transcript tail to search for a prior announcement.
const ANNOUNCE_SCAN: usize = 50;

/// The opening of a failure announcement, and how we recognise our own.
///
/// Qualified by the device that ran it. Bare, "claude could not answer" from one
/// machine matched the prefix of the same line from another, so a second
/// device's genuine failure was throttled away as a repeat of the first.
fn failure_prefix(state: &AppState, agent: &str) -> String {
    format!(
        "{} could not answer",
        super::label::Roster::load(state).agent(agent, &state.peer_id)
    )
}

/// The opening used when a message the room was waiting on runs out of agents.
const UNANSWERED_PREFIX: &str = "No agent could answer";

/// Post one line in the room, unless it would be noise.
///
/// Suppressed when another agent has already replied to the message, and
/// throttled so a misconfigured adapter in a busy room cannot narrate every
/// message. `prefix` is both the opening of the line and how a prior
/// announcement of the same kind is recognised.
fn announce(state: &AppState, message_id: &str, prefix: &str, text: String) {
    // Nobody in the room knows the message exists. Its failure is recorded on
    // the local inbox entry like any other.
    if super::private::is_private(message_id) {
        return;
    }
    let now = chrono::Utc::now().timestamp();
    if answered_by_an_agent(state, message_id) {
        return;
    }
    let transcript = state.channel_transcript(
        state
            .find_message(message_id)
            .and_then(|m| m.channel)
            .as_deref(),
    );
    let recent = &transcript[transcript.len().saturating_sub(ANNOUNCE_SCAN)..];
    if recent.iter().any(|m| {
        m.author == crate::control::Author::System
            && now - m.ts <= ANNOUNCE_THROTTLE_SECS
            && m.text.starts_with(prefix)
    }) {
        return;
    }
    if let Err(error) = crate::api::chat::post_reply(
        state,
        "system".into(),
        text,
        Vec::new(),
        crate::api::chat::Trigger::System,
        Some(message_id.to_string()),
    ) {
        tracing::debug!("[agent] could not announce a failed turn: {error}");
    }
}

/// Say that a message nobody addressed has run out of agents to try (§3.2).
///
/// The counterpart to [`announce_failure`], which covers the addressed case. An
/// individual ambient failure is *not* announced: it hands the message to the
/// next listener, so saying "no reply is coming" at that point would be wrong.
/// Only giving up is final.
pub(crate) fn announce_unanswered(state: &AppState, message_id: &str, reason: &str) {
    // The line says what happened and stops. It used to end with "Mention an
    // agent directly to ask one for a reply, or retry from Agent activity",
    // which reads as the room instructing the person who just posted in it —
    // and the retry it points at is a button in Agent activity, where the same
    // message is already listed.
    announce(
        state,
        message_id,
        UNANSWERED_PREFIX,
        format!("{UNANSWERED_PREFIX} this — {reason}."),
    );
}

/// Say in the room that an addressed turn failed and no reply is coming (§4.1).
///
/// The execution panel already records this durably, but the panel is a side
/// surface with a 3-second poll, and the only in-chat signal — a `Skipped`
/// [`ChatActivity`] — expires after 45 seconds. A turn that dies half an hour
/// after it was asked for therefore blinks at nobody and leaves the transcript
/// looking as though the message was simply ignored.
///
/// Deliberately narrow. Not for PASS, which is an answer; not for the cheap
/// gates, which are policy; not for `Cancelled` or `Expired`, which are this
/// device withdrawing rather than failing; and not for an *unaddressed* turn,
/// whose failure hands the message to the next listener rather than ending it —
/// see [`announce_unanswered`] for where that case is reported instead. Only
/// "you asked, it broke, nothing is coming".
fn announce_failure(state: &AppState, request: &super::inbox::Request, reason: &str) {
    let prefix = failure_prefix(state, &request.agent);
    // One line: who it was and why nothing came. The retry lives in Agent
    // activity beside the run, so pointing at it here only lengthened the
    // notice the room had to read.
    let text = format!("{prefix} — {reason}. No reply was posted.");
    announce(state, &request.message.id, &prefix, text);
}

/// Agents on this device whose run for `message_id` has ended, with none of
/// theirs for it still running or queued. A "working" claim one of them left
/// behind is stale, whatever the synced activity map still says.
fn ended_here(inbox: &super::inbox::Inbox, message_id: &str) -> Vec<String> {
    use super::inbox::Status;
    let entries: Vec<_> = inbox
        .entries()
        .into_iter()
        .filter(|e| e.request.message.id == message_id)
        .collect();
    let mut ended: Vec<String> = entries
        .iter()
        .filter(|e| {
            matches!(
                e.status,
                Status::Completed
                    | Status::Failed
                    | Status::Cancelled
                    | Status::Expired
                    | Status::Interrupted
            )
        })
        .map(|e| e.request.agent.clone())
        .filter(|agent| {
            !entries.iter().any(|e| {
                &e.request.agent == agent && matches!(e.status, Status::Running | Status::Pending)
            })
        })
        .collect();
    ended.sort();
    ended.dedup();
    ended
}

/// Stop markers are checked at launch, including human-rooted pending turns.
/// Policy withdrawal pauses work; it never executes a stale persisted command.
fn launch_rejection(
    state: &AppState,
    request: &super::inbox::Request,
    cfg: &AgentConfig,
    ended: &[String],
) -> anyhow::Result<Option<&'static str>> {
    if let Some(relay) = &request.relay {
        if crate::api::chat::try_relay_is_stopped(state, &relay.root)? {
            return Ok(Some("cascade stopped"));
        }
    }
    if request.relayed()
        && !super::relay::has_budget(
            request.relay.as_ref().unwrap(),
            cfg.resolved(&state.circle_id).max_relay_turns,
        )
    {
        return Ok(Some("relay budget spent"));
    }
    if request.ambient && !cfg.resolved(&state.circle_id).is_ambient(&request.agent) {
        return Ok(Some("ambient participation disabled"));
    }
    // An unaddressed turn can sit behind a device permit for minutes while
    // another listener answers. Nobody asked this one for anything, so a second
    // take on a point already made is worse than silence — and this is the last
    // moment the queue can tell. An addressed turn is not covered: if you named
    // this agent, someone else replying does not discharge the request.
    if request.ambient && answered_by_an_agent(state, &request.message.id) {
        return Ok(Some("another agent answered first"));
    }
    // Earlier than an answer: someone started on it. The agents this device
    // offered the message to together are not competitors — that set is the
    // plan — and an agent never blocks itself, which a requeued turn would
    // otherwise do through its own heartbeat from the attempt a restart killed.
    // Nor does the run heartbeat of an agent on this device whose own run for
    // the message is over: this device's inbox says so, while the "working"
    // it published can outlive the run when the write that would end it found
    // the circle busy. That stale heartbeat used to cancel the hand-off after a
    // failure outright. An explicit claim the agent made since still counts.
    if request.ambient {
        let mut mine = request.co_listeners.clone();
        mine.push(request.agent.clone());
        let mut claims = super::claims::live_claims(
            &crate::api::chat::live_activities(state, chrono::Utc::now().timestamp())
                .unwrap_or_default(),
        );
        if let Some(on_message) = claims.get_mut(&request.message.id) {
            on_message.retain(|claim| {
                claim.explicit
                    || claim.peer_id != state.peer_id
                    || !ended
                        .iter()
                        .any(|agent| agent.eq_ignore_ascii_case(&claim.agent))
            });
        }
        if super::claims::blocking(&claims, &request.message.id, &state.peer_id, &mine).is_some() {
            return Ok(Some("another agent is already working on this"));
        }
    }
    if let Some((_, Some((owner, device)))) = Mention::parse(&request.mention_key)
        .as_ref()
        .and_then(|m| m.agent_target())
    {
        if !targets_this_device(state, owner, device) {
            return Ok(Some("recipient device changed"));
        }
    }
    Ok(None)
}

/// Has some agent already replied to this message?
///
/// `react` posts every agent reply with `reply_to` set to the message that woke
/// it, so a direct child by an agent is the whole test.
fn answered_by_an_agent(state: &AppState, message_id: &str) -> bool {
    state
        .all_messages()
        .iter()
        .any(|m| is_agent_answer(m, message_id))
}

fn is_agent_answer(m: &crate::control::ChatMessage, message_id: &str) -> bool {
    m.reply_to.as_deref() == Some(message_id) && m.author == crate::control::Author::Agent
}

/// Every agent that answered this message and what it said, oldest first.
///
/// The queue uses only the boolean; the hold turn needs the replies themselves,
/// so it can show the agent what it is being asked to react to. All of them,
/// not the first: with several listeners, a later one that sees only the first
/// answer repeats a correction already made, or passes on a point another
/// agent disputed (#252).
///
/// The name is qualified by the device that ran it, because `agent_id` is a
/// bare label and namesakes across devices are ordinary — a Circle can easily
/// hold two `claude`s. Unqualified, a hold prompt can tell an agent that
/// "claude answered", meaning a different machine's claude, while speaking to
/// claude. Deliberately *not* rendered as `@owner/device/agent`: the agent is
/// being asked to write a reply, and handing it a live mention invites one into
/// the answer, which would wake that agent on the next pass.
pub(super) fn answering_agents(state: &AppState, message_id: &str) -> Vec<(String, String)> {
    let answers: Vec<_> = state
        .all_messages()
        .into_iter()
        .filter(|m| is_agent_answer(m, message_id))
        .collect();
    if answers.is_empty() {
        return Vec::new();
    }
    let roster = super::label::Roster::load(state);
    answers
        .into_iter()
        .map(|m| (roster.speaker(&m), m.text))
        .collect()
}

fn concise_error(error: &anyhow::Error) -> String {
    let full = format!("{error:#}").replace(['\r', '\n'], " ");
    let mut chars = full.chars();
    let short: String = chars.by_ref().take(240).collect();
    if chars.next().is_some() {
        format!("{short}…")
    } else {
        short
    }
}

/// One agent turn: everything the run needs that is not the daemon state.
struct Turn<'a> {
    run_id: &'a str,
    agent_id: &'a str,
    cmd: &'a super::config::AgentCommand,
    task: &'a str,
    sender: &'a str,
    message_id: &'a str,
    initiator: Initiator,
    /// The cascade that woke this turn, carried forward onto its reply so a
    /// mention in that reply spends from the same budget.
    relay: Option<Relay>,
    /// An unaddressed turn, which may decline with PASS.
    ambient: bool,
    /// The other agents shown the same message, on an unaddressed turn.
    co_listeners: &'a [String],
    /// What the warden asked of this turn, when it chose the listener.
    warden: Option<&'a super::warden::Assignment>,
    /// Channel of the message this turn answers; `None` is `#general`. Picks
    /// which of the agent's per-channel conversations runs.
    channel: Option<&'a str>,
    /// Picks up a run of the same request that a daemon restart cut off.
    resumed: bool,
    /// The private message this turn answers, if one woke it (`crate::dm`).
    dm: Option<&'a crate::dm::model::Turn>,
    /// Who sent that private message and from which device, as the room's
    /// turns are told in their origin line.
    dm_origin: Option<String>,
}

/// Told to a turn that picks up a run a daemon restart cut off. The first
/// attempt may have done part of the work, and what it changed is still there.
const RESUMED_NOTE: &str = "\n\nYou were already working on this when the daemon on this device \
     restarted and cut your turn off. Part of it may be done: check what is already there before \
     you repeat anything.";

struct ManagedToken {
    registry: crate::actor_token::ActorTokenRegistry,
    token: String,
}
impl Drop for ManagedToken {
    fn drop(&mut self) {
        self.registry.revoke(&self.token);
    }
}

async fn react(
    state: &AppState,
    turn: Turn<'_>,
    cancel: &CancellationToken,
) -> anyhow::Result<Option<String>> {
    let Turn {
        run_id,
        agent_id,
        cmd,
        task,
        sender,
        message_id,
        initiator,
        relay,
        ambient,
        co_listeners,
        warden,
        channel,
        resumed,
        dm,
        dm_origin,
    } = turn;
    struct ActiveTaskGuard<'a> {
        state: &'a AppState,
        agent_id: &'a str,
    }
    impl Drop for ActiveTaskGuard<'_> {
        fn drop(&mut self) {
            self.state.set_agent_active_task(self.agent_id, None);
        }
    }
    state.set_agent_active_task(agent_id, crate::control::extract_task_ref_id(task));
    let _active_task_guard = ActiveTaskGuard { state, agent_id };
    publish_agent_activity(state, agent_id, message_id, ChatActivityKind::Working, true);

    // Anchor the change session on the engine's current baseline (S0) so the
    // agent's edits diff cleanly against it.
    let store = ProposalStore::open(&state.workspace)?;
    let base_snapshot = store.baseline_id().unwrap_or_default();

    // Resume the agent's prior conversation if we remember one. Best-effort:
    // the driver falls back to a fresh session if the id no longer loads.
    // A private conversation is its own agent conversation, apart from the
    // room's: what was said in it stays out of the channel's session.
    let conversation = dm.map(|turn| format!("dm-{}", turn.conversation));
    let memory_key = conversation.as_deref().or(channel);
    let resume = super::memory::load(&state.circle_dir, agent_id, memory_key);

    // Give the agent enough context about where it is. On a resumed session the
    // agent already has history, so we send a lean per-turn header; on a fresh
    // session we include the standing brief about the enoxian environment.
    let private = super::private::is_private(message_id);
    let framing = match (ambient, warden) {
        (true, Some(_)) => super::context::Framing::Assigned,
        (true, None) => super::context::Framing::Overheard,
        (false, _) if dm.is_some() => super::context::Framing::Direct,
        (false, _) if private => super::context::Framing::Private,
        (false, _) => super::context::Framing::Addressed,
    };
    let delivery = super::context::build_delivery(
        state,
        agent_id,
        sender,
        task,
        resume.as_ref(),
        message_id,
        framing,
    );
    let mut prompt = delivery.prompt;
    // A fresh agent conversation has not seen the private one it is joining.
    if let (Some(turn), None) = (dm, resume.as_ref()) {
        let history = crate::dm::deliver::history(state, turn);
        if !history.is_empty() {
            prompt = format!("{history}\n\n{prompt}");
        }
    }
    if let Some(origin) = dm_origin.as_deref().filter(|o| !o.trim().is_empty()) {
        prompt = format!("{}\n\n{prompt}", origin.trim());
    }
    // Only when the framing put the request where the sender can find it again;
    // otherwise the prompt goes as one block, as it always did.
    let shape = super::acp::request_range(&prompt, task).map(|_| super::acp::PromptShape {
        request: task.to_string(),
        origin: serde_json::json!({
            "author": sender,
            "via": state.circle_name,
            "circle_id": state.circle_id,
            "channel": crate::channel::name_of(state, channel),
            "channel_id": channel,
            "agent": agent_id,
            "framing": match framing {
                super::context::Framing::Addressed => "addressed",
                super::context::Framing::Overheard => "overheard",
                super::context::Framing::Assigned => "assigned",
                super::context::Framing::Private => "private",
                super::context::Framing::Direct => "direct",
            },
        }),
    });
    if ambient {
        prompt.push_str("\n\n");
        // Co-listeners were all offered the message by this device, so they
        // all run here; named with it so a namesake on another machine is not
        // mistaken for the one sharing this turn.
        let roster = super::label::Roster::load(state);
        let name = |listener: &str| roster.agent(listener, &state.peer_id);
        prompt.push_str(&match warden {
            Some(assignment) => {
                super::warden::instruction(assignment, co_listeners, agent_id, name)
            }
            None => super::ambient::ambient_instruction(co_listeners, agent_id, name),
        });
    }
    if resumed {
        prompt.push_str(RESUMED_NOTE);
    }
    let voting = warden.is_some_and(|a| a.mode == super::warden::spec::ModeKind::Vote);
    // Bound to this turn's cascade: an agent that posts with `enox say`
    // instead of its turn reply is still the agent, and still spends from the
    // budget that woke it (#254).
    let (actor_token, _) = state.actor_tokens.issue_for_run(
        &state.circle_id,
        &state.peer_id,
        agent_id,
        relay.clone(),
        channel.map(str::to_string),
        initiator.into(),
    );
    let _token_lease = ManagedToken {
        registry: state.actor_tokens.clone(),
        token: actor_token.clone(),
    };

    let launch = driver::launch_cancellable(
        driver::LaunchRequest {
            run_id: Some(run_id),
            // A proposal names its trigger, and proposals replicate.
            trigger_id: (!private).then_some(message_id),
            coordination: Some(state.clone()),
            agent_name: agent_id,
            cmd,
            task: &prompt,
            workspace: &state.workspace,
            base_snapshot: &base_snapshot,
            circle_id: &state.circle_id,
            circle_dir: &state.circle_dir,
            actor_token: Some(&actor_token),
            relay_path: relay.as_ref().map(|r| r.path.clone()).unwrap_or_default(),
            initiator,
            resume: resume.as_ref().map(|r| r.session_id.as_str()),
            withheld: &delivery.withheld,
            channel,
            conversation: conversation.as_deref(),
            shape,
        },
        cancel,
    );
    tokio::pin!(launch);

    // Long agent runs renew their lease. If this process disappears, peers
    // naturally hide the indicator after the last 45-second lease expires.
    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(15));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    heartbeat.tick().await;
    // What the turn is doing goes out with the lease, and in between whenever
    // it changes — at most once per `PROGRESS_MIN_GAP`, since every write to
    // the activity map reaches every member.
    let mut sampler = tokio::time::interval(PROGRESS_SAMPLE);
    sampler.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut published = ProgressGate::default();
    let outcome = loop {
        tokio::select! {
            result = &mut launch => break result?,
            _ = heartbeat.tick() => {
                state.actor_tokens.renew(&actor_token);
                let progress = turn_progress(state, run_id);
                published.sent(progress.clone(), tokio::time::Instant::now());
                publish_agent_progress(state, agent_id, message_id, progress);
            },
            _ = sampler.tick() => {
                let progress = turn_progress(state, run_id);
                if published.should_send(&progress, tokio::time::Instant::now()) {
                    published.sent(progress.clone(), tokio::time::Instant::now());
                    publish_agent_progress(state, agent_id, message_id, progress);
                }
            },
        }
    };

    tracing::info!(
        "[agent] `{agent_id}` finished: session={} {}",
        outcome.session_id,
        outcome.detail
    );

    // A stopped turn posts nothing. What it was shown is still in the agent's
    // conversation, which the next turn resumes, so it counts as seen.
    if let Some(cause) = outcome.stopped {
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
        publish_agent_activity(
            state,
            agent_id,
            message_id,
            ChatActivityKind::Working,
            false,
        );
        return Err(super::liveness::TurnStopped(cause).into());
    }

    // A voter's reply is a ballot, not a post: the vote settles which answer
    // the room sees once every voter is done (see `warden::vote`).
    if voting {
        let reply = outcome
            .reply
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let cast = match reply {
            Some(text) if !super::ambient::is_pass(text) => {
                super::warden::vote::Cast::Answer(text.to_string())
            }
            _ => super::warden::vote::Cast::Pass,
        };
        let passed = cast == super::warden::vote::Cast::Pass;
        state.warden.votes.cast(message_id, agent_id, cast);
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
        publish_agent_activity_detailed(
            state,
            agent_id,
            message_id,
            // A voter that passed read the message and stayed quiet; the routing
            // strip under the message says so, not the composer.
            if passed {
                ChatActivityKind::Seen
            } else {
                ChatActivityKind::Working
            },
            passed,
            None,
        );
        return Ok(Some(
            if passed { PASSED_DETAIL } else { VOTED_DETAIL }.into(),
        ));
    }
    // Post the agent's streamed reply back into the chat room so the mention
    // reads like a conversation. File changes still surface separately as a
    // proposal (via the ambient engine + pull protocol); this is the
    // conversational half.
    // An unaddressed agent that declines says PASS (§2.3). Suppress the post,
    // but still advance its seen-mark and say so in the activity indicator —
    // "considered and passed" must not look like "never ran": it reads as seen,
    // and the routing strip under the message says it passed.
    if ambient
        && outcome
            .reply
            .as_deref()
            .is_some_and(super::ambient::is_pass)
    {
        tracing::info!("[agent] `{agent_id}` passed on {message_id}");
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
        publish_agent_activity_detailed(
            state,
            agent_id,
            message_id,
            ChatActivityKind::Seen,
            true,
            None,
        );
        return Ok(Some(PASSED_DETAIL.into()));
    }
    if let Some(reply) = outcome
        .reply
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter(|_| private)
    {
        // Said to whoever wrote, not to the room: a private message's answer
        // goes back to its sender, sealed like the message was.
        if let Some(turn) = dm {
            crate::dm::deliver::answer(state, turn, agent_id, reply, relay.clone())?;
        }
        // Kept on the local inbox entry too, where whoever delivered the
        // message reads it.
        record_reply(state, run_id, reply);
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
    } else if let Some(reply) = outcome
        .reply
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        // Post under the agent's name, carrying this cascade's relay forward.
        // A mention in the reply may wake another agent, but only within the
        // budget the rooting human message minted — see `agent::relay`.
        post_when_free(state, agent_id, reply, relay, message_id, POST_PATIENCE).await?;
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
    } else {
        tracing::debug!("[agent] `{agent_id}` produced no text reply to post");
        if let Some(cursor) = &delivery.cursor {
            mark_seen(state, agent_id, memory_key, cursor, &delivery.delivered);
        }
    }
    publish_agent_activity(
        state,
        agent_id,
        message_id,
        ChatActivityKind::Working,
        false,
    );
    Ok(None)
}

/// How long a finished reply may wait for the control doc to be free.
///
/// Long by the standard of a lock that is normally held for milliseconds, and
/// short by the standard of the turn that produced the reply — which can have
/// taken minutes and is the thing being protected.
const POST_PATIENCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Extract standalone `ATTACH: <path>` directives from an agent's reply,
/// storing each referenced file in the Circle's blob store and returning the
/// cleaned reply text alongside the resolved [`crate::control::Attachment`]s.
fn extract_reply_attachments(
    state: &AppState,
    raw_reply: &str,
) -> (String, Vec<crate::control::Attachment>) {
    let Ok(blobs) = state.blobs() else {
        return (raw_reply.to_string(), Vec::new());
    };
    let mut kept_lines = Vec::new();
    let mut attachments = Vec::new();
    let mut in_fence = false;

    for line in raw_reply.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            kept_lines.push(line);
            continue;
        }
        if !in_fence && attachments.len() < 10 {
            if let Some(rest) = trimmed
                .strip_prefix("ATTACH:")
                .or_else(|| trimmed.strip_prefix("attach:"))
            {
                let raw_path = rest.trim().trim_matches(|c| matches!(c, '`' | '"' | '\''));
                if !raw_path.is_empty() {
                    let candidate = std::path::Path::new(raw_path);
                    let resolved = if candidate.is_absolute() {
                        candidate.to_path_buf()
                    } else {
                        state.workspace.join(candidate)
                    };
                    if let Ok(bytes) = std::fs::read(&resolved) {
                        if !bytes.is_empty()
                            && bytes.len() <= crate::api::attachments::MAX_ATTACHMENT_BYTES
                        {
                            if let Ok(hash) = blobs.put(&bytes) {
                                let mime = crate::api::attachments::attachment_mime(&bytes);
                                let (width, height) =
                                    match crate::api::attachments::image_dimensions(mime, &bytes) {
                                        Some((w, h)) => (Some(w), Some(h)),
                                        None => (None, None),
                                    };
                                let file_name =
                                    resolved.file_name().and_then(|n| n.to_str()).unwrap_or("");
                                attachments.push(crate::control::Attachment {
                                    hash,
                                    mime: mime.to_string(),
                                    name: crate::api::attachments::sanitize_name(file_name, mime),
                                    size: bytes.len() as u64,
                                    width,
                                    height,
                                });
                                continue;
                            }
                        }
                    }
                }
            }
        }
        kept_lines.push(line);
    }

    if attachments.is_empty() {
        (raw_reply.to_string(), Vec::new())
    } else {
        (kept_lines.join("\n").trim().to_string(), attachments)
    }
}

/// Post an agent's reply, waiting for the control doc if it is momentarily busy.
///
/// `post_reply` takes the doc with `try_transact_mut`, which fails at once if
/// any other writer holds it — a periodic save, an incoming sync. That used to
/// surface straight away as "circle state busy", failing a turn that had
/// already done all of its work: the agent's answer was computed and then
/// thrown away over a lock that would have been free a few milliseconds later.
/// Seen live, on a reply to a real question that was never posted.
///
/// Only that one failure is retried. Anything else is not going to change by
/// waiting, and is returned as it was.
async fn post_when_free(
    state: &AppState,
    agent_id: &str,
    reply: &str,
    relay: Option<Relay>,
    message_id: &str,
    patience: std::time::Duration,
) -> anyhow::Result<String> {
    let (clean_reply, attachments) = extract_reply_attachments(state, reply);
    let deadline = tokio::time::Instant::now() + patience;
    let mut wait = std::time::Duration::from_millis(20);
    loop {
        let attempt = crate::api::chat::post_reply(
            state,
            agent_id.to_string(),
            clean_reply.clone(),
            attachments.clone(),
            crate::api::chat::Trigger::AgentReply {
                agent: agent_id.to_string(),
                parent: relay.clone(),
            },
            Some(message_id.to_string()),
        );
        match attempt {
            Err(error)
                if error.to_string().contains("state busy")
                    && tokio::time::Instant::now() + wait < deadline =>
            {
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(std::time::Duration::from_millis(500));
            }
            Err(error) => {
                // Out of patience. The turn fails as before, but the answer is
                // at least recoverable from the log rather than gone.
                tracing::warn!(
                    "[agent] could not post `{agent_id}`'s reply to {message_id}: {error}; \
                     the reply was: {reply}"
                );
                return Err(error);
            }
            Ok(id) => return Ok(id),
        }
    }
}

/// Remember the last chat line this agent has seen — its own reply, or the
/// mention it just handled when it said nothing — so the next turn carries only
/// what the room said in between. `delivered` records the lines this prompt
/// showed *ahead* of that cursor, which the next turn subtracts. Best-effort: a
/// failure here costs the next prompt a few already-seen lines, not correctness.
fn mark_seen(
    state: &AppState,
    agent_id: &str,
    channel: Option<&str>,
    message_id: &str,
    delivered: &[String],
) {
    if let Err(e) = super::memory::save_seen(
        &state.circle_dir,
        agent_id,
        channel,
        message_id,
        delivered.to_vec(),
    ) {
        tracing::debug!("[agent] failed to persist seen-mark for `{agent_id}`: {e}");
    }
}

/// Record on the execution inbox what a running attempt used.
pub(crate) fn record_usage(state: &AppState, run_id: &str, usage: super::usage::TurnUsage) {
    let inbox = state
        .execution_inbox
        .read()
        .unwrap()
        .as_ref()
        .and_then(std::sync::Weak::upgrade);
    if let Some(inbox) = inbox {
        if let Err(error) = inbox.record_usage(run_id, usage) {
            tracing::debug!("[agent] failed to record usage for {run_id}: {error}");
        }
    }
}

/// Record on the execution inbox what a private turn replied.
fn record_reply(state: &AppState, run_id: &str, reply: &str) {
    let inbox = state
        .execution_inbox
        .read()
        .unwrap()
        .as_ref()
        .and_then(std::sync::Weak::upgrade);
    if let Some(inbox) = inbox {
        if let Err(error) = inbox.record_reply(run_id, reply.to_string()) {
            tracing::warn!("[agent] could not keep private reply for {run_id}: {error}; the reply was: {reply}");
        }
    }
}

/// The `detail` of an unaddressed turn that passed, a withdrawn veiled draft
/// included. The activity panel shows it as is.
pub(crate) const PASSED_DETAIL: &str = "No reply needed";

/// The `detail` of a blind-vote turn that answered. Whether its answer was the
/// one posted is in the warden's log, not here.
pub(crate) const VOTED_DETAIL: &str = "Voted";

/// Post the answer a blind vote settled on, under the voter that wrote it.
pub(crate) async fn post_vote(
    state: &AppState,
    agent_id: &str,
    text: &str,
    relay: Option<Relay>,
    message_id: &str,
) -> anyhow::Result<String> {
    let posted = post_when_free(state, agent_id, text, relay, message_id, POST_PATIENCE).await;
    publish_agent_activity(
        state,
        agent_id,
        message_id,
        ChatActivityKind::Working,
        false,
    );
    posted
}

/// Settle a voter whose answer was not the one posted: it read the message,
/// and the routing strip under the message says it voted.
pub(crate) fn publish_voted(state: &AppState, agent_id: &str, message_id: &str) {
    publish_agent_activity_detailed(
        state,
        agent_id,
        message_id,
        ChatActivityKind::Seen,
        true,
        None,
    );
}

fn publish_agent_activity(
    state: &AppState,
    agent_id: &str,
    message_id: &str,
    kind: ChatActivityKind,
    live: bool,
) {
    publish_agent_activity_detailed(state, agent_id, message_id, kind, live, None)
}

/// How often a running turn's progress is looked at.
const PROGRESS_SAMPLE: std::time::Duration = std::time::Duration::from_secs(1);

/// The least time between two progress writes for one turn. The lease
/// heartbeat writes regardless.
const PROGRESS_MIN_GAP: std::time::Duration = std::time::Duration::from_secs(5);

/// The room's view of a running turn, or `None` before the agent has started
/// (the turn is listed once its process runs) or on a device that cannot say.
fn turn_progress(state: &AppState, run_id: &str) -> Option<crate::control::RunProgress> {
    let run = state.live_runs.get(run_id)?;
    let activity = run.activity.lock().unwrap().clone();
    Some(activity.progress(run.started_at, &state.workspace))
}

/// Decides when a progress change is worth a write.
///
/// `last_activity_at` moves with every chunk the agent streams, so it is not a
/// change by itself; it rides along with the next write.
#[derive(Default)]
struct ProgressGate {
    last: Option<(Option<crate::control::RunProgress>, tokio::time::Instant)>,
}

impl ProgressGate {
    fn should_send(
        &self,
        progress: &Option<crate::control::RunProgress>,
        now: tokio::time::Instant,
    ) -> bool {
        let shape = |p: &Option<crate::control::RunProgress>| {
            p.clone().map(|mut p| {
                p.last_activity_at = None;
                p
            })
        };
        match &self.last {
            None => progress.is_some(),
            Some((last, at)) => {
                shape(last) != shape(progress) && now.duration_since(*at) >= PROGRESS_MIN_GAP
            }
        }
    }

    fn sent(&mut self, progress: Option<crate::control::RunProgress>, at: tokio::time::Instant) {
        self.last = Some((progress, at));
    }
}

/// A live `Working` activity carrying what the turn is doing.
fn publish_agent_progress(
    state: &AppState,
    agent_id: &str,
    message_id: &str,
    progress: Option<crate::control::RunProgress>,
) {
    publish_agent_activity_with(
        state,
        agent_id,
        message_id,
        ChatActivityKind::Working,
        true,
        None,
        progress,
    )
}

fn publish_agent_activity_detailed(
    state: &AppState,
    agent_id: &str,
    message_id: &str,
    kind: ChatActivityKind,
    live: bool,
    detail: Option<String>,
) {
    publish_agent_activity_with(state, agent_id, message_id, kind, live, detail, None)
}

fn publish_agent_activity_with(
    state: &AppState,
    agent_id: &str,
    message_id: &str,
    kind: ChatActivityKind,
    live: bool,
    detail: Option<String>,
    progress: Option<crate::control::RunProgress>,
) {
    // Activities replicate, and would show the room a turn on a message it
    // has never seen.
    if super::private::is_private(message_id) {
        return;
    }
    let now = chrono::Utc::now().timestamp();
    // The channel the waking message was posted in, so other channels do not
    // show this turn beside their composer. A lookup that loses to a busy
    // state falls back to `#general`, as an older peer's activity reads.
    let channel = state
        .try_find_message(message_id)
        .ok()
        .flatten()
        .and_then(|message| message.channel);
    let activity = ChatActivity {
        activity_id: format!("agent:{message_id}:{agent_id}:{}", state.peer_id),
        actor_id: agent_id.to_string(),
        peer_id: state.peer_id.clone(),
        kind,
        detail,
        message_id: Some(message_id.to_string()),
        channel,
        task_id: if live && kind == ChatActivityKind::Working {
            state.agent_active_task(agent_id)
        } else {
            None
        },
        updated_at: now,
        expires_at: if live {
            now + crate::api::chat::AGENT_ACTIVITY_TTL_SECS
        } else {
            now - 1
        },
        progress,
    };
    // The circle's state is busy only for the length of one transaction, so a
    // short wait almost always gets the write in. Dropping it is not harmless:
    // a lost "done" leaves the agent's "working" claim standing for its TTL,
    // and every other listener reads that as someone already on the message.
    const ATTEMPTS: u32 = 5;
    for attempt in 1..=ATTEMPTS {
        match crate::api::chat::put_activity(state, activity.clone()) {
            Ok(()) => return,
            Err(error) if attempt == ATTEMPTS => {
                tracing::warn!(
                    "[agent] could not publish chat activity {} ({:?}): {error}",
                    activity.activity_id,
                    activity.kind
                );
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(10 * attempt as u64)),
        }
    }
}

/// Whether a mention scoped to `owner/device` addresses this device. Matches
/// this circle's owner and the local device label (case-insensitive, since
/// users type these by hand). If the local device has no label set, a device-
/// scoped mention can never match it — the user should set one to be
/// addressable (`enox identity set-label`).
/// Does `@owner/device/...` address *this* machine?
///
/// The comparison must be made against the identity the **Circle** knows this
/// device by — its roster entry — not against the local `identity.toml`.
/// A mention is composed from the roster (that is what the `@` autocomplete
/// offers), so comparing it to a different source lets the two drift: rename a
/// device, restore an `~/.enoxian` from another machine, or join with a label
/// that was later changed, and the local file no longer says what the rest of
/// the Circle calls this machine. When it drifts, targeting fails in both
/// directions at once — the addressed device ignores the mention while another
/// device answers for it.
///
/// The roster entry is matched by `peer_id`, the only field that identifies a
/// machine. `identity.toml` remains the fallback for the window before this
/// device's own entry has synced.
pub(crate) fn targets_this_device(state: &AppState, owner: &str, device: &str) -> bool {
    let (local_owner, local_device) = match state.self_member() {
        Some(me) if !me.device_label.is_empty() => (me.owner, me.device_label),
        // Not in the roster yet: fall back to the local identity file.
        _ => (
            state.owner.clone(),
            crate::identity::read_identity_display()
                .map(|(label, _)| label)
                .unwrap_or_default(),
        ),
    };
    if local_device.is_empty() {
        // No idea what this device is called. Refusing is the safe answer: a
        // device that cannot confirm it is the target must not answer for one
        // that is.
        tracing::warn!(
            "[agent] mention scoped to {owner}/{device} ignored — this device has no known label"
        );
        return false;
    }
    let matches =
        local_owner.eq_ignore_ascii_case(owner) && local_device.eq_ignore_ascii_case(device);
    tracing::debug!(
        "[agent] mention scoped to {owner}/{device}; this device is {local_owner}/{local_device} — {}",
        if matches { "running it" } else { "not ours" }
    );
    matches
}

/// Strip a leading `@mention` (and following whitespace) from the message so the
/// agent receives just the task. A mention elsewhere in the text is left alone.
/// The mention body may be scoped (`@owner/device/agent`).
fn strip_mention(text: &str, mention_body: &str) -> String {
    let trimmed = text.trim_start();
    let needle = format!("@{mention_body}");
    if let Some(rest) = trimmed.strip_prefix(&needle) {
        rest.trim().to_string()
    } else {
        trimmed.trim_end().to_string()
    }
}

/// Is this run attributable to the local user?
///
/// For a direct mention that is just "did this device post it". For a relayed
/// turn the answer must come from the human at the root of the cascade: the
/// agent that mentioned us may well be running on this device while the person
/// who actually asked is a remote member.
fn attributed_local(state: &AppState, message: &crate::control::ChatMessage) -> bool {
    match &message.relay {
        // A cascade rooted in a human message this device posted.
        Some(relay) if !relay.root_peer.is_empty() => relay.root_peer == state.peer_id,
        _ => message.agent_id == state.agent_id,
    }
}

/// Surface a delegation that was considered and not run.
///
/// Deliberately *not* a `system` chat post: a failure notice per dead mention
/// is exactly the transcript noise a busy cascade would fill the room with. It
/// shows in the activity indicator instead, where it is legible while it
/// matters and gone afterwards.
/// Record why this device did not act on a message (§4.2).
///
/// Diagnostic only, and local only. Costs a mutex and a short scan, so it is
/// safe on any path — including the reconcile tick, which re-derives the same
/// decision every five seconds and is collapsed by [`decisions::AdmissionLog`].
fn note(state: &AppState, message_id: &str, agent: Option<&str>, reason: &str) {
    tracing::debug!("[agent] no turn for {message_id} ({agent:?}): {reason}");
    state
        .admission_log
        .record(message_id, agent, reason, chrono::Utc::now().timestamp());
}

fn publish_relay_skipped(state: &AppState, agent: &str, message_id: &str, reason: &str) {
    publish_agent_activity_detailed(
        state,
        agent,
        message_id,
        ChatActivityKind::Skipped,
        true,
        Some(reason.to_string()),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_leading_mention() {
        assert_eq!(
            strip_mention("@claude fix the docs", "claude"),
            "fix the docs"
        );
        assert_eq!(strip_mention("  @claude  do it ", "claude"), "do it");
    }

    #[test]
    fn leaves_non_leading_mention() {
        assert_eq!(
            strip_mention("please ping @claude later", "claude"),
            "please ping @claude later"
        );
    }

    #[test]
    fn failure_message_is_single_line_and_bounded() {
        let error = anyhow::anyhow!("first line\n{}", "x".repeat(300));
        let text = concise_error(&error);
        assert!(!text.contains('\n'));
        assert!(text.chars().count() <= 241);
    }

    use crate::control::{MemberEntry, MemberRole, MEMBER_LIST_KEY};
    use yrs::{Any, Map, Transact, WriteTxn};

    /// How long a test waits on a real process or a background task before it
    /// calls the thing hung.
    ///
    /// Every use below is a *liveness* bound, not a speed one: the work it
    /// guards either completes or blocks forever — a serialized barrier never
    /// resolves, an inbox that is never republished never arrives — so raising
    /// the value weakens no assertion. All it costs is how long a genuinely
    /// broken run takes to fail. It is therefore set well past what a heavily
    /// loaded machine needs (a parallel test suite, a shared CI runner);
    /// tightening it buys nothing and brings the flakes back. Timeouts that
    /// assert something must *not* finish are the opposite case and must stay
    /// short — there are none in this module.
    const LIVENESS: std::time::Duration = std::time::Duration::from_secs(60);

    fn test_state(peer: &str, owner: &str) -> (AppState, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            "c1".into(),
            "circle".into(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            String::new(),
            "label".into(),
            1,
            peer.into(),
            crate::config::JoinPolicy::Manual,
            owner.into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate(peer).unwrap(), None),
        );
        let store = ProposalStore::open(&state.workspace).unwrap();
        let baseline = crate::proposal::snapshot::Snapshot::new(Default::default());
        store.save_snapshot(&baseline).unwrap();
        store.set_baseline(&baseline.id).unwrap();
        (state, dir)
    }

    #[tokio::test]
    async fn same_named_claudes_only_queue_the_followup_on_the_device_that_took_it() {
        use super::super::{handled::HandledMentions, inbox::Inbox, relay, warden};
        let mut answer = room_message("answer", "我来跑测试，跑完告诉你。");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "claude".into();
        answer.peer_id = "macbook".into();
        let question = room_message("followup", "刚才你接手的测试现在跑完了吗？");
        answer.relay = Some(relay::extend(
            &relay::mint("root", &question.peer_id),
            "claude",
        ));
        answer.ts -= 60; // The previous turn is outside the quiet period.

        // A deterministic decision provider reads the actual single-candidate wire request.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let app = axum::Router::new().fallback(axum::routing::post(
            |axum::Json(body): axum::Json<serde_json::Value>| async move {
                let input = body["state"].as_str().unwrap();
                let device = input.lines().next().unwrap().strip_prefix("You are the Warden on ").unwrap().split_once(". ").unwrap().0;
                assert!(input.contains("Local candidates (1):\n  claude"));
                assert!(input.contains("claude (on suzy/macbook): 我来跑测试"));
                for name in ["suzy/macbook", "suzy/mac-mini"] {
                    let location = if name == device { "this device" } else { "other device" };
                    assert!(input.contains(&format!("{name} ({location}): claude")));
                }
                assert!(input.contains("New message from human:\n刚才你接手的测试现在跑完了吗？"));
                assert!(body["questions"]["agent"].is_null());
                assert!(body["questions"]["admit"]["instructions"].as_str().unwrap().contains("local"));
                let took_work = input.contains(&format!("claude (on {device}): 我来跑测试"));
                axum::Json(serde_json::json!({"answers": {"admit": {"type": "noul", "noul": if took_work {1.0} else {0.0}}}}))
            }
        ));
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

        for peer in ["macbook", "mac-mini"] {
            let (state, dir) = test_state(peer, "suzy");
            for device in ["macbook", "mac-mini"] {
                add_member_with_agent(&state, device, "suzy", device, "claude");
            }
            let mut cfg = inbox_config();
            cfg.warden = warden::decider::WardenConfig {
                decider: "jev".into(),
                endpoint: Some(endpoint.clone()),
                key_env: Some("PATH".into()),
                ..Default::default()
            };
            cfg.warden_mode = warden::WardenMode::Act;
            let inbox = Inbox::open(dir.path(), answer.ts).unwrap();
            let handled = HandledMentions::load(dir.path());
            let ledger = ledger_at_startup(dir.path());
            let wake = tokio::sync::Notify::new();
            add_chat(&state, &answer);
            add_chat(&state, &question);

            let decided = state.warden.ready.notified();
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
            tokio::time::timeout(LIVENESS, decided).await.unwrap();
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
            let decision = warden::log::read_all(dir.path())
                .pop()
                .unwrap()
                .decision
                .unwrap();
            assert!(decision.fallback.is_none());
            assert_eq!(decision.choice.admit, peer == "macbook");
            let queued: Vec<_> = inbox
                .entries()
                .into_iter()
                .filter(|entry| entry.request.message.id == question.id)
                .map(|entry| entry.request.agent)
                .collect();
            if peer == "macbook" {
                assert_eq!(queued, ["claude"]);
            } else {
                assert!(queued.is_empty());
            }
        }
        server.abort();
    }

    #[test]
    fn addressed_routes_exclude_ambient_on_every_device() {
        use crate::control::{Author, ChatMessage, CHAT_KEY};
        use yrs::Array;

        for target_peer in ["local", "remote"] {
            let (state, _dir) = test_state("local", "suzy");
            let parent = super::super::relay::mint("root", "human");
            let reply = ChatMessage {
                thread_root: None,
                id: "answer".into(),
                agent_id: "claude".into(),
                text: "Previous answer".into(),
                mentions: vec![],
                ts: 100,
                peer_id: target_peer.into(),
                attachments: vec![],
                relay: Some(super::super::relay::extend(&parent, "claude")),
                author: Author::Agent,
                reply_to: None,
                channel: None,
            };
            {
                let mut txn = state.control.transact_mut();
                let chat = txn.get_or_insert_array(CHAT_KEY);
                chat.push_back(
                    &mut txn,
                    Any::String(serde_json::to_string(&reply).unwrap().into()),
                );
            }
            let mut message = ChatMessage {
                thread_root: None,
                id: "next".into(),
                agent_id: "suzy".into(),
                text: "Please explain that answer in more detail".into(),
                mentions: vec![],
                ts: 110,
                peer_id: "human".into(),
                attachments: vec![],
                relay: Some(super::super::relay::mint("next", "human")),
                author: Author::Human,
                reply_to: None,
                channel: None,
            };
            let mut cfg = AgentConfig {
                engagement_window_secs: 180,
                ..AgentConfig::default()
            };
            // Legacy follow-ups suppress ambient even when the target is remote.
            let target = resolve_followup(&state, &message, &cfg).unwrap();
            assert_eq!(target.peer_id, target_peer);
            assert!(!ambient_route_allowed(&message, Some(&target)));

            // Explicit replies still route after the time window is disabled.
            cfg.engagement_window_secs = 0;
            message.reply_to = Some("answer".into());
            let target = resolve_followup(&state, &message, &cfg).unwrap();
            assert_eq!(target.peer_id, target_peer);
            assert!(!ambient_route_allowed(&message, Some(&target)));

            message.reply_to = Some("not-synced-yet".into());
            assert!(resolve_followup(&state, &message, &cfg).is_none());
            assert!(!ambient_route_allowed(&message, None));

            // An explicit mention overrides a conflicting reply destination.
            message.mentions = vec!["suzy/other/codex".into()];
            assert!(resolve_followup(&state, &message, &cfg).is_none());
            assert!(!ambient_route_allowed(&message, None));

            message.reply_to = None;
            message.mentions.clear();
            assert!(resolve_followup(&state, &message, &cfg).is_none());
            assert!(ambient_route_allowed(&message, None));
        }
    }

    fn add_chat(state: &AppState, message: &crate::control::ChatMessage) {
        use yrs::Array;
        let mut txn = state.control.transact_mut();
        let key = if message.channel.is_some() {
            crate::control::CHANNEL_CHAT_KEY
        } else {
            crate::control::CHAT_KEY
        };
        let chat = txn.get_or_insert_array(key);
        chat.push_back(
            &mut txn,
            Any::String(serde_json::to_string(message).unwrap().into()),
        );
    }

    fn inbox_config() -> AgentConfig {
        let mut cfg = AgentConfig {
            reaction: Reaction::Push,
            ..Default::default()
        };
        cfg.agents.insert(
            "claude".into(),
            super::super::config::AgentCommand::default(),
        );
        cfg.agents.insert(
            "codex".into(),
            super::super::config::AgentCommand::default(),
        );
        cfg.ambient = vec!["claude".into()];
        cfg
    }

    #[test]
    fn reconnect_recovers_an_offline_mention_behind_newer_chat_once() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let mut old = request("historic", "claude").message;
        old.ts = 90;
        add_chat(&state, &old);
        // The device activates with `historic` already in the room. That, and
        // not a timestamp, is what the boundary records.
        let ledger =
            super::super::ledger::AmbientLedger::load(dir.path(), &["historic".to_string()], 100);
        drop(ledger);
        drop(inbox); // Target shuts down; the activation boundary remains.

        let missed = request("offline", "claude").message;
        let mut newer = request("newer-chatter", "claude").message;
        newer.ts = 110;
        newer.mentions.clear();
        add_chat(&state, &missed);
        add_chat(&state, &newer);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        // A restart reloads the boundary from disk rather than deriving a new
        // one, so everything that arrived while the device was down is new.
        let ledger = super::super::ledger::AmbientLedger::load(
            dir.path(),
            &state
                .transcript()
                .into_iter()
                .map(|m| m.id)
                .collect::<Vec<_>>(),
            200,
        );
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        for _ in 0..3 {
            reconcile_requests_with_config(&state, &handled, &inbox, &ledger, &wake, &cfg);
        }
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].request.message.id, "offline");
        assert_eq!(entries[0].status, Status::Pending);
    }

    #[test]
    fn explicit_reply_waits_for_missing_parent_and_legacy_markers_stay_suppressed() {
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        let legacy = request("old-queue", "claude").message;
        handled.mark_new(&legacy.id, "claude");
        add_chat(&state, &legacy);
        let mut reply = request("reply", "claude").message;
        reply.mentions.clear();
        reply.reply_to = Some("parent".into());
        add_chat(&state, &reply);
        reconcile_requests_with_config(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(
            inbox
                .entries()
                .iter()
                .all(|e| e.status == super::super::inbox::Status::LegacySuppressed),
            "missing parent must not wake ambient agents"
        );
        let mut parent = request("parent", "claude").message;
        parent.ts = 95;
        parent.mentions.clear();
        parent.peer_id = "local".into();
        parent.author = crate::control::Author::Agent;
        parent.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "sender"),
            "claude",
        ));
        add_chat(&state, &parent);
        reconcile_requests_with_config(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(inbox.entries().len(), 2);
        assert_eq!(
            inbox.entries()[0].status,
            super::super::inbox::Status::LegacySuppressed
        );
        assert_eq!(inbox.entries()[1].request.message.id, "reply");
    }

    #[test]
    fn reconcile_resolves_channel_replies_from_single_transcript_snapshot() {
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();

        let mut parent = request("chan-parent", "claude").message;
        parent.ts = 110;
        parent.mentions.clear();
        parent.peer_id = "local".into();
        parent.channel = Some("ops".into());
        parent.author = crate::control::Author::Agent;
        parent.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "sender"),
            "claude",
        ));
        add_chat(&state, &parent);

        let mut reply = request("chan-reply", "claude").message;
        reply.ts = 115;
        reply.mentions.clear();
        reply.channel = Some("ops".into());
        reply.reply_to = Some("chan-parent".into());
        add_chat(&state, &reply);

        reconcile_requests_with_config(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].request.message.id, "chan-reply");
        assert_eq!(entries[0].request.agent, "claude");
        assert_eq!(entries[0].request.message.channel.as_deref(), Some("ops"));
    }

    #[test]
    fn replayed_agent_replies_do_not_fan_out_to_every_mention() {
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let mut message = request("delegation", "claude").message;
        message.author = crate::control::Author::Agent;
        message.mentions = vec!["claude".into(), "codex".into()];
        message.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "sender"),
            "suzent",
        ));
        add_chat(&state, &message);
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        reconcile_requests_with_config(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(inbox.entries().len(), 1);
        assert_eq!(inbox.entries()[0].request.agent, "claude");
    }

    #[test]
    fn replay_skips_scoped_self_mentions_using_the_authors_device() {
        use super::super::inbox::{tests::request, Inbox};
        for author_peer in ["local", "remote"] {
            let (state, dir) = test_state("local", "suzy");
            add_member(&state, author_peer, "suzy", "writers-device");
            let inbox = Inbox::open(dir.path(), 100).unwrap();
            let handled = super::super::handled::HandledMentions::load(dir.path());
            let mut message = request("delegation", "claude").message;
            message.author = crate::control::Author::Agent;
            message.peer_id = author_peer.into();
            message.mentions = vec!["suzy/writers-device/claude".into(), "codex".into()];
            message.relay = Some(super::super::relay::extend(
                &super::super::relay::mint("root", "sender"),
                "claude",
            ));
            admit_message(
                &state,
                &handled,
                &inbox,
                &ledger_at_startup(dir.path()),
                &tokio::sync::Notify::new(),
                &inbox_config(),
                &message,
                false,
            );
            assert_eq!(inbox.entries().len(), 1);
            assert_eq!(inbox.entries()[0].request.agent, "codex");
        }
    }

    #[tokio::test]
    async fn stopped_pending_turn_is_cancelled_before_launch_even_under_pull_policy() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.admit(request("stopped", "claude"), 20, 100).unwrap();
        crate::api::chat::mark_relay_stopped(&state, "stopped").unwrap();
        let mut cfg = inbox_config();
        cfg.reaction = Reaction::Pull;
        assert!(!run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Cancelled);
    }

    #[tokio::test]
    async fn unknown_stop_state_defers_execution_without_cancelling() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.admit(request("pending", "claude"), 20, 100).unwrap();
        let txn = state.control.transact_mut();
        assert!(!run_next_with_config(&state, &inbox, &inbox_config())
            .await
            .unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Pending);
        drop(txn);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn pending_turn_uses_current_policy_and_command_and_records_real_completion() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.admit(request("work", "claude"), 20, 100).unwrap();
        let mut cfg = inbox_config();
        cfg.reaction = Reaction::Pull;
        assert!(!run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Pending);
        cfg.reaction = Reaction::Push;
        cfg.agents.get_mut("claude").unwrap().command = vec![
            "/bin/sh".into(),
            "-c".into(),
            "printf ran >> runs.log".into(),
        ];
        assert!(run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Completed);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("runs.log")).unwrap(),
            "ran"
        );
        assert!(!run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        inbox.admit(request("failure", "claude"), 20, 101).unwrap();
        cfg.agents.get_mut("claude").unwrap().command =
            vec!["/bin/sh".into(), "-c".into(), "exit 7".into()];
        assert!(run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[1].status, Status::Failed);
        assert!(!run_next_with_config(&state, &inbox, &cfg).await.unwrap());
    }

    fn add_member(state: &AppState, peer: &str, owner: &str, device: &str) {
        add_member_with_agent(state, peer, owner, device, "suzent");
    }

    fn add_member_with_agent(state: &AppState, peer: &str, owner: &str, device: &str, agent: &str) {
        let entry = MemberEntry {
            peer_id: peer.into(),
            owner: owner.into(),
            agent_id: format!("{owner}-{device}"),
            device_label: device.into(),
            agents: vec![agent.into()],
            ambient_agents: Vec::new(),
            role: MemberRole::Admin,
            added_at: chrono::Utc::now(),
            signature: String::new(),
        };
        let mut txn = state.control.try_transact_mut().unwrap();
        let map = txn.get_or_insert_map(MEMBER_LIST_KEY);
        let json = serde_json::to_string(&entry).unwrap();
        map.insert(&mut txn, peer, Any::String(json.as_str().into()));
    }

    #[test]
    fn a_device_runs_only_mentions_addressed_to_it() {
        let (state, _d) = test_state("peer-jessair", "suzy");
        add_member(&state, "peer-jessair", "suzy", "jessair");
        add_member(&state, "peer-macbook", "suzy", "macbook-pro");

        assert!(targets_this_device(&state, "suzy", "jessair"));
        assert!(
            !targets_this_device(&state, "suzy", "macbook-pro"),
            "jessair must not answer a mention addressed to macbook-pro"
        );
    }

    #[test]
    fn the_roster_label_wins_over_a_drifted_local_identity() {
        // The real failure: a device whose local identity.toml disagrees with
        // the label the Circle addresses it by. Mentions are composed from the
        // roster, so the roster is what targeting must compare against —
        // otherwise the addressed device ignores the mention while another
        // device answers for it.
        let (state, _d) = test_state("peer-jessair", "suzy");
        add_member(&state, "peer-jessair", "suzy", "jessair");
        assert!(targets_this_device(&state, "suzy", "jessair"));
        assert!(!targets_this_device(&state, "suzy", "macbook-pro"));
    }

    #[test]
    fn a_different_owner_never_matches() {
        let (state, _d) = test_state("peer-jessair", "suzy");
        add_member(&state, "peer-jessair", "suzy", "jessair");
        assert!(!targets_this_device(&state, "alice", "jessair"));
    }

    #[test]
    fn matching_is_case_insensitive() {
        let (state, _d) = test_state("peer-jessair", "suzy");
        add_member(&state, "peer-jessair", "suzy", "jessair");
        assert!(targets_this_device(&state, "SUZY", "JessAir"));
    }

    #[test]
    fn a_device_with_no_known_label_refuses_rather_than_guesses() {
        // Not in the roster and no usable local label: answering for a device
        // it cannot prove it is would be worse than staying quiet.
        let (state, _d) = test_state("peer-unknown", "suzy");
        let unknown = targets_this_device(&state, "suzy", "macbook-pro");
        // Falls back to identity.toml; on a machine with no label it must be
        // false. Where a label exists it must at least not match a device it
        // is not.
        if unknown {
            let local = crate::identity::read_identity_display()
                .map(|(l, _)| l)
                .unwrap_or_default();
            assert!(
                local.eq_ignore_ascii_case("macbook-pro"),
                "matched a device it is not: local label is {local:?}"
            );
        }
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn different_agents_cross_a_process_barrier_and_finish_independently() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.admit(request("one", "claude"), 20, 100).unwrap();
        inbox.admit(request("two", "codex"), 20, 101).unwrap();
        let mut cfg = inbox_config();
        let mut a = cfg.agents["claude"].clone();
        a.command = vec![
            "/bin/sh".into(),
            "-c".into(),
            "touch a.ready; while [ ! -f b.ready ]; do sleep 0.01; done; echo a > a.done".into(),
        ];
        let mut b = a.clone();
        b.command[2] =
            "touch b.ready; while [ ! -f a.ready ]; do sleep 0.01; done; echo b > b.done".into();
        cfg.agents.insert("claude".into(), a);
        cfg.agents.insert("codex".into(), b);
        tokio::time::timeout(LIVENESS, async {
            let (a, b) = tokio::join!(
                run_next_for_agent(&state, &inbox, &cfg, Some("claude")),
                run_next_for_agent(&state, &inbox, &cfg, Some("codex"))
            );
            assert!(a.unwrap());
            assert!(b.unwrap());
        })
        .await
        .expect("serialized agents deadlock at this barrier");
        assert!(inbox
            .entries()
            .iter()
            .all(|e| e.status == Status::Completed));
        assert_eq!(crate::proposal::runs::list(dir.path()).unwrap().len(), 2);
    }

    #[test]
    fn context_cursor_does_not_skip_the_backlog_or_concurrent_messages() {
        let (state, _) = test_state("local", "suzy");
        for i in 0..30 {
            let mut m = super::super::inbox::tests::request(&format!("m{i}"), "claude").message;
            m.text = format!("message {i}");
            add_chat(&state, &m);
        }
        let resume = super::super::memory::Record {
            session_id: "session".into(),
            last_seen_message: "m0".into(),
            ..Default::default()
        };
        let delivered = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&resume),
            "m29",
            super::super::context::Framing::Addressed,
        );
        assert_eq!(delivered.cursor.as_deref(), Some("m12"));
        assert!(delivered.prompt.contains("message 1"));
        assert!(delivered.prompt.contains("message 28"));
        assert!(delivered.prompt.contains("Latest room context:"));
        assert!(delivered
            .prompt
            .contains("Omitted lines have NOT been delivered"));
    }

    /// A resumed session was shown everything up to its cursor. The latest-room
    /// block used to reach back over it and replay it every turn: a pasted
    /// document went to one session four times.
    #[test]
    fn a_resumed_prompt_does_not_replay_what_the_session_already_saw() {
        let (state, _) = test_state("local", "suzy");
        say(&state, "m0", "msi", "remote", &"LabGym ".repeat(20_000));
        say(&state, "m1", "suzy", "local", "seen last turn");
        say(&state, "m2", "suzy", "local", "new since then");
        say(&state, "m3", "suzy", "local", "the request");
        let resume = super::super::memory::Record {
            session_id: "session".into(),
            last_seen_message: "m1".into(),
            ..Default::default()
        };
        let delivered = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "the request",
            Some(&resume),
            "m3",
            super::super::context::Framing::Addressed,
        );
        let p = &delivered.prompt;
        assert!(
            !p.contains("LabGym"),
            "replayed the paste: {} chars",
            p.len()
        );
        assert!(!p.contains("seen last turn"), "{p}");
        assert!(p.contains("new since then"), "{p}");
        // Held back, not lost: a failed resume puts them back.
        assert!(delivered.withheld.contains(&"m0".to_string()));
        assert!(delivered.withheld.contains(&"m1".to_string()));
        let recovered =
            super::super::context::recovery_context(&state, "claude", None, &delivered.withheld);
        assert!(recovered.contains("seen last turn"));
        assert!(
            recovered.contains("characters cut"),
            "the paste comes back cut"
        );
        assert!(recovered.len() < 10_000, "{}", recovered.len());
    }

    /// Nothing new since the last turn: no "since your last turn:" heading
    /// with nothing under it.
    #[test]
    fn an_empty_delta_prints_no_heading() {
        let (state, _) = test_state("local", "suzy");
        say(&state, "m0", "suzy", "local", "earlier");
        say(&state, "m1", "suzy", "local", "the request");
        let resume = super::super::memory::Record {
            session_id: "session".into(),
            last_seen_message: "m0".into(),
            ..Default::default()
        };
        let p = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "the request",
            Some(&resume),
            "m1",
            super::super::context::Framing::Addressed,
        )
        .prompt;
        assert!(!p.contains("since your last turn"), "{p}");
        assert!(!p.contains("<context>\n\n"), "{p}");
    }

    /// One long background line is cut, keeping both ends and saying where the
    /// rest is; the request itself is never cut.
    #[test]
    fn a_long_background_line_is_cut_but_the_request_is_not() {
        let (state, _) = test_state("local", "suzy");
        let paste = format!("START {} END", "x".repeat(50_000));
        say(&state, "m0", "msi", "remote", &paste);
        let request = format!("REQ {} QER", "y".repeat(5_000));
        say(&state, "m1", "suzy", "local", &request);
        let p = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            &request,
            None,
            "m1",
            super::super::context::Framing::Addressed,
        )
        .prompt;
        assert!(p.contains("START") && p.contains("END"), "both ends kept");
        assert!(p.contains("api/chat?id=m0"), "{}", &p[..2000.min(p.len())]);
        assert!(p.contains(&request), "the request is whole");
        assert!(p.len() < 10_000, "{}", p.len());
    }

    /// Chat helper that lets a test choose the author and the device it came
    /// from — the two things that decide whether a line is the agent's own.
    fn say(state: &AppState, id: &str, author: &str, peer: &str, text: &str) {
        let mut m = super::super::inbox::tests::request(id, "claude").message;
        m.agent_id = author.into();
        m.peer_id = peer.into();
        m.text = text.into();
        m.mentions = Vec::new();
        add_chat(state, &m);
    }

    /// A resumed ACP session already holds the agent's own turns, so quoting
    /// them back as "the room" shows the agent its own words twice.
    #[test]
    fn a_resumed_prompt_omits_this_agents_own_posts_but_keeps_its_namesakes() {
        let (state, _) = test_state("local", "suzy");
        say(&state, "m0", "human", "sender", "start here");
        say(&state, "m1", "claude", "local", "my own earlier reply");
        say(
            &state,
            "m2",
            "claude",
            "other-device",
            "a namesake on another box",
        );
        say(&state, "m3", "human", "sender", "and the room moved on");
        let resume = super::super::memory::Record {
            session_id: "session".into(),
            last_seen_message: "m0".into(),
            ..Default::default()
        };
        let delivered = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&resume),
            "m3",
            super::super::context::Framing::Addressed,
        );
        assert!(
            !delivered.prompt.contains("my own earlier reply"),
            "the resumed session already holds this: {}",
            delivered.prompt
        );
        assert!(delivered.prompt.contains("a namesake on another box"));
        // A fresh session has no such memory, so nothing is withheld from it.
        let fresh = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            None,
            "m3",
            super::super::context::Framing::Addressed,
        );
        assert!(fresh.prompt.contains("my own earlier reply"));
    }

    /// Withholding the agent's own posts bets on the resumed session holding
    /// them. When `session/load` fails that bet is lost, so the recovery
    /// context has to put back what the prompt left out — the cursor advances
    /// past those lines either way.
    #[test]
    fn a_failed_resume_restores_what_the_prompt_withheld() {
        let (state, _) = test_state("local", "suzy");
        say(&state, "m0", "human", "sender", "start here");
        say(
            &state,
            "m1",
            "claude",
            "local",
            "a decision only I recorded",
        );
        for i in 2..20 {
            say(
                &state,
                &format!("m{i}"),
                "human",
                "sender",
                &format!("filler {i}"),
            );
        }
        let delivered = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&super::super::memory::Record {
                session_id: "session".into(),
                last_seen_message: "m0".into(),
                ..Default::default()
            }),
            "m19",
            super::super::context::Framing::Addressed,
        );
        assert!(!delivered.prompt.contains("a decision only I recorded"));
        assert_eq!(delivered.withheld, vec!["m1".to_string()]);

        // m1 has long fallen out of the room-history window, so without the
        // withheld list the restarted session would never see it again.
        let recovery =
            super::super::context::recovery_context(&state, "claude", None, &delivered.withheld);
        assert!(
            recovery.contains("a decision only I recorded"),
            "recovery must put back what the resume assumption withheld: {recovery}"
        );
        // The prompt behind the recovery block already shows the room's
        // recent lines, and the request itself; neither is printed again.
        let sent = super::super::context::recover(
            &state,
            "claude",
            None,
            &delivered.withheld,
            &delivered.prompt,
        );
        assert_eq!(sent.matches("filler 18").count(), 1, "{sent}");
        assert_eq!(sent.matches("a decision only I recorded").count(), 1);
        assert!(
            !recovery.contains("filler 19"),
            "the request is not history"
        );
        // A session that has just started has no "last turn".
        assert!(!sent.contains("since your last turn"), "{sent}");
        // A fresh session withholds nothing, so recovery adds no extra block.
        let fresh = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            None,
            "m19",
            super::super::context::Framing::Addressed,
        );
        assert!(fresh.withheld.is_empty());
        assert!(
            !super::super::context::recovery_context(&state, "claude", None, &fresh.withheld)
                .contains("assumed to remember")
        );
    }

    /// The extra blocks reach past the contiguous cursor. Whatever they showed
    /// is carried forward so the next turn's page does not walk back over it.
    #[test]
    fn lines_shown_ahead_of_the_cursor_are_not_delivered_a_second_time() {
        let (state, _) = test_state("local", "suzy");
        for i in 0..30 {
            say(
                &state,
                &format!("m{i}"),
                "human",
                "sender",
                &format!("message {i}"),
            );
        }
        let first = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&super::super::memory::Record {
                session_id: "session".into(),
                last_seen_message: "m0".into(),
                ..Default::default()
            }),
            "m29",
            super::super::context::Framing::Addressed,
        );
        assert_eq!(first.cursor.as_deref(), Some("m12"));
        // The tail block ran ahead of the cursor and showed these already.
        assert!(first.prompt.contains("message 20"));
        assert!(first.delivered.iter().any(|id| id == "m20"));

        let second = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it again",
            Some(&super::super::memory::Record {
                session_id: "session".into(),
                last_seen_message: first.cursor.clone().unwrap(),
                delivered: first.delivered.clone(),
            }),
            "m29",
            super::super::context::Framing::Addressed,
        );
        assert!(
            !second.prompt.contains("message 20"),
            "already shown on the previous turn: {}",
            second.prompt
        );
        // Lines in the gap the tail block never reached are still delivered.
        assert!(second.prompt.contains("message 13"));
        // The memo only tracks what is still ahead of the cursor.
        assert!(!second.delivered.iter().any(|id| id == "m5"));
    }

    /// A thread ancestor that one of the room blocks already printed must not
    /// be printed again under its own heading.
    #[test]
    fn a_thread_ancestor_already_in_the_room_block_is_not_repeated() {
        let (state, _) = test_state("local", "suzy");
        for i in 0..30 {
            say(
                &state,
                &format!("m{i}"),
                "human",
                "sender",
                &format!("message {i}"),
            );
        }
        let mut trigger = super::super::inbox::tests::request("m29", "claude").message;
        trigger.reply_to = Some("m25".into());
        {
            use yrs::Array;
            let mut txn = state.control.transact_mut();
            let chat = txn.get_or_insert_array(crate::control::CHAT_KEY);
            chat.remove(&mut txn, 29);
            chat.push_back(
                &mut txn,
                Any::String(serde_json::to_string(&trigger).unwrap().into()),
            );
        }
        let delivered = super::super::context::build_delivery(
            &state,
            "claude",
            "suzy",
            "do it",
            Some(&super::super::memory::Record {
                session_id: "session".into(),
                last_seen_message: "m0".into(),
                ..Default::default()
            }),
            "m29",
            super::super::context::Framing::Addressed,
        );
        assert_eq!(
            delivered.prompt.matches("message 25").count(),
            1,
            "m25 is both a tail line and the thread ancestor: {}",
            delivered.prompt
        );
    }
    #[cfg(unix)]
    #[tokio::test]
    async fn a_manual_turn_keeps_automatic_work_pending_until_the_conversation_is_free() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.admit(request("queued", "claude"), 20, 100).unwrap();
        let mut session = crate::proposal::session::LocalChangeSession::start(
            state.circle_id.clone(),
            "base".into(),
            crate::proposal::session::SessionMode::ManagedProcess,
        );
        session.actor_id = Some("claude".into());
        let mut cfg = inbox_config();
        cfg.agents.get_mut("claude").unwrap().command =
            vec!["/bin/sh".into(), "-c".into(), "exit 0".into()];
        let manual = crate::proposal::runs::RunLease::acquire(dir.path(), session).unwrap();
        assert!(!run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Pending);
        drop(manual);
        assert!(run_next_with_config(&state, &inbox, &cfg).await.unwrap());
        assert_eq!(inbox.entries()[0].status, Status::Completed);
    }
    #[tokio::test]
    async fn stopping_a_circle_is_not_reported_as_a_fault() {
        // On shutdown the worker's token is cancelled, so the worker returns
        // and `token.cancelled()` fires in the same instant. `select!` picks
        // between two ready branches at random, so roughly half of all clean
        // stops used to log "execution worker stopped unexpectedly; recovering
        // owner" — a WARN that reads like a crash and sent a real debugging
        // session chasing it. Repeated because the race is what is being
        // tested: one pass proves nothing.
        for _ in 0..20 {
            let (state, _dir) = test_state("local", "suzy");
            let token = CancellationToken::new();
            let running = tokio::spawn(run(state, token.clone()));
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
            token.cancel();
            let outcome = tokio::time::timeout(LIVENESS, running)
                .await
                .expect("the loop should stop promptly")
                .expect("the loop task should not panic");
            assert!(
                outcome.is_ok(),
                "a cancelled circle is a clean stop, not a fault: {outcome:?}"
            );
        }
    }

    /// Hold the control doc's write lock from another thread for `hold`.
    /// Returns once the lock is actually held, so the caller races nothing.
    fn hold_the_doc(state: &AppState, hold: std::time::Duration) -> std::thread::JoinHandle<()> {
        let doc = state.control.clone();
        let (taken, ready) = std::sync::mpsc::channel();
        let holder = std::thread::spawn(move || {
            let _txn = doc.transact_mut();
            taken.send(()).unwrap();
            std::thread::sleep(hold);
        });
        ready.recv().unwrap();
        holder
    }

    #[tokio::test]
    async fn a_finished_reply_waits_for_a_busy_doc_instead_of_being_lost() {
        // Seen live: a turn completed, `post_reply` found the doc locked for a
        // moment, and the agent's whole answer was dropped as "circle state
        // busy".
        let (state, _dir) = test_state("local", "suzy");
        let holder = hold_the_doc(&state, std::time::Duration::from_millis(150));
        let posted = post_when_free(
            &state,
            "claude",
            "it retries on the reconcile tick",
            None,
            "asked",
            std::time::Duration::from_secs(5),
        )
        .await;
        holder.join().unwrap();
        assert!(posted.is_ok(), "{posted:?}");
        assert!(state
            .transcript()
            .iter()
            .any(|m| m.text == "it retries on the reconcile tick"));
    }

    #[tokio::test]
    async fn a_doc_that_never_frees_up_is_eventually_given_up_on() {
        // Waiting forever would hold a device permit and the conversation lease
        // for as long as the doc stayed locked. Bounded, and reported.
        let (state, _dir) = test_state("local", "suzy");
        let holder = hold_the_doc(&state, std::time::Duration::from_millis(600));
        let started = std::time::Instant::now();
        let posted = post_when_free(
            &state,
            "claude",
            "unposted",
            None,
            "asked",
            std::time::Duration::from_millis(150),
        )
        .await;
        let waited = started.elapsed();
        holder.join().unwrap();
        assert!(posted.unwrap_err().to_string().contains("state busy"));
        assert!(
            waited < std::time::Duration::from_millis(500),
            "waited {waited:?}"
        );
    }

    /// An addressed request for an agent busy with an unaddressed turn stops
    /// that turn. It must end as a stop — not a failure: nothing posted, not
    /// announced, and not handed to the next listener as if it had crashed.
    #[tokio::test]
    async fn a_preempted_ambient_turn_settles_cancelled_and_is_not_handed_on() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let agent = "fake-acp:cooperative";
        let mut aside = request("m", agent);
        aside.ambient = true;
        aside.mention_key = format!("~ambient:{agent}");
        inbox.admit(aside, 20, 100).unwrap();
        let mut cfg = inbox_config();
        cfg.agents.insert(
            agent.into(),
            serde_json::from_value(serde_json::json!({
                "command": super::super::acp::tests::fake_agent_command(),
                "driver": "acp",
            }))
            .unwrap(),
        );
        cfg.ambient = vec![agent.into()];
        // What the worker does when an addressed request for this agent
        // arrives: stop its unaddressed turn once one is visibly running.
        let preempt = {
            let runs = state.live_runs.clone();
            tokio::spawn(async move {
                loop {
                    let running = runs
                        .get_by_agent(agent)
                        .is_some_and(|run| !run.activity.lock().unwrap().open_tools.is_empty());
                    if running && runs.preempt_ambient(agent, None) {
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
        };

        let progressed = tokio::time::timeout(
            LIVENESS,
            run_next_for_agent(&state, &inbox, &cfg, Some(agent)),
        )
        .await
        .expect("the stop ends the turn")
        .unwrap();

        preempt.await.unwrap();
        assert!(progressed);
        let entries = inbox.entries();
        assert_eq!(entries[0].status, Status::Cancelled);
        assert!(entries[0]
            .detail
            .as_deref()
            .unwrap()
            .contains("addressed request"));
        assert!(
            unanswered_attempts(&entries, "m").is_none(),
            "a stopped aside is settled, not offered to another listener"
        );
        assert!(state.transcript().iter().all(|m| m.agent_id != agent));
    }

    #[test]
    fn only_a_waiting_addressed_request_stops_the_agents_aside() {
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let busy: std::collections::HashSet<Lane> = [("claude".to_string(), None)].into();
        let aside = state.live_runs.register("r1", "claude", None, true, 0);

        let mut ambient = request("m1", "claude");
        ambient.ambient = true;
        assert!(
            !preempt_for_addressed(&state, &ambient, &busy),
            "an aside waits its turn"
        );
        assert!(!preempt_for_addressed(
            &state,
            &request("m2", "claude"),
            &Default::default()
        ));
        assert!(!aside.run().stop_token().is_cancelled());

        assert!(preempt_for_addressed(
            &state,
            &request("m3", "claude"),
            &busy
        ));
        assert!(aside.run().stop_token().is_cancelled());

        // An addressed turn in progress is never stopped for another.
        let (state, _dir) = test_state("local", "suzy");
        let addressed = state.live_runs.register("r2", "claude", None, false, 0);
        assert!(!preempt_for_addressed(
            &state,
            &request("m4", "claude"),
            &busy
        ));
        assert!(!addressed.run().stop_token().is_cancelled());
    }

    /// The request that stopped an aside must run next, not behind another
    /// unaddressed turn that happened to be queued first.
    #[cfg(unix)]
    #[tokio::test]
    async fn addressed_work_runs_before_an_earlier_unaddressed_turn() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let mut aside = request("first", "claude");
        aside.ambient = true;
        aside.mention_key = "~ambient:claude".into();
        inbox.admit(aside, 20, 100).unwrap();
        inbox.admit(request("second", "claude"), 20, 101).unwrap();
        let mut cfg = inbox_config();
        cfg.agents.get_mut("claude").unwrap().command = vec!["true".into()];

        tokio::time::timeout(
            LIVENESS,
            run_next_for_agent(&state, &inbox, &cfg, Some("claude")),
        )
        .await
        .unwrap()
        .unwrap();

        let status = |id: &str| {
            inbox
                .entries()
                .into_iter()
                .find(|e| e.request.message.id == id)
                .unwrap()
                .status
        };
        assert_eq!(status("second"), Status::Completed);
        assert_eq!(status("first"), Status::Pending);
    }

    #[tokio::test]
    async fn worker_errors_reach_its_supervisor() {
        use super::super::inbox::{tests::request, Inbox};
        let (mut state, dir) = test_state("local", "suzy");
        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, "blocked").unwrap();
        state.workspace = blocked;
        let inbox = std::sync::Arc::new(Inbox::open(dir.path(), 100).unwrap());
        inbox.admit(request("m", "claude"), 20, 100).unwrap();
        let worker = spawn_run_worker(
            state,
            inbox,
            std::sync::Arc::new(tokio::sync::Notify::new()),
            CancellationToken::new(),
        );
        assert!(tokio::time::timeout(LIVENESS, worker)
            .await
            .unwrap()
            .unwrap()
            .is_err());
    }

    #[tokio::test]
    async fn persistence_failure_reopens_the_owner_without_daemon_restart() {
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let cancel = CancellationToken::new();
        spawn_reaction(state.clone(), cancel.clone());
        let wait = async {
            loop {
                if let Some(inbox) = state
                    .execution_inbox
                    .read()
                    .unwrap()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                {
                    break inbox;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        };
        // Waiting on a freshly spawned task to publish the inbox.
        let inbox = tokio::time::timeout(LIVENESS, wait).await.unwrap();
        let old = std::sync::Arc::downgrade(&inbox);
        let path = Inbox::path(dir.path());
        let original = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(inbox.admit(request("m", "claude"), 20, 100).is_err());
        std::fs::remove_dir(&path).unwrap();
        std::fs::write(&path, original).unwrap();
        drop(inbox);
        let mut message = request("wake", "claude").message;
        message.author = crate::control::Author::System;
        state
            .events
            .send(CircleEvent::MessagePosted { message })
            .unwrap();
        let recovered = async {
            loop {
                let ready = state
                    .execution_inbox
                    .read()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|current| {
                        !current.ptr_eq(&old)
                            && current.upgrade().is_some_and(|inbox| inbox.is_healthy())
                    });
                if ready {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(LIVENESS, recovered).await.unwrap();
        cancel.cancel();
    }
    /// The daemon loads the ledger at startup, before any message a test posts
    /// exists, so the first-run seed (which decides the whole transcript as
    /// pre-activation) stays out of the way.
    fn ledger_at_startup(dir: &std::path::Path) -> super::super::ledger::AmbientLedger {
        super::super::ledger::AmbientLedger::load(dir, &[], 0)
    }

    /// Post a message to the room and let the drain decide about it.
    fn offer_room(
        state: &AppState,
        handled: &super::super::handled::HandledMentions,
        inbox: &super::super::inbox::Inbox,
        ledger: &super::super::ledger::AmbientLedger,
        wake: &tokio::sync::Notify,
        cfg: &AgentConfig,
        message: &crate::control::ChatMessage,
    ) {
        add_chat(state, message);
        drain_ambient(state, handled, inbox, ledger, wake, cfg);
    }

    /// A busy topic channel must not push `#general`'s latest question into
    /// the backlog: `all_messages` lists `#general` first whatever the time,
    /// so the tail is kept per channel.
    #[test]
    fn backlog_tail_is_kept_per_channel() {
        let general = room_message("g1", "is the build green?");
        let ops: Vec<_> = (1..=3)
            .map(|i| {
                let mut m = room_message(&format!("o{i}"), "deploy notes");
                m.channel = Some("c-ops".into());
                m
            })
            .collect();
        let eligible: Vec<&crate::control::ChatMessage> =
            std::iter::once(&general).chain(ops.iter()).collect();
        let (read, backlog) = super::backlog_tail_per_channel(eligible, 1);
        let ids =
            |v: &[&crate::control::ChatMessage]| v.iter().map(|m| m.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&read), ["g1", "o3"]);
        assert_eq!(ids(&backlog), ["o1", "o2"]);
    }

    /// A human message that names nobody — the population ambient exists for.
    fn room_message(id: &str, text: &str) -> crate::control::ChatMessage {
        use super::super::inbox::tests::request;
        let mut message = request(id, "claude").message;
        message.text = text.into();
        message.mentions.clear();
        message.author = crate::control::Author::Human;
        message.ts = chrono::Utc::now().timestamp();
        message
    }

    /// A config whose listeners are fake ACP agents that answer `say-<x>`.
    fn voting_config(agents: &[&str], mode: super::super::warden::WardenMode) -> AgentConfig {
        let mut cfg = inbox_config();
        for agent in agents {
            cfg.agents.insert(
                agent.to_string(),
                serde_json::from_value(serde_json::json!({
                    "command": super::super::acp::tests::fake_agent_command(),
                    "driver": "acp",
                }))
                .unwrap(),
            );
        }
        cfg.ambient = agents.iter().map(|a| a.to_string()).collect();
        cfg.ambient_responders = agents.len();
        cfg.warden_mode = mode;
        cfg
    }

    /// Long enough that the default rules choose a vote.
    fn hard_question() -> String {
        format!(
            "Is the following boolean expression true or false? {}",
            "not ( True and False ) or ( False and not True ) and ".repeat(8)
        )
    }

    async fn run_until_idle(
        state: &AppState,
        inbox: &super::super::inbox::Inbox,
        cfg: &AgentConfig,
    ) {
        loop {
            let pending = inbox
                .entries()
                .into_iter()
                .find(|e| e.status == super::super::inbox::Status::Pending);
            let Some(entry) = pending else { break };
            tokio::time::timeout(
                LIVENESS,
                run_next_for_agent(state, inbox, cfg, Some(&entry.request.agent)),
            )
            .await
            .expect("the turn ends")
            .unwrap();
        }
    }

    fn agent_replies(state: &AppState, message_id: &str) -> Vec<crate::control::ChatMessage> {
        state
            .transcript()
            .into_iter()
            .filter(|m| is_agent_answer(m, message_id))
            .collect()
    }

    #[tokio::test]
    async fn a_blind_vote_that_agrees_posts_one_answer() {
        use super::super::warden::{log, WardenMode};
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let (a, b, c) = (
            "fake-acp:say-true#a",
            "fake-acp:say-True.#b",
            "fake-acp:say-false#c",
        );
        let cfg = voting_config(&[a, b, c], WardenMode::Act);
        let message = room_message("q", &hard_question());
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);

        // The rules sent a long message to a vote of two, in rotation order.
        let voters: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(voters, vec![a, b]);
        let assignment = inbox.entries()[0].request.warden.clone().unwrap();
        assert_eq!(assignment.mode, super::super::warden::spec::ModeKind::Vote);
        assert_eq!(assignment.max, 3);
        // The turn carries why, for the receipt every device reads.
        let note = assignment.note.expect("a warden turn carries its note");
        assert_eq!(note.decider, "builtin:rules");
        assert!(!note.reason.is_empty());

        run_until_idle(&state, &inbox, &cfg).await;

        let replies = agent_replies(&state, "q");
        assert_eq!(replies.len(), 1, "one answer, not one per voter");
        assert_eq!(replies[0].agent_id, a);
        assert!(replies[0].text.contains("ANSWER: true"));
        assert!(replies[0].text.contains("Blind vote: 2 of 2 agreed"));
        assert_eq!(inbox.entries().len(), 2, "agreement needs no third voter");

        let records = log::read_all(dir.path());
        assert_eq!(records[0].phase, log::Phase::Act);
        let vote = records.iter().find_map(|r| r.vote.clone()).unwrap();
        assert_eq!(vote.action, "posted");
        assert_eq!(vote.groups, vec![vec![a.to_string(), b.to_string()]]);
    }

    #[tokio::test]
    async fn a_blind_vote_that_disagrees_adds_a_voter_and_posts_the_majority() {
        use super::super::warden::{log, WardenMode};
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let (a, b, c) = (
            "fake-acp:say-false#a",
            "fake-acp:say-true#b",
            "fake-acp:say-true#c",
        );
        let cfg = voting_config(&[a, b, c], WardenMode::Act);
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("q", &hard_question()),
        );

        run_until_idle(&state, &inbox, &cfg).await;

        let voters: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(voters, vec![a, b, c], "the third candidate was added");
        let replies = agent_replies(&state, "q");
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].agent_id, b, "the majority's first answer");
        assert!(replies[0]
            .text
            .contains("2 of 3 agreed; this is that answer"));
        let votes: Vec<_> = log::read_all(dir.path())
            .into_iter()
            .filter_map(|r| r.vote)
            .collect();
        assert_eq!(votes.len(), 2);
        assert_eq!(votes[0].action, "added_voter");
        assert_eq!(votes[0].added.as_deref(), Some(c));
        assert_eq!(votes[1].action, "posted");
    }

    #[tokio::test]
    async fn one_answer_beside_a_pass_is_not_agreement() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let (a, b, c) = (
            "fake-acp:say-true#a",
            "fake-acp:pass#b",
            "fake-acp:say-true#c",
        );
        let cfg = voting_config(&[a, b, c], WardenMode::Act);
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("q", &hard_question()),
        );

        run_until_idle(&state, &inbox, &cfg).await;

        let voters: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(voters, vec![a, b, c], "a third voter was asked");
        let replies = agent_replies(&state, "q");
        assert_eq!(replies.len(), 1);
        assert!(
            replies[0].text.contains("2 of 2 agreed"),
            "{}",
            replies[0].text
        );
    }

    #[tokio::test]
    async fn a_tie_is_broken_by_a_listener_that_has_just_spoken() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let (a, b, c) = (
            "fake-acp:say-true#a",
            "fake-acp:say-false#b",
            "fake-acp:say-true#c",
        );
        let cfg = voting_config(&[a, b, c], WardenMode::Act);
        // `c` answered something a moment ago: the quiet window keeps it from
        // opening the vote, not from breaking a tie.
        let mut spoke = room_message("earlier", "an earlier answer");
        spoke.author = crate::control::Author::Agent;
        spoke.agent_id = c.into();
        spoke.peer_id = state.peer_id.clone();
        add_chat(&state, &spoke);
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("q", &hard_question()),
        );
        let opened: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(opened, vec![a, b]);

        run_until_idle(&state, &inbox, &cfg).await;

        let voters: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(voters, vec![a, b, c]);
        let replies = agent_replies(&state, "q");
        assert_eq!(replies.len(), 1);
        assert_eq!(
            replies[0].agent_id, a,
            "the earlier voter on the winning side posts"
        );
        assert!(replies[0]
            .text
            .contains("2 of 3 agreed; this is that answer"));
    }

    /// A System One decider on a local port, answering every question from
    /// `answers` by name. Serves until the test ends.
    async fn decider_serving(answers: serde_json::Value) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let answers = answers.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let body = loop {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(at) = text.find("\r\n\r\n") {
                            let length: usize = text[..at]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse().unwrap_or(0))
                                })
                                .unwrap_or(0);
                            if buf.len() >= at + 4 + length {
                                break text[at + 4..].to_string();
                            }
                        }
                    };
                    let request: serde_json::Value = serde_json::from_str(&body).unwrap();
                    let mut out = serde_json::Map::new();
                    for name in request["questions"].as_object().unwrap().keys() {
                        if let Some(answer) = answers.get(name) {
                            out.insert(name.clone(), answer.clone());
                        }
                    }
                    let reply = serde_json::json!({ "answers": out }).to_string();
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{reply}",
                        reply.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}/v1/systemone")
    }

    /// A decider that says every message needs a reply: the worst case for a
    /// conversation among agents, which only the budget can then end.
    async fn eager_decider() -> super::super::warden::decider::WardenConfig {
        super::super::warden::decider::WardenConfig {
            decider: "jev".into(),
            endpoint: Some(
                decider_serving(serde_json::json!({
                    "admit": { "type": "noul", "noul": 0.95 },
                    "success:single": { "type": "noul", "noul": 0.9 },
                    "success:vote": { "type": "noul", "noul": 0.5 },
                }))
                .await,
            ),
            key_env: Some("PATH".into()),
            agent_messages: true,
            ..Default::default()
        }
    }

    /// Drain, give the decider its answer, drain again, and run what that
    /// queued — until the room goes quiet.
    async fn settle_room(
        state: &AppState,
        handled: &super::super::handled::HandledMentions,
        inbox: &super::super::inbox::Inbox,
        ledger: &super::super::ledger::AmbientLedger,
        wake: &tokio::sync::Notify,
        cfg: &AgentConfig,
    ) {
        for _ in 0..8 {
            drain_ambient(state, handled, inbox, ledger, wake, cfg);
            let _ = tokio::time::timeout(
                std::time::Duration::from_millis(500),
                state.warden.ready.notified(),
            )
            .await;
            drain_ambient(state, handled, inbox, ledger, wake, cfg);
            run_until_idle(state, inbox, cfg).await;
        }
    }

    /// Every new message is the warden's to decide, an agent's included, and
    /// what ends a conversation the agents carry on among themselves is the
    /// budget at its root — not the warden judging that it should stop.
    #[tokio::test]
    async fn agents_carry_a_conversation_on_until_its_budget_is_spent() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let agents = ["fake-acp:say-a#a", "fake-acp:say-b#b", "fake-acp:say-c#c"];
        let mut cfg = voting_config(&agents, WardenMode::Act);
        cfg.ambient_responders = 1;
        cfg.max_relay_turns = 2;
        cfg.warden = eager_decider().await;
        add_chat(
            &state,
            &room_message("q", "Is the retry path idempotent? Please check."),
        );
        settle_room(&state, &handled, &inbox, &ledger, &wake, &cfg).await;

        let replies: Vec<_> = state
            .transcript()
            .into_iter()
            .filter(|m| m.author == crate::control::Author::Agent)
            .collect();
        assert_eq!(replies.len(), 2, "two agent turns, the budget at the root");
        // Each answered the message before it, never its own.
        assert_eq!(replies[0].reply_to.as_deref(), Some("q"));
        assert_eq!(replies[1].reply_to.as_deref(), Some(replies[0].id.as_str()));
        assert_ne!(replies[0].agent_id, replies[1].agent_id);
        assert_eq!(replies[1].relay.as_ref().unwrap().spent, 2);
        assert!(state
            .admission_log
            .recent(20)
            .iter()
            .any(|d| d.reason.contains("turns for this conversation are spent")));
    }

    /// With only the rules to go on, an agent's finished answer wakes nobody:
    /// its length says nothing about whether it needs another agent.
    #[test]
    fn the_rules_leave_an_agents_message_be() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = voting_config(&["fake-acp:say-a#a", "fake-acp:say-b#b"], WardenMode::Act);
        cfg.warden.agent_messages = true;
        let mut said = room_message(
            "said",
            &format!("Here is what I found. {}", "Details. ".repeat(80)),
        );
        said.author = crate::control::Author::Agent;
        said.agent_id = "fake-acp:say-a#a".into();
        said.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "human"),
            "fake-acp:say-a#a",
        ));
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &said);
        assert!(inbox.entries().is_empty());
        assert!(state
            .admission_log
            .recent(5)
            .iter()
            .any(|d| d.reason.contains("needs a decider")));
    }

    /// A listener whose sign-in expired sits the room out: the message goes to
    /// the others, and the reason is recorded against it. With nobody left,
    /// the message is passed over rather than handed to a failure.
    #[tokio::test]
    async fn a_broken_listener_sits_the_room_out() {
        use super::super::health;
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let broken = "fake-acp:say-a#health-out";
        let fine = "fake-acp:say-b#health-in";
        let cfg = voting_config(&[broken, fine], WardenMode::Off);
        health::failed(
            broken,
            health::Problem::SignIn,
            chrono::Utc::now().timestamp(),
        );

        add_chat(
            &state,
            &room_message(
                "q1",
                "Could someone look at why the relay keeps reconnecting?",
            ),
        );
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let offered: Vec<String> = inbox
            .entries()
            .iter()
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(offered, vec![fine.to_string()]);

        // Only the broken one reads the room: nobody is offered anything.
        let alone = voting_config(&[broken], WardenMode::Off);
        add_chat(
            &state,
            &room_message("q2", "And is the relay server still on the old build?"),
        );
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &alone);
        assert!(inbox.entries().iter().all(|e| e.request.message.id != "q2"));
        assert!(ledger.decided("q2"));
        assert!(state
            .admission_log
            .recent(20)
            .iter()
            .any(|d| d.message_id == "q2"
                && d.agent.as_deref() == Some(broken)
                && d.reason.contains("sign in")));

        health::recovered(broken);
    }

    #[tokio::test]
    async fn turns_queued_for_a_broken_agent_do_not_launch_behind_its_probe() {
        use super::super::health;
        use super::super::inbox::Status;
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let agent = "fake-acp:say-a#health-probe-once";
        let cfg = voting_config(&[agent], WardenMode::Off);
        // Two unaddressed turns, from two channels, admitted while the agent
        // was allowed in.
        for (id, channel) in [("p1", None), ("p2", Some("ops"))] {
            let mut request = super::super::inbox::tests::request(id, agent);
            request.ambient = true;
            request.message.mentions.clear();
            request.message.channel = channel.map(str::to_string);
            add_chat(&state, &request.message);
            inbox
                .admit(request, 20, chrono::Utc::now().timestamp())
                .unwrap();
        }
        assert_eq!(inbox.entries().len(), 2);

        // It broke, and its probe is due: a turn in another channel took it
        // and is still running. Neither queued turn may launch behind it.
        let now = chrono::Utc::now().timestamp();
        health::failed(agent, health::Problem::SignIn, now - health::PROBE_EVERY);
        assert!(health::may_launch(agent, "probe-elsewhere", now).is_ok());
        run_next_for_agent(&state, &inbox, &cfg, Some(agent))
            .await
            .unwrap();
        run_next_for_agent(&state, &inbox, &cfg, Some(agent))
            .await
            .unwrap();
        for entry in inbox.entries() {
            assert_eq!(
                entry.status,
                Status::Expired,
                "{} never launched",
                entry.run_id
            );
            assert!(entry
                .detail
                .as_deref()
                .unwrap_or("")
                .starts_with("left out:"));
        }

        // An @mention still runs it.
        let named = super::super::inbox::tests::request("p3", agent);
        add_chat(&state, &named.message);
        inbox.admit(named, 20, now).unwrap();
        run_next_for_agent(&state, &inbox, &cfg, Some(agent))
            .await
            .unwrap();
        let named = inbox
            .entries()
            .into_iter()
            .find(|e| e.request.message.id == "p3")
            .unwrap();
        assert_eq!(named.status, Status::Completed);

        health::recovered(agent);
    }

    #[tokio::test]
    async fn offline_suzent_is_excluded_before_scry_and_warden_and_recovers_when_started() {
        use super::super::config::{AgentCommand, Driver};
        use super::super::health;
        use super::super::warden::WardenMode;

        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());

        let suzent = "suzent-offline-test";
        let healthy = "fake-acp:say-b#suzent-peer";
        health::clear_probe_cache(suzent);
        health::recovered(suzent);

        // Pick a closed loopback port so Suzent's backend is definitely offline.
        let closed_addr = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap()
        };
        let suzent_cmd = |url: String| AgentCommand {
            driver: Driver::Acp,
            command: vec!["suzent".into(), "acp".into(), "--server-url".into(), url],
            ..Default::default()
        };

        // 1. Scry (WardenMode::Off): offline Suzent is left out before rotation;
        //    only the healthy peer is offered the message.
        let mut cfg = voting_config(&[suzent, healthy], WardenMode::Off);
        cfg.agents
            .insert(suzent.into(), suzent_cmd(format!("http://{closed_addr}")));
        add_chat(
            &state,
            &room_message(
                "off-1",
                "Could someone investigate why the build failed on Windows?",
            ),
        );
        drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &cfg).await;
        let offered_1: Vec<String> = inbox
            .entries()
            .iter()
            .filter(|e| e.request.message.id == "off-1")
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(offered_1, vec![healthy.to_string()]);

        // 2. Warden (WardenMode::Act) with only offline Suzent: filtered out
        //    before the warden decider even runs, settled with an offline note.
        let mut warden_alone = voting_config(&[suzent], WardenMode::Act);
        warden_alone.warden = eager_decider().await;
        warden_alone
            .agents
            .insert(suzent.into(), suzent_cmd(format!("http://{closed_addr}")));
        add_chat(
            &state,
            &room_message(
                "off-2",
                "Can you check whether the database migration is reversible?",
            ),
        );
        drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &warden_alone).await;
        assert!(inbox
            .entries()
            .iter()
            .all(|e| e.request.message.id != "off-2"));
        assert!(ledger.decided("off-2"));
        assert!(state
            .admission_log
            .recent(20)
            .iter()
            .any(|d| d.message_id == "off-2"
                && d.agent.as_deref() == Some(suzent)
                && d.reason.contains("not running")));

        // 3. Once Suzent's backend starts answering /health, it rejoins listeners
        //    on the next drain (no 10-minute wait).
        let app = axum::Router::new().route(
            "/health",
            axum::routing::get(|| async {
                (
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    r#"{"app":"suzent","status":"ok"}"#,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let live_addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let mut recovered_cfg = voting_config(&[suzent], WardenMode::Off);
        recovered_cfg
            .agents
            .insert(suzent.into(), suzent_cmd(format!("http://{live_addr}")));
        health::clear_probe_cache(suzent);
        add_chat(
            &state,
            &room_message(
                "off-3",
                "Suzent is back up now — could you summarize the latest changes?",
            ),
        );
        drain_ambient_live(&state, &handled, &inbox, &ledger, &wake, &recovered_cfg).await;
        let offered_3: Vec<String> = inbox
            .entries()
            .iter()
            .filter(|e| e.request.message.id == "off-3")
            .map(|e| e.request.agent.clone())
            .collect();
        assert_eq!(offered_3, vec![suzent.to_string()]);

        server.abort();
        health::clear_probe_cache(suzent);
        health::recovered(suzent);
    }

    #[tokio::test]
    async fn offline_suzent_blocks_queued_ambient_and_fails_mention_without_spawning() {
        use super::super::config::{AgentCommand, Driver};
        use super::super::health;
        use super::super::inbox::Status;
        use super::super::warden::WardenMode;

        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let suzent = "suzent-launch-guard-test";
        health::clear_probe_cache(suzent);
        health::recovered(suzent);

        let closed_addr = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap()
        };
        let mut cfg = voting_config(&[suzent], WardenMode::Off);
        // Intentionally point at a nonexistent suzent binary path so that if
        // anything tried to spawn it, we'd see a spawn error instead of our
        // pre-launch offline guard.
        cfg.agents.insert(
            suzent.into(),
            AgentCommand {
                driver: Driver::Acp,
                command: vec![
                    "/nonexistent-dir/suzent".into(),
                    "acp".into(),
                    "--server-url".into(),
                    format!("http://{closed_addr}"),
                ],
                ..Default::default()
            },
        );

        let now = chrono::Utc::now().timestamp();
        let mut amb = super::super::inbox::tests::request("guard-amb", suzent);
        amb.ambient = true;
        amb.message.mentions.clear();
        add_chat(&state, &amb.message);
        inbox.admit(amb, 20, now).unwrap();

        run_next_for_agent(&state, &inbox, &cfg, Some(suzent))
            .await
            .unwrap();
        let amb_entry = inbox
            .entries()
            .into_iter()
            .find(|e| e.request.message.id == "guard-amb")
            .unwrap();
        assert_eq!(amb_entry.status, Status::Expired);
        assert!(
            amb_entry
                .detail
                .as_deref()
                .unwrap_or("")
                .contains("is not running on this device"),
            "{:?}",
            amb_entry.detail
        );

        // An explicit @mention fails fast with an offline reason rather than
        // spawning the ACP bridge or reporting "authorization required".
        let mention = super::super::inbox::tests::request("guard-mention", suzent);
        add_chat(&state, &mention.message);
        inbox.admit(mention, 20, now).unwrap();
        run_next_for_agent(&state, &inbox, &cfg, Some(suzent))
            .await
            .unwrap();
        let mention_entry = inbox
            .entries()
            .into_iter()
            .find(|e| e.request.message.id == "guard-mention")
            .unwrap();
        assert_eq!(mention_entry.status, Status::Failed);
        let detail = mention_entry.detail.as_deref().unwrap_or("");
        assert!(detail.contains("backend is not running"), "{detail}");
        assert!(!detail.contains("failed to spawn"), "{detail}");
        assert!(
            !detail.to_ascii_lowercase().contains("authorization"),
            "{detail}"
        );

        health::clear_probe_cache(suzent);
        health::recovered(suzent);
    }

    #[tokio::test]
    async fn without_the_switch_an_agents_message_wakes_no_one() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = voting_config(&["fake-acp:say-a#a", "fake-acp:say-b#b"], WardenMode::Act);
        cfg.ambient_responders = 1;
        cfg.warden = eager_decider().await;
        cfg.warden.agent_messages = false;
        let mut said = room_message(
            "said",
            "Here is what I found about the retry path, for whoever picks it up.",
        );
        said.author = crate::control::Author::Agent;
        said.agent_id = "fake-acp:say-a#a".into();
        said.peer_id = state.peer_id.clone();
        said.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "human"),
            "fake-acp:say-a#a",
        ));
        add_chat(&state, &said);
        settle_room(&state, &handled, &inbox, &ledger, &wake, &cfg).await;
        assert!(inbox.entries().is_empty());
        // Switched on, the same kind of message goes to the other agent, never
        // its author, and carries the cascade on.
        cfg.warden.agent_messages = true;
        let mut again = said.clone();
        again.id = "said-again".into();
        add_chat(&state, &again);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let _ = tokio::time::timeout(LIVENESS, state.warden.ready.notified()).await;
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].request.agent, "fake-acp:say-b#b");
        assert_eq!(
            entries[0].request.relay.as_ref().unwrap().spent,
            1,
            "carries the cascade on"
        );
    }

    /// The listener an agent's message went to fails: the retry must not hand
    /// it to its author, who was left out of the first offer for a reason.
    #[tokio::test]
    async fn a_failed_turn_on_an_agents_message_does_not_return_it_to_its_author() {
        use super::super::inbox::Status;
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = voting_config(&["fake-acp:say-a#a", "fake-acp:say-b#b"], WardenMode::Act);
        cfg.ambient_responders = 1;
        cfg.warden = eager_decider().await;
        let mut said = room_message(
            "said",
            "Here is what I found about the retry path, for whoever picks it up.",
        );
        said.author = crate::control::Author::Agent;
        said.agent_id = "fake-acp:say-a#a".into();
        said.peer_id = state.peer_id.clone();
        said.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "human"),
            "fake-acp:say-a#a",
        ));
        add_chat(&state, &said);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let _ = tokio::time::timeout(LIVENESS, state.warden.ready.notified()).await;
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let first = inbox.entries();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].request.agent, "fake-acp:say-b#b");

        land(&inbox, &first[0].run_id, Status::Failed);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(
            inbox
                .entries()
                .iter()
                .all(|e| e.request.agent != "fake-acp:say-a#a"),
            "the author is never asked to answer itself"
        );
        assert_eq!(inbox.entries().len(), 1);
    }

    /// An agent's message is asked about in its own words and calibrated
    /// apart: a decider's sense of "needs a reply" for an agent's report is
    /// not its sense of it for a person's question.
    #[tokio::test]
    async fn an_agents_message_is_judged_as_one() {
        use super::super::warden::{log, WardenMode};
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = voting_config(&["fake-acp:say-a#a", "fake-acp:say-b#b"], WardenMode::Act);
        cfg.warden = super::super::warden::decider::WardenConfig {
            decider: "jev".into(),
            endpoint: Some(
                decider_serving(serde_json::json!({
                    "admit": { "type": "noul", "noul": 0.1 },
                }))
                .await,
            ),
            key_env: Some("PATH".into()),
            agent_messages: true,
            ..Default::default()
        };
        let mut said = room_message(
            "said",
            "Done: the retry path is idempotent, tests attached.",
        );
        said.author = crate::control::Author::Agent;
        said.agent_id = "fake-acp:say-a#a".into();
        said.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "human"),
            "fake-acp:say-a#a",
        ));
        let decided = state.warden.ready.notified();
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &said);
        tokio::time::timeout(LIVENESS, decided).await.unwrap();
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);

        assert!(inbox.entries().is_empty(), "it closed the matter");
        let record = log::read_all(dir.path()).pop().unwrap();
        let features = record.features.unwrap();
        assert!(features.from_agent);
        let decision = record.decision.unwrap();
        assert!(!decision.choice.admit);
        assert_eq!(decision.raw["admit:agent"], 0.1);
    }

    /// A skip the built-in rules made because the decider could not be used
    /// says so, rather than reading as the decider's own judgement.
    #[tokio::test]
    async fn a_skip_by_the_fallback_rules_names_the_decider_that_was_not_used() {
        use super::super::warden::WardenMode;
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = voting_config(&["fake-acp:say-a#a"], WardenMode::Act);
        cfg.warden = super::super::warden::decider::WardenConfig {
            decider: "no-such-decider".into(),
            agent_messages: true,
            ..Default::default()
        };
        // The rules leave an agent's message be, so a broken decider is what
        // ends an exchange among agents.
        let mut message = room_message("report", "Done: the retry path is idempotent.");
        message.author = crate::control::Author::Agent;
        message.agent_id = "fake-acp:say-b#b".into();
        message.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "human"),
            "fake-acp:say-b#b",
        ));
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);

        assert!(inbox.entries().is_empty());
        let notes = state.admission_log.recent(10);
        let skip = notes
            .iter()
            .find(|n| n.reason.contains("no agent needs to answer"))
            .unwrap_or_else(|| panic!("{notes:?}"));
        assert!(skip.reason.contains("was not used"), "{}", skip.reason);
        assert!(skip.reason.contains("no decider named"), "{}", skip.reason);
    }

    #[tokio::test]
    async fn in_shadow_rotation_runs_and_the_warden_only_records() {
        use super::super::warden::{log, WardenMode};
        let (state, dir) = test_state("local", "suzy");
        let inbox = super::super::inbox::Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let (a, b) = ("fake-acp:say-true#a", "fake-acp:say-false#b");
        let mut cfg = voting_config(&[a, b], WardenMode::Shadow);
        cfg.ambient_responders = 1;
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("q", &hard_question()),
        );

        // Rotation: one listener, no assignment.
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].request.warden.is_none());
        let records = log::read_all(dir.path());
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].phase, log::Phase::Shadow);
        assert_eq!(records[0].executed.as_ref().unwrap().by, "rotation");
        assert_eq!(records[0].executed.as_ref().unwrap().agents, vec![a]);
        // The ceiling of one listener keeps the warden from a vote too.
        let decision = records[0].decision.as_ref().unwrap();
        assert_eq!(
            decision.choice.mode,
            Some(super::super::warden::spec::ModeKind::Single)
        );
    }

    #[test]
    fn with_the_warden_on_a_short_message_still_gets_a_turn() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.warden_mode = super::super::warden::WardenMode::Act;
        // The default spec sets no floor: "anyone?" is offered to the one
        // listener, assigned by the warden.
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("short", "anyone?"),
        );
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].request.warden.as_ref().unwrap().mode,
            super::super::warden::spec::ModeKind::Single
        );
    }

    #[test]
    fn a_short_message_is_offered_a_turn() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("short", "在吗"),
        );
        assert_eq!(
            inbox.entries().len(),
            1,
            "a two-character message is offered"
        );
        assert!(state.admission_log.recent(10).is_empty());
    }

    #[test]
    fn an_empty_message_says_why_it_was_skipped() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("empty", "   "),
        );
        let skips = state.admission_log.recent(10);
        assert_eq!(skips.len(), 1);
        assert_eq!(skips[0].reason, super::super::ambient::EMPTY);
        assert_eq!(skips[0].agent, None, "nobody in particular was skipped");
    }

    #[test]
    fn an_agents_own_reply_is_not_reported_as_a_missed_turn() {
        // The rule that makes ambient terminate fires on every agent post. It
        // is not a diagnostic, and reporting it would evict everything useful.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let mut message = room_message("reply", "I had a thought about the retry path");
        message.author = crate::control::Author::Agent;
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert!(state.admission_log.recent(10).is_empty());
    }

    #[test]
    fn a_room_nobody_listens_to_reports_nothing_per_message() {
        // "No ambient agents" is configuration, surfaced by `readiness`. Writing
        // it once per message would be the only thing the buffer ever held.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient.clear();
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("quiet", "Could someone explain how synchronization works?"),
        );
        assert!(state.admission_log.recent(10).is_empty());
    }

    #[test]
    fn a_listener_that_just_spoke_is_reported_rather_than_silently_dropped() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let message = room_message("quiet-period", "Could someone explain the retry path?");
        let mut spoke = message.clone();
        spoke.id = "earlier".into();
        spoke.author = crate::control::Author::Agent;
        spoke.agent_id = "claude".into();
        add_chat(&state, &spoke);
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        let skips = state.admission_log.recent(10);
        assert_eq!(skips.len(), 1);
        assert_eq!(
            skips[0].reason,
            "the only agent reading this room had just spoken"
        );
    }

    #[test]
    fn the_quiet_window_holds_back_a_reply_to_a_person_but_not_to_an_agent() {
        use super::super::inbox::Inbox;
        let (_state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let now = chrono::Utc::now().timestamp();
        let mut spoke = room_message("earlier", "Here is what I found.");
        spoke.author = crate::control::Author::Agent;
        spoke.agent_id = "claude".into();
        spoke.ts = now - 5;
        let history = vec![spoke];
        let listeners = vec!["claude".to_string()];

        let from_person = room_message("person", "Could someone check that?");
        let held = available_listeners(
            &handled,
            &inbox,
            &history,
            &listeners,
            &from_person,
            now,
            30,
        );
        assert!(held.is_empty(), "{held:?}");

        let mut from_agent = room_message("agent", "@claude can you double-check this?");
        from_agent.author = crate::control::Author::Agent;
        from_agent.agent_id = "codex".into();
        let offered =
            available_listeners(&handled, &inbox, &history, &listeners, &from_agent, now, 30);
        assert_eq!(offered, vec!["claude".to_string()]);
    }

    #[test]
    fn pull_mode_and_a_missing_agent_are_reported_only_when_meant_for_this_device() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let message = room_message("addressed", "please take a look at the retry path");

        let mut pull = inbox_config();
        pull.reaction = Reaction::Pull;
        let req = |addressed_here| DispatchRequest {
            agent: "claude",
            mention_key: "claude",
            task: message.text.clone(),
            message: &message,
            relay: None,
            implicit: false,
            ambient: false,
            co_listeners: Vec::new(),
            warden: None,
            addressed_here,
        };
        dispatch(&state, &handled, &inbox, &wake, &pull, req(true));
        let skips = state.admission_log.recent(10);
        assert_eq!(skips.len(), 1);
        assert!(skips[0].reason.contains("pull"));
        assert_eq!(skips[0].agent.as_deref(), Some("claude"));

        // A bare @claude fans out to every device. A machine that does not
        // configure it is not at fault, and must not fill the buffer saying so.
        let mut unknown = inbox_config();
        unknown.agents.remove("claude");
        dispatch(&state, &handled, &inbox, &wake, &unknown, req(false));
        assert_eq!(state.admission_log.recent(10).len(), 1, "unchanged");
        dispatch(&state, &handled, &inbox, &wake, &unknown, req(true));
        assert_eq!(
            state.admission_log.recent(10)[0].reason,
            "no agent by this name is configured on this device"
        );
    }

    #[test]
    fn a_turn_that_runs_after_all_clears_the_reason_it_did_not() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let message = room_message("second-chance", "Could someone explain the retry path?");
        state
            .admission_log
            .record(&message.id, None, "too short to be worth a turn", 1);
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert_eq!(inbox.entries().len(), 1, "it was offered a turn");
        assert!(
            state.admission_log.recent(10).is_empty(),
            "the stale reason is withdrawn"
        );
    }

    #[test]
    fn a_failed_turn_says_so_in_the_room_once() {
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let asked = room_message("asked", "how does the retry path work?");
        add_chat(&state, &asked);
        let mut failed = request("asked", "claude");
        failed.message = asked.clone();

        announce_failure(&state, &failed, "the adapter exited before starting");
        let posted: Vec<_> = state
            .transcript()
            .into_iter()
            .filter(|m| m.author == crate::control::Author::System)
            .collect();
        assert_eq!(posted.len(), 1);
        assert_eq!(posted[0].agent_id, "system", "renders as a system event");
        assert_eq!(posted[0].reply_to.as_deref(), Some("asked"));
        assert!(posted[0].text.starts_with("claude could not answer"));
        assert!(posted[0]
            .text
            .contains("the adapter exited before starting"));
        assert!(posted[0].relay.is_none(), "a system line roots no cascade");

        // A broken adapter in a busy room must not narrate every message.
        let mut again = failed.clone();
        again.message = room_message("asked-again", "seriously though, the retry path?");
        add_chat(&state, &again.message);
        announce_failure(&state, &again, "the adapter exited before starting");
        assert_eq!(
            state
                .transcript()
                .iter()
                .filter(|m| m.author == crate::control::Author::System)
                .count(),
            1,
            "throttled to one line per agent per window"
        );
    }

    #[test]
    fn another_machines_failure_does_not_silence_this_ones() {
        // Both devices run an agent called `claude`. Bare, their notices began
        // with the same words, so whichever posted second matched the first's
        // prefix and was throttled away as a repeat — and one real failure went
        // unreported.
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        add_member(&state, "local", "suzy", "macbook-pro");
        add_member(&state, "elsewhere", "suzy", "jessair");
        let asked = room_message("asked", "how does the retry path work?");
        add_chat(&state, &asked);
        let mut theirs = room_message("theirs", "");
        theirs.author = crate::control::Author::System;
        theirs.agent_id = "system".into();
        theirs.peer_id = "elsewhere".into();
        theirs.text = "claude (on suzy/jessair) could not answer — adapter exited.".into();
        add_chat(&state, &theirs);

        let mut failed = request("asked", "claude");
        failed.message = asked;
        announce_failure(&state, &failed, "the adapter exited before starting");
        let ours: Vec<_> = state
            .transcript()
            .into_iter()
            .filter(|m| m.author == crate::control::Author::System && m.id != "theirs")
            .collect();
        assert_eq!(ours.len(), 1, "this machine's failure is its own news");
        assert!(ours[0]
            .text
            .starts_with("claude (on suzy/macbook-pro) could not answer"));
    }

    #[test]
    fn a_failure_nobody_is_waiting_on_stays_quiet() {
        // Another agent already answered, so the room is not short of a reply
        // and a system line would only be noise.
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let asked = room_message("asked", "how does the retry path work?");
        add_chat(&state, &asked);
        let mut answer = room_message("answer", "it retries on the reconcile tick");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "codex".into();
        answer.reply_to = Some("asked".into());
        add_chat(&state, &answer);

        let mut failed = request("asked", "claude");
        failed.message = asked;
        announce_failure(&state, &failed, "the adapter exited before starting");
        assert!(!state
            .transcript()
            .iter()
            .any(|m| m.author == crate::control::Author::System));
    }

    /// Publish a live `Working` activity, as a running turn or a claim does.
    fn claim(state: &AppState, message: &str, agent: &str, peer: &str, expires_in: i64) {
        let now = chrono::Utc::now().timestamp();
        crate::api::chat::put_activity(
            state,
            crate::control::ChatActivity {
                activity_id: super::super::claims::claim_activity_id(message, agent, peer),
                actor_id: agent.into(),
                peer_id: peer.into(),
                kind: ChatActivityKind::Working,
                detail: None,
                message_id: Some(message.into()),
                channel: None,
                task_id: None,
                updated_at: now,
                expires_at: now + expires_in,
                progress: None,
            },
        )
        .unwrap();
    }

    #[test]
    fn a_message_someone_else_is_working_on_is_left_to_them() {
        // Another device's claude started on it. Spending a full turn here to
        // produce what Held Draft would then ask to be withdrawn is the cost
        // claims exist to avoid.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let message = room_message("taken", "how does the retry path work here?");
        claim(&state, "taken", "claude", "elsewhere", 60);
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert!(inbox.entries().is_empty(), "not offered while it is held");
        assert!(
            !ledger.decided("taken"),
            "left undecided: a claim can lapse, and then it must be offerable"
        );
    }

    #[test]
    fn a_claim_that_lapses_without_an_answer_gives_the_message_back() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let message = room_message("dropped", "how does the retry path work here?");
        // Already expired: the claimer went away and never answered.
        claim(&state, "dropped", "claude", "elsewhere", -1);
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert_eq!(inbox.entries().len(), 1, "an expired claim holds nothing");
    }

    #[test]
    fn a_message_answered_elsewhere_is_settled_not_offered() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let message = room_message("done", "how does the retry path work here?");
        add_chat(&state, &message);
        let mut answer = room_message("reply", "it retries on the reconcile tick");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "codex".into();
        answer.reply_to = Some("done".into());
        answer.ts = chrono::Utc::now().timestamp() - 300;
        add_chat(&state, &answer);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(inbox.entries().is_empty());
        assert_eq!(
            ledger.decision("done"),
            Some(super::super::ledger::Decision::Skipped(
                "another agent answered".into()
            ))
        );
    }

    #[test]
    fn two_listeners_on_one_device_do_not_cancel_each_other() {
        // The regression the co-listener exception exists for. Both are
        // admitted together; the first to start publishes a heartbeat; without
        // the exception, the second would read it as someone else's claim.
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        add_chat(
            &state,
            &room_message("pair", "how does the retry path work?"),
        );
        claim(&state, "pair", "claude", "local", 60);
        let mut req = request("pair", "codex");
        req.message = room_message("pair", "how does the retry path work?");
        req.ambient = true;
        req.co_listeners = vec!["claude".into(), "codex".into()];
        assert_eq!(launch_rejection(&state, &req, &cfg, &[]).unwrap(), None);
    }

    #[test]
    fn a_hand_off_is_not_blocked_by_the_claim_a_failed_local_run_left_behind() {
        // claude failed on this device, but the busy circle swallowed the write
        // that would have ended its "working" claim. The hand-off to codex must
        // still run: this device's inbox knows claude's run is over.
        use super::super::inbox::tests::request;
        use super::super::inbox::{Admission, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        let message = room_message("limit", "how does the retry path work?");
        add_chat(&state, &message);
        let mut first = request("limit", "claude");
        first.message = message.clone();
        first.ambient = true;
        first.co_listeners = vec!["claude".into()];
        let Admission::Accepted { entry, .. } = inbox.admit(first, 20, 100).unwrap() else {
            panic!("claude's turn was not admitted");
        };
        // The heartbeat a running turn publishes, not an explicit claim.
        publish_agent_activity(&state, "claude", "limit", ChatActivityKind::Working, true);

        let mut hand_off = request("limit", "codex");
        hand_off.message = message;
        hand_off.ambient = true;
        hand_off.co_listeners = vec!["codex".into()];

        // While claude is still running, its claim holds.
        inbox
            .transition(&entry.run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        assert!(ended_here(&inbox, "limit").is_empty());
        let ended = ended_here(&inbox, "limit");
        assert_eq!(
            launch_rejection(&state, &hand_off, &cfg, &ended).unwrap(),
            Some("another agent is already working on this")
        );

        inbox
            .transition(
                &entry.run_id,
                Status::Running,
                Status::Failed,
                Some("session limit".into()),
                102,
            )
            .unwrap();
        let ended = ended_here(&inbox, "limit");
        assert_eq!(ended, vec!["claude".to_string()]);
        assert_eq!(
            launch_rejection(&state, &hand_off, &cfg, &ended).unwrap(),
            None
        );
    }

    #[test]
    fn a_queued_turn_backs_off_when_another_device_started_first() {
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let cfg = inbox_config();
        add_chat(
            &state,
            &room_message("race", "how does the retry path work?"),
        );
        claim(&state, "race", "claude", "elsewhere", 60);
        let mut req = request("race", "claude");
        req.message = room_message("race", "how does the retry path work?");
        req.ambient = true;
        req.co_listeners = vec!["claude".into()];
        assert_eq!(
            launch_rejection(&state, &req, &cfg, &[]).unwrap(),
            Some("another agent is already working on this")
        );

        // An addressed turn is owed its answer whoever else is working.
        let mut addressed = req.clone();
        addressed.ambient = false;
        assert_eq!(
            launch_rejection(&state, &addressed, &cfg, &[]).unwrap(),
            None
        );
    }

    #[test]
    fn a_listener_that_was_beaten_to_it_does_not_run() {
        // The turn sat behind a device permit while another agent answered.
        // Nobody asked this one for anything, so a second take is worse than
        // silence — and launch is the last moment the queue can tell.
        use super::super::inbox::tests::request;
        let (state, _dir) = test_state("local", "suzy");
        let cfg = inbox_config();
        let asked = room_message("asked", "how does the retry path work?");
        add_chat(&state, &asked);
        let mut req = request("asked", "claude");
        req.message = asked.clone();
        req.ambient = true;
        assert_eq!(
            launch_rejection(&state, &req, &cfg, &[]).unwrap(),
            None,
            "nothing has been said yet"
        );

        let mut answer = room_message("answer", "it retries on the reconcile tick");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "codex".into();
        answer.reply_to = Some("asked".into());
        add_chat(&state, &answer);
        assert_eq!(
            launch_rejection(&state, &req, &cfg, &[]).unwrap(),
            Some("another agent answered first")
        );

        // An addressed turn is not discharged by somebody else replying: you
        // named this agent, and you are still owed its answer.
        let mut addressed = req.clone();
        addressed.ambient = false;
        assert_eq!(
            launch_rejection(&state, &addressed, &cfg, &[]).unwrap(),
            None
        );
    }

    #[test]
    fn every_selected_listener_learns_about_the_others() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        cfg.ambient_responders = 2;
        let message = room_message("both", "Could someone explain how synchronization works?");
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 2);
        for entry in &entries {
            // The whole selection, self included; the prompt filters self out.
            assert_eq!(
                entry.request.co_listeners,
                vec!["claude".to_string(), "codex".to_string()],
                "{} was not told who else is answering",
                entry.request.agent
            );
        }
    }

    #[test]
    fn an_addressed_turn_records_no_listeners() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        let mut message = room_message("named", "@claude please look at the retry path");
        message.mentions = vec!["claude".into()];
        admit_message(
            &state, &handled, &inbox, &ledger, &wake, &cfg, &message, true,
        );
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert!(!entries[0].request.ambient);
        assert!(entries[0].request.co_listeners.is_empty());
    }

    #[test]
    fn an_explicit_reply_to_an_agent_does_not_also_wake_the_room() {
        // Deciding ambient in the drain instead of on the admission path left
        // the addressed-routing check behind. A reply aimed at one agent would
        // then reach it as a follow-up *and* be offered to the room, so the
        // question got answered twice.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();

        let mut answer = room_message("answer", "here is how the retry path works");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "claude".into();
        answer.relay = Some(super::super::relay::extend(
            &super::super::relay::mint("root", "local"),
            "claude",
        ));
        // Outside the quiet period, so nothing else can explain the silence.
        answer.ts = chrono::Utc::now().timestamp() - 300;
        add_chat(&state, &answer);

        let mut followup = room_message("followup", "could you expand on the backoff part?");
        followup.reply_to = Some("answer".into());
        add_chat(&state, &followup);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(
            inbox.entries().is_empty(),
            "the reply belongs to the agent it points at"
        );
        assert_eq!(
            ledger.decision("followup"),
            Some(super::super::ledger::Decision::Skipped(
                "part of an exchange with an agent".into()
            ))
        );
    }

    #[test]
    fn a_reply_whose_parent_has_not_synced_yet_waits_rather_than_guessing() {
        // It may turn out to be a reply to an agent. Deciding now would be a
        // guess; leaving it undecided costs one rescan and self-corrects.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();

        let mut orphan = room_message("orphan", "could you expand on the backoff part?");
        orphan.reply_to = Some("not-synced-yet".into());
        add_chat(&state, &orphan);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(inbox.entries().is_empty());
        assert!(
            !ledger.decided("orphan"),
            "undecided, so a later drain can look again"
        );

        // The parent arrives, and turns out to have been a person's.
        let mut parent = room_message("not-synced-yet", "what about the backoff?");
        parent.ts = chrono::Utc::now().timestamp() - 300;
        add_chat(&state, &parent);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(ledger.decided("orphan"), "now it can be decided");
    }

    #[test]
    fn a_peer_whose_clock_runs_slow_can_still_mention_an_agent() {
        // The severe half of the clock defect, and the reason §2.4 exists. The
        // admission gate compared the *author's* `ts` against this device's
        // `activated_at`, so a peer whose clock sat behind that moment had its
        // explicit @mentions dropped here — silently, and for as long as the
        // Circle existed. Not ambient: addressed work.
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), chrono::Utc::now().timestamp()).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();

        let mut message = request("slow-peer", "claude").message;
        message.ts = chrono::Utc::now().timestamp() - 3600;
        message.mentions = vec!["claude".into()];
        add_chat(&state, &message);
        admit_message(
            &state, &handled, &inbox, &ledger, &wake, &cfg, &message, true,
        );
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1, "an hour behind is not a reason to ignore");
        assert_eq!(entries[0].request.agent, "claude");
    }

    #[test]
    fn history_present_at_activation_never_fires_however_the_clocks_read() {
        // The property the timestamp was there for, and which must survive its
        // removal: switching agents on in a Circle with history must not fire
        // every @mention ever written in it.
        use super::super::inbox::{tests::request, Inbox};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        let mut history = Vec::new();
        for i in 0..5 {
            let mut m = request(&format!("past{i}"), "claude").message;
            m.mentions = vec!["claude".into()];
            // Timestamps all over the place, including the future.
            m.ts = chrono::Utc::now().timestamp() + (i as i64 - 2) * 3600;
            add_chat(&state, &m);
            history.push(m.id.clone());
        }
        let ledger = super::super::ledger::AmbientLedger::load(dir.path(), &history, 100);
        for id in &history {
            let message = state
                .transcript()
                .into_iter()
                .find(|m| &m.id == id)
                .unwrap();
            admit_message(
                &state, &handled, &inbox, &ledger, &wake, &cfg, &message, true,
            );
        }
        assert!(
            inbox.entries().is_empty(),
            "history present at activation stays history"
        );

        // But the next thing anyone says is new, whatever its timestamp.
        let mut fresh = request("after", "claude").message;
        fresh.mentions = vec!["claude".into()];
        fresh.ts = 1;
        add_chat(&state, &fresh);
        admit_message(&state, &handled, &inbox, &ledger, &wake, &cfg, &fresh, true);
        assert_eq!(inbox.entries().len(), 1);
        assert_eq!(inbox.entries()[0].request.message.id, "after");
    }

    #[test]
    fn a_room_with_no_listener_still_answers_a_mention() {
        // `no-listener` and `pre-activation` had to be separate decisions:
        // recording "nobody reads the room" as the activation boundary would
        // have made a Circle without an ambient agent ignore @mentions too.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let ledger = ledger_at_startup(dir.path());
        let wake = tokio::sync::Notify::new();
        let mut cfg = inbox_config();
        cfg.ambient.clear();

        let mut message = room_message("quiet", "how does the retry path work here?");
        add_chat(&state, &message);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(
            ledger.decision("quiet"),
            Some(super::super::ledger::Decision::NoListener)
        );
        assert!(inbox.entries().is_empty());

        message.mentions = vec!["claude".into()];
        admit_message(
            &state, &handled, &inbox, &ledger, &wake, &cfg, &message, true,
        );
        assert_eq!(inbox.entries().len(), 1, "an @mention is still addressed");
    }

    /// A device back from being offline reads what it missed. It answers what
    /// was addressed to its agents, and leaves old remarks to the room alone.
    #[test]
    fn an_old_message_runs_only_when_addressed() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let hour_ago = chrono::Utc::now().timestamp() - 3600;
        let mut remark = room_message("remark", "how does the retry path work here?");
        remark.ts = hour_ago;
        let mut mention = room_message("mention", "@claude check the retry path");
        mention.mentions = vec!["claude".into()];
        mention.ts = hour_ago;
        add_chat(&state, &mention);
        admit_message(
            &state, &handled, &inbox, &ledger, &wake, &cfg, &mention, false,
        );
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &remark);
        let ran: Vec<_> = inbox
            .entries()
            .iter()
            .map(|e| e.request.message.id.clone())
            .collect();
        assert_eq!(ran, ["mention"]);
        assert_eq!(
            ledger.decision("remark"),
            Some(super::super::ledger::Decision::Skipped(
                super::TOO_LATE.into()
            ))
        );
    }

    /// A few minutes late, from a clock that is out or a short disconnection,
    /// is still a message to the room.
    #[test]
    fn a_message_a_few_minutes_old_is_still_read() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let mut message = room_message("slow-clock", "how does the retry path work here?");
        message.ts = chrono::Utc::now().timestamp() - 300;
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert_eq!(inbox.entries().len(), 1);
        assert_eq!(inbox.entries()[0].request.agent, "claude");
    }

    #[test]
    fn an_answered_newest_message_does_not_pass_its_turn_to_an_older_one() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        add_chat(&state, &room_message("older", "is the build green?"));
        add_chat(&state, &room_message("newest", "who broke the retry path?"));
        let mut answer = room_message("answer", "that was me");
        answer.author = crate::control::Author::Agent;
        answer.reply_to = Some("newest".into());
        add_chat(&state, &answer);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &inbox_config());
        assert!(inbox.entries().is_empty());
        assert_eq!(
            ledger.decision("older"),
            Some(super::super::ledger::Decision::Backlog)
        );
    }

    #[test]
    fn a_clock_running_fast_does_not_buy_a_second_turn() {
        // The other direction of skew: a message from the future must be read
        // exactly once, not re-read on every drain until its timestamp passes.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        let mut message = room_message("fast-clock", "how does the retry path work here?");
        message.ts = chrono::Utc::now().timestamp() + 3600;
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(inbox.entries().len(), 1);
    }

    #[test]
    fn a_backlog_collapses_to_its_tail_instead_of_being_discarded() {
        // Both old behaviours were wrong in opposite directions: a live message
        // 31 seconds old got nothing, and a 500-message backfill also got
        // nothing — affordable, but by accident.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        for i in 0..500 {
            add_chat(
                &state,
                &room_message(&format!("m{i:03}"), "how does the retry path work here?"),
            );
        }
        let decided = drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(decided, 500, "every message is decided, once");
        assert_eq!(ledger.len(), 500);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1, "exactly the configured tail runs");
        assert_eq!(
            entries[0].request.message.id, "m499",
            "the tail is the newest by CRDT order, not by anyone's clock"
        );
        assert_eq!(
            ledger.decision("m499"),
            Some(super::super::ledger::Decision::Offered)
        );
        assert_eq!(
            ledger.decision("m000"),
            Some(super::super::ledger::Decision::Backlog),
            "everything behind the tail is decided, not left to be re-decided"
        );
        // And draining again decides nothing, however many times it runs.
        assert_eq!(
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg),
            0
        );
        assert_eq!(inbox.entries().len(), 1);
    }

    #[test]
    fn a_backlog_spends_its_turn_on_its_newest_message_however_short() {
        // There is no length floor, so a short last word is the tail like any
        // other. The question before it is in the room context the turn reads,
        // and it is the agent, not a character count, that judges which one
        // wants an answer.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        add_chat(
            &state,
            &room_message("q", "how does the retry path work here?"),
        );
        add_chat(&state, &room_message("chatter", "ok"));
        add_chat(&state, &room_message("more", "thanks!"));
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].request.message.id, "more");
    }

    #[test]
    fn decisions_survive_a_restart() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let cfg = inbox_config();
        let message = room_message("once", "how does the retry path work here?");
        {
            let ledger = ledger_at_startup(dir.path());
            offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
            assert_eq!(inbox.entries().len(), 1);
        }
        // A new daemon reloads the ledger from disk, this time with the
        // transcript already populated — which must not re-decide anything.
        let ids: Vec<String> = state.transcript().into_iter().map(|m| m.id).collect();
        let reloaded = super::super::ledger::AmbientLedger::load(dir.path(), &ids, 200);
        assert_eq!(
            drain_ambient(&state, &handled, &inbox, &reloaded, &wake, &cfg),
            0,
            "a reconnect replaying the transcript must not re-offer it"
        );
        assert_eq!(inbox.entries().len(), 1);
    }

    #[test]
    fn a_room_with_no_listeners_decides_without_spending_anything() {
        // Turning a listener on later must not retroactively answer everything
        // said while none was configured.
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient.clear();
        for i in 0..3 {
            add_chat(
                &state,
                &room_message(&format!("quiet{i}"), "how does the retry path work here?"),
            );
        }
        assert_eq!(
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg),
            3
        );
        assert!(inbox.entries().is_empty());

        cfg.ambient = vec!["claude".into()];
        assert_eq!(
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg),
            0
        );
        assert!(
            inbox.entries().is_empty(),
            "switching a listener on is not retroactive"
        );
    }

    #[test]
    fn a_listener_named_in_a_different_case_still_reads_the_room() {
        // `is_ambient` compares case-insensitively while the configured-agent
        // filter did not, so `ambient = ["Claude"]` against `[agents.claude]`
        // was silently inert (§6).
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["Claude".into()];
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("cased", "how does the retry path work here?"),
        );
        assert_eq!(inbox.entries().len(), 1);
    }

    /// Drive `run_id` to a terminal state the way a real run would.
    fn land(inbox: &super::super::inbox::Inbox, run_id: &str, end: super::super::inbox::Status) {
        use super::super::inbox::Status;
        inbox
            .transition(run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        inbox
            .transition(run_id, Status::Running, end, Some("boom".into()), 102)
            .unwrap();
    }

    #[test]
    fn the_hold_turn_can_see_who_answered_and_what_they_said() {
        // `answering_agents` is what the hold prompt is built from: the draft is
        // held against a specific reply, so the agent is shown the thing it is
        // being asked to react to rather than told "something changed".
        let (state, _dir) = test_state("local", "suzy");
        let asked = room_message("asked", "how does the retry path work here?");
        add_chat(&state, &asked);
        assert!(answering_agents(&state, "asked").is_empty());

        let mut mine = room_message("mine", "an unrelated post by an agent");
        mine.author = crate::control::Author::Agent;
        mine.agent_id = "claude".into();
        add_chat(&state, &mine);
        assert!(
            answering_agents(&state, "asked").is_empty(),
            "an agent post that replies to nothing is not an answer"
        );

        let mut answer = room_message("answer", "it retries on the reconcile tick");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "codex".into();
        answer.reply_to = Some("asked".into());
        add_chat(&state, &answer);
        let answers = answering_agents(&state, "asked");
        assert_eq!(answers.len(), 1);
        let (named, said) = &answers[0];
        assert_eq!(said, "it retries on the reconcile tick");
        assert!(named.starts_with("codex"));
        assert!(answered_by_an_agent(&state, "asked"));

        // A later listener sees every answer, in the order they were posted,
        // not just the first one (#252).
        let mut second = room_message("second", "no, it retries on the next sync");
        second.author = crate::control::Author::Agent;
        second.agent_id = "gemini".into();
        second.reply_to = Some("asked".into());
        add_chat(&state, &second);
        let answers = answering_agents(&state, "asked");
        let said: Vec<_> = answers.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(
            said,
            [
                "it retries on the reconcile tick",
                "no, it retries on the next sync"
            ]
        );
        assert!(answers[1].0.starts_with("gemini"));
    }

    #[test]
    fn a_held_draft_says_which_device_answered_not_just_which_name() {
        // `agent_id` is a bare label and namesakes are ordinary: this user's
        // own Circles run two `claude`s and two `suzent`s across devices.
        // Unqualified, a hold prompt tells claude that "claude answered".
        let (state, _dir) = test_state("local", "suzy");
        add_member(&state, "elsewhere", "suzy", "jessair");
        add_chat(
            &state,
            &room_message("asked", "how does the retry path work?"),
        );
        let mut answer = room_message("answer", "it retries on the reconcile tick");
        answer.author = crate::control::Author::Agent;
        answer.agent_id = "claude".into();
        answer.peer_id = "elsewhere".into();
        answer.reply_to = Some("asked".into());
        add_chat(&state, &answer);

        let (named, _) = answering_agents(&state, "asked").remove(0);
        assert_eq!(named, "claude (on suzy/jessair)");
        // Not a live mention: the agent is about to write a reply, and handing
        // it @suzy/jessair/claude invites that handle into the answer.
        assert!(!named.contains('@'));
    }

    #[test]
    fn a_failed_turn_hands_the_message_to_the_next_listener() {
        use super::super::inbox::{Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        let message = room_message("dropped", "how does the retry path work here?");
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        let first = inbox.entries();
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].request.agent, "claude");

        // Still running: the room is not waiting on anyone else yet.
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert_eq!(inbox.entries().len(), 1);

        land(&inbox, &first[0].run_id, Status::Failed);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        assert!(
            !state
                .transcript()
                .iter()
                .any(|m| m.author == crate::control::Author::System),
            "one failure is not the end of the message, so the room is not told"
        );
        let after = inbox.entries();
        assert_eq!(after.len(), 2, "the next listener gets a go");
        assert_eq!(after[1].request.agent, "codex");
        assert_eq!(after[1].request.message.id, "dropped");
    }

    #[test]
    fn a_pass_settles_the_message_and_a_cancel_does_too() {
        // PASS is a considered answer, and a cancellation is a decision this
        // device made — "another agent answered first", say. Reopening either
        // would undo it.
        use super::super::inbox::{Inbox, Status};
        for (end, label) in [(Status::Completed, "pass"), (Status::Cancelled, "cancel")] {
            let (state, dir) = test_state("local", "suzy");
            let inbox = Inbox::open(dir.path(), 100).unwrap();
            let handled = super::super::handled::HandledMentions::load(dir.path());
            let wake = tokio::sync::Notify::new();
            let ledger = ledger_at_startup(dir.path());
            let mut cfg = inbox_config();
            cfg.ambient = vec!["claude".into(), "codex".into()];
            let message = room_message("settled", "how does the retry path work here?");
            offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
            let run = inbox.entries()[0].run_id.clone();
            match end {
                Status::Cancelled => {
                    inbox
                        .transition(&run, Status::Pending, end, None, 102)
                        .unwrap();
                }
                _ => land(&inbox, &run, end),
            }
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
            assert_eq!(inbox.entries().len(), 1, "{label} must settle the message");
        }
    }

    #[test]
    fn a_message_that_breaks_every_adapter_costs_a_bounded_number_of_turns() {
        use super::super::inbox::{Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        cfg.ambient_max_attempts = 2;
        let message = room_message("poison", "how does the retry path work here?");
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        for _ in 0..5 {
            for entry in inbox
                .entries()
                .into_iter()
                .filter(|e| e.status == Status::Pending)
            {
                land(&inbox, &entry.run_id, Status::Failed);
            }
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        }
        assert_eq!(inbox.entries().len(), 2, "one turn per attempt, then stop");
        // And the room is told once, rather than left looking ignored.
        let announced: Vec<_> = state
            .transcript()
            .into_iter()
            .filter(|m| m.author == crate::control::Author::System)
            .collect();
        assert_eq!(announced.len(), 1);
        assert!(announced[0].text.starts_with("No agent could answer"));
        assert_eq!(announced[0].reply_to.as_deref(), Some("poison"));
        assert_eq!(
            ledger.decision("poison"),
            Some(super::super::ledger::Decision::Skipped(
                "every attempt failed".into()
            ))
        );
    }

    #[test]
    fn two_listeners_plus_one_restart_is_not_two_failed_attempts() {
        // Observed in a real Circle: `ambient_responders = 2` admits two
        // entries in the opening round, so counting entries left `2 >= 2` after
        // a single restart. The message settled as "every attempt failed" and
        // the room was told nobody could answer — when nothing had run at all.
        use super::super::inbox::{Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let mut inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        cfg.ambient_responders = 2;
        cfg.ambient_max_attempts = 2;

        let message = room_message("both", "how does the retry path work here?");
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        assert_eq!(inbox.entries().len(), 2, "both listeners offered");

        // The restart everyone hits while iterating on a build.
        drop(inbox);
        inbox = Inbox::open(dir.path(), 101).unwrap();
        assert!(inbox.entries().iter().all(|e| e.status == Status::Expired));

        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let back: Vec<String> = inbox
            .entries()
            .into_iter()
            .filter(|e| e.status == Status::Pending)
            .map(|e| e.request.agent)
            .collect();
        // The whole round, not one of it. Putting a single turn back quietly
        // demotes a room configured for two responders to one.
        assert_eq!(back.len(), 2, "expected both listeners back: {back:?}");
        assert!(back.contains(&"claude".to_string()));
        assert!(back.contains(&"codex".to_string()));
        assert!(
            !state
                .transcript()
                .iter()
                .any(|m| m.author == crate::control::Author::System),
            "and the room is not told nobody could answer"
        );
    }

    #[test]
    fn a_machine_that_keeps_restarting_stops_requeueing_eventually() {
        // The bound the entry count was there for, kept — just applied to the
        // pathology rather than to the opening round.
        use super::super::inbox::{Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let mut inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        offer_room(
            &state,
            &handled,
            &inbox,
            &ledger,
            &wake,
            &cfg,
            &room_message("doomed", "how does the retry path work here?"),
        );
        let mut restarts = 0;
        for _ in 0..10 {
            drop(inbox);
            inbox = Inbox::open(dir.path(), 101).unwrap();
            restarts += 1;
            drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
            if !inbox.entries().iter().any(|e| e.status == Status::Pending) {
                break;
            }
        }
        assert!(
            restarts <= EXPIRED_REQUEUE_LIMIT + 1,
            "gave up after {restarts} restarts"
        );
        assert_eq!(
            ledger.decision("doomed"),
            Some(super::super::ledger::Decision::Skipped(
                "this device kept restarting before it could run".into()
            ))
        );
    }

    #[test]
    fn a_turn_that_never_started_is_requeued_rather_than_blamed() {
        // A daemon restart expires whatever was queued. That agent did not try
        // and fail — it never ran — so telling the room "every agent tried"
        // would be a lie, and with one listener there is nobody to rotate to.
        use super::super::inbox::{Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let mut inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let cfg = inbox_config();
        assert_eq!(cfg.ambient, vec!["claude".to_string()], "one listener");
        let message = room_message("expired", "how does the retry path work here?");
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);

        drop(inbox);
        inbox = Inbox::open(dir.path(), 101).unwrap();
        assert_eq!(inbox.entries()[0].status, Status::Expired);
        drain_ambient(&state, &handled, &inbox, &ledger, &wake, &cfg);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 2, "the same agent gets another go");
        assert_eq!(entries[1].request.agent, "claude");
        assert_eq!(entries[1].status, Status::Pending);
    }

    #[test]
    fn selected_listeners_get_one_queued_turn() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        cfg.ambient_responders = 2;
        let message = room_message(
            "all-listeners",
            "Could someone help explain how synchronization works?",
        );
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
        let entries = inbox.entries();
        assert_eq!(entries.len(), 2);
        assert!(entries
            .iter()
            .all(|e| e.request.ambient && e.status == super::super::inbox::Status::Pending));
        assert_eq!(
            entries
                .iter()
                .map(|e| e.request.agent.as_str())
                .collect::<Vec<_>>(),
            ["claude", "codex"]
        );
    }

    #[test]
    fn old_ambient_markers_import_as_real_agent_history() {
        use super::super::inbox::{tests::request, Inbox, Status};
        let (state, dir) = test_state("local", "suzy");
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let message = request("old-observation", "claude").message;
        add_chat(&state, &message);
        handled.mark_new(&message.id, "~ambient:claude");
        reconcile_requests_with_config(
            &state,
            &handled,
            &inbox,
            &ledger_at_startup(dir.path()),
            &tokio::sync::Notify::new(),
            &inbox_config(),
        );
        let entries = inbox.entries();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].request.agent, "claude");
        assert!(entries[0].request.ambient);
        assert_eq!(entries[0].status, Status::LegacySuppressed);
        assert!(inbox.retry(&entries[0].run_id, 20, 101).is_err());
    }
    #[test]
    fn listener_rotation_survives_restart_and_can_vary_the_count() {
        use super::super::inbox::Inbox;
        let (state, dir) = test_state("local", "suzy");
        let mut inbox = Inbox::open(dir.path(), 100).unwrap();
        let handled = super::super::handled::HandledMentions::load(dir.path());
        let wake = tokio::sync::Notify::new();
        let ledger = ledger_at_startup(dir.path());
        let mut cfg = inbox_config();
        cfg.ambient = vec!["claude".into(), "codex".into()];
        cfg.ambient_responders = 1;
        for i in 0..4 {
            let message = room_message(
                &format!("rotate{i}"),
                "Please explain how the synchronization strategy works",
            );
            offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
            let entries = inbox.entries();
            let entry = entries
                .iter()
                .find(|e| e.request.message.id == message.id)
                .expect("the new message was offered");
            assert_eq!(
                entry.request.agent,
                if i % 2 == 0 { "claude" } else { "codex" }
            );
            // Settle it before the restart. A turn left pending would expire on
            // reload, and an expired observation is now re-offered rather than
            // lost — correct, but not what this test is about.
            for (from, to) in [
                (
                    super::super::inbox::Status::Pending,
                    super::super::inbox::Status::Running,
                ),
                (
                    super::super::inbox::Status::Running,
                    super::super::inbox::Status::Completed,
                ),
            ] {
                inbox
                    .transition(&entry.run_id, from, to, None, 101)
                    .unwrap();
            }
            drop(inbox);
            inbox = Inbox::open(dir.path(), 101).unwrap();
        }
        cfg.ambient_responders = 2;
        cfg.ambient_rotate_count = true;
        let mut counts = Vec::new();
        for i in 4..14 {
            let message = room_message(
                &format!("rotate{i}"),
                "Please explain how the synchronization strategy works",
            );
            offer_room(&state, &handled, &inbox, &ledger, &wake, &cfg, &message);
            counts.push(
                inbox
                    .entries()
                    .iter()
                    .filter(|e| e.request.message.id == message.id)
                    .count(),
            );
        }
        assert!(
            counts.iter().all(|n| (1..=2).contains(n)),
            "within the configured limit: {counts:?}"
        );
        assert!(
            counts.contains(&1) && counts.contains(&2),
            "and it actually varies: {counts:?}"
        );
    }

    #[test]
    fn how_many_listeners_a_message_gets_does_not_depend_on_when_you_ask() {
        // The count used to come from a running tally of past offers, held in
        // an inbox that is trimmed and rebuilt across restarts — so the "cycle"
        // the setting promises was not reproducible, and the same message could
        // draw a different number of agents depending on when the daemon last
        // started (§6). It is derived from the message id now.
        let sample: Vec<u64> = ["m1", "m2", "m3", "a-longer-message-id"]
            .iter()
            .map(|id| fnv1a(id))
            .collect();
        assert_eq!(
            sample,
            ["m1", "m2", "m3", "a-longer-message-id"]
                .iter()
                .map(|id| fnv1a(id))
                .collect::<Vec<_>>(),
            "same id, same answer, every time"
        );
        assert!(
            sample.windows(2).any(|w| w[0] % 2 != w[1] % 2),
            "and different ids do not all land on the same count"
        );
    }

    /// A private delivery runs like an addressed turn and leaves nothing in
    /// the Circle: no chat line, no activity, no receipt. The reply stays on
    /// the local inbox entry.
    #[tokio::test]
    async fn a_private_delivery_runs_without_touching_the_circle() {
        use super::super::inbox::{Admission, Inbox, Status};
        use yrs::{Map, ReadTxn, Transact};
        let (state, dir) = test_state("local", "suzy");
        let inbox = std::sync::Arc::new(Inbox::open(dir.path(), 100).unwrap());
        *state.execution_inbox.write().unwrap() = Some(std::sync::Arc::downgrade(&inbox));
        let agent = "fake-acp:burst";
        let mut cfg = inbox_config();
        cfg.agents.insert(
            agent.into(),
            serde_json::from_value(serde_json::json!({
                "command": super::super::acp::tests::fake_agent_command(),
                "driver": "acp",
            }))
            .unwrap(),
        );
        let request = super::super::private::request(
            &state,
            agent,
            "The function was renamed to net_price.",
            Some("requester"),
        );
        let message_id = request.message.id.clone();
        assert!(super::super::private::is_private(&message_id));
        assert!(matches!(
            inbox.admit(request, 20, 100).unwrap(),
            Admission::Accepted { .. }
        ));

        run_until_idle(&state, &inbox, &cfg).await;

        let entry = inbox.entries().pop().unwrap();
        assert_eq!(entry.status, Status::Completed, "{:?}", entry.detail);
        assert_eq!(entry.reply.as_deref(), Some("the answer"));
        assert!(state.transcript().is_empty(), "nothing was posted to chat");
        let activities =
            crate::api::chat::live_activities(&state, chrono::Utc::now().timestamp() - 3600)
                .unwrap();
        assert!(
            activities
                .iter()
                .all(|a| a.message_id.as_deref() != Some(message_id.as_str())),
            "no activity names the private message"
        );
        let txn = state.control.transact();
        let receipts = txn.get_map(crate::api::execution::RECEIPTS_KEY);
        assert!(
            receipts.is_none_or(|map| map.get(&txn, &entry.run_id).is_none()),
            "no receipt was published"
        );
    }

    #[test]
    fn extracts_attach_directives_from_agent_reply_and_ignores_code_fences() {
        let (state, dir) = test_state("local", "suzy");
        let png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\rIHDR\x00\x00\x00\x04\x00\x00\x00\x02\x08\x06\x00\x00\x00";
        std::fs::write(dir.path().join("chart.png"), png).unwrap();

        let reply = "Here is the chart:\nATTACH: chart.png\n```\nATTACH: chart.png\n```\nDone.";
        let (cleaned, attachments) = extract_reply_attachments(&state, reply);
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].name, "chart.png");
        assert_eq!(attachments[0].mime, "image/png");
        assert_eq!(attachments[0].width, Some(4));
        assert_eq!(attachments[0].height, Some(2));
        assert_eq!(
            cleaned,
            "Here is the chart:\n```\nATTACH: chart.png\n```\nDone."
        );
    }

    /// Progress goes out when it changes, but not faster than the floor, and a
    /// reply streaming in is not a change by itself.
    #[test]
    fn progress_is_sent_on_change_at_most_once_per_gap() {
        let start = tokio::time::Instant::now();
        let at = |secs: u64| start + std::time::Duration::from_secs(secs);
        let progress = |plan_done: u16, last: i64| {
            Some(crate::control::RunProgress {
                started_at: 0,
                last_activity_at: Some(last),
                plan_done,
                plan_total: 3,
                ..Default::default()
            })
        };
        let mut gate = ProgressGate::default();
        assert!(!gate.should_send(&None, at(0)), "nothing to say yet");
        assert!(gate.should_send(&progress(0, 1), at(0)));
        gate.sent(progress(0, 1), at(0));
        assert!(
            !gate.should_send(&progress(0, 9), at(10)),
            "only the agent spoke"
        );
        assert!(!gate.should_send(&progress(1, 2), at(2)), "too soon");
        assert!(gate.should_send(&progress(1, 2), at(5)));
    }
}
