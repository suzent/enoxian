//! Minimal MLS delivery stream used before content encryption is available.
//!
//! Only public membership material, Welcomes and MLS commits cross this stream.
//! It is protected by libp2p Noise, but the circle PSK guards direct TCP only:
//! QUIC and relayed connections reach it without one. So what a peer gets, and
//! what it may write, depends on whether it holds a leaf in our MLS group. A
//! peer without one exchanges only its own entries, plus its own Welcome and
//! removal. Workspace/control content uses the MLS-encrypted v2 protocols.

use anyhow::{Context, Result};
use libp2p_identity::PeerId;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing::warn;
use yrs::{Array, Map, Out, ReadTxn, Transact, WriteTxn};

use crate::control::{
    MlsCommitEntry, MEMBERSHIP_KEY, MEMBER_LIST_KEY, MLS_COMMITS_KEY, MLS_KEY_PACKAGES_KEY,
    MLS_KEY_PACKAGE_BINDINGS_KEY, MLS_OWNER_CLAIMS_KEY, MLS_PENDING_KEY, MLS_PQ_KEY_PACKAGES_KEY,
    MLS_PQ_RETRY_KEY, MLS_REMOVED_KEY, MLS_WELCOMES_KEY,
};
use crate::network::net::PeerStream;
use crate::state::AppState;

const MAX_FRAME: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Snapshot {
    circle_id: String,
    sender_peer_id: String,
    key_packages: Vec<(String, String)>,
    /// KeyPackages for the post-quantum ciphersuite. Absent from older peers.
    #[serde(default)]
    key_packages_pq: Vec<(String, String)>,
    /// Requests to be readmitted to a post-quantum group; see
    /// `MLS_PQ_RETRY_KEY`. Absent from older peers.
    #[serde(default)]
    pq_retry: Vec<(String, String)>,
    /// Absent from peers that predate KeyPackage bindings.
    #[serde(default)]
    key_package_bindings: Vec<(String, String)>,
    owner_claims: Vec<(String, String)>,
    pending: Vec<(String, String)>,
    members: Vec<(String, String)>,
    removed: Vec<(String, String)>,
    /// Admin-signed membership records. Absent from older peers. Relayed to
    /// anyone, since each carries its own authority (see `crate::membership`):
    /// a removed device gets its readmission this way, being refused sync.
    #[serde(default)]
    membership: Vec<(String, String)>,
    welcome: Option<String>,
    commits: Vec<MlsCommitEntry>,
}

/// Contention retry budget for the control doc.
///
/// This is the plaintext recovery path out of an MLS epoch deadlock: once two
/// devices are on different epochs, neither can decrypt the other's CRDT
/// frames, so the commits needed to catch up can only arrive here. Giving up
/// on a momentarily busy control doc makes that deadlock permanent — and the
/// control doc is the busiest doc in a circle, so "momentarily busy" is the
/// normal case rather than the exception.
const CONTENTION_RETRIES: u32 = 10;
const CONTENTION_BACKOFF: std::time::Duration = std::time::Duration::from_millis(50);

fn map_strings_in<T: ReadTxn>(txn: &T, key: &str) -> Vec<(String, String)> {
    let Some(map) = txn.get_map(key) else {
        return Vec::new();
    };
    let mut values: Vec<_> = map
        .iter(txn)
        .filter_map(|(key, value)| match value {
            Out::Any(yrs::Any::String(value)) => Some((key.to_string(), value.to_string())),
            _ => None,
        })
        .collect();
    values.sort_by(|a, b| a.0.cmp(&b.0));
    values
}

/// Build the snapshot from a single read transaction.
///
/// Previously each field took its own transaction — seven acquisitions per
/// snapshot, every one an independent chance to abort the whole bootstrap.
/// One transaction is both cheaper and a consistent view of the group state.
fn try_snapshot(state: &AppState, receiver: &PeerId) -> Option<Snapshot> {
    let txn = state.control.try_transact().ok()?;
    let mut commits: Vec<MlsCommitEntry> = txn
        .get_array(MLS_COMMITS_KEY)
        .into_iter()
        .flat_map(|commits| commits.iter(&txn))
        .filter_map(|value| match value {
            Out::Any(yrs::Any::String(value)) => serde_json::from_str(&value).ok(),
            _ => None,
        })
        .collect();
    commits.sort_by_key(|entry: &MlsCommitEntry| entry.epoch);
    let receiver = receiver.to_string();
    Some(Snapshot {
        circle_id: state.circle_id.clone(),
        sender_peer_id: state.peer_id.clone(),
        key_packages: map_strings_in(&txn, MLS_KEY_PACKAGES_KEY),
        key_packages_pq: map_strings_in(&txn, MLS_PQ_KEY_PACKAGES_KEY),
        pq_retry: map_strings_in(&txn, MLS_PQ_RETRY_KEY),
        key_package_bindings: map_strings_in(&txn, MLS_KEY_PACKAGE_BINDINGS_KEY),
        owner_claims: map_strings_in(&txn, MLS_OWNER_CLAIMS_KEY),
        pending: map_strings_in(&txn, MLS_PENDING_KEY),
        members: map_strings_in(&txn, MEMBER_LIST_KEY),
        removed: map_strings_in(&txn, MLS_REMOVED_KEY),
        membership: crate::membership::entries(&txn),
        welcome: map_strings_in(&txn, MLS_WELCOMES_KEY)
            .into_iter()
            .find(|(peer, _)| peer == &receiver)
            .map(|(_, value)| value),
        commits,
    })
}

/// Whether `peer` holds a leaf in our MLS group.
///
/// The only membership a peer cannot claim for itself: a leaf is added by an
/// admin's commit. The member list is no proof — this stream merges entries a
/// joiner writes about itself into it, before anyone has approved it.
async fn is_group_member(state: &AppState, peer: &str) -> bool {
    state
        .mls
        .lock()
        .await
        .group
        .as_ref()
        .is_some_and(|group| group.leaf_index_for_peer(peer).is_some())
}

impl Snapshot {
    /// What a peer outside the group may see: our own entries, which a joiner
    /// needs the admin to receive, and its own Welcome and removal. Not the
    /// member list, other join requests, owner claims or commits.
    fn for_non_member(mut self, receiver: &str) -> Self {
        let sender = self.sender_peer_id.clone();
        let keep = |entries: &mut Vec<(String, String)>, peer: &str| {
            entries.retain(|(key, _)| key == peer);
        };
        keep(&mut self.key_packages, &sender);
        keep(&mut self.key_packages_pq, &sender);
        keep(&mut self.pq_retry, &sender);
        keep(&mut self.key_package_bindings, &sender);
        keep(&mut self.owner_claims, &sender);
        keep(&mut self.pending, &sender);
        keep(&mut self.members, &sender);
        keep(&mut self.removed, receiver);
        let own_records = format!("{receiver}#");
        self.membership
            .retain(|(key, _)| key.starts_with(&own_records));
        self.commits.clear();
        self
    }
}

async fn snapshot(state: &AppState, receiver: &PeerId) -> Result<Snapshot> {
    let receiver_id = receiver.to_string();
    // Judged per snapshot, so the first one after admission is complete.
    let member = is_group_member(state, &receiver_id).await;
    for attempt in 0..CONTENTION_RETRIES {
        if let Some(snapshot) = try_snapshot(state, receiver) {
            return Ok(if member {
                snapshot
            } else {
                snapshot.for_non_member(&receiver_id)
            });
        }
        tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
    }
    anyhow::bail!("circle state busy after retries; could not build MLS bootstrap snapshot")
}

/// Send what a bootstrap write created to every peer.
///
/// Bootstrap writes carry the "p2p" origin so the observers that act on a
/// peer's changes (approval, chat, presence) treat them as such. But the items
/// are new, authored by this device, and the control doc's forwarder skips
/// "p2p" writes — so peers never received them. Every later change from this
/// device follows them in its update sequence, and Yjs holds an update back
/// until all before it have arrived: this device's chat, presence and
/// membership then stopped reaching its peers until the next full catch-up,
/// with nothing logged on either side.
fn forward(state: &AppState, update: Vec<u8>) {
    let _ = state.all_updates.send(("__control__".to_string(), update));
}

/// Merge every incoming map under one write transaction, retrying on contention.
async fn merge_maps(state: &AppState, groups: &[(&str, &[(String, String)])]) -> Result<()> {
    for attempt in 0..CONTENTION_RETRIES {
        {
            if let Ok(mut txn) = state.control.try_transact_mut_with("p2p") {
                let mut wrote = false;
                for (key, entries) in groups {
                    let map = txn.get_or_insert_map(*key);
                    for (entry_key, value) in entries.iter() {
                        let unchanged = map
                            .get(&txn, entry_key.as_str())
                            .is_some_and(|current| current.to_string(&txn) == *value);
                        if !unchanged {
                            map.insert(&mut txn, entry_key.as_str(), value.as_str());
                            wrote = true;
                        }
                    }
                }
                let update = wrote.then(|| txn.encode_update_v1());
                drop(txn);
                if let Some(update) = update {
                    forward(state, update);
                }
                return Ok(());
            }
        }
        tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
    }
    anyhow::bail!("circle state busy after retries; MLS bootstrap merge deferred")
}

async fn apply_snapshot(state: &AppState, peer: PeerId, incoming: Snapshot) -> Result<()> {
    // This exchange is not MLS-encrypted, which makes it the only place a
    // peer's Circle can be established before any key agreement. The sync
    // handshake carries `circle_id` too, but inside the encrypted envelope —
    // so a peer from another Circle fails decryption there long before the
    // check runs, and could never be identified. Record it here instead, so
    // the swarm stops dialing it.
    if incoming.circle_id != state.circle_id {
        if state.mark_foreign_peer(&peer.to_string()) {
            warn!(
                "[mls-bootstrap] {peer} belongs to circle {}; suppressing further dials from circle {}",
                incoming.circle_id, state.circle_id
            );
        }
        anyhow::bail!("bootstrap circle mismatch");
    }
    anyhow::ensure!(
        incoming.sender_peer_id == peer.to_string(),
        "bootstrap peer mismatch"
    );
    // A peer speaks for its own KeyPackage only. Merging every entry let two
    // peers with different values under one key overwrite each other on every
    // exchange — the admin's stale copy of a rejoined device's old KeyPackage
    // against the new one the device just published — and let any peer
    // publish a KeyPackage under another's id.
    let own = |entries: &[(String, String)]| -> Vec<(String, String)> {
        entries
            .iter()
            .filter(|(peer_id, _)| *peer_id == incoming.sender_peer_id)
            .cloned()
            .collect()
    };
    let key_packages = own(&incoming.key_packages);
    let key_packages_pq = own(&incoming.key_packages_pq);
    let pq_retry = own(&incoming.pq_retry);
    let key_package_bindings = own(&incoming.key_package_bindings);
    // A peer outside the group speaks for itself alone: its join request,
    // self-entry and owner claim. Otherwise anyone who reached this stream
    // could list itself as a member, file requests for others, or tombstone a
    // real member. Commits still apply below: MLS verifies those itself, and a
    // member we only think is outside because we are behind is exactly who
    // carries the commits we lack.
    let member = is_group_member(state, &incoming.sender_peer_id).await;
    let (owner_claims, pending, members, removed) = if member {
        (
            incoming.owner_claims.clone(),
            incoming.pending.clone(),
            incoming.members.clone(),
            incoming.removed.clone(),
        )
    } else {
        (
            own(&incoming.owner_claims),
            own(&incoming.pending),
            own(&incoming.members),
            Vec::new(),
        )
    };
    // Signed records need no trust in the sender, so they are taken from
    // anyone. Each lives under its own key and is never rewritten: one already
    // held is skipped, so two copies differing only in `at` cannot flip back
    // and forth between peers.
    let mut membership = crate::membership::accept_relayed(
        &state.circle_id,
        &state.admin_pubkey_hex,
        &incoming.membership,
    );
    if !membership.is_empty() {
        match state.control.try_transact() {
            Ok(txn) => {
                let held = txn.get_map(MEMBERSHIP_KEY);
                membership.retain(|(key, _)| {
                    held.as_ref()
                        .is_none_or(|map| map.get(&txn, key.as_str()).is_none())
                });
            }
            // Unable to tell which are new, take none this time; the peer
            // resends its snapshot when anything changes, and on reconnect.
            Err(_) => membership.clear(),
        }
    }
    merge_maps(
        state,
        &[
            (MEMBERSHIP_KEY, &membership),
            (MLS_KEY_PACKAGES_KEY, &key_packages),
            (MLS_PQ_KEY_PACKAGES_KEY, &key_packages_pq),
            (MLS_PQ_RETRY_KEY, &pq_retry),
            (MLS_KEY_PACKAGE_BINDINGS_KEY, &key_package_bindings),
            (MLS_OWNER_CLAIMS_KEY, &owner_claims),
            (MLS_PENDING_KEY, &pending),
            (MEMBER_LIST_KEY, &members),
            (MLS_REMOVED_KEY, &removed),
        ],
    )
    .await?;

    if let Some(welcome) = incoming.welcome {
        crate::lifecycle::consume_welcome(welcome.clone(), state.mls.clone(), state.clone()).await;
        merge_maps(
            state,
            &[(MLS_WELCOMES_KEY, &[(state.peer_id.clone(), welcome)][..])],
        )
        .await?;
    }

    // This stream is how a removed device usually learns it was removed: its
    // own tombstone or record arrives here, and sync is refused from then on.
    crate::lifecycle::settle_own_standing(state).await;

    for entry in incoming.commits {
        crate::lifecycle::apply_commit_entry(entry.clone(), state.mls.clone(), state.clone()).await;
        let json = serde_json::to_string(&entry)?;
        append_commit(state, json).await?;
    }
    Ok(())
}

/// Append a commit to the shared log if it is not already there, retrying on
/// contention. Dropping a commit here is what strands a peer on an old epoch.
async fn append_commit(state: &AppState, json: String) -> Result<()> {
    for attempt in 0..CONTENTION_RETRIES {
        {
            if let Ok(mut txn) = state.control.try_transact_mut_with("p2p") {
                let commits_ref = txn.get_or_insert_array(MLS_COMMITS_KEY);
                let exists = commits_ref
                    .iter(&txn)
                    .any(|value| value.to_string(&txn) == json);
                if !exists {
                    commits_ref.push_back(&mut txn, json);
                    let update = txn.encode_update_v1();
                    drop(txn);
                    forward(state, update);
                }
                return Ok(());
            }
        }
        tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
    }
    anyhow::bail!("circle state busy after retries; MLS commit not recorded")
}

async fn write_snapshot<W: AsyncWriteExt + Unpin>(writer: &mut W, value: &Snapshot) -> Result<()> {
    let bytes = serde_json::to_vec(value)?;
    anyhow::ensure!(bytes.len() <= MAX_FRAME, "MLS bootstrap frame too large");
    writer
        .write_all(&(bytes.len() as u32).to_be_bytes())
        .await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_snapshot<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<Snapshot> {
    let mut len = [0; 4];
    reader.read_exact(&mut len).await?;
    let len = u32::from_be_bytes(len) as usize;
    anyhow::ensure!(len <= MAX_FRAME, "MLS bootstrap frame too large: {len}");
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).await?;
    serde_json::from_slice(&bytes).context("decoding MLS bootstrap snapshot")
}

struct SnapshotReader {
    incoming: tokio::sync::mpsc::Receiver<Result<Snapshot>>,
    task: tokio::task::JoinHandle<()>,
}

impl SnapshotReader {
    fn spawn<R: AsyncReadExt + Unpin + Send + 'static>(mut reader: R) -> Self {
        let (sender, incoming) = tokio::sync::mpsc::channel(16);
        let task = tokio::spawn(async move {
            loop {
                let result = read_snapshot(&mut reader).await;
                let stop = result.is_err();
                if sender.send(result).await.is_err() || stop {
                    break;
                }
            }
        });
        Self { incoming, task }
    }

    async fn recv(&mut self) -> Result<Snapshot> {
        self.incoming
            .recv()
            .await
            .context("MLS bootstrap reader stopped")?
    }
}

impl Drop for SnapshotReader {
    fn drop(&mut self) {
        self.task.abort();
    }
}

pub async fn run(peer: PeerId, stream: PeerStream, state: AppState, initiator: bool) {
    if let Err(error) = run_inner(peer, stream, &state, initiator).await {
        warn!("[mls-bootstrap] {peer}: bootstrap ended: {error}");
    }
}

async fn run_inner(
    peer: PeerId,
    stream: PeerStream,
    state: &AppState,
    initiator: bool,
) -> Result<()> {
    let (mut reader, mut writer) = tokio::io::split(stream);
    let first = snapshot(state, &peer).await?;
    let remote = if initiator {
        write_snapshot(&mut writer, &first).await?;
        read_snapshot(&mut reader).await?
    } else {
        let remote = read_snapshot(&mut reader).await?;
        write_snapshot(&mut writer, &first).await?;
        remote
    };
    apply_snapshot(state, peer, remote).await?;

    let mut interval = tokio::time::interval(std::time::Duration::from_millis(500));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut last_sent = serde_json::to_vec(&first)?;
    // read_exact is not cancellation-safe: a timer tick after consuming part
    // of a frame would discard its progress and interpret JSON as a length.
    // Only the channel receive competes with ticks; the socket reader persists.
    let mut incoming = SnapshotReader::spawn(reader);
    loop {
        tokio::select! {
            remote = incoming.recv() => apply_snapshot(state, peer, remote?).await?,
            _ = interval.tick() => {
                let next = snapshot(state, &peer).await?;
                let encoded = serde_json::to_vec(&next)?;
                if encoded != last_sent {
                    write_snapshot(&mut writer, &next).await?;
                    last_sent = encoded;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::{
        pin::Pin,
        task::{Context as TaskContext, Poll},
        time::Duration,
    };
    use tokio::io::{AsyncRead, ReadBuf};

    struct CountReads {
        inner: tokio::io::DuplexStream,
        consumed: Arc<AtomicUsize>,
    }

    impl AsyncRead for CountReads {
        fn poll_read(
            mut self: Pin<&mut Self>,
            cx: &mut TaskContext<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<std::io::Result<()>> {
            let before = buf.filled().len();
            let result = Pin::new(&mut self.inner).poll_read(cx, buf);
            self.consumed
                .fetch_add(buf.filled().len() - before, Ordering::SeqCst);
            result
        }
    }

    fn snapshot_value(circle: &str) -> Snapshot {
        Snapshot {
            circle_id: circle.into(),
            sender_peer_id: "peer".into(),
            key_packages: vec![],
            key_packages_pq: vec![],
            pq_retry: vec![],
            key_package_bindings: vec![],
            owner_claims: vec![],
            pending: vec![],
            members: vec![],
            removed: vec![],
            membership: vec![],
            welcome: None,
            commits: vec![],
        }
    }

    async fn fragmented_snapshot(split: usize) {
        let (mut writer, reader) = tokio::io::duplex(4096);
        let consumed = Arc::new(AtomicUsize::new(0));
        let mut reader = SnapshotReader::spawn(CountReads {
            inner: reader,
            consumed: consumed.clone(),
        });
        let value = snapshot_value("enoxian");
        let payload = serde_json::to_vec(&value).unwrap();
        let mut frame = (payload.len() as u32).to_be_bytes().to_vec();
        frame.extend_from_slice(&payload);
        writer.write_all(&frame[..split]).await.unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while consumed.load(Ordering::SeqCst) < split {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        // Force several timer wins after the socket has consumed a partial
        // header/payload. Each win cancels recv, but must not cancel the read.
        let mut ticks = tokio::time::interval(Duration::from_millis(1));
        for _ in 0..3 {
            tokio::select! {
                result = reader.recv() => panic!("partial frame completed: {result:?}"),
                _ = ticks.tick() => {}
            }
        }
        writer.write_all(&frame[split..]).await.unwrap();
        write_snapshot(&mut writer, &snapshot_value("second"))
            .await
            .unwrap();
        let first = tokio::time::timeout(Duration::from_secs(2), reader.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(first.circle_id, "enoxian");
        let second = tokio::time::timeout(Duration::from_secs(2), reader.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(second.circle_id, "second");
        drop(writer);
        assert!(tokio::time::timeout(Duration::from_secs(2), reader.recv())
            .await
            .unwrap()
            .is_err());
    }

    /// A peer that only gets what this device sends live must still see a
    /// change made after a bootstrap write. The bootstrap write used to stay
    /// local, and the peer held every later update from this device back.
    #[tokio::test]
    async fn bootstrap_writes_reach_peers_so_later_changes_apply() {
        use yrs::{updates::decoder::Decode, Map, ReadTxn, Transact, Update};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::new(
            "circle".into(),
            "test".into(),
            dir.path().into(),
            dir.path().into(),
            String::new(),
            "agent".into(),
            1,
            libp2p_identity::Keypair::generate_ed25519()
                .public()
                .to_peer_id()
                .to_string(),
            crate::config::JoinPolicy::Auto,
            "owner".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("local").unwrap(), None),
        );
        let mut sent = state.all_updates.subscribe();

        let entries = [("peer-b".to_string(), "{}".to_string())];
        merge_maps(&state, &[(MLS_PENDING_KEY, &entries[..])])
            .await
            .unwrap();
        append_commit(&state, "commit-1".into()).await.unwrap();
        {
            let mut txn = state.control.transact_mut();
            let presence = txn.get_or_insert_map("presence");
            presence.insert(&mut txn, "agent", "here");
        }

        let peer = yrs::Doc::new();
        while let Ok((path, update)) = sent.try_recv() {
            assert_eq!(path, "__control__");
            peer.transact_mut()
                .apply_update(Update::decode_v1(&update).unwrap())
                .unwrap();
        }
        let txn = peer.transact();
        let get = |key: &str, field: &str| {
            txn.get_map(key)
                .and_then(|map| map.get(&txn, field))
                .map(|v| v.to_string(&txn))
        };
        assert_eq!(
            get("presence", "agent").as_deref(),
            Some("here"),
            "the later change applied"
        );
        assert_eq!(get(MLS_PENDING_KEY, "peer-b").as_deref(), Some("{}"));
        assert_eq!(txn.get_array(MLS_COMMITS_KEY).map(|a| a.len(&txn)), Some(1));
    }

    #[tokio::test]
    async fn partial_header_survives_timer_ticks() {
        fragmented_snapshot(2).await;
    }

    #[tokio::test]
    async fn partial_payload_survives_timer_ticks() {
        fragmented_snapshot(8).await;
    }

    #[tokio::test]
    async fn truncated_frame_and_oversized_frame_report_errors() {
        for header in [32u32, MAX_FRAME as u32 + 1] {
            let (mut writer, stream) = tokio::io::duplex(64);
            let mut reader = SnapshotReader::spawn(stream);
            writer.write_all(&header.to_be_bytes()).await.unwrap();
            drop(writer);
            let error = tokio::time::timeout(Duration::from_secs(2), reader.recv())
                .await
                .unwrap()
                .unwrap_err();
            if header > MAX_FRAME as u32 {
                assert!(error.to_string().contains("frame too large"));
            } else {
                assert!(error.to_string().contains("early eof"));
            }
        }
    }

    #[tokio::test]
    async fn dropping_reader_closes_pending_socket() {
        let (mut writer, stream) = tokio::io::duplex(64);
        let reader = SnapshotReader::spawn(stream);
        drop(reader);
        let mut byte = [0];
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), writer.read(&mut byte))
                .await
                .unwrap()
                .unwrap(),
            0
        );
    }

    /// A peer's snapshot speaks for its own KeyPackage only. Otherwise the
    /// admin's stale copy of a rejoined device's old KeyPackage and the new one
    /// the device publishes overwrite each other on every exchange, and any
    /// peer could plant a KeyPackage under someone else's id.
    #[tokio::test]
    async fn a_snapshot_merges_only_the_senders_own_key_package() {
        use yrs::{Map, ReadTxn, Transact, WriteTxn};
        let dir = tempfile::tempdir().unwrap();
        let identity = crate::mls::MlsIdentity::generate("local").unwrap();
        let state = AppState::new(
            "circle".into(),
            "test".into(),
            dir.path().into(),
            dir.path().into(),
            String::new(),
            "agent".into(),
            1,
            libp2p_identity::Keypair::generate_ed25519()
                .public()
                .to_peer_id()
                .to_string(),
            crate::config::JoinPolicy::Auto,
            "owner".into(),
            crate::mls::new_mls_state(identity, None),
        );
        let sender = libp2p_identity::Keypair::generate_ed25519()
            .public()
            .to_peer_id();
        {
            let mut txn = state.control.transact_mut();
            let packages = txn.get_or_insert_map(MLS_KEY_PACKAGES_KEY);
            packages.insert(&mut txn, "victim", "victims-own");
        }
        let mut incoming = snapshot_value("circle");
        incoming.sender_peer_id = sender.to_string();
        incoming.key_packages = vec![
            (sender.to_string(), "senders-own".into()),
            ("victim".into(), "planted".into()),
        ];
        incoming.key_package_bindings = vec![("victim".into(), "planted".into())];

        apply_snapshot(&state, sender, incoming).await.unwrap();

        let txn = state.control.transact();
        let get = |key: &str, peer: &str| {
            txn.get_map(key)
                .and_then(|m| m.get(&txn, peer))
                .map(|v| v.to_string(&txn))
        };
        assert_eq!(
            get(MLS_KEY_PACKAGES_KEY, &sender.to_string()).as_deref(),
            Some("senders-own")
        );
        assert_eq!(
            get(MLS_KEY_PACKAGES_KEY, "victim").as_deref(),
            Some("victims-own")
        );
        assert_eq!(get(MLS_KEY_PACKAGE_BINDINGS_KEY, "victim"), None);
    }

    fn peer() -> PeerId {
        libp2p_identity::Keypair::generate_ed25519()
            .public()
            .to_peer_id()
    }

    /// A state whose MLS group holds this device and, when given, `member`.
    async fn group_state(dir: &std::path::Path, member: Option<&PeerId>) -> AppState {
        administered_state(dir, member, String::new()).await
    }

    /// As [`group_state`], in a circle whose admin key is `admin_pubkey_hex`.
    async fn administered_state(
        dir: &std::path::Path,
        member: Option<&PeerId>,
        admin_pubkey_hex: String,
    ) -> AppState {
        let local = peer().to_string();
        let identity = crate::mls::MlsIdentity::generate(&local).unwrap();
        let mut group = crate::mls::MlsGroupManager::create(&identity).unwrap();
        if let Some(member) = member {
            let theirs = crate::mls::MlsIdentity::generate(&member.to_string()).unwrap();
            group
                .add_member(&identity, &theirs.generate_key_package().unwrap())
                .unwrap();
        }
        AppState::new(
            "circle".into(),
            "test".into(),
            dir.into(),
            dir.into(),
            admin_pubkey_hex,
            "agent".into(),
            1,
            local,
            crate::config::JoinPolicy::Auto,
            "owner".into(),
            crate::mls::new_mls_state(identity, Some(group)),
        )
    }

    fn seed(state: &AppState, entries: &[(&str, &str)]) {
        let mut txn = state.control.transact_mut();
        for (key, peer) in entries {
            let map = txn.get_or_insert_map(*key);
            map.insert(&mut txn, *peer, format!("{key}:{peer}"));
        }
        let commit = MlsCommitEntry {
            epoch: 1,
            data_hex: String::new(),
            sender_peer_id: state.peer_id.clone(),
            ratchet_tree_hex: String::new(),
            group: None,
        };
        txn.get_or_insert_array(MLS_COMMITS_KEY)
            .push_back(&mut txn, serde_json::to_string(&commit).unwrap());
    }

    fn keys(entries: &[(String, String)]) -> Vec<&str> {
        entries.iter().map(|(key, _)| key.as_str()).collect()
    }

    /// QUIC and relayed connections carry no circle PSK, so anyone who can
    /// reach a member opens this stream. Outside the group it learns nothing
    /// about the Circle beyond what concerns it.
    #[tokio::test]
    async fn a_peer_outside_the_group_sees_only_our_entries_and_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let state = group_state(dir.path(), None).await;
        let me = state.peer_id.clone();
        let (joiner, other) = (peer(), peer().to_string());
        let joiner_id = joiner.to_string();
        seed(
            &state,
            &[
                (MEMBER_LIST_KEY, &me),
                (MEMBER_LIST_KEY, &other),
                (MLS_PENDING_KEY, &other),
                (MLS_OWNER_CLAIMS_KEY, &me),
                (MLS_OWNER_CLAIMS_KEY, &other),
                (MLS_KEY_PACKAGES_KEY, &me),
                (MLS_KEY_PACKAGES_KEY, &other),
                (MLS_REMOVED_KEY, &other),
                (MLS_REMOVED_KEY, &joiner_id),
                (MLS_WELCOMES_KEY, &joiner_id),
                (MLS_WELCOMES_KEY, &other),
            ],
        );

        let sent = snapshot(&state, &joiner).await.unwrap();

        assert_eq!(keys(&sent.members), [me.as_str()]);
        assert_eq!(keys(&sent.owner_claims), [me.as_str()]);
        assert_eq!(keys(&sent.key_packages), [me.as_str()]);
        assert!(sent.pending.is_empty());
        assert_eq!(keys(&sent.removed), [joiner_id.as_str()]);
        assert_eq!(
            sent.welcome.as_deref(),
            Some(format!("{MLS_WELCOMES_KEY}:{joiner_id}").as_str())
        );
        assert!(sent.commits.is_empty());
    }

    #[tokio::test]
    async fn a_group_member_gets_the_whole_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let member = peer();
        let state = group_state(dir.path(), Some(&member)).await;
        let other = peer().to_string();
        seed(
            &state,
            &[
                (MEMBER_LIST_KEY, &other),
                (MLS_PENDING_KEY, &other),
                (MLS_REMOVED_KEY, &other),
            ],
        );

        let sent = snapshot(&state, &member).await.unwrap();

        assert_eq!(keys(&sent.members), [other.as_str()]);
        assert_eq!(keys(&sent.pending), [other.as_str()]);
        assert_eq!(keys(&sent.removed), [other.as_str()]);
        assert_eq!(sent.commits.len(), 1);
    }

    /// A joiner's own request, self-entry and owner claim must still reach the
    /// admin. Anything it says about others must not: listing a stranger as a
    /// member, or tombstoning a real one.
    #[tokio::test]
    async fn a_peer_outside_the_group_writes_only_its_own_entries() {
        let dir = tempfile::tempdir().unwrap();
        let member = peer();
        let state = group_state(dir.path(), Some(&member)).await;
        let victim = peer().to_string();
        let incoming = |sender: &PeerId| {
            let sender = sender.to_string();
            let mut snapshot = snapshot_value("circle");
            snapshot.sender_peer_id = sender.clone();
            for (field, key) in [
                (&mut snapshot.members, MEMBER_LIST_KEY),
                (&mut snapshot.pending, MLS_PENDING_KEY),
                (&mut snapshot.owner_claims, MLS_OWNER_CLAIMS_KEY),
            ] {
                field.push((sender.clone(), format!("{key}:{sender}")));
                field.push((victim.clone(), format!("{key}:planted-by-{sender}")));
            }
            snapshot.removed = vec![(victim.clone(), format!("removed-by-{sender}"))];
            snapshot
        };
        let stored = |key: &str, peer: &str| {
            let txn = state.control.transact();
            txn.get_map(key)
                .and_then(|m| m.get(&txn, peer))
                .map(|v| v.to_string(&txn))
        };

        let joiner = peer();
        apply_snapshot(&state, joiner, incoming(&joiner))
            .await
            .unwrap();
        for key in [MEMBER_LIST_KEY, MLS_PENDING_KEY, MLS_OWNER_CLAIMS_KEY] {
            assert_eq!(
                stored(key, &joiner.to_string()),
                Some(format!("{key}:{joiner}"))
            );
            assert_eq!(stored(key, &victim), None, "{key} planted by outsider");
        }
        assert_eq!(stored(MLS_REMOVED_KEY, &victim), None);

        // A member still relays what it knows about others: that is how an
        // inviter forwards a join request to the admin.
        apply_snapshot(&state, member, incoming(&member))
            .await
            .unwrap();
        assert_eq!(
            stored(MLS_PENDING_KEY, &victim),
            Some(format!("{MLS_PENDING_KEY}:planted-by-{member}"))
        );
        assert_eq!(
            stored(MLS_REMOVED_KEY, &victim),
            Some(format!("removed-by-{member}"))
        );
    }

    fn membership_record(
        admin: &libp2p_identity::Keypair,
        peer: &str,
        standing: crate::membership::Standing,
        gen: u64,
    ) -> (String, String) {
        let record = crate::membership::MembershipRecord {
            peer_id: peer.into(),
            standing,
            gen,
            at: chrono::Utc::now(),
            admin_signature: hex::encode(
                admin
                    .sign(crate::membership::message("circle", peer, standing, gen).as_bytes())
                    .unwrap(),
            ),
        };
        (record.key(), serde_json::to_string(&record).unwrap())
    }

    /// A removed device is refused sync, so the bootstrap stream is the only
    /// way its readmission reaches it. It gets its own records and no one
    /// else's (#260).
    #[tokio::test]
    async fn a_device_outside_the_group_gets_its_own_membership_records() {
        use crate::membership::Standing;
        let dir = tempfile::tempdir().unwrap();
        let admin = libp2p_identity::Keypair::generate_ed25519();
        let state = administered_state(
            dir.path(),
            None,
            hex::encode(admin.public().encode_protobuf()),
        )
        .await;
        let (removed, other) = (peer(), peer().to_string());
        let removed_id = removed.to_string();
        {
            let mut txn = state.control.transact_mut();
            let map = txn.get_or_insert_map(MEMBERSHIP_KEY);
            for (peer, standing, gen) in [
                (&removed_id, Standing::Out, 1),
                (&removed_id, Standing::In, 2),
                (&other, Standing::Out, 1),
            ] {
                let (key, json) = membership_record(&admin, peer, standing, gen);
                map.insert(&mut txn, key.as_str(), json.as_str());
            }
        }

        let sent = snapshot(&state, &removed).await.unwrap();
        let mut got = keys(&sent.membership);
        got.sort();
        let mut want = [format!("{removed_id}#1#out"), format!("{removed_id}#2#in")];
        want.sort();
        assert_eq!(got, want.iter().map(String::as_str).collect::<Vec<_>>());
    }

    /// Signed records carry their own authority, so they are taken from
    /// anyone, including the device they are about. Unsigned or forged ones
    /// are not, and a record already held is never rewritten.
    #[tokio::test]
    async fn signed_membership_records_are_taken_from_anyone_and_forgeries_from_no_one() {
        use crate::membership::Standing;
        let dir = tempfile::tempdir().unwrap();
        let admin = libp2p_identity::Keypair::generate_ed25519();
        let state = administered_state(
            dir.path(),
            None,
            hex::encode(admin.public().encode_protobuf()),
        )
        .await;
        let device = peer();
        let device_id = device.to_string();
        seed(&state, &[(MLS_REMOVED_KEY, &device_id)]);
        assert!(state.is_peer_removed(&device_id));

        let stranger = libp2p_identity::Keypair::generate_ed25519();
        let forged = membership_record(&stranger, &device_id, Standing::In, 5);
        let mut incoming = snapshot_value("circle");
        incoming.sender_peer_id = device_id.clone();
        incoming.membership = vec![forged];
        apply_snapshot(&state, device, incoming).await.unwrap();
        assert!(state.is_peer_removed(&device_id), "a forged readmission");

        let genuine = membership_record(&admin, &device_id, Standing::In, 1);
        let mut incoming = snapshot_value("circle");
        incoming.sender_peer_id = device_id.clone();
        incoming.membership = vec![genuine.clone()];
        apply_snapshot(&state, device, incoming).await.unwrap();
        assert!(
            !state.is_peer_removed(&device_id),
            "relayed by the device itself"
        );

        // The same record again, re-timestamped and re-signed: kept as it was.
        let again = membership_record(&admin, &device_id, Standing::In, 1);
        assert_ne!(again.1, genuine.1);
        let mut incoming = snapshot_value("circle");
        incoming.sender_peer_id = device_id.clone();
        incoming.membership = vec![again];
        apply_snapshot(&state, device, incoming).await.unwrap();
        let txn = state.control.transact();
        let held = txn
            .get_map(MEMBERSHIP_KEY)
            .and_then(|m| m.get(&txn, genuine.0.as_str()))
            .map(|v| v.to_string(&txn));
        assert_eq!(held, Some(genuine.1));
    }
}
