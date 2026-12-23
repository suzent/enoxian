use crate::control::{
    ChatActivity, ChatMessage, CircleEvent, MemberEntry, Presence, Task, TaskStatus,
    CHANNEL_CHAT_KEY, CHAT_ACTIVITY_KEY, CHAT_KEY, MEMBER_LIST_KEY, MLS_PENDING_KEY, PRESENCE_KEY,
    TASKS_KEY,
};

fn raw_chat_items<T: ReadTxn>(txn: &T, key: &str) -> Vec<Arc<str>> {
    let Some(arr) = txn.get_array(key) else {
        return Vec::new();
    };
    arr.iter(txn)
        .filter_map(|item| match item {
            Out::Any(Any::String(s)) => Some(s),
            _ => None,
        })
        .collect()
}

fn parse_chat_items(raw: Vec<Arc<str>>) -> impl Iterator<Item = ChatMessage> {
    raw.into_iter()
        .filter_map(|s| serde_json::from_str::<ChatMessage>(&s).ok())
}
use dashmap::DashMap;
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;
use yrs::{Any, Array, Doc, Map, Observable, Out, ReadTxn, Transact};

pub const EVENT_CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConnectionKind {
    Lan,
    Tailscale,
    Public,
    Relay,
}

impl ConnectionKind {
    fn rank(self) -> u8 {
        match self {
            Self::Lan => 0,
            Self::Tailscale => 1,
            Self::Public => 2,
            Self::Relay => 3,
        }
    }
}

/// One peer's live connections, by transport connection id, each with its
/// route once the transport has selected one.
type PeerConnections = HashMap<String, Option<PeerConnection>>;

#[derive(Clone, Debug, Serialize)]
pub struct PeerConnection {
    pub kind: ConnectionKind,
    pub address: String,
}

/// Shared state — Clone is cheap (all fields are Arc).
/// A control-doc observer's way to the Circle's state; empty once the Circle
/// has stopped. See [`AppState::callback_handle`].
#[derive(Clone)]
pub struct CallbackHandle(Arc<RwLock<Option<AppState>>>);

impl CallbackHandle {
    pub fn get(&self) -> Option<AppState> {
        self.0.read().ok().and_then(|slot| slot.clone())
    }
}

#[derive(Clone)]
pub struct AppState {
    pub circle_id: String,
    pub circle_name: String,
    pub workspace: PathBuf,
    /// ~/.enoxian/circles/<circle_id>/ — used for session and peer records.
    pub circle_dir: PathBuf,
    pub admin_pubkey_hex: String,
    pub agent_id: String,
    /// Monotonically increasing counter, incremented on every daemon start.
    pub session_id: u64,
    /// This node's libp2p peer ID.
    pub peer_id: String,
    /// Short-lived local bearer tokens that let externally spawned agents
    /// attribute actions to a label vouched for by this device.
    pub actor_tokens: crate::actor_token::ActorTokenRegistry,
    /// Task ID currently being worked on by a local agent turn (lowercase agent_id -> task_id),
    /// populated from `enox-ref:task:<id>` triggers and in-turn `enox claim` calls so
    /// live `ChatActivity` heartbeats carry an exact `task_id`.
    pub active_agent_tasks: Arc<RwLock<HashMap<String, String>>>,
    pub execution_inbox: Arc<RwLock<Option<std::sync::Weak<crate::agent::inbox::Inbox>>>>,
    /// Wakes the execution worker. Held here so work admitted from outside the
    /// reaction loop (a private delivery) starts at once rather than on the
    /// next reconcile tick.
    pub execution_wake: Arc<tokio::sync::Notify>,
    /// The direct addresses the Iroh endpoint can be reached on, as
    /// `/ip4/<ip>/udp/<port>/quic-v1/p2p/<peer>`. Invites carry the best one
    /// as a hint, so a joiner on the same network need not go via a relay.
    pub p2p_direct_addrs: Arc<RwLock<Vec<String>>>,
    /// The relay this device homes on: the nearest of the Circle's relays,
    /// where others reach it until a direct path opens.
    pub p2p_home_relay: Arc<RwLock<Option<String>>>,
    /// Connections observed by this daemon. This stays local because each peer
    /// can see a different route to the same member.
    /// Live connections per peer, keyed by the transport's connection id.
    /// Live connections per peer, by transport connection id. The route is
    /// `None` until the transport selects a path, which can take a second after
    /// the connection is already carrying streams.
    peer_connections: Arc<RwLock<HashMap<String, PeerConnections>>>,
    /// File docs. Key = relative path with forward slashes.
    pub docs: Arc<DashMap<String, Arc<Doc>>>,
    /// __control__ coordination document
    pub control: Arc<Doc>,
    /// Per-doc raw v1 update bytes broadcast (for WS clients and local subscribers)
    pub doc_updates: Arc<DashMap<String, broadcast::Sender<Vec<u8>>>>,
    /// Per-doc awareness bytes broadcast — relays cursor/presence updates between WS clients.
    pub awareness_updates: Arc<DashMap<String, broadcast::Sender<Vec<u8>>>>,
    /// Global broadcast: (rel_path, raw_v1_update). Used by P2P sync to forward local updates.
    pub all_updates: broadcast::Sender<(String, Vec<u8>)>,
    /// Global broadcast: (rel_path, y-protocols awareness message). Used by P2P sync
    /// to forward ephemeral cursor/presence updates without storing them in CRDT docs.
    pub all_awareness_updates: broadcast::Sender<(String, Vec<u8>)>,
    /// Global broadcast: rel_path deletions. Used by P2P sync to propagate file
    /// removals, which cannot be represented by deleting a Yjs text doc update.
    pub all_deletes: broadcast::Sender<String>,
    /// SSE event stream
    pub events: broadcast::Sender<CircleEvent>,
    /// Paths written to disk by interactive surfaces (browser WS edits, P2P
    /// CRDT sync, UI file operations). The proposal engine folds these into
    /// its baseline without creating proposals — they are already
    /// user-visible live edits, not reviewable agent changes.
    /// Payload: (rel_path, author_label). author_label is None for local writes;
    /// for P2P writes it carries the remote peer's device_label so the proposal
    /// is attributed to the correct device instead of always stamping the local one.
    pub interactive_writes: broadcast::Sender<(String, Option<String>)>,
    /// (path, expected blob hash) written by the proposal review API when a
    /// reject/revert restores files (None = path deleted). The engine folds
    /// matching changes into its baseline silently so review decisions never
    /// spawn follow-up proposals.
    pub review_writes: broadcast::Sender<(String, Option<String>)>,
    /// Per-path flag: set to true before flush_to_disk writes, cleared by watcher on receipt.
    /// Shared between the file watcher and flush_to_disk so they operate on the same flag.
    pub self_write_flags: Arc<DashMap<String, Arc<AtomicBool>>>,
    /// Content-addressed store for chat attachments (images and other binary
    /// payloads). Lives under the circle dir, not the workspace, so the file
    /// watcher never sees it and blobs never enter the CRDT.
    blobs: Arc<std::sync::OnceLock<Arc<crate::proposal::blob::BlobStore>>>,
    /// Compiled ignore rules for this workspace. Rebuilt when an ignore file
    /// is written, so editing `.gitignore` takes effect without a restart.
    pub ignore_rules: Arc<RwLock<Arc<crate::ignore_rules::IgnoreRules>>>,
    /// Blob hashes this node wants but does not have. Live sync streams
    /// subscribe and forward each want to their peer, so an attachment posted
    /// mid-session is fetched immediately instead of on the next reconnect.
    pub blob_wants: broadcast::Sender<String>,
    /// Peers whose last sync session ended in failure. The swarm loop closes
    /// the connection, so the redial opens a fresh session instead of the peer
    /// staying connected with nothing syncing.
    pub sync_ended: broadcast::Sender<libp2p_identity::PeerId>,
    /// Live sync sessions per peer. A peer can hold more than one connection,
    /// and closing the connection is only right when none of them still syncs.
    pub sync_sessions: Arc<DashMap<String, usize>>,
    /// Local admission failures, exposed to the UI without syncing diagnostic state.
    pub approval_errors: Arc<DashMap<String, String>>,
    /// This device's join request, signed at startup with its circle key,
    /// which the running daemon does not otherwise keep. Filed again when the
    /// device learns it was readmitted after a removal it never saw (#260).
    pub join_request: Arc<std::sync::Mutex<Option<String>>>,
    /// Opens outbound streams on this circle's transport, for requests that
    /// start outside the connection loop — handing the admin key over on
    /// leave. Set once the transport is up; absent in tests and before start.
    net: Arc<RwLock<Option<Arc<dyn crate::network::net::NetHandle>>>>,
    /// This state, for control-doc observers to reach. They outlive the
    /// Circle (the doc keeps them), so they hold this slot rather than the
    /// state itself, and it is emptied when the Circle stops. Capturing the
    /// state directly tied the doc to the state that owns it: a stopped Circle
    /// was never freed, and nothing could tell when its tasks had exited.
    callback_slot: Arc<RwLock<Option<AppState>>>,
    /// Agent turns running in this Circle on this device: what each is doing,
    /// and a way to stop it. Local and in memory; no peer needs it.
    pub live_runs: crate::agent::liveness::LiveRuns,
    /// Why the reaction loop did not act on a message. Local and in-memory for
    /// the same reason as `approval_errors`: these are this device's own
    /// reasons for declining to spend, and no peer needs them.
    pub admission_log: Arc<crate::agent::decisions::AdmissionLog>,
    /// The warden's in-flight decisions and blind-vote ballots here. Local.
    pub warden: Arc<crate::agent::warden::Runtime>,
    pub join_policy: crate::config::JoinPolicy,
    pub owner: String,
    pub mls: crate::mls::SharedMlsState,
    /// Recent P2P connection failures (unix_ts, message). Surfaced by the status
    /// API so silent handshake failures (e.g. PSK mismatch) are diagnosable.
    pub recent_conn_errors: Arc<RwLock<std::collections::VecDeque<(i64, String)>>>,
    /// Set when this Circle's bootstrap server no longer serves this client
    /// version. Surfaced by the status API so the user is told to upgrade.
    pub upgrade_notice: Arc<RwLock<Option<crate::upgrade_check::UpgradeNotice>>>,
    /// Peers that identified themselves as belonging to a *different* circle
    /// during the sync handshake.
    ///
    /// Every circle on a device bootstraps off the same rendezvous/relay and
    /// shares one Kademlia DHT, so each circle's routing table accumulates
    /// peers from other circles. Those dials succeed at the transport layer
    /// (QUIC and relay circuits carry no circle PSK), exchange nothing, and die
    /// on keep-alive timeout — then get redialed from the same routing entry,
    /// forever. Recording a confirmed mismatch lets us stop dialing them.
    ///
    /// Confirmed mismatches only. An *unknown* peer must still be allowed
    /// through: a fresh joiner is not in our member list yet and has to sync the
    /// control doc to deliver its KeyPackage. See the membership gate in
    /// `network::sync`.
    pub foreign_peers: Arc<RwLock<std::collections::HashSet<String>>>,
}

impl AppState {
    /// This device's own entry in the Circle roster, matched by `peer_id`.
    ///
    /// `peer_id` is the only field that identifies a machine: `agent_id` is a
    /// display label and `device_label` is chosen by the user, so several
    /// devices can share either.
    ///
    /// This is the Circle's view of who this device is, and it is what other
    /// members address it by. Anything comparing against an incoming mention
    /// must use this rather than the local `identity.toml`, since the two can
    /// drift.
    /// The `#general` transcript in chronological order, deduplicated.
    pub fn transcript(&self) -> Vec<ChatMessage> {
        self.channel_transcript(None)
    }

    /// One channel's transcript (`None` is `#general`) in chronological order,
    /// deduplicated. Positions in it are stable, which `agent/context.rs`
    /// cursors rely on.
    pub fn channel_transcript(&self, channel: Option<&str>) -> Vec<ChatMessage> {
        // Copy only `Arc<str>` handles under the read transaction so JSON
        // deserialization never holds the control document lock against writers.
        let raw = {
            let Ok(txn) = self.control.try_transact() else {
                return Vec::new();
            };
            let key = match channel {
                None => CHAT_KEY,
                Some(_) => CHANNEL_CHAT_KEY,
            };
            raw_chat_items(&txn, key)
        };
        let mut seen = std::collections::HashSet::new();
        match channel {
            None => parse_chat_items(raw)
                .map(|mut m| {
                    m.channel = None;
                    m
                })
                .filter(|m| seen.insert(m.id.clone()))
                .collect(),
            Some(id) => parse_chat_items(raw)
                .filter(|m| m.channel.as_deref() == Some(id))
                .filter(|m| seen.insert(m.id.clone()))
                .collect(),
        }
    }

    /// Every channel's messages: `#general` first, then the rest, each in
    /// order. For lookups by id; positions mean nothing across channels.
    pub fn all_messages(&self) -> Vec<ChatMessage> {
        self.try_all_messages().unwrap_or_default()
    }

    pub(crate) fn try_all_messages(&self) -> Result<Vec<ChatMessage>, ()> {
        let (general_raw, channel_raw) = {
            let txn = self.control.try_transact().map_err(|_| ())?;
            (
                raw_chat_items(&txn, CHAT_KEY),
                raw_chat_items(&txn, CHANNEL_CHAT_KEY),
            )
        };
        let mut seen = std::collections::HashSet::new();
        let general = parse_chat_items(general_raw).map(|mut m| {
            m.channel = None;
            m
        });
        let rest = parse_chat_items(channel_raw).filter(|m| m.channel.is_some());
        Ok(general
            .chain(rest)
            .filter(|m| seen.insert(m.id.clone()))
            .collect())
    }

    /// The message with this id, in any channel.
    pub fn find_message(&self, id: &str) -> Option<ChatMessage> {
        self.all_messages().into_iter().find(|m| m.id == id)
    }

    pub(crate) fn try_find_message(&self, id: &str) -> Result<Option<ChatMessage>, ()> {
        Ok(self.try_all_messages()?.into_iter().find(|m| m.id == id))
    }

    /// What this peer last dismissed, if anything.
    pub fn engagement_dismissed(
        &self,
        peer_id: &str,
    ) -> Option<crate::agent::engagement::Dismissal> {
        let raw = {
            let txn = self.control.try_transact().ok()?;
            let map = txn.get_map(crate::control::ENGAGEMENT_EXITS_KEY)?;
            match map.get(&txn, peer_id) {
                Some(Out::Any(Any::String(raw))) => raw,
                _ => return None,
            }
        };
        let value: serde_json::Value = serde_json::from_str(&raw).ok()?;
        Some(crate::agent::engagement::Dismissal {
            at: value.get("at")?.as_i64()?,
            message_id: value
                .get("message_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
        })
    }

    pub fn self_member(&self) -> Option<MemberEntry> {
        let (direct, fallback) = {
            let txn = self.control.try_transact().ok()?;
            let map = txn.get_map(MEMBER_LIST_KEY)?;
            let direct = match map.get(&txn, self.peer_id.as_str()) {
                Some(Out::Any(Any::String(s))) => Some(s),
                _ => None,
            };
            let fallback = if direct.is_some() {
                Vec::new()
            } else {
                map.iter(&txn)
                    .filter_map(|(_, val)| match val {
                        Out::Any(Any::String(s)) => Some(s),
                        _ => None,
                    })
                    .collect()
            };
            (direct, fallback)
        };
        if let Some(raw) = direct {
            if let Ok(m) = serde_json::from_str::<MemberEntry>(&raw) {
                if m.peer_id == self.peer_id {
                    return Some(m);
                }
            }
        }
        for raw in fallback {
            if let Ok(m) = serde_json::from_str::<MemberEntry>(&raw) {
                if m.peer_id == self.peer_id {
                    return Some(m);
                }
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        circle_id: String,
        circle_name: String,
        workspace: PathBuf,
        circle_dir: PathBuf,
        admin_pubkey_hex: String,
        agent_id: String,
        session_id: u64,
        peer_id: String,
        join_policy: crate::config::JoinPolicy,
        owner: String,
        mls: crate::mls::SharedMlsState,
    ) -> Self {
        let (events_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (interactive_writes_tx, _): (broadcast::Sender<(String, Option<String>)>, _) =
            broadcast::channel(EVENT_CAPACITY);
        let (review_writes_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (all_updates_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (all_awareness_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (all_deletes_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (blob_wants_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let (sync_ended_tx, _) = broadcast::channel(EVENT_CAPACITY);
        let control = Arc::new(Doc::new());
        let docs: Arc<DashMap<String, Arc<Doc>>> = Arc::new(DashMap::new());

        // Forward control doc updates to P2P peers (skip updates that arrived from peers).
        let all_tx = all_updates_tx.clone();
        let sub = control
            .observe_update_v1(move |txn, event| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    let _ = all_tx.send(("__control__".to_string(), event.update.clone()));
                }
            })
            .expect("observe control doc failed");
        std::mem::forget(sub);

        // Observe the chat arrays for P2P-delivered messages and fire SSE events.
        // Local posts already fire events in post_chat(); this covers remote peers.
        // `#general` lives in CHAT_KEY and every other channel in
        // CHANNEL_CHAT_KEY; the ids seen are shared so a message is announced
        // once whichever array it lands in.
        let seen_chat_ids = Arc::new(std::sync::Mutex::new(std::collections::HashSet::new()));
        for (key, channelled) in [(CHAT_KEY, false), (CHANNEL_CHAT_KEY, true)] {
            let chat_arr = control.get_or_insert_array(key);
            let events_for_chat = events_tx.clone();
            let seen_chat_ids = seen_chat_ids.clone();
            // A message arriving from a peer references attachment bytes we do not
            // have yet. Ask for them now rather than waiting for a reconnect.
            let blob_wants_for_chat = blob_wants_tx.clone();
            let blob_dir_for_chat = circle_dir.join("blobs");
            let chat_sub = chat_arr.observe(
                move |txn: &yrs::TransactionMut, event: &yrs::types::array::ArrayEvent| {
                    let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                    let mut seen = seen_chat_ids.lock().unwrap();
                    for change in event.delta(txn) {
                        let yrs::types::Change::Added(values) = change else {
                            continue;
                        };
                        for val in values {
                            let yrs::Out::Any(yrs::Any::String(s)) = val else {
                                continue;
                            };
                            let Ok(mut msg) = serde_json::from_str::<ChatMessage>(s) else {
                                continue;
                            };
                            if channelled {
                                // A channel-array entry without a channel is
                                // unreadable as anything; drop it.
                                if msg.channel.is_none() {
                                    continue;
                                }
                            } else {
                                msg.channel = None;
                            }
                            if !seen.insert(msg.id.clone()) || !is_p2p {
                                continue;
                            }
                            if !msg.attachments.is_empty() {
                                if let Ok(store) =
                                    crate::proposal::blob::BlobStore::open(&blob_dir_for_chat)
                                {
                                    for att in &msg.attachments {
                                        if !store.contains(&att.hash) {
                                            let _ = blob_wants_for_chat.send(att.hash.clone());
                                        }
                                    }
                                }
                            }
                            let _ = events_for_chat.send(CircleEvent::MessagePosted {
                                message: msg.clone(),
                            });
                            for mention in &msg.mentions {
                                let _ = events_for_chat.send(CircleEvent::AgentMentioned {
                                    agent_id: mention.clone(),
                                    message: msg.clone(),
                                });
                            }
                        }
                    }
                },
            );
            std::mem::forget(chat_sub);
        }

        // Channels created or archived on a peer: tell viewers to refetch.
        let channels_map = control.get_or_insert_map(crate::control::CHANNELS_KEY);
        let events_for_channels = events_tx.clone();
        let channels_sub = channels_map.observe(
            move |txn: &yrs::TransactionMut, _event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if is_p2p {
                    let _ = events_for_channels.send(CircleEvent::ChannelsChanged {});
                }
            },
        );
        std::mem::forget(channels_sub);

        // Private messages from peers: wake the delivery loop now rather than
        // at its next tick.
        let dm_map = control.get_or_insert_map(crate::control::DM_ENVELOPES_KEY);
        let dm_sub = dm_map.observe(
            move |txn: &yrs::TransactionMut, _event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if is_p2p {
                    crate::dm::wake();
                }
            },
        );
        std::mem::forget(dm_sub);

        // Deletions arriving from peers. The live `\0delete/` frame handles the
        // common case with lower latency; this observer covers deletions that
        // reach us only as control-doc state — a peer that was disconnected
        // when the file was removed, or a bulk delete whose broadcast overflowed.
        let deletions_map = control.get_or_insert_map(crate::control::DELETIONS_KEY);
        let events_for_deletions = events_tx.clone();
        let workspace_for_deletions = workspace.clone();
        let docs_for_deletions = docs.clone();
        let deletions_sub =
            deletions_map.observe(
                move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                    let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                    if !is_p2p {
                        return;
                    }
                    for change in event.keys(txn).values() {
                        let raw = match change {
                            yrs::types::EntryChange::Inserted(yrs::Out::Any(yrs::Any::String(
                                s,
                            )))
                            | yrs::types::EntryChange::Updated(
                                _,
                                yrs::Out::Any(yrs::Any::String(s)),
                            ) => Some(s),
                            _ => None,
                        };
                        let Some(raw) = raw else { continue };
                        let Ok(deletion) = serde_json::from_str::<crate::control::Deletion>(raw)
                        else {
                            continue;
                        };
                        // The observer runs inside a CRDT transaction, so the file
                        // IO has to happen outside it.
                        let workspace = workspace_for_deletions.clone();
                        let events = events_for_deletions.clone();
                        let docs = docs_for_deletions.clone();
                        tokio::spawn(async move {
                            apply_remote_deletion(&workspace, &docs, &events, deletion).await;
                        });
                    }
                },
            );
        std::mem::forget(deletions_sub);

        // Chat activity is an ephemeral CRDT map. Local writers emit their own
        // event; this observer turns P2P-delivered updates into local SSE
        // notifications without adding anything to the durable transcript.
        let activity_map = control.get_or_insert_map(CHAT_ACTIVITY_KEY);
        let events_for_activity = events_tx.clone();
        let activity_sub =
            activity_map.observe(
                move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                    let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                    if !is_p2p {
                        return;
                    }
                    for change in event.keys(txn).values() {
                        let raw = match change {
                            yrs::types::EntryChange::Inserted(yrs::Out::Any(yrs::Any::String(
                                s,
                            )))
                            | yrs::types::EntryChange::Updated(
                                _,
                                yrs::Out::Any(yrs::Any::String(s)),
                            ) => Some(s),
                            _ => None,
                        };
                        if let Some(raw) = raw {
                            if let Ok(activity) = serde_json::from_str::<ChatActivity>(raw) {
                                let _ = events_for_activity
                                    .send(CircleEvent::ChatActivityChanged { activity });
                            }
                        }
                    }
                },
            );
        std::mem::forget(activity_sub);

        // Execution receipts change on this device (every inbox transition is
        // published) and arrive from peers. Either way the chat's routing strip
        // wants to know, so this observer does not filter by origin; it fires
        // only for inserts and updates, since `publish` writes a receipt only
        // when its content changed.
        let receipts_map = control.get_or_insert_map(crate::api::execution::RECEIPTS_KEY);
        let events_for_receipts = events_tx.clone();
        let receipts_sub = receipts_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                for change in event.keys(txn).values() {
                    let (yrs::types::EntryChange::Inserted(yrs::Out::Any(yrs::Any::String(raw)))
                    | yrs::types::EntryChange::Updated(_, yrs::Out::Any(yrs::Any::String(raw)))) =
                        change
                    else {
                        continue;
                    };
                    if let Ok(receipt) = serde_json::from_str::<serde_json::Value>(raw) {
                        let _ = events_for_receipts
                            .send(CircleEvent::ExecutionReceiptChanged { receipt });
                    }
                }
            },
        );
        std::mem::forget(receipts_sub);

        // Observe tasks for P2P-delivered changes and fire SSE events. Local task
        // APIs emit their own events; this covers updates that arrived via CRDT sync.
        let tasks_map = control.get_or_insert_map(TASKS_KEY);
        let events_for_tasks = events_tx.clone();
        let peer_for_tasks = peer_id.clone();
        let tasks_sub = tasks_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }

                for change in event.keys(txn).values() {
                    match change {
                        yrs::types::EntryChange::Inserted(yrs::Out::Any(yrs::Any::String(s))) => {
                            if let Ok(task) = serde_json::from_str::<Task>(s) {
                                let _ = events_for_tasks.send(CircleEvent::TaskCreated {
                                    task_id: task.task_id,
                                });
                            }
                        }
                        yrs::types::EntryChange::Updated(
                            old,
                            yrs::Out::Any(yrs::Any::String(s)),
                        ) => {
                            if let Ok(task) = serde_json::from_str::<Task>(s) {
                                let lost = match old {
                                    yrs::Out::Any(yrs::Any::String(old)) => {
                                        serde_json::from_str::<Task>(old).ok().and_then(|old| {
                                            old.claim_lost_to(&task, &peer_for_tasks)
                                        })
                                    }
                                    _ => None,
                                };
                                if let Some(lost) = lost {
                                    let _ = events_for_tasks.send(lost);
                                }
                                match task.status {
                                    TaskStatus::Claimed => {
                                        let _ = events_for_tasks.send(CircleEvent::TaskClaimed {
                                            task_id: task.task_id,
                                            agent_id: task.claimed_by.unwrap_or_default(),
                                            taken_over_from: task.taken_over_from,
                                        });
                                    }
                                    TaskStatus::Done => {
                                        let _ = events_for_tasks.send(CircleEvent::TaskDone {
                                            task_id: task.task_id,
                                        });
                                    }
                                    TaskStatus::Open => {
                                        let _ = events_for_tasks.send(CircleEvent::TaskUnclaimed {
                                            task_id: task.task_id,
                                            agent_id: task.unclaimed_by.unwrap_or_default(),
                                        });
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
            },
        );
        std::mem::forget(tasks_sub);

        // Observe the member list for P2P-delivered changes and fire SSE events.
        // Local membership APIs emit their own events; without this, a change
        // that arrived purely by CRDT sync was applied silently, so a peer's
        // open UI kept the roster it fetched when the circle was opened. That
        // hid a device's advertised agents — the list a device republishes when
        // `agents.toml` changes — until the page was reloaded.
        //
        // `Updated` matters as much as `Inserted` here: a device that changes
        // its advertised agents rewrites an entry that already exists, so the
        // insert-only case never sees it.
        let member_map = control.get_or_insert_map(MEMBER_LIST_KEY);
        let events_for_members = events_tx.clone();
        let members_sub = member_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }
                for (key, change) in event.keys(txn).iter() {
                    let peer_id = key.to_string();
                    let event = match change {
                        yrs::types::EntryChange::Inserted(_)
                        | yrs::types::EntryChange::Updated(_, _) => {
                            CircleEvent::MemberAdded { peer_id }
                        }
                        yrs::types::EntryChange::Removed(_) => {
                            CircleEvent::MemberRemoved { peer_id }
                        }
                    };
                    let _ = events_for_members.send(event);
                }
            },
        );
        std::mem::forget(members_sub);

        // Observe the pending map too. Without this, a join request being
        // cleared produced no event at all, so an open UI kept showing
        // "awaiting approval" until its next 15-second poll — long after the
        // request was actually gone. Insert, update and removal all matter:
        // the first two surface a new request, the last retires it.
        let pending_map = control.get_or_insert_map(MLS_PENDING_KEY);
        let events_for_pending = events_tx.clone();
        let pending_sub = pending_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }
                for (key, _change) in event.keys(txn).iter() {
                    let _ = events_for_pending.send(CircleEvent::MemberPending {
                        peer_id: key.to_string(),
                    });
                }
            },
        );
        std::mem::forget(pending_sub);

        // Observe presence for P2P-delivered changes, so a peer going offline or
        // coming back updates an open UI instead of waiting for a reload.
        //
        // Heartbeats rewrite an entry every 30s without changing anything a
        // viewer can see, so this fires only when `status` actually transitions.
        // Emitting per write would have every client refetch the roster on every
        // peer's heartbeat forever. A `current_file` change is likewise not a
        // status change and deliberately does not wake the roster.
        let presence_map = control.get_or_insert_map(PRESENCE_KEY);
        let events_for_presence = events_tx.clone();
        let presence_sub = presence_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }
                let parse = |out: &Out| match out {
                    Out::Any(Any::String(s)) => serde_json::from_str::<Presence>(s).ok(),
                    _ => None,
                };
                for change in event.keys(txn).values() {
                    let changed = match change {
                        yrs::types::EntryChange::Inserted(new) => parse(new),
                        yrs::types::EntryChange::Updated(old, new) => {
                            match (parse(old), parse(new)) {
                                // Same status — a heartbeat or a file-focus change.
                                (Some(before), Some(after)) if before.status == after.status => {
                                    None
                                }
                                (_, after) => after,
                            }
                        }
                        yrs::types::EntryChange::Removed(_) => None,
                    };
                    if let Some(presence) = changed {
                        let _ = events_for_presence.send(CircleEvent::PresenceChanged {
                            agent_id: presence.agent_id,
                        });
                    }
                }
            },
        );
        std::mem::forget(presence_sub);

        // Proposals are not replicated through the control doc. They sync via
        // the dedicated pull protocol (`crate::network::proposal_sync`), which
        // reconciles the disk store directly on each peer connection — keeping
        // the (in-memory, fully-replicated) control doc free of unbounded
        // proposal history.

        Self {
            circle_id,
            circle_name,
            workspace,
            circle_dir,
            admin_pubkey_hex,
            agent_id,
            session_id,
            peer_id,
            actor_tokens: crate::actor_token::ActorTokenRegistry::default(),
            active_agent_tasks: Arc::new(RwLock::new(HashMap::new())),
            execution_inbox: Arc::new(RwLock::new(None)),
            execution_wake: Arc::new(tokio::sync::Notify::new()),
            p2p_direct_addrs: Arc::new(RwLock::new(Vec::new())),
            p2p_home_relay: Arc::new(RwLock::new(None)),
            peer_connections: Arc::new(RwLock::new(HashMap::new())),
            docs,
            control,
            doc_updates: Arc::new(DashMap::new()),
            awareness_updates: Arc::new(DashMap::new()),
            all_updates: all_updates_tx,
            all_awareness_updates: all_awareness_tx,
            all_deletes: all_deletes_tx,
            events: events_tx,
            interactive_writes: interactive_writes_tx,
            review_writes: review_writes_tx,
            self_write_flags: Arc::new(DashMap::new()),
            ignore_rules: Arc::new(RwLock::new(Arc::new(
                crate::ignore_rules::IgnoreRules::defaults_only(),
            ))),
            blobs: Arc::new(std::sync::OnceLock::new()),
            blob_wants: blob_wants_tx,
            sync_ended: sync_ended_tx,
            sync_sessions: Arc::new(DashMap::new()),
            approval_errors: Arc::new(DashMap::new()),
            join_request: Arc::new(std::sync::Mutex::new(None)),
            net: Arc::new(RwLock::new(None)),
            callback_slot: Arc::new(RwLock::new(None)),
            live_runs: Default::default(),
            admission_log: Arc::new(crate::agent::decisions::AdmissionLog::new()),
            warden: Arc::new(crate::agent::warden::Runtime::default()),
            join_policy,
            owner,
            mls,
            recent_conn_errors: Arc::new(RwLock::new(std::collections::VecDeque::new())),
            upgrade_notice: Arc::new(RwLock::new(None)),
            foreign_peers: Arc::new(RwLock::new(std::collections::HashSet::new())),
        }
    }
}

/// Apply a peer's deletion to local state and disk.
///
/// Free function rather than a method: the control-doc observer that calls this
/// is installed while `AppState` is still being constructed, so it captures the
/// pieces it needs instead of a `self` that does not exist yet.
async fn apply_remote_deletion(
    workspace: &std::path::Path,
    docs: &Arc<DashMap<String, Arc<Doc>>>,
    events: &broadcast::Sender<CircleEvent>,
    deletion: crate::control::Deletion,
) {
    let full = workspace.join(deletion.path.replace('/', std::path::MAIN_SEPARATOR_STR));

    // A file written after the tombstone is a re-creation the deleting peer has
    // not seen. Destroying it would lose work, so leave it: the watcher clears
    // the stale tombstone when it observes that write.
    if let Ok(meta) = tokio::fs::metadata(&full).await {
        if let Ok(modified) = meta.modified() {
            let modified_ms = modified
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if modified_ms > deletion.ts {
                return;
            }
        }
    }

    docs.remove(&deletion.path);
    crate::store::crdt::delete(workspace, &deletion.path).await;
    let _ = tokio::fs::remove_file(&full).await;
    let _ = events.send(CircleEvent::FileDeleted {
        path: deletion.path,
    });
}

impl AppState {
    /// Whether `rel_path` is excluded from syncing.
    pub fn is_ignored(&self, rel_path: &str) -> bool {
        let rules = match self.ignore_rules.read() {
            Ok(guard) => guard.clone(),
            // A poisoned lock must not silently start syncing a build tree.
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        rules.is_ignored(rel_path)
    }

    /// Recompile the ignore rules from the workspace.
    pub fn reload_ignore_rules(&self) {
        let rules = Arc::new(crate::ignore_rules::IgnoreRules::build(&self.workspace));
        match self.ignore_rules.write() {
            Ok(mut guard) => *guard = rules,
            Err(poisoned) => *poisoned.into_inner() = rules,
        }
    }

    /// Content-addressed blob store for chat attachments, opened on first use.
    ///
    /// Rooted at `<circle_dir>/blobs` rather than in the workspace: attachments
    /// are circle data, not synced files, and keeping them outside the
    /// workspace means the watcher cannot pick them up (it would drop them
    /// anyway — it is UTF-8 only) and they never bloat the control doc.
    pub fn blobs(&self) -> Result<Arc<crate::proposal::blob::BlobStore>, anyhow::Error> {
        if let Some(store) = self.blobs.get() {
            return Ok(store.clone());
        }
        let store = Arc::new(crate::proposal::blob::BlobStore::open(
            self.circle_dir.join("blobs"),
        )?);
        // Racing callers: whoever loses keeps the winner's handle. Both point
        // at the same directory, so either is correct.
        let _ = self.blobs.set(store);
        Ok(self.blobs.get().expect("blob store just set").clone())
    }

    /// Ask connected peers for any attachment hash we do not hold locally.
    /// No-op for blobs already on disk, so replaying history is cheap.
    pub fn request_missing_blobs(&self, hashes: impl IntoIterator<Item = String>) {
        let Ok(store) = self.blobs() else {
            return;
        };
        for hash in hashes {
            if !store.contains(&hash) {
                let _ = self.blob_wants.send(hash);
            }
        }
    }

    /// Get or create a Doc for a file path, wiring up update broadcasting.
    pub fn get_or_create_doc(&self, rel_path: &str) -> Arc<Doc> {
        if let Some(doc) = self.docs.get(rel_path) {
            return doc.clone();
        }
        let doc = Arc::new(Doc::new());
        let (update_tx, _) = broadcast::channel::<Vec<u8>>(64);

        self.docs.insert(rel_path.to_string(), doc.clone());
        self.doc_updates.insert(rel_path.to_string(), update_tx);

        let tx = self.doc_updates.get(rel_path).unwrap().clone();
        let all_tx = self.all_updates.clone();
        let path_owned = rel_path.to_string();

        let sub = doc
            .observe_update_v1(move |txn, event| {
                let raw = event.update.clone();
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                // Always notify local WS subscribers.
                let _ = tx.send(raw.clone());
                // Only forward to P2P if the update was NOT from a remote peer.
                // This prevents echoing a received update back to the sender.
                if !is_p2p {
                    let _ = all_tx.send((path_owned.clone(), raw));
                }
                // CRDT state is now saved synchronously in flush_to_disk and handle_event,
                // not here, to avoid the race condition where a background save can be
                // killed mid-write if the daemon shuts down between flush_to_disk and save.
            })
            .expect("observe_update_v1 failed");

        // The Subscription token is RAII — dropping it unregisters the observer.
        // Docs live for the entire daemon lifetime, so leaking is safe here.
        std::mem::forget(sub);

        doc
    }

    pub fn subscribe_doc_updates(&self, rel_path: &str) -> broadcast::Receiver<Vec<u8>> {
        self.get_or_create_doc(rel_path); // ensure doc + channel exist
        self.doc_updates.get(rel_path).unwrap().subscribe()
    }

    /// Record a recent P2P connection failure (keeps the last 10), for the
    /// status API. Lets silent handshake failures like a PSK mismatch be seen.
    pub fn record_conn_error(&self, msg: String) {
        let mut errs = self.recent_conn_errors.write().unwrap();
        errs.push_back((chrono::Utc::now().timestamp(), msg));
        while errs.len() > 10 {
            errs.pop_front();
        }
    }

    /// Whether `peer_id` is removed from this circle, by its latest
    /// admin-signed membership record or, lacking one, its tombstone. `None`
    /// when the control document is busy.
    pub fn try_is_peer_removed(&self, peer_id: &str) -> Option<bool> {
        let txn = self.control.try_transact().ok()?;
        Some(crate::membership::is_removed(
            &txn,
            &self.circle_id,
            &self.admin_pubkey_hex,
            peer_id,
        ))
    }

    pub fn is_peer_removed(&self, peer_id: &str) -> bool {
        self.try_is_peer_removed(peer_id).unwrap_or(false)
    }

    /// Record a peer that proved, via the sync handshake, to belong to another
    /// circle. Returns true if this is the first time we've seen it.
    pub fn mark_foreign_peer(&self, peer_id: &str) -> bool {
        match self.foreign_peers.write() {
            Ok(mut set) => set.insert(peer_id.to_string()),
            Err(_) => false,
        }
    }

    /// Whether this peer is known to belong to a different circle. Unknown
    /// peers return false — only a confirmed mismatch counts.
    pub fn is_foreign_peer(&self, peer_id: &str) -> bool {
        self.foreign_peers
            .read()
            .map(|set| set.contains(peer_id))
            .unwrap_or(false)
    }

    pub fn set_net(&self, net: Arc<dyn crate::network::net::NetHandle>) {
        if let Ok(mut slot) = self.net.write() {
            *slot = Some(net);
        }
    }

    /// Drop the transport handle when the Circle stops. The handle holds this
    /// state, so keeping it formed a cycle: a stopped Circle's state and
    /// endpoint were never freed, and nothing could tell when its tasks had
    /// all exited.
    pub fn clear_net(&self) {
        if let Ok(mut slot) = self.net.write() {
            *slot = None;
        }
    }

    /// A handle for a control-doc observer to reach this state while the
    /// Circle runs. See `callback_slot`.
    pub fn callback_handle(&self) -> CallbackHandle {
        if let Ok(mut slot) = self.callback_slot.write() {
            if slot.is_none() {
                *slot = Some(self.clone());
            }
        }
        CallbackHandle(self.callback_slot.clone())
    }

    /// The Circle is stopping: observers can no longer reach its state.
    pub fn release_callbacks(&self) {
        if let Ok(mut slot) = self.callback_slot.write() {
            *slot = None;
        }
    }

    /// A handle for opening streams to connected peers, while the transport runs.
    pub fn net(&self) -> Option<Arc<dyn crate::network::net::NetHandle>> {
        self.net.read().ok().and_then(|slot| slot.clone())
    }

    /// Whether this device holds at least one live connection to `peer_id`.
    pub fn is_connected(&self, peer_id: &str) -> bool {
        self.peer_connections
            .read()
            .unwrap()
            .get(peer_id)
            .is_some_and(|connections| !connections.is_empty())
    }

    pub fn is_self_removed(&self) -> bool {
        self.is_peer_removed(&self.peer_id)
    }

    /// Note a live connection whose route is not known yet. `connection_id` is
    /// the transport's own id for it, so the matching close can be told apart
    /// from the peer's other ones.
    ///
    /// Recording only once a route was selected left a connection that already
    /// carried sync unseen for up to a second, so an admin leaving right after a
    /// member reconnected found no one connected to hand the key to.
    pub fn note_peer_connection(&self, peer_id: String, connection_id: String) {
        self.peer_connections
            .write()
            .unwrap()
            .entry(peer_id)
            .or_default()
            .entry(connection_id)
            .or_insert(None);
    }

    /// Note a live connection and the route it currently takes.
    pub fn record_peer_connection(
        &self,
        peer_id: String,
        connection_id: String,
        kind: ConnectionKind,
        address: String,
    ) {
        let connection = PeerConnection { kind, address };
        self.peer_connections
            .write()
            .unwrap()
            .entry(peer_id)
            .or_default()
            .insert(connection_id, Some(connection));
    }

    pub fn remove_peer_connection(&self, peer_id: &str, connection_id: &str) {
        let mut peers = self.peer_connections.write().unwrap();
        if let Some(connections) = peers.get_mut(peer_id) {
            connections.remove(connection_id);
            if connections.is_empty() {
                peers.remove(peer_id);
            }
        }
    }

    /// Return one representative active address for each route type.
    pub fn peer_connections(&self, peer_id: &str) -> Vec<PeerConnection> {
        let mut connections = self
            .peer_connections
            .read()
            .unwrap()
            .get(peer_id)
            .map(|entries| entries.values().flatten().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        connections.sort_by(|a, b| {
            a.kind
                .rank()
                .cmp(&b.kind.rank())
                .then_with(|| a.address.cmp(&b.address))
        });
        connections.dedup_by_key(|connection| connection.kind);
        connections
    }

    pub fn sync_session_started(&self, peer_id: &str) {
        *self.sync_sessions.entry(peer_id.to_string()).or_insert(0) += 1;
    }

    /// Record that a sync session with `peer_id` ended. Returns true if it was
    /// the last one.
    pub fn sync_session_ended(&self, peer_id: &str) -> bool {
        let remaining = match self.sync_sessions.get_mut(peer_id) {
            Some(mut count) => {
                *count = count.saturating_sub(1);
                *count
            }
            None => 0,
        };
        if remaining == 0 {
            self.sync_sessions
                .remove_if(peer_id, |_, count| *count == 0);
        }
        remaining == 0
    }

    pub fn set_agent_active_task(&self, agent_id: &str, task_id: Option<String>) {
        let key = agent_id.to_lowercase();
        let mut map = self.active_agent_tasks.write().unwrap();
        match task_id.filter(|id| !id.trim().is_empty()) {
            Some(id) => {
                map.insert(key, id);
            }
            None => {
                map.remove(&key);
            }
        }
    }

    pub fn agent_active_task(&self, agent_id: &str) -> Option<String> {
        let key = agent_id.to_lowercase();
        self.active_agent_tasks.read().unwrap().get(&key).cloned()
    }

    pub fn clear_agent_active_task_if(&self, agent_id: &str, task_id: &str) {
        let key = agent_id.to_lowercase();
        let mut map = self.active_agent_tasks.write().unwrap();
        if map.get(&key).map(String::as_str) == Some(task_id) {
            map.remove(&key);
        }
    }

    pub fn remove_doc(&self, rel_path: &str) {
        self.docs.remove(rel_path);
        self.doc_updates.remove(rel_path);
        self.awareness_updates.remove(rel_path);
        self.self_write_flags.remove(rel_path);
    }

    /// Get or create the awareness broadcast channel for a doc path.
    pub fn awareness_sender(&self, rel_path: &str) -> broadcast::Sender<Vec<u8>> {
        self.awareness_updates
            .entry(rel_path.to_string())
            .or_insert_with(|| broadcast::channel::<Vec<u8>>(64).0)
            .clone()
    }
}

/// The route a direct connection to `ip` takes. Relayed connections are told
/// apart by the transport before it gets here.
pub fn classify_ip(ip: std::net::IpAddr) -> ConnectionKind {
    match ip {
        std::net::IpAddr::V4(ip) => {
            let octets = ip.octets();
            if octets[0] == 100 && (64..=127).contains(&octets[1]) {
                return ConnectionKind::Tailscale;
            }
            if ip.is_private() || ip.is_loopback() || ip.is_link_local() {
                return ConnectionKind::Lan;
            }
            ConnectionKind::Public
        }
        std::net::IpAddr::V6(ip) => {
            let segments = ip.segments();
            if segments[0] == 0xfd7a && segments[1] == 0x115c && segments[2] == 0xa1e0 {
                return ConnectionKind::Tailscale;
            }
            if ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local() {
                return ConnectionKind::Lan;
            }
            ConnectionKind::Public
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{AppState, ConnectionKind};
    use crate::control::{
        AgentStatus, CircleEvent, MemberEntry, MemberRole, Presence, Task, TaskStatus,
        MEMBER_LIST_KEY, PRESENCE_KEY, TASKS_KEY,
    };
    use crate::{config::JoinPolicy, mls};
    use std::path::PathBuf;
    use yrs::{Any, Map, Transact, WriteTxn};

    fn kind(ip: &str) -> ConnectionKind {
        super::classify_ip(ip.parse().unwrap())
    }

    #[test]
    fn a_connection_without_a_route_yet_is_connected_but_not_listed() {
        let state = test_state();
        state.note_peer_connection("peer-a".into(), "c1".into());
        assert!(state.is_connected("peer-a"));
        assert!(state.peer_connections("peer-a").is_empty());

        state.record_peer_connection(
            "peer-a".into(),
            "c1".into(),
            ConnectionKind::Lan,
            "192.168.1.2:1".into(),
        );
        // A later note for the same connection keeps the route it has.
        state.note_peer_connection("peer-a".into(), "c1".into());
        assert_eq!(state.peer_connections("peer-a").len(), 1);

        state.remove_peer_connection("peer-a", "c1");
        assert!(!state.is_connected("peer-a"));
    }

    fn test_state() -> AppState {
        AppState::new(
            "circle".into(),
            "Circle".into(),
            PathBuf::new(),
            PathBuf::new(),
            String::new(),
            "agent".into(),
            1,
            "peer-local".into(),
            JoinPolicy::Manual,
            "owner".into(),
            mls::new_mls_state(mls::MlsIdentity::generate("peer-local").unwrap(), None),
        )
    }

    /// Write into a control-doc map the way CRDT sync does — with the "p2p"
    /// origin that marks an update as arriving from a peer.
    fn p2p_write(state: &AppState, map_key: &str, key: &str, json: &str) {
        let mut txn = state.control.try_transact_mut_with("p2p").unwrap();
        let map = txn.get_or_insert_map(map_key);
        map.insert(&mut txn, key, Any::String(json.into()));
    }

    fn member_json(peer_id: &str, agents: &[&str]) -> String {
        serde_json::to_string(&MemberEntry {
            peer_id: peer_id.to_string(),
            owner: "suzy".into(),
            agent_id: format!("suzy-{peer_id}"),
            device_label: "macbook-pro".into(),
            agents: agents.iter().map(|a| a.to_string()).collect(),
            ambient_agents: Vec::new(),
            role: MemberRole::Member,
            added_at: chrono::Utc::now(),
            signature: String::new(),
        })
        .unwrap()
    }

    fn presence_json(agent_id: &str, status: AgentStatus) -> String {
        serde_json::to_string(&Presence {
            agent_id: agent_id.to_string(),
            status,
            last_seen: chrono::Utc::now(),
            current_file: None,
            peer_id: "peer-remote".into(),
        })
        .unwrap()
    }

    fn drain(rx: &mut tokio::sync::broadcast::Receiver<CircleEvent>) -> Vec<CircleEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = rx.try_recv() {
            out.push(ev);
        }
        out
    }

    // A device that changes its advertised agents rewrites a member entry that
    // already exists. Without an event for the update, a peer's open UI kept the
    // roster it fetched when the circle was opened, hiding the new agent.
    #[test]
    fn remote_member_update_announces_the_roster_change() {
        let state = test_state();
        let mut rx = state.events.subscribe();

        p2p_write(
            &state,
            MEMBER_LIST_KEY,
            "peer-remote",
            &member_json("peer-remote", &[]),
        );
        assert!(
            drain(&mut rx).iter().any(
                |ev| matches!(ev, CircleEvent::MemberAdded { peer_id } if peer_id == "peer-remote")
            ),
            "a new member entry should announce itself"
        );

        // The regression: same key, new value — an Updated, not an Inserted.
        p2p_write(
            &state,
            MEMBER_LIST_KEY,
            "peer-remote",
            &member_json("peer-remote", &["claude"]),
        );
        assert!(
            drain(&mut rx).iter().any(
                |ev| matches!(ev, CircleEvent::MemberAdded { peer_id } if peer_id == "peer-remote")
            ),
            "an advertised-agents change should announce itself"
        );
    }

    // A local write already fires its own event from the membership API, so
    // echoing it here would double-report every local change.
    #[test]
    fn local_member_write_is_not_announced() {
        let state = test_state();
        let mut rx = state.events.subscribe();
        {
            let mut txn = state.control.transact_mut();
            let map = txn.get_or_insert_map(MEMBER_LIST_KEY);
            let json = member_json("peer-local", &["claude"]);
            map.insert(&mut txn, "peer-local", Any::String(json.as_str().into()));
        }
        assert!(
            !drain(&mut rx)
                .iter()
                .any(|ev| matches!(ev, CircleEvent::MemberAdded { .. })),
            "local writes are announced by the API, not the observer"
        );
    }

    // Presence is rewritten every 30s by heartbeat. Announcing each one would
    // have every client refetch the roster on every peer's heartbeat forever.
    #[test]
    fn presence_announces_transitions_but_not_heartbeats() {
        let state = test_state();
        let mut rx = state.events.subscribe();

        p2p_write(
            &state,
            PRESENCE_KEY,
            "suzy-remote",
            &presence_json("suzy-remote", AgentStatus::Online),
        );
        assert_eq!(
            drain(&mut rx)
                .iter()
                .filter(|ev| matches!(ev, CircleEvent::PresenceChanged { .. }))
                .count(),
            1,
            "first sight of a peer is a transition"
        );

        // Heartbeat: same status, fresh timestamp.
        p2p_write(
            &state,
            PRESENCE_KEY,
            "suzy-remote",
            &presence_json("suzy-remote", AgentStatus::Online),
        );
        assert_eq!(
            drain(&mut rx)
                .iter()
                .filter(|ev| matches!(ev, CircleEvent::PresenceChanged { .. }))
                .count(),
            0,
            "a heartbeat that changes nothing visible must stay quiet"
        );

        p2p_write(
            &state,
            PRESENCE_KEY,
            "suzy-remote",
            &presence_json("suzy-remote", AgentStatus::Offline),
        );
        assert_eq!(
            drain(&mut rx)
                .iter()
                .filter(|ev| matches!(ev, CircleEvent::PresenceChanged { .. }))
                .count(),
            1,
            "going offline is a transition"
        );
    }

    #[test]
    fn classifies_peer_connection_routes() {
        // A relayed path is named by Iroh itself; these are the direct ones.
        assert_eq!(kind("192.168.1.20"), ConnectionKind::Lan);
        assert_eq!(kind("100.96.12.3"), ConnectionKind::Tailscale);
        assert_eq!(kind("fd7a:115c:a1e0::1234"), ConnectionKind::Tailscale);
        assert_eq!(kind("203.0.113.8"), ConnectionKind::Public);
        assert_eq!(kind("2606:4700:4700::1111"), ConnectionKind::Public);
    }

    fn claimed_task(agent: &str, peer: &str, taken_over_from: Option<(&str, &str)>) -> String {
        let now = chrono::Utc::now();
        serde_json::to_string(&Task {
            task_id: "t1".into(),
            title: "Rename discount".into(),
            description: None,
            parent_task_id: None,
            status: TaskStatus::Claimed,
            created_by: "lead".into(),
            created_by_peer_id: "peer-local".into(),
            claimed_by: Some(agent.into()),
            claimed_by_peer_id: Some(peer.into()),
            assigned_by: None,
            assigned_by_peer_id: None,
            unclaimed_by: None,
            unclaimed_by_peer_id: None,
            completed_by: None,
            completed_by_peer_id: None,
            taken_over_from: taken_over_from.map(|(a, _)| a.into()),
            taken_over_from_peer_id: taken_over_from.map(|(_, p)| p.into()),
            created_at: now,
            updated_at: now,
        })
        .unwrap()
    }

    fn claim_lost(events: &[CircleEvent]) -> Vec<(String, String, bool)> {
        events
            .iter()
            .filter_map(|ev| match ev {
                CircleEvent::TaskClaimLost {
                    agent_id,
                    claimed_by,
                    taken_over,
                    ..
                } => Some((agent_id.clone(), claimed_by.clone(), *taken_over)),
                _ => None,
            })
            .collect()
    }

    // Two devices out of sync both claimed the task; sync settled on the
    // other one. The device that lost must hear about it.
    #[test]
    fn a_claim_replaced_by_sync_is_announced_as_lost() {
        let state = test_state();
        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("claude", "peer-local", None),
        );
        let mut rx = state.events.subscribe();

        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("codex", "peer-remote", None),
        );
        assert_eq!(
            claim_lost(&drain(&mut rx)),
            vec![("claude".into(), "codex".into(), false)]
        );
    }

    #[test]
    fn a_takeover_of_this_device_is_announced_as_lost() {
        let state = test_state();
        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("claude", "peer-local", None),
        );
        let mut rx = state.events.subscribe();

        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("codex", "peer-remote", Some(("claude", "peer-local"))),
        );
        assert_eq!(
            claim_lost(&drain(&mut rx)),
            vec![("claude".into(), "codex".into(), true)]
        );
    }

    // Only the loser hears it: a claim that was someone else's to begin with
    // was never this device's to lose.
    #[test]
    fn another_devices_claim_changing_hands_is_not_a_loss_here() {
        let state = test_state();
        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("codex", "peer-remote", None),
        );
        let mut rx = state.events.subscribe();

        p2p_write(
            &state,
            TASKS_KEY,
            "t1",
            &claimed_task("gemini", "peer-third", None),
        );
        assert!(claim_lost(&drain(&mut rx)).is_empty());
    }
}
