//! This device's copy of its private conversations.
//!
//! Never replicated: a conversation lives under the Circle's local state
//! directory, one file each, and nowhere else in the clear. The envelopes in
//! the control doc expire; this is the history.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use super::model::{Endpoint, Message};

/// Most messages kept per conversation. The oldest go first.
const MAX_MESSAGES: usize = 2000;

/// Most envelope ids remembered as handled. Envelopes expire well before
/// this many arrive, which is all the memory has to outlast.
const MAX_SEEN: usize = 20_000;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    /// The two ends, in the order the first message named them.
    pub a: Option<Endpoint>,
    pub b: Option<Endpoint>,
    pub messages: Vec<Message>,
    /// The last message the person at this device has seen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_through: Option<String>,
}

impl Conversation {
    /// Messages after `read_through` that `me` did not write.
    pub fn unread(&self, me: &Endpoint) -> usize {
        let start = self
            .read_through
            .as_ref()
            .and_then(|id| self.messages.iter().position(|m| &m.id == id))
            .map_or(0, |i| i + 1);
        self.messages[start..]
            .iter()
            .filter(|m| !m.from.same(me) && !m.notice)
            .count()
    }

    /// The end that is not `me`, when `me` is one of them.
    pub fn other(&self, me: &Endpoint) -> Option<&Endpoint> {
        match (&self.a, &self.b) {
            (Some(a), Some(b)) if a.same(me) => Some(b),
            (Some(a), Some(b)) if b.same(me) => Some(a),
            _ => None,
        }
    }
}

fn dir(circle_dir: &Path) -> PathBuf {
    circle_dir.join("dm")
}

fn path(circle_dir: &Path, id: &str) -> PathBuf {
    // Ids are hex; anything else never names a file.
    let safe: String = id.chars().filter(char::is_ascii_hexdigit).collect();
    dir(circle_dir).join(format!("{safe}.json"))
}

fn seen_path(circle_dir: &Path) -> PathBuf {
    dir(circle_dir).join("seen.json")
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

/// One conversation, if this device has it.
pub fn load(circle_dir: &Path, id: &str) -> Option<Conversation> {
    let raw = std::fs::read_to_string(path(circle_dir, id)).ok()?;
    serde_json::from_str(&raw).ok()
}

/// Every conversation, most recently active first.
pub fn list(circle_dir: &Path) -> Vec<Conversation> {
    let Ok(entries) = std::fs::read_dir(dir(circle_dir)) else {
        return Vec::new();
    };
    let mut all: Vec<Conversation> = entries
        .flatten()
        .filter(|e| e.file_name() != "seen.json")
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .filter_map(|raw| serde_json::from_str::<Conversation>(&raw).ok())
        .filter(|c| !c.messages.is_empty())
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.messages.last().map_or(0, |m| m.ts)));
    all
}

/// Add a message to its conversation. `false` when it was already there.
pub fn append(circle_dir: &Path, message: &Message) -> Result<bool> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut conversation =
        load(circle_dir, &message.conversation).unwrap_or_else(|| Conversation {
            id: message.conversation.clone(),
            a: Some(message.from.clone()),
            b: Some(message.to.clone()),
            ..Default::default()
        });
    if conversation.messages.iter().any(|m| m.id == message.id) {
        return Ok(false);
    }
    // In the order they were written, as far as the clocks agree; a message
    // that arrives late slots in where it belongs.
    let at = conversation
        .messages
        .iter()
        .rposition(|m| m.ts <= message.ts)
        .map_or(0, |i| i + 1);
    conversation.messages.insert(at, message.clone());
    // Ends keep the names their newest message gave them, so a rename shows.
    if at + 1 == conversation.messages.len() {
        for end in [&message.from, &message.to] {
            for slot in [&mut conversation.a, &mut conversation.b] {
                if slot.as_ref().is_some_and(|e| e.key() == end.key()) {
                    *slot = Some(end.clone());
                }
            }
        }
    }
    if conversation.messages.len() > MAX_MESSAGES {
        let drop = conversation.messages.len() - MAX_MESSAGES;
        conversation.messages.drain(..drop);
    }
    write_atomic(
        &path(circle_dir, &message.conversation),
        &serde_json::to_vec_pretty(&conversation)?,
    )?;
    Ok(true)
}

/// Mark a conversation read through its latest message.
pub fn mark_read(circle_dir: &Path, id: &str) -> Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut conversation = load(circle_dir, id).context("no such conversation")?;
    conversation.read_through = conversation.messages.last().map(|m| m.id.clone());
    write_atomic(
        &path(circle_dir, id),
        &serde_json::to_vec_pretty(&conversation)?,
    )
}

/// Envelope ids already handled on this device, opened or not.
pub fn seen(circle_dir: &Path) -> Vec<String> {
    std::fs::read_to_string(seen_path(circle_dir))
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Remember envelope ids as handled.
pub fn mark_seen(circle_dir: &Path, ids: &[String]) -> Result<()> {
    if ids.is_empty() {
        return Ok(());
    }
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = seen(circle_dir);
    for id in ids {
        if !all.contains(id) {
            all.push(id.clone());
        }
    }
    if all.len() > MAX_SEEN {
        let drop = all.len() - MAX_SEEN;
        all.drain(..drop);
    }
    write_atomic(&seen_path(circle_dir), &serde_json::to_vec(&all)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dm::model::{conversation_id, Trust};

    fn msg(id: &str, from: &Endpoint, to: &Endpoint, ts: i64) -> Message {
        Message {
            id: id.into(),
            conversation: conversation_id(from, to),
            from: from.clone(),
            to: to.clone(),
            text: format!("text {id}"),
            ts,
            reply_to: None,
            relay: None,
            trust: Trust::Local,
            notice: false,
        }
    }

    #[test]
    fn messages_keep_their_order_and_unread_counts_only_the_other_side() {
        let dir = tempfile::tempdir().unwrap();
        let me = Endpoint::Person {
            id: "user:me".into(),
            name: "me".into(),
        };
        let agent = Endpoint::Agent {
            peer: "p".into(),
            agent: "claude".into(),
        };
        assert!(append(dir.path(), &msg("1", &me, &agent, 10)).unwrap());
        assert!(append(dir.path(), &msg("3", &agent, &me, 30)).unwrap());
        // Late, but written between the two.
        assert!(append(dir.path(), &msg("2", &agent, &me, 20)).unwrap());
        assert!(!append(dir.path(), &msg("2", &agent, &me, 20)).unwrap());
        let id = conversation_id(&me, &agent);
        let c = load(dir.path(), &id).unwrap();
        let ids: Vec<_> = c.messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["1", "2", "3"]);
        assert_eq!(c.unread(&me), 2);
        assert!(c.other(&me).unwrap().same(&agent));
        mark_read(dir.path(), &id).unwrap();
        assert_eq!(load(dir.path(), &id).unwrap().unread(&me), 0);
        assert_eq!(list(dir.path()).len(), 1);
    }
}
