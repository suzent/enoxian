//! Sending private messages, taking them in, and waking the agent they are for.

use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use tokio::sync::oneshot;
use tracing::{debug, info, warn};
use yrs::{Any, Map, Out, Transact, WriteTxn};

use super::crypto::{Envelope, Recipient};
use super::directory::{self, Device};
use super::model::{conversation_id, Endpoint, Message, Trust, Turn};
use super::store;
use crate::agent::driver::Initiator;
use crate::control::{Author, ChatMessage, CircleEvent, Relay, DM_ENVELOPES_KEY};
use crate::daemon::DaemonState;
use crate::identity::{same_key, DeviceIdentity};
use crate::state::AppState;

/// How long an envelope waits in the Circle for its recipients. A device
/// offline for longer misses it; the sender still has the message.
pub const TTL_SECS: i64 = 7 * 24 * 3600;

/// Longest text a private message may carry.
pub const MAX_TEXT: usize = 32 * 1024;

/// How often every Circle is checked, besides being woken by a peer's write.
const INTERVAL: Duration = Duration::from_secs(5);

/// The mention key a private-message turn is admitted under.
const MENTION_KEY: &str = "~dm";

static WAKE: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);

/// Senders waiting for an answer, by the id of the message they sent.
static WAITERS: LazyLock<Mutex<HashMap<String, oneshot::Sender<Message>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// Look at the Circles now: a peer wrote an envelope.
pub fn wake() {
    WAKE.notify_one();
}

/// The id of the inbox request a private message becomes.
pub fn request_id(message_id: &str) -> String {
    format!("{}dm-{message_id}", crate::agent::private::ID_PREFIX)
}

// ── Sending ──────────────────────────────────────────────────────────────────

/// A message about to be sent.
#[derive(Debug, Clone)]
pub struct Outgoing {
    pub id: String,
    pub from: Endpoint,
    pub to: Endpoint,
    pub text: String,
    pub reply_to: Option<String>,
    /// The cascade an agent's message continues. `None` for a person's, which
    /// starts its own.
    pub relay: Option<Relay>,
    pub trust: Trust,
    pub notice: bool,
}

impl Outgoing {
    pub fn new(from: Endpoint, to: Endpoint, text: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            from,
            to,
            text: text.into(),
            reply_to: None,
            relay: None,
            trust: Trust::Local,
            notice: false,
        }
    }
}

/// Whether `endpoint` is the person at this device or one of its agents.
fn is_here(state: &AppState, endpoint: &Endpoint) -> bool {
    match endpoint {
        Endpoint::Agent { peer, .. } => *peer == state.peer_id,
        Endpoint::Person { .. } => endpoint.same(&directory::me(state)),
    }
}

/// Send a private message: sealed into the Circle for every device of both
/// owners, kept in this device's history, and handed straight to its agent
/// when the recipient is on this device.
pub fn send(state: &AppState, out: Outgoing) -> Result<Message> {
    let text = out.text.trim();
    if text.is_empty() {
        bail!("nothing to say");
    }
    if text.len() > MAX_TEXT {
        bail!("a private message holds at most {} KB", MAX_TEXT / 1024);
    }
    if out.from.same(&out.to) {
        bail!("that is the sender itself");
    }
    if !out.from.is_agent() && !out.to.is_agent() {
        bail!("private messages go to an agent, or come from one");
    }
    let devices = directory::devices(state);
    if !is_here(state, &out.to) {
        reachable(state, &devices, &out.to)?;
    }
    let message = Message {
        conversation: conversation_id(&out.from, &out.to),
        relay: out.relay.clone().or_else(|| {
            (!out.from.is_agent())
                .then(|| crate::agent::relay::mint(&request_id(&out.id), &state.peer_id))
        }),
        id: out.id,
        from: out.from,
        to: out.to,
        text: text.to_string(),
        ts: chrono::Utc::now().timestamp(),
        reply_to: out.reply_to,
        trust: out.trust,
        notice: out.notice,
    };
    let recipients: Vec<Recipient> =
        directory::audience(state, &devices, &message.from, &message.to)
            .into_iter()
            .filter(|d| d.peer != state.peer_id)
            .filter_map(|d| {
                d.dm.clone().map(|key| Recipient {
                    peer: d.peer.clone(),
                    key,
                })
            })
            .collect();
    if !recipients.is_empty() {
        let device = DeviceIdentity::load().context("this device has no identity")?;
        let envelope = Envelope::seal(
            &device,
            &state.peer_id,
            &message.id,
            message.ts,
            message.ts + TTL_SECS,
            &recipients,
            &serde_json::to_vec(&message)?,
        )?;
        write_envelope(state, &envelope)?;
    }
    store::append(&state.circle_dir, &message)?;
    store::mark_seen(&state.circle_dir, std::slice::from_ref(&message.id))?;
    let _ = state.events.send(CircleEvent::DirectMessage {
        conversation: message.conversation.clone(),
    });
    if is_here(state, &message.to) {
        dispatch(state, &message, &state.peer_id);
    }
    Ok(message)
}

/// Send, then wait up to `wait` for the answer to it. An answer that comes
/// later is handled as any other message: it wakes the agent it is for.
pub async fn send_and_wait(
    state: &AppState,
    out: Outgoing,
    wait: Duration,
) -> Result<(Message, Option<Message>)> {
    let (tx, rx) = oneshot::channel();
    let id = out.id.clone();
    WAITERS.lock().unwrap().insert(id.clone(), tx);
    let sent = match send(state, out) {
        Ok(sent) => sent,
        Err(e) => {
            WAITERS.lock().unwrap().remove(&id);
            return Err(e);
        }
    };
    let answer = tokio::time::timeout(wait, rx)
        .await
        .ok()
        .and_then(Result::ok);
    WAITERS.lock().unwrap().remove(&id);
    Ok((sent, answer))
}

/// Refuse a recipient no device here could deliver to.
fn reachable(state: &AppState, devices: &[Device], to: &Endpoint) -> Result<()> {
    match to {
        Endpoint::Agent { peer, agent } => {
            let who = crate::agent::label::Roster::load(state).agent(agent, peer);
            let Some(device) = devices.iter().find(|d| d.peer == *peer) else {
                bail!(
                    "the device {who} runs on has not proven who it belongs to in this Circle, so it cannot receive private messages"
                );
            };
            if device.dm.is_none() {
                bail!(
                    "the device {who} runs on has a version of enoxian without private messages; it needs updating first"
                );
            }
        }
        Endpoint::Person { id, name } => {
            if !devices.iter().any(|d| d.person == *id && d.dm.is_some()) {
                bail!("none of {name}'s devices in this Circle can receive private messages yet");
            }
        }
    }
    Ok(())
}

fn write_envelope(state: &AppState, envelope: &Envelope) -> Result<()> {
    let json = serde_json::to_string(envelope)?;
    for attempt in 0..20u64 {
        if let Ok(mut txn) = state.control.try_transact_mut() {
            txn.get_or_insert_map(DM_ENVELOPES_KEY).insert(
                &mut txn,
                envelope.id.as_str(),
                json.as_str(),
            );
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(5 * (attempt + 1)));
    }
    bail!("the Circle is busy; try again")
}

fn read_envelopes(state: &AppState) -> Vec<Envelope> {
    use yrs::ReadTxn;
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(DM_ENVELOPES_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<Envelope>(&s).ok(),
            _ => None,
        })
        .collect()
}

fn remove_envelopes(state: &AppState, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return;
    };
    let map = txn.get_or_insert_map(DM_ENVELOPES_KEY);
    for id in ids {
        map.remove(&mut txn, id.as_str());
    }
}

// ── Receiving ────────────────────────────────────────────────────────────────

/// Why an envelope did not open.
enum Refusal {
    /// The sender's claim has not reached this device yet. Tried again.
    NotYet(String),
    /// It never will.
    Never(String),
}

fn open_checked(
    state: &AppState,
    me: &DeviceIdentity,
    devices: &[Device],
    envelope: &Envelope,
) -> std::result::Result<Message, Refusal> {
    let Some(sender) = devices.iter().find(|d| d.peer == envelope.from_peer) else {
        return Err(Refusal::NotYet(
            "its sender proves no identity here yet".into(),
        ));
    };
    if !same_key(&sender.device_key, &envelope.from_key) {
        return Err(Refusal::Never(
            "it names a device key its sender does not have".into(),
        ));
    }
    let plain = envelope
        .open(me, &state.peer_id, sender.pq.as_deref())
        .map_err(|e| Refusal::Never(e.to_string()))?;
    let message: Message =
        serde_json::from_slice(&plain).map_err(|e| Refusal::Never(e.to_string()))?;
    if message.id != envelope.id {
        return Err(Refusal::Never("its id does not match its envelope".into()));
    }
    if message.conversation != conversation_id(&message.from, &message.to) {
        return Err(Refusal::Never(
            "its conversation does not match its ends".into(),
        ));
    }
    // A device speaks only for itself: as one of its agents, or as its owner.
    let speaks_for_itself = match &message.from {
        Endpoint::Agent { peer, .. } => *peer == envelope.from_peer,
        Endpoint::Person { id, .. } => *id == sender.person,
    };
    if !speaks_for_itself {
        return Err(Refusal::Never(
            "its sender wrote as someone it is not".into(),
        ));
    }
    Ok(message)
}

/// Take in what the Circle holds for this device. Returns how many messages
/// were new.
pub fn receive(state: &AppState) -> usize {
    let envelopes = read_envelopes(state);
    if envelopes.is_empty() {
        return 0;
    }
    let now = chrono::Utc::now().timestamp();
    let expired: Vec<String> = envelopes
        .iter()
        .filter(|e| e.expires_at <= now)
        .map(|e| e.id.clone())
        .collect();
    remove_envelopes(state, &expired);
    let seen: HashSet<String> = store::seen(&state.circle_dir).into_iter().collect();
    let waiting: Vec<&Envelope> = envelopes
        .iter()
        .filter(|e| e.expires_at > now && e.is_for(&state.peer_id) && !seen.contains(&e.id))
        .collect();
    if waiting.is_empty() {
        return 0;
    }
    let Ok(me) = DeviceIdentity::load() else {
        return 0;
    };
    let devices = directory::devices(state);
    let mut handled = Vec::new();
    let mut new = 0;
    for envelope in waiting {
        match open_checked(state, &me, &devices, envelope) {
            Ok(message) => {
                handled.push(envelope.id.clone());
                match store::append(&state.circle_dir, &message) {
                    Ok(true) => {
                        new += 1;
                        let _ = state.events.send(CircleEvent::DirectMessage {
                            conversation: message.conversation.clone(),
                        });
                        if is_here(state, &message.to) {
                            dispatch(state, &message, &envelope.from_peer);
                        }
                    }
                    Ok(false) => {}
                    Err(e) => {
                        warn!("[dm] could not keep message {}: {e:#}", envelope.id);
                        handled.pop();
                    }
                }
            }
            Err(Refusal::NotYet(why)) => {
                debug!("[dm] message {} waits: {why}", envelope.id);
            }
            Err(Refusal::Never(why)) => {
                warn!("[dm] message {} refused: {why}", envelope.id);
                handled.push(envelope.id.clone());
            }
        }
    }
    if let Err(e) = store::mark_seen(&state.circle_dir, &handled) {
        warn!("[dm] could not record handled messages: {e:#}");
    }
    new
}

// ── Waking the agent ─────────────────────────────────────────────────────────

/// The trust a turn answering `message` runs with. A person is trusted as the
/// owner when it is the owner of this device, and as a member otherwise. An
/// agent never brings more than the turn it wrote from had, and from another
/// person's device no more than a member's.
pub fn trust_for(message: &Message, same_owner: bool) -> Trust {
    match &message.from {
        Endpoint::Person { .. } if same_owner => Trust::Local,
        Endpoint::Person { .. } => Trust::Remote,
        Endpoint::Agent { .. } if same_owner => message.trust,
        Endpoint::Agent { .. } => message.trust.min(Trust::Remote),
    }
}

pub fn initiator(trust: Trust) -> Initiator {
    match trust {
        Trust::Local => Initiator::Local,
        Trust::Remote => Initiator::RemoteMember,
        Trust::Ambient => Initiator::Ambient,
    }
}

/// A message for someone on this device arrived: answer a sender waiting on
/// it, or wake the agent it is for.
fn dispatch(state: &AppState, message: &Message, via_peer: &str) {
    if let Some(waiter) = message
        .reply_to
        .as_ref()
        .and_then(|id| WAITERS.lock().unwrap().remove(id))
    {
        if waiter.send(message.clone()).is_ok() {
            return;
        }
    }
    if message.notice {
        return;
    }
    let Endpoint::Agent { peer, agent } = &message.to else {
        // For the person here: it waits in their list, unread.
        return;
    };
    if *peer != state.peer_id {
        return;
    }
    if let Err(reason) = admit(state, message, agent, via_peer) {
        info!("[dm] {agent} did not take message {}: {reason}", message.id);
        let mut notice = Outgoing::new(message.to.clone(), message.from.clone(), reason);
        notice.reply_to = Some(message.id.clone());
        notice.notice = true;
        if let Err(e) = send(state, notice) {
            warn!("[dm] could not tell the sender: {e:#}");
        }
    }
}

fn admit(
    state: &AppState,
    message: &Message,
    agent: &str,
    via_peer: &str,
) -> std::result::Result<(), String> {
    use crate::agent::config::{AgentConfig, Reaction};
    use crate::agent::inbox::Admission;
    let cfg = AgentConfig::load();
    let who = crate::agent::label::Roster::load(state).agent(agent, &state.peer_id);
    if cfg.resolve(agent).is_none() {
        return Err(format!("{who} no longer runs on its device."));
    }
    let devices = directory::devices(state);
    let my_person = directory::owner_of(state, &devices, &directory::me(state));
    let same_owner = directory::owner_of(state, &devices, &message.from) == my_person;
    if !same_owner && cfg.refuses_dms(agent) {
        return Err(format!(
            "{who} does not take private messages from other people. Mention it in the room instead."
        ));
    }
    if cfg.resolved(&state.circle_id).reaction != Reaction::Push {
        return Err(format!(
            "The device {who} runs on is set to pull, so it runs no agent turns. The message is kept for its owner."
        ));
    }
    let inbox = state
        .execution_inbox
        .read()
        .unwrap()
        .as_ref()
        .and_then(std::sync::Weak::upgrade)
        .ok_or_else(|| "This Circle is not running on the agent's device.".to_string())?;
    let trust = trust_for(message, same_owner);
    let roster_name = match &message.from {
        Endpoint::Person { name, .. } => name.clone(),
        Endpoint::Agent { agent, .. } => agent.clone(),
    };
    let chat = ChatMessage {
        thread_root: None,
        id: request_id(&message.id),
        agent_id: roster_name,
        text: message.text.clone(),
        mentions: Vec::new(),
        ts: message.ts,
        peer_id: match &message.from {
            Endpoint::Agent { peer, .. } => peer.clone(),
            Endpoint::Person { .. } => via_peer.to_string(),
        },
        attachments: Vec::new(),
        relay: message.relay.clone(),
        author: if message.from.is_agent() {
            Author::Agent
        } else {
            Author::Human
        },
        reply_to: None,
        channel: None,
    };
    let request = crate::agent::inbox::Request {
        agent: agent.to_string(),
        mention_key: MENTION_KEY.to_string(),
        task: message.text.clone(),
        message: chat,
        relay: message.relay.clone(),
        implicit: false,
        ambient: false,
        co_listeners: Vec::new(),
        warden: None,
        dm: Some(Turn {
            conversation: message.conversation.clone(),
            message: message.id.clone(),
            from: message.from.clone(),
            to: message.to.clone(),
            trust,
        }),
    };
    if request.relayed()
        && !crate::agent::relay::has_budget(
            request.relay.as_ref().expect("relayed has a relay"),
            cfg.resolved(&state.circle_id).max_relay_turns,
        )
    {
        return Err(
            "The agents in this conversation have used up the turns one request may cost. A person has to write to continue."
                .into(),
        );
    }
    inbox.set_per_agent_limit(cfg.max_queued_per_agent);
    let now = chrono::Utc::now().timestamp();
    match inbox.admit(request, cfg.resolved(&state.circle_id).max_relay_turns, now) {
        Ok(Admission::Accepted { .. }) | Ok(Admission::Duplicate) => {
            state.execution_wake.notify_one();
            Ok(())
        }
        Ok(Admission::Rejected(entry)) => Err(entry
            .detail
            .unwrap_or_else(|| format!("{who} has too much waiting to take this now."))),
        Err(e) => Err(format!("The agent's queue could not be saved: {e}")),
    }
}

// ── After the turn ───────────────────────────────────────────────────────────

/// What the turn's agent said goes back to whoever wrote.
pub fn answer(
    state: &AppState,
    turn: &Turn,
    agent: &str,
    text: &str,
    relay: Option<Relay>,
) -> Result<Message> {
    let mut out = Outgoing::new(
        Endpoint::Agent {
            peer: state.peer_id.clone(),
            agent: agent.to_string(),
        },
        turn.from.clone(),
        text,
    );
    out.reply_to = Some(turn.message.clone());
    out.relay = Some(match relay {
        Some(parent) => crate::agent::relay::extend(&parent, agent),
        None => crate::agent::relay::extend(
            &crate::agent::relay::mint(&request_id(&turn.message), &state.peer_id),
            agent,
        ),
    });
    out.trust = turn.trust;
    send(state, out)
}

/// Most earlier messages shown to a fresh agent conversation.
const HISTORY_LINES: usize = 12;

/// Earlier messages of the conversation a turn answers, for an agent
/// conversation that has not seen them. Empty when there are none.
pub fn history(state: &AppState, turn: &Turn) -> String {
    let Some(conversation) = store::load(&state.circle_dir, &turn.conversation) else {
        return String::new();
    };
    let earlier: Vec<&Message> = conversation
        .messages
        .iter()
        .take_while(|m| m.id != turn.message)
        .filter(|m| !m.notice)
        .collect();
    if earlier.is_empty() {
        return String::new();
    }
    let roster = crate::agent::label::Roster::load(state);
    let name = |e: &Endpoint| match e {
        Endpoint::Person { name, .. } => name.clone(),
        Endpoint::Agent { peer, agent } => roster.agent(agent, peer),
    };
    let mut out = String::from("Earlier in this private conversation (background, not a request):");
    for m in &earlier[earlier.len().saturating_sub(HISTORY_LINES)..] {
        out.push_str(&format!("\n{}: {}", name(&m.from), m.text));
    }
    out
}

/// The turn failed: say so in the conversation, so nobody waits on it.
pub fn failed(state: &AppState, turn: &Turn, agent: &str, reason: &str) {
    let mut out = Outgoing::new(
        Endpoint::Agent {
            peer: state.peer_id.clone(),
            agent: agent.to_string(),
        },
        turn.from.clone(),
        format!(
            "{} could not answer: {reason}",
            crate::agent::label::Roster::load(state).agent(agent, &state.peer_id)
        ),
    );
    out.reply_to = Some(turn.message.clone());
    out.notice = true;
    if let Err(e) = send(state, out) {
        warn!("[dm] could not report a failed turn: {e:#}");
    }
}

// ── The loop ─────────────────────────────────────────────────────────────────

/// Take in private messages in every Circle, now and then and whenever a
/// peer writes one.
pub fn spawn(daemon: DaemonState) {
    tokio::spawn(async move {
        loop {
            for state in daemon.list() {
                receive(&state);
            }
            tokio::select! {
                _ = daemon.shutdown_token.cancelled() => break,
                _ = tokio::time::sleep(INTERVAL) => {}
                _ = WAKE.notified() => {
                    // Let a burst of writes settle into one pass.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str) -> Endpoint {
        Endpoint::Person {
            id: id.into(),
            name: id.into(),
        }
    }

    fn agent(peer: &str) -> Endpoint {
        Endpoint::Agent {
            peer: peer.into(),
            agent: "claude".into(),
        }
    }

    fn message(from: Endpoint, trust: Trust) -> Message {
        let to = agent("here");
        Message {
            id: "m".into(),
            conversation: conversation_id(&from, &to),
            from,
            to,
            text: "hi".into(),
            ts: 0,
            reply_to: None,
            relay: None,
            trust,
            notice: false,
        }
    }

    #[test]
    fn trust_is_the_senders_capped_by_whose_device_it_came_from() {
        // The owner, from any of their devices.
        assert_eq!(
            trust_for(&message(person("me"), Trust::Local), true),
            Trust::Local
        );
        // Someone else, whatever they claim.
        assert_eq!(
            trust_for(&message(person("bob"), Trust::Local), false),
            Trust::Remote
        );
        // An agent of the owner's carries its own turn's trust.
        assert_eq!(
            trust_for(&message(agent("mine"), Trust::Local), true),
            Trust::Local
        );
        assert_eq!(
            trust_for(&message(agent("mine"), Trust::Ambient), true),
            Trust::Ambient
        );
        // Someone else's agent never brings more than a member's.
        assert_eq!(
            trust_for(&message(agent("bobs"), Trust::Local), false),
            Trust::Remote
        );
        assert_eq!(
            trust_for(&message(agent("bobs"), Trust::Ambient), false),
            Trust::Ambient
        );
    }
}
