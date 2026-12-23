//! What a private message says, once opened.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::control::Relay;

/// One end of a private conversation.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Endpoint {
    /// A person: every device of theirs in the Circle receives what is said
    /// to them. `id` is `user:<fingerprint>` for a device with an identity,
    /// or `peer:<peer id>` for one without (which only works on that device).
    Person { id: String, name: String },
    /// One agent on one device.
    Agent { peer: String, agent: String },
}

impl Endpoint {
    /// Stable identity, for keys and comparisons. Names are left out: a
    /// person's display name can change without the conversation changing.
    pub fn key(&self) -> String {
        match self {
            Endpoint::Person { id, .. } => format!("person:{id}"),
            Endpoint::Agent { peer, agent } => format!("agent:{peer}:{agent}"),
        }
    }

    pub fn is_agent(&self) -> bool {
        matches!(self, Endpoint::Agent { .. })
    }

    pub fn same(&self, other: &Endpoint) -> bool {
        self.key() == other.key()
    }
}

/// The trust the sender had when it wrote, which the receiving turn never
/// exceeds. A person writes with their own; an agent with that of the turn it
/// was running, which is how a request cannot gain standing by passing
/// through an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Trust {
    /// The person at the device, or a turn they started there.
    #[default]
    Local,
    /// Another member, or a turn they started.
    Remote,
    /// A turn nobody asked for (an agent that read the room). Whatever it
    /// leads to is held for review.
    Ambient,
}

impl Trust {
    pub fn of(initiator: crate::agent::driver::Initiator) -> Self {
        use crate::agent::driver::Initiator;
        match initiator {
            Initiator::Local => Trust::Local,
            Initiator::RemoteMember => Trust::Remote,
            Initiator::Ambient => Trust::Ambient,
        }
    }

    /// The lower of the two.
    pub fn min(self, other: Trust) -> Trust {
        let rank = |t: Trust| match t {
            Trust::Local => 2,
            Trust::Remote => 1,
            Trust::Ambient => 0,
        };
        if rank(self) <= rank(other) {
            self
        } else {
            other
        }
    }
}

/// A private message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    /// [`conversation_id`] of `from` and `to`.
    pub conversation: String,
    pub from: Endpoint,
    pub to: Endpoint,
    pub text: String,
    /// Unix seconds, by the sender's clock.
    pub ts: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<String>,
    /// The cascade this message continues, when an agent wrote it; a person's
    /// message starts one. Its budget is what stops two agents from writing
    /// to each other forever.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<Relay>,
    #[serde(default)]
    pub trust: Trust,
    /// Something enoxian says about the conversation (a refusal, a failure)
    /// rather than something to answer. Never starts a turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub notice: bool,
}

/// What an agent turn woken by a private message needs to answer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub conversation: String,
    /// The message it answers.
    pub message: String,
    pub from: Endpoint,
    pub to: Endpoint,
    /// What the turn runs with: the sender's trust, capped by where it came
    /// from (see `dm::deliver::trust_for`).
    pub trust: Trust,
}

/// The id of the conversation between two endpoints, the same whichever of
/// them writes first.
pub fn conversation_id(a: &Endpoint, b: &Endpoint) -> String {
    let (mut x, mut y) = (a.key(), b.key());
    if x > y {
        std::mem::swap(&mut x, &mut y);
    }
    let mut hash = Sha256::new();
    hash.update(b"enoxian-dm-conversation-v1\0");
    hash.update(x.as_bytes());
    hash.update(b"\0");
    hash.update(y.as_bytes());
    hex::encode(hash.finalize())[..24].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_is_the_same_from_either_end() {
        let a = Endpoint::Person {
            id: "user:ab".into(),
            name: "suzy".into(),
        };
        let b = Endpoint::Agent {
            peer: "p1".into(),
            agent: "claude".into(),
        };
        assert_eq!(conversation_id(&a, &b), conversation_id(&b, &a));
        let renamed = Endpoint::Person {
            id: "user:ab".into(),
            name: "Suzy".into(),
        };
        assert_eq!(conversation_id(&a, &b), conversation_id(&renamed, &b));
        let c = Endpoint::Agent {
            peer: "p2".into(),
            agent: "claude".into(),
        };
        assert_ne!(conversation_id(&a, &b), conversation_id(&a, &c));
    }

    #[test]
    fn trust_never_rises() {
        assert_eq!(Trust::Local.min(Trust::Remote), Trust::Remote);
        assert_eq!(Trust::Ambient.min(Trust::Local), Trust::Ambient);
        assert_eq!(Trust::Remote.min(Trust::Remote), Trust::Remote);
    }
}
