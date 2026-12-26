//! Posting to a Circle's conversation.

use crate::control::{ChatMessage, CircleEvent, CHAT_KEY};
use yrs::{Any, Array, Transact, WriteTxn};

/// Who is posting, and with what authority to wake other agents.
///
/// This replaces the old `fire_mentions: bool`. The flag answered "may this
/// post trigger anything?" with a hard yes/no, and agent replies were always
/// `false` because an agent that mentions another agent would otherwise set
/// off an endless trigger loop. Delegation needs a middle answer: an agent
/// reply may trigger, but only within the budget its cascade still has (see
/// [`crate::relay`] and `docs/guide/agents.md`).
///
/// Mentions are always *stored* on the message, for chip rendering, whatever
/// the trigger decision is.
#[derive(Clone)]
pub enum Trigger {
    /// A person posting through the UI or CLI. Mints a fresh relay budget and
    /// fires every mention.
    Human,
    /// An agent's own reply, continuing the cascade that woke it. Fires at
    /// most one mention, never itself, and only while the budget holds.
    AgentReply {
        agent: String,
        /// The relay carried by the message that triggered this agent.
        parent: Option<crate::control::Relay>,
    },
    /// A `system` post. Never triggers anything; a failure notice that wakes
    /// an agent is a loop waiting to happen.
    System,
}

/// Post a chat message into the circle's control CRDT.
///
/// Returns the new message id.
pub fn post_message(
    state: &crate::state::CircleState,
    sender: String,
    text: String,
    trigger: Trigger,
) -> anyhow::Result<String> {
    post_message_with_attachments(state, sender, text, Vec::new(), trigger)
}

/// As [`post_message_with_attachments`], but threading the post as a reply to
/// an earlier message (§1.4).
pub fn post_reply(
    state: &crate::state::CircleState,
    sender: String,
    text: String,
    attachments: Vec<crate::control::Attachment>,
    trigger: Trigger,
    reply_to: Option<String>,
) -> anyhow::Result<String> {
    post_inner(state, sender, text, attachments, trigger, reply_to, None)
}

/// As [`post_reply`], posting into `channel` (`None` is `#general`). A reply
/// always lands in its parent's channel, whatever `channel` says.
pub fn post_in_channel(
    state: &crate::state::CircleState,
    sender: String,
    text: String,
    attachments: Vec<crate::control::Attachment>,
    trigger: Trigger,
    reply_to: Option<String>,
    channel: Option<String>,
) -> anyhow::Result<String> {
    post_inner(state, sender, text, attachments, trigger, reply_to, channel)
}

/// As [`post_message`], but carries attachment metadata. The bytes must already
/// be in the local blob store — only the reference travels in the control doc.
pub fn post_message_with_attachments(
    state: &crate::state::CircleState,
    sender: String,
    text: String,
    attachments: Vec<crate::control::Attachment>,
    trigger: Trigger,
) -> anyhow::Result<String> {
    post_inner(state, sender, text, attachments, trigger, None, None)
}

fn post_inner(
    state: &crate::state::CircleState,
    sender: String,
    text: String,
    attachments: Vec<crate::control::Attachment>,
    trigger: Trigger,
    reply_to: Option<String>,
    channel: Option<String>,
) -> anyhow::Result<String> {
    let mentions = crate::mention::extract(&text);
    let id = uuid::Uuid::new_v4().to_string();
    // A human post roots a new cascade at itself; an agent reply extends the
    // one that woke it. A system post carries none, so nothing downstream can
    // spend a budget on its behalf.
    let author = match &trigger {
        Trigger::Human => crate::control::Author::Human,
        Trigger::AgentReply { .. } => crate::control::Author::Agent,
        Trigger::System => crate::control::Author::System,
    };
    let relay = match &trigger {
        Trigger::Human => Some(crate::relay::mint(&id, &state.peer_id)),
        Trigger::AgentReply { agent, parent } => Some(crate::relay::extend(
            parent
                .as_ref()
                // An agent woken by a peer that predates the field has no
                // parent chain. Root the cascade at the message it replies to
                // rather than handing it an unbounded one.
                .unwrap_or(&crate::relay::mint(&id, &state.peer_id)),
            agent,
        )),
        Trigger::System => None,
    };
    let parent = match reply_to.as_deref() {
        Some(p) => state
            .try_find_message(p)
            .map_err(|()| anyhow::anyhow!("circle state busy"))?,
        None => None,
    };
    let thread_root = match (&reply_to, &parent) {
        (Some(_), Some(p)) => p.thread_root.clone().or_else(|| Some(p.id.clone())),
        (Some(p), None) => Some(p.clone()),
        (None, _) => Some(id.clone()),
    };
    // A reply stays in its parent's channel: the daemon decides where an
    // agent's answer goes, never the model.
    let channel = match &parent {
        Some(p) => p.channel.clone(),
        None => channel.filter(|c| !c.is_empty()),
    };
    let msg = ChatMessage {
        thread_root,
        id,
        agent_id: sender,
        text,
        mentions: mentions.clone(),
        ts: chrono::Utc::now().timestamp(),
        peer_id: state.peer_id.clone(),
        attachments,
        relay,
        author,
        reply_to,
        channel,
    };

    let json_str = serde_json::to_string(&msg)?;
    {
        let mut txn = state
            .control
            .try_transact_mut()
            .map_err(|_| anyhow::anyhow!("circle state busy"))?;
        let key = if msg.channel.is_some() {
            crate::control::CHANNEL_CHAT_KEY
        } else {
            CHAT_KEY
        };
        let arr = txn.get_or_insert_array(key);
        arr.push_back(&mut txn, Any::String(json_str.as_str().into()));
    }

    let _ = state.events.send(CircleEvent::MessagePosted {
        message: msg.clone(),
    });
    // Which of those mentions actually wake anything depends on who posted.
    // A system post never triggers: `@claude failed to start` naming the agent
    // it is about would wake that agent, which is a loop. An absent relay
    // cannot stand in for this — a message from a peer predating the field has
    // no relay either, and those must still fire.
    //
    // This is the sender-side filter only; the device that would run the agent
    // re-checks the budget against its own config, which is the real gate.
    let to_fire = match &trigger {
        Trigger::System => Vec::new(),
        Trigger::Human => mentions.clone(),
        Trigger::AgentReply { .. } => {
            // This device's own labels, so a mention scoped *here* reads as
            // self while one scoped elsewhere does not.
            let me = state.self_member();
            let self_device = me
                .as_ref()
                .map(|m| (m.owner.as_str(), m.device_label.as_str()));
            crate::relay::triggerable_mentions(
                &msg,
                crate::relay::DEFAULT_MAX_RELAY_TURNS,
                self_device,
            )
        }
    };
    for mentioned in to_fire {
        let _ = state.events.send(CircleEvent::AgentMentioned {
            agent_id: mentioned,
            message: msg.clone(),
        });
    }

    Ok(msg.id)
}

/// Every attachment hash referenced anywhere in the transcript.
///
/// Used to backfill a late joiner: a want broadcast while no peer was connected
/// reaches nobody, so a freshly established sync stream re-asks for whatever is
/// still missing.
pub fn transcript_attachment_hashes(state: &crate::state::CircleState) -> Vec<String> {
    state
        .all_messages()
        .into_iter()
        .flat_map(|m| m.attachments.into_iter().map(|a| a.hash))
        .collect()
}
