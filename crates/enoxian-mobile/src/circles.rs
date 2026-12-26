//! What a chat screen shows of a Circle, and posting to it.

use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use enoxian_core::{
    channel, chat, config,
    control::{
        AgentStatus, Author, ChatMessage, MemberEntry, OwnerClaim, Presence, Revocations,
        MEMBER_LIST_KEY, MLS_OWNER_CLAIMS_KEY, PRESENCE_KEY,
    },
    device_offers,
    identity::{same_key, DeviceIdentity},
    network::admin_handover,
    state::CircleState,
};
use yrs::{Any, Map, Out, ReadTxn, Transact};

use crate::{CoreError, Enoxian, Result};

/// A member that wrote presence this recently is there.
const ONLINE_WITHIN_SECS: i64 = 90;

/// How far this device has come into a Circle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Standing {
    /// Not started yet, or no other member reached so far.
    Connecting,
    /// Connected, and waiting to be let in.
    Waiting,
    /// In; what arrives can be read. `online` tells whether anyone is there.
    Member,
    /// Taken out of the Circle.
    Removed,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Circle {
    pub id: String,
    pub name: String,
    /// The Circle only the user's own devices are in.
    pub personal: bool,
    pub standing: Standing,
    /// Members this device is connected to right now.
    pub connected: u32,
    /// The newest message in any channel.
    pub last: Option<Message>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Channel {
    /// `None` for `#general`.
    pub id: Option<String>,
    pub name: String,
    pub purpose: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Message {
    pub id: String,
    pub channel: Option<String>,
    /// The person's name, or the agent's.
    pub sender: String,
    pub device: String,
    pub from_agent: bool,
    /// Written by the enoxian program itself.
    pub from_system: bool,
    /// Written by this user, on any of their devices.
    pub mine: bool,
    pub text: String,
    /// Unix time in seconds.
    pub sent_at: i64,
    /// Names of attached files. Their contents are not offered yet.
    pub attachments: Vec<String>,
    pub reply_to: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Agent {
    pub name: String,
    /// What to write after `@` to call it.
    pub mention: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Member {
    pub peer_id: String,
    pub name: String,
    pub device: String,
    pub admin: bool,
    pub online: bool,
    pub this_device: bool,
    pub mine: bool,
    pub agents: Vec<Agent>,
}

/// Sync locks a Circle's state for a moment at a time, so wait that out.
fn patiently<T>(mut read: impl FnMut() -> Option<T>) -> Result<T> {
    for _ in 0..50 {
        if let Some(found) = read() {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    Err(CoreError::Busy)
}

fn entries<T: serde::de::DeserializeOwned>(txn: &impl ReadTxn, key: &str) -> HashMap<String, T> {
    let Some(map) = txn.get_map(key) else {
        return HashMap::new();
    };
    map.iter(txn)
        .filter_map(|(id, value)| match value {
            Out::Any(Any::String(raw)) => Some((id.to_string(), serde_json::from_str(&raw).ok()?)),
            _ => None,
        })
        .collect()
}

/// Who is in a Circle, read at one moment.
struct People {
    members: HashMap<String, MemberEntry>,
    /// The peers that prove to be this user's devices, this one included.
    mine: HashSet<String>,
    online: HashSet<String>,
}

impl People {
    fn read(state: &CircleState) -> Result<Self> {
        let (members, claims, presence) = patiently(|| {
            let txn = state.control.try_transact().ok()?;
            Some((
                entries::<MemberEntry>(&txn, MEMBER_LIST_KEY),
                entries::<OwnerClaim>(&txn, MLS_OWNER_CLAIMS_KEY),
                entries::<Presence>(&txn, PRESENCE_KEY),
            ))
        })?;
        let mut mine = HashSet::from([state.peer_id.clone()]);
        // A name is only what a member calls itself. Whose device it is takes
        // the proof in its claim.
        if let Some(user) = DeviceIdentity::load().ok().and_then(|d| d.user_pubkey_hex) {
            let revoked = Revocations::from_claims(claims.values());
            mine.extend(
                claims
                    .iter()
                    .filter(|(peer, claim)| {
                        claim
                            .verified_user_given(peer, &state.circle_id, &revoked)
                            .is_some_and(|proven| same_key(&proven, &user))
                    })
                    .map(|(peer, _)| peer.clone()),
            );
        }
        let now = chrono::Utc::now();
        let online = presence
            .into_values()
            .filter(|p| {
                p.status != AgentStatus::Offline
                    && (now - p.last_seen).num_seconds() < ONLINE_WITHIN_SECS
            })
            .map(|p| p.peer_id)
            .collect();
        Ok(Self {
            members,
            mine,
            online,
        })
    }

    fn message(&self, message: ChatMessage) -> Message {
        let member = self.members.get(&message.peer_id);
        let human = message.author == Author::Human;
        Message {
            sender: match member {
                Some(member) if human && !member.owner.is_empty() => member.owner.clone(),
                _ => message.agent_id,
            },
            device: member.map(|m| m.device_label.clone()).unwrap_or_default(),
            from_agent: message.author == Author::Agent,
            from_system: message.author == Author::System,
            mine: human && self.mine.contains(&message.peer_id),
            text: message.text,
            sent_at: message.ts,
            attachments: message.attachments.into_iter().map(|a| a.name).collect(),
            reply_to: message.reply_to,
            channel: message.channel,
            id: message.id,
        }
    }
}

async fn standing(state: &CircleState, connected: u32) -> Standing {
    if state.is_self_removed() {
        return Standing::Removed;
    }
    let admitted = state
        .mls
        .lock()
        .await
        .group
        .as_ref()
        .is_some_and(|group| group.is_active());
    match (admitted, connected) {
        (true, _) => Standing::Member,
        (false, 0) => Standing::Connecting,
        (false, _) => Standing::Waiting,
    }
}

fn connected(state: &CircleState, people: &People) -> u32 {
    // Before it is let in, a device knows no members, only whom the invite named.
    let known: HashSet<&String> = people.members.keys().collect();
    let named = config::load(&state.circle_id)
        .map(|config| config.peers)
        .unwrap_or_default();
    let invited = named
        .iter()
        .filter_map(|addr| addr.rsplit_once("/p2p/").map(|(_, peer)| peer.to_string()))
        .collect::<Vec<_>>();
    known
        .into_iter()
        .chain(invited.iter())
        .collect::<HashSet<_>>()
        .into_iter()
        .filter(|peer| state.is_connected(peer))
        .count() as u32
}

/// The Circle's only admin leaving would strand it, so give the role to someone
/// who is there.
pub(crate) async fn hand_over_admin(
    circle_id: &str,
    state: Option<&CircleState>,
) -> anyhow::Result<()> {
    let key = match std::fs::read_to_string(config::circle_dir(circle_id)?.join("admin.key")) {
        Ok(key) => key,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.into()),
    };
    let state = state.ok_or_else(|| {
        anyhow::anyhow!("this phone is the Circle's admin; open the Circle before leaving it")
    })?;
    let candidates = admin_handover::candidates(state).await?;
    if candidates.is_empty() {
        return Ok(());
    }
    let successor =
        admin_handover::choose_successor(&candidates, None).map_err(|e| anyhow::anyhow!(e))?;
    admin_handover::hand_over(state, &successor, key.trim()).await
}

#[uniffi::export]
impl Enoxian {
    /// Every Circle this device is in, running or not.
    pub async fn circles(&self) -> Result<Vec<Circle>> {
        let inner = self.inner.clone();
        self.run(async move {
            let mut circles = Vec::new();
            for config in config::load_all()? {
                let personal = device_offers::is_personal(&config.circle_name);
                let mut circle = Circle {
                    id: config.circle_id.clone(),
                    name: config.circle_name,
                    personal,
                    standing: Standing::Connecting,
                    connected: 0,
                    last: None,
                };
                if let Ok(state) = inner.state(&config.circle_id) {
                    let people = People::read(&state)?;
                    circle.connected = connected(&state, &people);
                    circle.standing = standing(&state, circle.connected).await;
                    circle.last = patiently(|| state.try_all_messages().ok())?
                        .into_iter()
                        .max_by_key(|message| message.ts)
                        .map(|message| people.message(message));
                }
                circles.push(circle);
            }
            Ok(circles)
        })
        .await
    }

    /// The channels to choose from, `#general` first.
    pub fn channels(&self, circle_id: String) -> Result<Vec<Channel>> {
        let state = self.inner.state(&circle_id)?;
        let others = patiently(|| channel::try_list(&state))?;
        Ok(std::iter::once(channel::ChannelInfo::general())
            .chain(others.into_iter().filter(|c| !c.archived))
            .map(|c| Channel {
                id: c.id,
                name: c.name,
                purpose: c.purpose,
            })
            .collect())
    }

    /// The newest `limit` messages of a channel, oldest first.
    pub fn messages(
        &self,
        circle_id: String,
        channel: Option<String>,
        limit: u32,
    ) -> Result<Vec<Message>> {
        let state = self.inner.state(&circle_id)?;
        let people = People::read(&state)?;
        let mut messages = patiently(|| state.try_all_messages().ok())?;
        messages.retain(|message| message.channel == channel);
        let skip = messages.len().saturating_sub(limit as usize);
        Ok(messages
            .into_iter()
            .skip(skip)
            .map(|message| people.message(message))
            .collect())
    }

    /// The Circle's devices, this one first and then the ones that are there.
    pub fn members(&self, circle_id: String) -> Result<Vec<Member>> {
        let state = self.inner.state(&circle_id)?;
        let people = People::read(&state)?;
        let mut members: Vec<Member> = people
            .members
            .values()
            .map(|entry| {
                let this_device = entry.peer_id == state.peer_id;
                Member {
                    name: if entry.owner.is_empty() {
                        entry.agent_id.clone()
                    } else {
                        entry.owner.clone()
                    },
                    device: entry.device_label.clone(),
                    admin: entry.role == enoxian_core::control::MemberRole::Admin,
                    online: this_device
                        || state.is_connected(&entry.peer_id)
                        || people.online.contains(&entry.peer_id),
                    mine: people.mine.contains(&entry.peer_id),
                    agents: entry
                        .agents
                        .iter()
                        .filter(|name| *name != "human")
                        .map(|name| Agent {
                            mention: format!("{}/{}/{name}", entry.owner, entry.device_label),
                            name: name.clone(),
                        })
                        .collect(),
                    this_device,
                    peer_id: entry.peer_id.clone(),
                }
            })
            .collect();
        members.sort_by_key(|m| (!m.this_device, !m.online, m.name.clone(), m.device.clone()));
        Ok(members)
    }

    /// Post to a channel (`None` is `#general`), and answer the message's id. It
    /// reaches the others as soon as one of them is connected.
    pub async fn send(
        &self,
        circle_id: String,
        channel: Option<String>,
        text: String,
        reply_to: Option<String>,
    ) -> Result<String> {
        if text.trim().is_empty() {
            return Err(anyhow::anyhow!("the message is empty").into());
        }
        let state = self.inner.state(&circle_id)?;
        self.run(async move {
            let mut tries = 0;
            loop {
                let posted = chat::post_in_channel(
                    &state,
                    state.agent_id.clone(),
                    text.clone(),
                    Vec::new(),
                    chat::Trigger::Human,
                    reply_to.clone(),
                    channel.clone(),
                );
                match posted {
                    Ok(id) => {
                        // The system may end the app at any time, and the next
                        // regular save can be half a minute away.
                        enoxian_core::circle::save_control(&state, &state.circle_dir).await?;
                        return Ok(id);
                    }
                    Err(error) if tries == 40 => return Err(error.context("message not sent")),
                    Err(_) => tries += 1,
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
    }
}
