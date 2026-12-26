/// P2P sync handler — runs the y-sync protocol over a peer stream.
///
/// Protocol (deadlock-free):
///   Initiator: sends [count][SyncStep1...] → reads [SyncStep2...][count_r][SyncStep1_r...] → sends [SyncStep2_r...]
///   Responder: reads [count][SyncStep1...] → sends [SyncStep2...][count_r][SyncStep1_r...] → reads [SyncStep2_r...]
///   Both: enter continuous Update/SyncStep1 exchange (see IncomingEvent).
///
/// Framing: [4-byte path len][path UTF-8][4-byte data len][y-sync bytes]
use anyhow::{Context, Result};
use libp2p_identity::PeerId;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tracing::{debug, info, warn};
use yrs::sync::protocol::{Message, SyncMessage};
use yrs::updates::decoder::{Decode, DecoderV1};
use yrs::updates::encoder::{Encode, Encoder, EncoderV1};
use yrs::{
    encoding::read::Cursor, Any, Doc, GetString, Map, Out, ReadTxn, StateVector, Transact, Update,
};

use crate::control::MLS_REMOVED_KEY;
use crate::network::net::PeerStream;
use crate::state::CircleState;

const MAX_FRAME_BYTES: usize = 64 * 1024 * 1024;

/// The coordination document's name among the synced docs.
const CONTROL_PATH: &str = "__control__";
const AWARENESS_PATH_PREFIX: &str = "\0awareness/";
const DELETE_PATH_PREFIX: &str = "\0delete/";
const REVOKED_PATH: &str = "\0revoked";
const SESSION_PATH: &str = "\0session";
/// A peer asking us for one content-addressed blob by hash.
const BLOB_WANT_PATH_PREFIX: &str = "\0blob-want/";
/// The answer: raw blob bytes. Frames are length-prefixed and sealed, so the
/// payload is binary-safe and needs no base64 (unlike the proposal bundle
/// path, which embeds blobs in JSON).
const BLOB_DATA_PATH_PREFIX: &str = "\0blob-data/";
const SESSION_HELLO_MAGIC: &[u8] = b"enoxian-sync-session-v2\0";

/// Doc-lock contention retry budget.
///
/// A `try_transact` failure means another writer holds the doc for the duration
/// of one update application — microseconds to low milliseconds. It is never a
/// reason to abort a sync, but we must not block the runtime waiting either
/// (that is what caused the WebUI lockups these `try_*` calls were introduced
/// for). So: retry with a short async backoff, which yields to the scheduler.
///
/// This matters most in large circles. Every one of these calls sits in a loop
/// over all docs, so a per-doc failure probability compounds across the whole
/// workspace — a circle with hundreds of files hits a busy doc on almost every
/// pass, while a three-file circle almost never does.
const CONTENTION_RETRIES: u32 = 8;
const CONTENTION_BACKOFF: std::time::Duration = std::time::Duration::from_millis(25);

/// Read a doc's state vector, retrying while another writer holds the lock.
///
/// On exhaustion returns an empty state vector — "I know nothing about this
/// doc" — which makes the peer send us its full state. Costs bandwidth, but
/// converges, and keeps the handshake's frame count intact (the reader expects
/// exactly one frame per path, so an early return here would desync framing).
async fn state_vector_retry(doc: &Doc, path: &str) -> StateVector {
    for attempt in 0..CONTENTION_RETRIES {
        if let Ok(txn) = doc.try_transact() {
            return txn.state_vector();
        }
        tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
    }
    warn!("[sync] {path}: state busy after retries; requesting full state from peer");
    StateVector::default()
}

/// Encode a doc's diff against `sv`, retrying while another writer holds the lock.
///
/// On exhaustion returns an empty diff rather than aborting. The doc is not
/// dropped from the sync: the continuous exchange forwards later edits, the
/// peer can ask for it explicitly with a resync request, and a lagged broadcast
/// still triggers a full-state resend.
async fn encode_diff_retry(doc: &Doc, sv: &StateVector, path: &str) -> Vec<u8> {
    for attempt in 0..CONTENTION_RETRIES {
        if let Ok(txn) = doc.try_transact() {
            return txn.encode_diff_v1(sv);
        }
        tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
    }
    warn!("[sync] {path}: state busy after retries; sending empty diff (catch-up will resend)");
    Vec::new()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PeerSession {
    circle_id: Option<String>,
    session_id: u64,
    you_are_removed: bool,
    control_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SessionHello {
    circle_id: String,
    session_id: u64,
    #[serde(default)]
    you_are_removed: bool,
    /// The sender keeps no files: it syncs the control doc and attachments,
    /// and has no use for file docs, their cursors or their deletions. A peer
    /// that predates the field sends them anyway, and the sender drops them.
    /// This saves bandwidth and is not a permission: a member may read every
    /// file whatever it says here.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    control_only: bool,
}

// ── Wire helpers ──────────────────────────────────────────────────────────────

async fn write_frame<W: AsyncWriteExt + Unpin>(
    w: &mut W,
    state: &CircleState,
    path: &str,
    data: &[u8],
) -> Result<()> {
    let pb = path.as_bytes();
    let mut plaintext = Vec::with_capacity(8 + pb.len() + data.len());
    plaintext.extend_from_slice(&(pb.len() as u32).to_be_bytes());
    plaintext.extend_from_slice(pb);
    plaintext.extend_from_slice(&(data.len() as u32).to_be_bytes());
    plaintext.extend_from_slice(data);
    let frame = crate::network::content_crypto::seal(
        state,
        crate::network::content_crypto::FrameKind::Crdt,
        &plaintext,
    )
    .await?;
    anyhow::ensure!(frame.len() <= MAX_FRAME_BYTES, "sync frame too large");
    w.write_all(&(frame.len() as u32).to_be_bytes()).await?;
    w.write_all(&frame).await?;
    w.flush().await?;
    Ok(())
}

async fn read_frame<R: AsyncReadExt + Unpin>(
    r: &mut R,
    state: &CircleState,
) -> Result<(String, Vec<u8>)> {
    let mut u32buf = [0u8; 4];
    r.read_exact(&mut u32buf).await?;
    let frame_len = u32::from_be_bytes(u32buf) as usize;
    anyhow::ensure!(
        frame_len <= MAX_FRAME_BYTES,
        "sync frame too large: {frame_len}"
    );
    let mut frame = vec![0; frame_len];
    r.read_exact(&mut frame).await?;
    let plaintext = crate::network::content_crypto::open(
        state,
        crate::network::content_crypto::FrameKind::Crdt,
        &frame,
    )
    .await?;
    let mut cursor = std::io::Cursor::new(plaintext);
    std::io::Read::read_exact(&mut cursor, &mut u32buf)?;
    let plen = u32::from_be_bytes(u32buf) as usize;
    anyhow::ensure!(plen <= MAX_FRAME_BYTES, "sync path too large");
    let mut pbuf = vec![0; plen];
    std::io::Read::read_exact(&mut cursor, &mut pbuf)?;
    let path = String::from_utf8(pbuf)?;
    std::io::Read::read_exact(&mut cursor, &mut u32buf)?;
    let dlen = u32::from_be_bytes(u32buf) as usize;
    anyhow::ensure!(dlen <= MAX_FRAME_BYTES, "sync payload too large");
    let mut data = vec![0; dlen];
    std::io::Read::read_exact(&mut cursor, &mut data)?;
    anyhow::ensure!(
        cursor.position() as usize == cursor.get_ref().len(),
        "trailing sync frame bytes"
    );
    Ok((path, data))
}

async fn write_u32<W: AsyncWriteExt + Unpin>(w: &mut W, n: u32) -> Result<()> {
    w.write_all(&n.to_be_bytes()).await?;
    w.flush().await?;
    Ok(())
}

async fn write_awareness_frame<W: AsyncWriteExt + Unpin>(
    w: &mut W,
    state: &CircleState,
    path: &str,
    data: &[u8],
) -> Result<()> {
    let path = format!("{AWARENESS_PATH_PREFIX}{path}");
    write_frame(w, state, &path, data).await
}

async fn flush_pending_awareness<W: AsyncWriteExt + Unpin>(
    w: &mut W,
    state: &CircleState,
    rx: &mut tokio::sync::broadcast::Receiver<(String, Vec<u8>)>,
    peer_id: PeerId,
    control_only: bool,
) -> Result<()> {
    loop {
        match rx.try_recv() {
            Ok(_) if control_only => {}
            Ok((path, data)) => write_awareness_frame(w, state, &path, &data).await?,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Lagged(n)) => {
                debug!("[sync] lagged {n} awareness updates to {peer_id}");
                continue;
            }
            Err(TryRecvError::Closed) => break,
        }
    }
    Ok(())
}

async fn read_u32<R: AsyncReadExt + Unpin>(r: &mut R) -> Result<u32> {
    let mut buf = [0u8; 4];
    r.read_exact(&mut buf).await?;
    Ok(u32::from_be_bytes(buf))
}

fn encode_sync(msg: Message) -> Vec<u8> {
    let mut enc = EncoderV1::new();
    msg.encode(&mut enc);
    enc.to_vec()
}

fn encode_session_hello(state: &CircleState, you_are_removed: bool) -> Result<Vec<u8>> {
    let hello = SessionHello {
        circle_id: state.circle_id.clone(),
        session_id: state.session_id,
        you_are_removed,
        control_only: state.files.is_none(),
    };
    let mut bytes = Vec::with_capacity(SESSION_HELLO_MAGIC.len() + 96);
    bytes.extend_from_slice(SESSION_HELLO_MAGIC);
    bytes.extend_from_slice(&serde_json::to_vec(&hello)?);
    Ok(bytes)
}

fn decode_session_hello(data: &[u8]) -> Result<PeerSession> {
    if let Some(json) = data.strip_prefix(SESSION_HELLO_MAGIC) {
        let hello: SessionHello =
            serde_json::from_slice(json).context("invalid sync session hello")?;
        return Ok(PeerSession {
            circle_id: Some(hello.circle_id),
            session_id: hello.session_id,
            you_are_removed: hello.you_are_removed,
            control_only: hello.control_only,
        });
    }

    // Backward compatibility for peers that only sent an 8-byte session_id.
    if data.len() == 8 {
        return Ok(PeerSession {
            circle_id: None,
            session_id: u64::from_be_bytes(data.try_into().unwrap()),
            you_are_removed: false,
            control_only: false,
        });
    }

    Err(anyhow::anyhow!("invalid sync session frame"))
}

async fn write_session_hello<W: AsyncWriteExt + Unpin>(
    w: &mut W,
    state: &CircleState,
    you_are_removed: bool,
) -> Result<()> {
    let hello = encode_session_hello(state, you_are_removed)?;
    write_frame(w, state, SESSION_PATH, &hello).await
}

async fn read_session_hello<R: AsyncReadExt + Unpin>(
    r: &mut R,
    state: &CircleState,
) -> Result<PeerSession> {
    let (path, data) = read_frame(r, state).await?;
    if path != SESSION_PATH {
        return Err(anyhow::anyhow!("expected sync session frame, got {path:?}"));
    }
    decode_session_hello(&data)
}

// ── Events from the reader task to the writer loop ───────────────────────────

#[derive(Debug)]
enum IncomingEvent {
    /// Peer sent an Update or SyncStep2 — apply locally
    Apply { path: String, raw_update: Vec<u8> },
    /// Peer sent SyncStep1 (they lagged and need our state) — send SyncStep2 back
    ResyncRequest { path: String, sv: Vec<u8> },
    /// Peer sent an ephemeral y-protocols awareness update for a file doc.
    Awareness { path: String, data: Vec<u8> },
    /// Peer deleted a file doc.
    Delete { path: String },
    /// Peer wants a blob we may hold.
    BlobWant { hash: String },
    /// Peer sent blob bytes we asked for.
    BlobData { hash: String, bytes: Vec<u8> },
    /// The remote peer has revoked this device's Circle membership.
    Revoked,
    /// A frame this version does not understand.
    Unrecognized { path: String },
    /// The stream ended or could not be read; carries the reason.
    Closed(String),
}

fn parse_frame(path: String, data: &[u8]) -> IncomingEvent {
    if path == REVOKED_PATH {
        return IncomingEvent::Revoked;
    }
    if let Some(doc_path) = path.strip_prefix(DELETE_PATH_PREFIX) {
        return IncomingEvent::Delete {
            path: doc_path.to_string(),
        };
    }

    if let Some(hash) = path.strip_prefix(BLOB_WANT_PATH_PREFIX) {
        return IncomingEvent::BlobWant {
            hash: hash.to_string(),
        };
    }
    if let Some(hash) = path.strip_prefix(BLOB_DATA_PATH_PREFIX) {
        return IncomingEvent::BlobData {
            hash: hash.to_string(),
            bytes: data.to_vec(),
        };
    }

    if let Some(doc_path) = path.strip_prefix(AWARENESS_PATH_PREFIX) {
        return IncomingEvent::Awareness {
            path: doc_path.to_string(),
            data: data.to_vec(),
        };
    }

    let mut dec = DecoderV1::new(Cursor::new(data));
    match Message::decode(&mut dec) {
        Ok(Message::Sync(SyncMessage::SyncStep1(sv))) => IncomingEvent::ResyncRequest {
            path,
            sv: sv.encode_v1(),
        },
        Ok(Message::Sync(SyncMessage::SyncStep2(raw)))
        | Ok(Message::Sync(SyncMessage::Update(raw))) => IncomingEvent::Apply {
            path,
            raw_update: raw,
        },
        _ => IncomingEvent::Unrecognized { path },
    }
}

/// Store a blob delivered by a peer.
///
/// The hash is the identity *and* the integrity check: content that does not
/// hash to the name it arrived under is dropped, so a peer cannot substitute
/// different bytes for an attachment another member posted.
fn apply_blob(state: &CircleState, hash: &str, bytes: &[u8]) {
    let Ok(store) = state.blobs() else {
        return;
    };
    if store.contains(hash) {
        return;
    }
    if crate::blob::BlobStore::hash(bytes) != hash {
        warn!("[sync] discarded blob {hash}: content hash mismatch");
        return;
    }
    if let Err(error) = store.put(bytes) {
        warn!("[sync] storing blob {hash}: {error}");
        return;
    }
    // Wake any transcript that rendered a placeholder for this attachment.
    let _ = state
        .events
        .send(crate::control::CircleEvent::AttachmentAvailable {
            hash: hash.to_string(),
        });
}

// ── Apply an update to the local CRDT ────────────────────────────────────────

fn device_label_for_peer(state: &CircleState, peer_id: &PeerId) -> Option<String> {
    use crate::control::{MemberEntry, MEMBER_LIST_KEY};
    use yrs::Map;
    let peer_str = peer_id.to_string();
    let txn = state.control.try_transact().ok()?;
    let map = txn.get_map(MEMBER_LIST_KEY)?;
    match map.get(&txn, &peer_str) {
        Some(Out::Any(Any::String(s))) => serde_json::from_str::<MemberEntry>(&s)
            .ok()
            .map(|e| e.device_label),
        _ => None,
    }
}

/// Outcome of one attempt to apply a peer update.
enum ApplyOutcome {
    Applied,
    /// The doc is locked by another writer — worth retrying.
    Busy,
    /// Malformed or unapplicable update — retrying cannot help.
    Fatal,
}

/// One attempt, kept synchronous so the transaction guard (which is not `Send`)
/// never spans an await point and `run_sync` stays spawnable.
fn try_apply_once(doc: &Doc, raw: &[u8], path: &str) -> ApplyOutcome {
    let update = match Update::decode_v1(raw) {
        Ok(update) => update,
        Err(e) => {
            warn!("[sync] decode_v1 for {path}: {e}");
            return ApplyOutcome::Fatal;
        }
    };
    // "p2p" origin so the observer skips forwarding this back to all_updates,
    // preventing the update from echoing to the peer that just sent it.
    let Ok(mut txn) = doc.try_transact_mut_with("p2p") else {
        return ApplyOutcome::Busy;
    };
    let tasks_before = (path == CONTROL_PATH).then(|| raw_tasks(&txn));
    if let Err(e) = txn.apply_update(update) {
        warn!("[sync] apply_update for {path}: {e}");
        return ApplyOutcome::Fatal;
    }
    drop(txn);
    if let Some(before) = tasks_before {
        keep_later_tasks(doc, before);
    }
    ApplyOutcome::Applied
}

fn raw_tasks(txn: &impl ReadTxn) -> HashMap<String, Arc<str>> {
    use yrs::Map;
    txn.get_map(crate::control::TASKS_KEY)
        .into_iter()
        .flat_map(|tasks| {
            tasks
                .iter(txn)
                .filter_map(|(id, value)| match value {
                    Out::Any(Any::String(raw)) => Some((id.to_string(), raw)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Put back each task that the update just applied replaced with an earlier
/// state of itself (see [`Task::supersedes`](crate::control::Task::supersedes)).
///
/// Written as this device's own edit rather than with the "p2p" origin, so it
/// reaches the peers that settled on the earlier state too.
fn keep_later_tasks(doc: &Doc, before: HashMap<String, Arc<str>>) {
    use crate::control::{Task, TASKS_KEY};
    use yrs::Map;
    let outdated = |now: &str, before: &str| {
        matches!(
            (serde_json::from_str::<Task>(now), serde_json::from_str::<Task>(before)),
            (Ok(now), Ok(before)) if before.supersedes(&now)
        )
    };
    let replaced: Vec<_> = {
        let txn = doc.transact();
        let now = raw_tasks(&txn);
        before
            .into_iter()
            .filter(|(id, before)| {
                now.get(id)
                    .is_some_and(|now| now != before && outdated(now, before))
            })
            .collect()
    };
    if replaced.is_empty() {
        return;
    }
    let mut txn = doc.transact_mut();
    let Some(tasks) = txn.get_map(TASKS_KEY) else {
        return;
    };
    for (id, before) in replaced {
        // Checked again: the task may have moved on between the transactions.
        let still_outdated = matches!(
            tasks.get(&txn, &id),
            Some(Out::Any(Any::String(now))) if outdated(&now, &before)
        );
        if still_outdated {
            info!("[sync] kept the later state of task {id} over a peer's outdated copy");
            tasks.insert(&mut txn, id, Any::String(before));
        }
    }
}

/// Apply an update received from a peer, retrying while the doc is busy.
///
/// Returning false tears the sync down and forces a reconnect that re-sends
/// everything from scratch, so a doc that is merely locked for a moment must
/// not be allowed to cause one.
///
/// `live` marks an update from the steady-state loop. Those come straight from
/// the peer that made them — `p2p` updates are never forwarded — so an edit to
/// a path bound on this device can be pinned on that peer. A handshake diff
/// can carry anyone's edits, the holder's own included, and is not checked.
async fn apply_update(
    state: &CircleState,
    path: &str,
    raw: &[u8],
    peer_id: PeerId,
    live: bool,
) -> bool {
    // No files here: a peer that does not know that sends them all the same.
    if path != CONTROL_PATH && state.files.is_none() {
        return true;
    }

    // A peer that has not yet seen the deletion will keep offering the file.
    // Applying it would recreate the doc and write the file back to disk, so
    // the deletion would bounce between peers forever. The control doc is
    // exempt: it is what carries the tombstone in the first place.
    if path != CONTROL_PATH && crate::deletions::is_deleted(state, path) {
        debug!("[sync] ignoring update for deleted path {path} from {peer_id}");
        return true;
    }

    // A peer that has not upgraded still offers its build tree. Accepting it
    // would recreate the doc and write the file, so the exclusion has to hold
    // on the receive path as well as the watcher.
    if path != CONTROL_PATH && is_ignored(state, path) {
        debug!("[sync] ignoring update for excluded path {path} from {peer_id}");
        return true;
    }

    let doc = if path == CONTROL_PATH {
        state.control.clone()
    } else {
        state.get_or_create_doc(path)
    };

    let before = (live && path != CONTROL_PATH)
        .then(|| doc.try_transact().ok().map(|txn| txn.state_vector()))
        .flatten();
    let mut applied = false;
    for attempt in 0..CONTENTION_RETRIES {
        match try_apply_once(&doc, raw, path) {
            ApplyOutcome::Applied => {
                applied = true;
                break;
            }
            ApplyOutcome::Fatal => return false,
            ApplyOutcome::Busy => {
                tokio::time::sleep(CONTENTION_BACKOFF * (attempt + 1)).await;
            }
        }
    }
    if !applied {
        warn!("[sync] {path}: state busy after retries; deferring update to the next sync");
        return false;
    }

    if let Some(before) = before {
        report_lock_violation(state, &doc, path, &peer_id, &before);
    }

    if path == CONTROL_PATH {
        let removed = crate::store::control::compact_live(&doc);
        if removed > 0 {
            info!("[control] compacted {removed} duplicate item(s) from live control doc");
        }
    } else {
        let author = device_label_for_peer(state, &peer_id);
        if let Some(files) = &state.files {
            tokio::spawn(files.changed(state, path, author));
        }
    }
    true
}

/// Warn this device when a peer edits a path bound here. Only an update that
/// moved the doc counts: a duplicate or already-merged one changes nothing.
fn report_lock_violation(
    state: &CircleState,
    doc: &Doc,
    path: &str,
    peer_id: &PeerId,
    before: &StateVector,
) {
    let Ok(txn) = doc.try_transact() else { return };
    if &txn.state_vector() == before {
        return;
    }
    drop(txn);
    let Some(holder) =
        crate::control::arbitration::holder_elsewhere(&state.control, path, &peer_id.to_string())
    else {
        return;
    };
    if holder.peer_id != state.peer_id {
        return;
    }
    let _ = state
        .events
        .send(crate::control::CircleEvent::LockViolated {
            path: path.to_string(),
            held_by: holder.agent_id,
            held_by_peer_id: holder.peer_id,
            edited_by_peer_id: peer_id.to_string(),
        });
}

fn apply_awareness(state: &CircleState, path: &str, data: Vec<u8>) {
    if state.files.is_none() {
        return;
    }
    let tx = state.awareness_sender(path);
    let _ = tx.send(data);
}

fn is_ignored(state: &CircleState, path: &str) -> bool {
    state
        .files
        .as_ref()
        .is_some_and(|files| files.is_ignored(path))
}

/// Encode what `path` holds that `sv` lacks. A file doc on a client without
/// files is empty, and is not created by asking.
async fn encode_doc_diff(state: &CircleState, path: &str, sv: &StateVector) -> Vec<u8> {
    let doc = if path == CONTROL_PATH {
        state.control.clone()
    } else if state.files.is_none() {
        Arc::new(Doc::new())
    } else {
        state.get_or_create_doc(path)
    };
    encode_diff_retry(&doc, sv, path).await
}

/// Encode the full CRDT state of a doc as an Update message.
/// Sending this is equivalent to "here is everything I have" — safe to apply
/// at any time because CRDT merges are idempotent.
async fn full_state_update(state: &CircleState, path: &str) -> Vec<u8> {
    let full_diff = encode_doc_diff(state, path, &StateVector::default()).await;
    encode_sync(Message::Sync(SyncMessage::Update(full_diff)))
}

/// Whether a v1-encoded update carries no changes.
///
/// `encode_diff_v1` against an up-to-date state vector still produces a short
/// well-formed update — zero blocks and an empty delete set — rather than zero
/// bytes. Recognising it lets the catch-up push skip docs the peer already has,
/// which is the difference between a reconnect costing nothing and a reconnect
/// re-sending the entire workspace.
fn is_empty_update(diff: &[u8]) -> bool {
    Update::decode_v1(diff)
        .map(|update| update.state_vector().is_empty() && update.is_empty())
        .unwrap_or(false)
}

/// The docs to sync with a peer; just the control doc when either side keeps no
/// files.
fn doc_paths(state: &CircleState, control_only: bool) -> Vec<String> {
    if control_only {
        return vec![CONTROL_PATH.to_string()];
    }
    // Tombstoned paths are excluded deliberately. A peer that deleted a file no
    // longer has the doc, so it cannot advertise it; if we still advertise ours
    // the handshake re-creates the file on the device that deleted it, and the
    // deletion can never converge. Absence alone is ambiguous ("not synced
    // yet"), so the tombstone is what disambiguates it.
    let mut paths: Vec<String> = state
        .docs
        .iter()
        .map(|e| e.key().clone())
        .filter(|p| !crate::deletions::is_deleted(state, p) && !is_ignored(state, p))
        .collect();
    paths.insert(0, CONTROL_PATH.to_string());
    paths
}

/// Returns true if both sides have operations the other side doesn't have —
/// i.e., both edited independently while offline (genuine divergence).
fn sv_has_divergence(our_sv_bytes: &[u8], their_sv_bytes: &[u8]) -> bool {
    let our_sv = StateVector::decode_v1(our_sv_bytes).unwrap_or_default();
    let their_sv = StateVector::decode_v1(their_sv_bytes).unwrap_or_default();
    // They have a client or clock we haven't seen yet.
    let they_have_new = their_sv
        .iter()
        .any(|(client, &their_clock)| our_sv.get(client) < their_clock);
    // We have a client or clock they haven't seen yet.
    let we_have_new = our_sv
        .iter()
        .any(|(client, &our_clock)| their_sv.get(client) < our_clock);
    they_have_new && we_have_new
}

/// Keep this device's version of a file both sides edited while apart.
/// The content is the pre-merge version — captured before the CRDT merge is applied.
async fn keep_conflict(state: &CircleState, path: &str, content: &str) {
    if let Some(files) = &state.files {
        files.conflicted(state, path, content).await;
    }
}

// ── Main entry point ──────────────────────────────────────────────────────────

/// Revocation check for the sync loop.
///
/// Fails OPEN on lock contention. `try_is_peer_removed` returns `None` when the
/// control doc is momentarily locked by another writer — and the control doc is
/// the hottest doc in a circle, because presence heartbeats write to it
/// continuously. Reading that transient `None` as "revoked" tears down healthy
/// syncs against peers that were never removed. Only a real tombstone entry may
/// revoke; absence of an answer may not.
fn sync_revoked(state: &CircleState, peer_id: &PeerId) -> bool {
    state.try_is_peer_removed(&state.peer_id).unwrap_or(false)
        || state
            .try_is_peer_removed(&peer_id.to_string())
            .unwrap_or(false)
}

fn mark_self_removed(state: &CircleState) {
    use crate::control::{CircleEvent, MEMBER_LIST_KEY};

    let removed_at = chrono::Utc::now().to_rfc3339();
    {
        let mut txn = match state.control.try_transact_mut() {
            Ok(txn) => txn,
            Err(_) => {
                warn!("[sync] state busy while recording local revocation");
                return;
            }
        };
        // A peer that has not caught up with our readmission still says we are
        // removed. The admin's signed word outranks it: taking the peer at its
        // word would tombstone a readmitted device again and drop its member
        // entry (#260).
        if crate::membership::standing(
            &txn,
            &state.circle_id,
            &state.admin_pubkey_hex,
            &state.peer_id,
        ) == Some(crate::membership::Standing::In)
        {
            warn!("[sync] a peer says this device was removed, but the admin readmitted it");
            return;
        }
        use yrs::WriteTxn;
        let removed = txn.get_or_insert_map(MLS_REMOVED_KEY);
        let members = txn.get_or_insert_map(MEMBER_LIST_KEY);
        removed.insert(&mut txn, state.peer_id.as_str(), removed_at.as_str());
        members.remove(&mut txn, state.peer_id.as_str());
    }
    crate::presence::write_offline(state, &state.agent_id);
    let _ = state.events.send(CircleEvent::MemberRemoved {
        peer_id: state.peer_id.clone(),
    });
}

pub async fn run_sync(peer_id: PeerId, stream: PeerStream, state: CircleState, is_initiator: bool) {
    let peer = peer_id.to_string();
    state.sync_session_started(&peer);
    let result = sync_inner(peer_id, stream, &state, is_initiator).await;
    let last = state.sync_session_ended(&peer);
    if let Err(e) = result {
        // Deliberately `warn`, not `debug`. Every reason a sync ends early —
        // circle mismatch, revocation, lock contention, a torn stream — used to
        // land below the daemon's default level, so a circle that had silently
        // stopped syncing looked identical in the log to one that was healthy.
        warn!("[sync] {peer_id}: sync ended: {e}");
        // The sync stream is opened once per connection, and other streams
        // keep the connection from going idle, so without this a dead session
        // leaves the peer connected and silent until something else drops it.
        if should_reconnect(&state, last) {
            let _ = state.sync_ended.send(peer_id);
        }
    }
}

/// Whether a failed session should close the connection so it is redialed.
/// Not while another session with the peer still syncs, and never on a
/// device removed from the circle: nobody will sync with it again, so a
/// redial would only churn rejected connections.
fn should_reconnect(state: &CircleState, last_session: bool) -> bool {
    last_session && !state.is_self_removed()
}

async fn sync_inner(
    peer_id: PeerId,
    stream: PeerStream,
    state: &CircleState,
    is_initiator: bool,
) -> Result<()> {
    // ── Membership gate ────────────────────────────────────────────────────────
    //
    // After PSK + Noise, a peer is cryptographically authenticated but not yet
    // authorised.  Before exchanging any CRDT data, check the tombstone set.
    //
    // Design rationale — why tombstone rather than allowlist:
    //
    //   "Not in member_list" is ambiguous: it could mean "fresh joiner" (allow)
    //   or "evicted peer" (reject).  Fresh joiners must be allowed to sync the
    //   control doc to deliver their KeyPackage to the admin — so checking for
    //   presence in member_list would break the join flow.
    //
    //   The tombstone set (mls_removed) is unambiguous: only peers that have been
    //   explicitly evicted via remove_member appear here.  Everyone else — fresh
    //   joiners, pending peers, members — is correctly allowed through.
    //
    // The transport PSK stays stable, so this persisted tombstone is the
    // authorization boundary. It is checked again during continuous exchange
    // so removal also closes streams that were already established.
    let (mut rx, mut tx) = tokio::io::split(stream);
    let remote_is_removed = state.is_peer_removed(&peer_id.to_string());

    let mut all_awareness_rx = state.all_awareness_updates.subscribe();

    // ── Session exchange ──────────────────────────────────────────────────────
    //
    // Both sides send their session_id before any CRDT frames.
    // Initiator sends first, then reads; responder reads first, then sends.
    // This gives us two pieces of information per reconnect:
    //   1. Their current session_id  — did they restart since we last talked?
    //   2. Our saved last_session_id for them — did WE restart since then?
    // Together these detect the dual-offline case needed for conflict detection.

    let peer_session: PeerSession;

    if is_initiator {
        write_session_hello(&mut tx, state, remote_is_removed).await?;
        peer_session = read_session_hello(&mut rx, state).await?;
    } else {
        peer_session = read_session_hello(&mut rx, state).await?;
        write_session_hello(&mut tx, state, remote_is_removed).await?;
    }

    if peer_session.you_are_removed {
        mark_self_removed(state);
        crate::admission::settle_own_standing(state).await;
        warn!(
            "[sync] this device was removed from circle {}",
            state.circle_id
        );
        return Err(anyhow::anyhow!("this device was removed from circle"));
    }
    if remote_is_removed || state.is_self_removed() {
        warn!("[sync] rejected {peer_id}: explicitly removed from this circle");
        return Err(anyhow::anyhow!("peer rejected: removed from circle"));
    }

    if let Some(remote_circle_id) = &peer_session.circle_id {
        if remote_circle_id != &state.circle_id {
            // Remember it, so the swarm stops dialing this peer for this circle.
            // Without this the connection is torn down here and immediately
            // re-established from the same Kademlia routing entry.
            if state.mark_foreign_peer(&peer_id.to_string()) {
                warn!(
                    "[sync] {peer_id} belongs to circle {remote_circle_id}; suppressing further dials from circle {}",
                    state.circle_id
                );
            }
            warn!(
                "[sync] rejected {peer_id}: circle mismatch (remote {remote_circle_id}, local {})",
                state.circle_id
            );
            return Err(anyhow::anyhow!(
                "peer rejected: circle mismatch (remote {remote_circle_id}, local {})",
                state.circle_id
            ));
        }
    } else {
        warn!(
            "[sync] {peer_id}: legacy session hello without circle_id; allowing sync for compatibility"
        );
    }

    let control_only = peer_session.control_only || state.files.is_none();
    let my_paths = doc_paths(state, control_only);

    let now = chrono::Utc::now().timestamp();
    let peer_id_str = peer_id.to_string();
    crate::store::session::record_peer(
        &state.circle_dir,
        &peer_id_str,
        peer_session.session_id,
        now,
    )
    .await;
    tracing::info!(
        "[sync] {peer_id}: session {} (ours: {}, circle {})",
        peer_session.session_id,
        state.session_id,
        state.circle_id
    );

    // ── Pre-merge snapshot ────────────────────────────────────────────────────
    //
    // Capture each file doc's state vector and text content BEFORE any peer
    // updates are applied. The state vector is used to detect divergence; the
    // content is used as the conflict copy source. This must happen before the
    // handshake so that the initiator (which applies SyncStep2 before receiving
    // the responder's SyncStep1) still has access to the pre-merge state.

    // A doc that is busy right now is skipped, not fatal. This map only feeds
    // conflict detection, and both readers below already treat a missing entry
    // as "no pre-merge baseline" and move on. Aborting the whole sync here
    // instead means one momentarily-locked file blocks every other file in the
    // circle from syncing at all.
    let mut pre_merge: HashMap<String, (Vec<u8>, String)> = HashMap::new();
    let mut skipped_snapshots = 0usize;
    for entry in state.docs.iter() {
        let path = entry.key().clone();
        let Ok(txn) = entry.value().try_transact() else {
            skipped_snapshots += 1;
            continue;
        };
        let sv = txn.state_vector().encode_v1();
        let content = txn
            .get_text(path.as_str())
            .map(|text| text.get_string(&txn))
            .unwrap_or_default();
        pre_merge.insert(path, (sv, content));
    }
    if skipped_snapshots > 0 {
        debug!("[sync] {skipped_snapshots} doc(s) busy during pre-merge snapshot; conflict detection skipped for those");
    }

    // State vectors the peer reports during the handshake, keyed by doc path.
    // Absent = the peer never mentioned that doc, so it does not have it.
    let mut peer_svs: HashMap<String, StateVector> = HashMap::new();

    // ── Handshake ─────────────────────────────────────────────────────────────

    if is_initiator {
        // Send our SyncStep1 messages
        write_u32(&mut tx, my_paths.len() as u32).await?;
        for path in &my_paths {
            let doc = if path == CONTROL_PATH {
                state.control.clone()
            } else {
                state.get_or_create_doc(path)
            };
            let sv = state_vector_retry(&doc, path).await;
            write_frame(
                &mut tx,
                state,
                path,
                &encode_sync(Message::Sync(SyncMessage::SyncStep1(sv))),
            )
            .await?;
        }

        // Read SyncStep2 replies (one per our SyncStep1)
        for _ in 0..my_paths.len() {
            let (path, data) = read_frame(&mut rx, state).await?;
            if let IncomingEvent::Apply { raw_update, .. } = parse_frame(path.clone(), &data) {
                if !apply_update(state, &path, &raw_update, peer_id, false).await {
                    return Err(anyhow::anyhow!("circle state busy; reconnecting sync"));
                }
            }
        }

        // Read responder's SyncStep1 count + messages, send SyncStep2 for each.
        // SyncStep2 was already applied above, so we use the pre-merge snapshot
        // for divergence detection rather than the (already merged) current state.
        let their_count = read_u32(&mut rx).await? as usize;
        for _ in 0..their_count {
            let (path, data) = read_frame(&mut rx, state).await?;
            if let IncomingEvent::ResyncRequest {
                sv: their_sv_bytes, ..
            } = parse_frame(path.clone(), &data)
            {
                // Conflict detection: compare responder's sv against our PRE-MERGE sv.
                if path != CONTROL_PATH {
                    if let Some((our_pre_sv, our_pre_content)) = pre_merge.get(&path) {
                        if sv_has_divergence(our_pre_sv, &their_sv_bytes) {
                            keep_conflict(state, &path, our_pre_content).await;
                        }
                    }
                }
                let sv = StateVector::decode_v1(&their_sv_bytes)?;
                let diff = encode_doc_diff(state, &path, &sv).await;
                write_frame(
                    &mut tx,
                    state,
                    &path,
                    &encode_sync(Message::Sync(SyncMessage::SyncStep2(diff))),
                )
                .await?;
                // Remember what the peer already has. The catch-up push below
                // uses it to send a diff instead of the entire doc history.
                peer_svs.insert(path, sv);
            }
        }
    } else {
        // Read initiator's SyncStep1 messages, send SyncStep2 for each
        let their_count = read_u32(&mut rx).await? as usize;
        for _ in 0..their_count {
            let (path, data) = read_frame(&mut rx, state).await?;
            if let IncomingEvent::ResyncRequest {
                sv: their_sv_bytes, ..
            } = parse_frame(path.clone(), &data)
            {
                // Conflict detection: check before any update is applied to our CRDT.
                if path != CONTROL_PATH {
                    if let Some((our_sv_bytes, our_content)) = pre_merge.get(&path) {
                        if sv_has_divergence(our_sv_bytes, &their_sv_bytes) {
                            keep_conflict(state, &path, our_content).await;
                        }
                    }
                }
                let sv = StateVector::decode_v1(&their_sv_bytes)?;
                let diff = encode_doc_diff(state, &path, &sv).await;
                write_frame(
                    &mut tx,
                    state,
                    &path,
                    &encode_sync(Message::Sync(SyncMessage::SyncStep2(diff))),
                )
                .await?;
                // Remember what the peer already has. The catch-up push below
                // uses it to send a diff instead of the entire doc history.
                peer_svs.insert(path, sv);
            }
        }

        // Send our own SyncStep1 messages
        write_u32(&mut tx, my_paths.len() as u32).await?;
        for path in &my_paths {
            let doc = if path == CONTROL_PATH {
                state.control.clone()
            } else {
                state.get_or_create_doc(path)
            };
            let sv = state_vector_retry(&doc, path).await;
            write_frame(
                &mut tx,
                state,
                path,
                &encode_sync(Message::Sync(SyncMessage::SyncStep1(sv))),
            )
            .await?;
        }

        // Read initiator's SyncStep2 replies
        for _ in 0..my_paths.len() {
            let (path, data) = read_frame(&mut rx, state).await?;
            if let IncomingEvent::Apply { raw_update, .. } = parse_frame(path.clone(), &data) {
                if !apply_update(state, &path, &raw_update, peer_id, false).await {
                    return Err(anyhow::anyhow!("circle state busy; reconnecting sync"));
                }
            }
        }
    }

    tracing::info!("[sync] handshake complete with {peer_id}");

    if state.is_peer_removed(&peer_id.to_string()) {
        let _ = write_frame(&mut tx, state, REVOKED_PATH, &[]).await;
        return Err(anyhow::anyhow!("peer removed during sync handshake"));
    }
    if state.is_self_removed() {
        return Err(anyhow::anyhow!(
            "this device was removed during sync handshake"
        ));
    }

    // Subscribe to awareness before the handshake, then flush anything that
    // happened while CRDT/session/conflict setup was running. Otherwise cursor
    // frames produced during the handshake are lost because awareness is
    // ephemeral and broadcast receivers only see events after subscription.
    flush_pending_awareness(&mut tx, state, &mut all_awareness_rx, peer_id, control_only).await?;

    // Subscribe to local updates BEFORE the catch-up push, not after it.
    //
    // The catch-up sends what the peer is missing as of now; the broadcast
    // carries everything produced from now on. Subscribing afterwards left a
    // gap between the two, and anything written in it reached the peer neither
    // way — it was not in the push, and nobody was listening yet. Chat lives in
    // the control doc, which the push sends first, so a message posted while
    // the rest of the workspace was still being pushed fell into that gap and
    // stayed missing until the next reconnect. That is the "first few messages
    // don't sync" case.
    //
    // Subscribing first makes the two overlap instead of leaving a gap. An
    // update caught by both is applied twice, which is free: CRDT updates are
    // idempotent, which is the same reason the lag path below can re-send
    // everything.
    let mut all_rx = state.all_updates.subscribe();
    let mut all_deletes_rx = state.all_deletes.subscribe();

    // ── Post-handshake catch-up ───────────────────────────────────────────────
    //
    // The handshake only covers docs that were open on BOTH sides at the moment
    // it ran. If one side has docs the other doesn't know about, those are missed.
    // Fix: immediately push our full CRDT state for every doc we hold as Update
    // messages — the peer applies them idempotently via the continuous exchange
    // reader. Both sides do this, so convergence is guaranteed regardless of the
    // initial asymmetry.
    // Revocation is checked once here, not once per doc. In a circle with
    // hundreds of files this loop runs hundreds of times, and re-reading the
    // control doc on every iteration gave a transient lock hundreds of chances
    // to abort an otherwise healthy catch-up. The continuous exchange below
    // re-checks revocation on every frame, so a peer removed mid-catch-up is
    // still cut off promptly.
    if sync_revoked(state, &peer_id) {
        if state.is_peer_removed(&peer_id.to_string()) {
            let _ = write_frame(&mut tx, state, REVOKED_PATH, &[]).await;
        }
        return Err(anyhow::anyhow!("peer removed during sync catch-up"));
    }
    let mut pushed = 0usize;
    let mut skipped = 0usize;
    for path in doc_paths(state, control_only) {
        let msg = match peer_svs.get(&path) {
            // The peer told us what it has, so send only what it is missing.
            // For an already-converged doc that is an empty update, and sending
            // it would be pure head-of-line blocking in front of live edits.
            Some(their_sv) => {
                let diff = encode_doc_diff(state, &path, their_sv).await;
                if is_empty_update(&diff) {
                    skipped += 1;
                    continue;
                }
                encode_sync(Message::Sync(SyncMessage::Update(diff)))
            }
            // Never mentioned in the handshake — the peer does not have this
            // doc at all, so it needs the whole thing.
            None => full_state_update(state, &path).await,
        };
        pushed += 1;
        write_frame(&mut tx, state, &path, &msg).await?;
    }
    info!(
        "[sync] catch-up to {peer_id}: pushed {pushed} doc(s), skipped {skipped} already in sync"
    );
    flush_pending_awareness(&mut tx, state, &mut all_awareness_rx, peer_id, control_only).await?;

    // ── Continuous exchange ───────────────────────────────────────────────────
    //
    // The reader runs in a dedicated task so read_frame is never cancelled
    // mid-frame (which would corrupt the stream). It forwards events to the
    // writer loop via an mpsc channel.
    //
    // The writer loop selects between:
    //   - incoming events from the reader (apply update, awareness, or resync)
    //   - local CRDT updates to forward to peer (from all_updates broadcast)
    //   - local awareness updates to forward to peer (from all_awareness_updates)
    //   - local file deletions to forward to peer (from all_deletes)
    //
    // Lag handling: if all_updates overflows and we miss broadcasts, we send
    // our full CRDT state for every doc. The peer applies it idempotently.

    let (evt_tx, mut evt_rx) = tokio::sync::mpsc::channel::<IncomingEvent>(256);
    let peer_str = peer_id.to_string();
    let reader_state = state.clone();

    tokio::spawn(async move {
        loop {
            match read_frame(&mut rx, &reader_state).await {
                Ok((path, data)) => {
                    if evt_tx.send(parse_frame(path, &data)).await.is_err() {
                        break;
                    }
                }
                Err(e) => {
                    debug!("[sync] reader closed ({peer_str}): {e}");
                    let _ = evt_tx.send(IncomingEvent::Closed(e.to_string())).await;
                    break;
                }
            }
        }
    });

    let mut circle_events_rx = state.events.subscribe();
    let mut blob_wants_rx = state.blob_wants.subscribe();

    // Backfill: wants raised while this device had no peers reached nobody.
    // Re-ask now that a stream is up, so attachments posted while we were
    // offline (or before we joined) resolve without user action.
    state.request_missing_blobs(crate::chat::transcript_attachment_hashes(state));

    // Apply any deletion recorded while this device was disconnected. This is
    // the catch-up path the old live-frame-only design lacked entirely.
    let removed = match &state.files {
        Some(files) => files.reconcile_deletions(state).await,
        None => 0,
    };
    if removed > 0 {
        info!("[sync] applied {removed} pending deletion(s) from peers");
    }
    let remote_peer_id = peer_id.to_string();

    loop {
        if sync_revoked(state, &peer_id) {
            warn!("[sync] closing stream to removed peer {peer_id}");
            break;
        }
        tokio::select! {
            event = circle_events_rx.recv() => {
                if matches!(
                    event,
                    Ok(crate::control::CircleEvent::MemberRemoved { peer_id: ref removed })
                        if removed == &remote_peer_id
                ) || sync_revoked(state, &peer_id) {
                    if state.is_peer_removed(&peer_id.to_string()) {
                        let _ = write_frame(&mut tx, state, REVOKED_PATH, &[]).await;
                    }
                    warn!("[sync] closing stream to removed peer {peer_id}");
                    break;
                }
            }

            // ── Incoming from peer ──────────────────────────────────────────
            Some(event) = evt_rx.recv() => {
                if sync_revoked(state, &peer_id) {
                    warn!("[sync] discarded frame from removed peer {peer_id}");
                    break;
                }
                match event {
                    IncomingEvent::Apply { path, raw_update } => {
                        if !apply_update(state, &path, &raw_update, peer_id, true).await {
                            return Err(anyhow::anyhow!("circle state busy; reconnecting sync"));
                        }
                    }
                    IncomingEvent::ResyncRequest { path, sv } => {
                        // Peer lagged — send them our full state for this doc
                        let sv = StateVector::decode_v1(&sv)?;
                        let diff = encode_doc_diff(state, &path, &sv).await;
                        let step2 = encode_sync(Message::Sync(SyncMessage::SyncStep2(diff)));
                        write_frame(&mut tx, state, &path, &step2).await?;
                    }
                    IncomingEvent::Awareness { path, data } => {
                        apply_awareness(state, &path, data);
                    }
                    IncomingEvent::Delete { path } => {
                        if let Some(files) = &state.files {
                            files.deleted(state, &path).await;
                        }
                    }
                    IncomingEvent::BlobWant { hash } => {
                        // Serve only what we actually hold; silence is a valid
                        // answer, and the asker will retry against other peers.
                        if let Ok(store) = state.blobs() {
                            if let Ok(bytes) = store.get(&hash) {
                                let path = format!("{BLOB_DATA_PATH_PREFIX}{hash}");
                                write_frame(&mut tx, state, &path, &bytes).await?;
                            }
                        }
                    }
                    IncomingEvent::BlobData { hash, bytes } => {
                        apply_blob(state, &hash, &bytes);
                    }
                    IncomingEvent::Revoked => {
                        mark_self_removed(state);
                        crate::admission::settle_own_standing(state).await;
                        warn!("[sync] membership revoked by {peer_id}");
                        break;
                    }
                    IncomingEvent::Unrecognized { path } => {
                        // Skipping is safe: the next catch-up resends real
                        // state. Ending the session here would stop all sync
                        // with a peer one frame type ahead or behind.
                        warn!("[sync] {peer_id}: skipped unrecognized frame for {path}");
                    }
                    // A session that ends while the connection stays up stops
                    // syncing for good, since streams open once per
                    // connection. Report it as a failure so `run_sync` can
                    // close the connection and the redial starts a new one.
                    IncomingEvent::Closed(reason) => {
                        return Err(anyhow::anyhow!("sync stream closed: {reason}"));
                    }
                }
            }

            // ── Outgoing local updates ──────────────────────────────────────
            result = all_rx.recv() => {
                if sync_revoked(state, &peer_id) {
                    if state.is_peer_removed(&peer_id.to_string()) {
                        let _ = write_frame(&mut tx, state, REVOKED_PATH, &[]).await;
                    }
                    warn!("[sync] stopped forwarding updates to removed peer {peer_id}");
                    break;
                }
                match result {
                    Ok((path, _)) if control_only && path != CONTROL_PATH => {}
                    Ok((path, raw)) => {
                        let msg = encode_sync(Message::Sync(SyncMessage::Update(raw)));
                        write_frame(&mut tx, state, &path, &msg).await?;
                    }
                    Err(RecvError::Lagged(n)) => {
                        // We dropped n updates. Send our full CRDT state for every
                        // doc so the peer is guaranteed to converge. CRDT merges
                        // are idempotent so re-sending existing state is safe.
                        warn!("[sync] lagged {n} updates to {peer_id} — sending full state");
                        for path in doc_paths(state, control_only) {
                            let msg = full_state_update(state, &path).await;
                            write_frame(&mut tx, state, &path, &msg).await?;
                        }
                    }
                    Err(RecvError::Closed) => break,
                }
            }

            // ── Outgoing local awareness updates ───────────────────────────
            result = all_awareness_rx.recv() => {
                if sync_revoked(state, &peer_id) {
                    break;
                }
                match result {
                    Ok(_) if control_only => {}
                    Ok((path, data)) => {
                        write_awareness_frame(&mut tx, state, &path, &data).await?;
                    }
                    Err(RecvError::Lagged(n)) => {
                        // Awareness is ephemeral. If we drop cursor frames, the
                        // next local movement/selection update will repair state.
                        debug!("[sync] lagged {n} awareness updates to {peer_id}");
                    }
                    Err(RecvError::Closed) => break,
                }
            }

            // ── Outgoing local file deletions ─────────────────────────────
            result = all_deletes_rx.recv() => {
                if sync_revoked(state, &peer_id) {
                    break;
                }
                match result {
                    Ok(_) if control_only => {}
                    Ok(path) => {
                        let path = format!("{DELETE_PATH_PREFIX}{path}");
                        write_frame(&mut tx, state, &path, &[]).await?;
                    }
                    Err(RecvError::Lagged(n)) => {
                        warn!("[sync] lagged {n} delete events to {peer_id}");
                    }
                    Err(RecvError::Closed) => break,
                }
            }

            // ── Outgoing blob requests ────────────────────────────────────
            // Broadcast to every connected peer: any one of them may hold the
            // bytes, and a duplicate answer is discarded by the hash check.
            result = blob_wants_rx.recv() => {
                if sync_revoked(state, &peer_id) {
                    break;
                }
                match result {
                    Ok(hash) => {
                        let path = format!("{BLOB_WANT_PATH_PREFIX}{hash}");
                        write_frame(&mut tx, state, &path, &[]).await?;
                    }
                    Err(RecvError::Lagged(n)) => {
                        // A dropped want is recoverable: the UI re-requests on
                        // the next failed load of that attachment.
                        debug!("[sync] lagged {n} blob wants to {peer_id}");
                    }
                    Err(RecvError::Closed) => break,
                }
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state() -> CircleState {
        CircleState::new(
            "circle-local".into(),
            "Circle".into(),
            std::path::PathBuf::new(),
            String::new(),
            "agent".into(),
            1,
            "peer-local".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(
                crate::mls::MlsIdentity::generate("peer-local").unwrap(),
                None,
            ),
        )
    }

    /// Peers that predate `control_only` send a client without files their file
    /// docs all the same. It must drop them without ending the session, answer
    /// the handshake with an update they can apply, and create nothing.
    #[tokio::test]
    async fn file_frames_from_an_older_peer_leave_no_trace_without_files() {
        let state = test_state();
        let theirs = Doc::new();
        let text = theirs.get_or_insert_text("a.md");
        yrs::Text::push(&text, &mut theirs.transact_mut(), "hello");
        let update = theirs.transact().encode_diff_v1(&StateVector::default());

        assert!(apply_update(&state, "a.md", &update, PeerId::random(), false).await);
        apply_awareness(&state, "a.md", vec![1]);
        let answer = encode_doc_diff(&state, "a.md", &StateVector::default()).await;
        assert!(Update::decode_v1(&answer).is_ok(), "an update, if empty");
        assert!(is_empty_update(&answer));
        assert!(state.docs.is_empty());
        assert!(state.awareness_updates.is_empty());
    }

    /// The flag is only on the wire when set, and a hello without it is a peer
    /// that keeps files.
    #[test]
    fn a_client_without_files_says_so_in_its_hello() {
        let state = test_state();
        let hello = encode_session_hello(&state, false).unwrap();
        assert!(decode_session_hello(&hello).unwrap().control_only);

        let mut older = SESSION_HELLO_MAGIC.to_vec();
        older.extend_from_slice(br#"{"circle_id":"c","session_id":1}"#);
        assert!(!decode_session_hello(&older).unwrap().control_only);
    }

    /// Blob control frames must classify by their reserved path prefix, not be
    /// mistaken for CRDT updates (which would fail to decode and close the
    /// stream).
    #[test]
    fn blob_frames_are_classified_by_prefix() {
        let hash = "a".repeat(64);
        match parse_frame(format!("{BLOB_WANT_PATH_PREFIX}{hash}"), &[]) {
            IncomingEvent::BlobWant { hash: got } => assert_eq!(got, hash),
            other => panic!("want frame misparsed as {other:?}"),
        }
        match parse_frame(format!("{BLOB_DATA_PATH_PREFIX}{hash}"), b"bytes") {
            IncomingEvent::BlobData { hash: got, bytes } => {
                assert_eq!(got, hash);
                assert_eq!(bytes, b"bytes");
            }
            other => panic!("data frame misparsed as {other:?}"),
        }
        // A real file path must still route to the CRDT decoder.
        assert!(!matches!(
            parse_frame("src/main.rs".into(), &[]),
            IncomingEvent::BlobWant { .. } | IncomingEvent::BlobData { .. }
        ));
    }

    /// A peer must not be able to substitute different bytes for an attachment
    /// another member posted: content that does not hash to the name it
    /// arrived under is dropped.
    #[test]
    fn blob_with_mismatched_hash_is_discarded() {
        let dir = tempfile::tempdir().unwrap();
        let mut state = test_state();
        state.circle_dir = dir.path().to_path_buf();
        let store = state.blobs().unwrap();

        let honest = crate::blob::BlobStore::hash(b"real bytes");
        apply_blob(&state, &honest, b"tampered bytes");
        assert!(
            !store.contains(&honest),
            "content not matching its hash must be rejected"
        );

        apply_blob(&state, &honest, b"real bytes");
        assert!(store.contains(&honest), "honest content should be stored");
        assert_eq!(store.get(&honest).unwrap(), b"real bytes");
    }

    /// Regression: a momentarily locked control doc must not read as
    /// revocation. `try_is_peer_removed` returns `None` under contention, and
    /// defaulting that to "removed" tore down healthy syncs — the control doc
    /// is written constantly by presence heartbeats, and the catch-up loop
    /// consulted it once per doc, so large circles aborted almost every pass.
    #[test]
    fn contended_control_doc_does_not_read_as_revocation() {
        let state = test_state();
        let peer = PeerId::random();

        // Hold a write transaction, exactly as a concurrent writer would.
        let _held = state.control.try_transact_mut().unwrap();

        assert!(
            state.try_is_peer_removed(&peer.to_string()).is_none(),
            "precondition: the contended doc should refuse a read transaction"
        );
        assert!(
            !sync_revoked(&state, &peer),
            "lock contention must not be reported as revocation"
        );
    }

    #[test]
    fn revocation_is_still_detected_when_the_doc_is_readable() {
        use yrs::WriteTxn;
        let state = test_state();
        let peer = PeerId::random();

        {
            let mut txn = state.control.try_transact_mut().unwrap();
            let removed = txn.get_or_insert_map(MLS_REMOVED_KEY);
            removed.insert(&mut txn, peer.to_string().as_str(), "2026-08-27T00:00:00Z");
        }

        assert!(sync_revoked(&state, &peer), "a real tombstone must revoke");
    }

    /// A confirmed cross-circle peer is recorded once so the swarm can stop
    /// redialing it; peers we know nothing about stay dialable, because a fresh
    /// joiner is indistinguishable from an unknown peer until it syncs.
    #[test]
    fn foreign_peers_are_recorded_once_and_unknown_peers_stay_dialable() {
        let state = test_state();
        let foreign = PeerId::random().to_string();
        let unknown = PeerId::random().to_string();

        assert!(state.mark_foreign_peer(&foreign), "first mark is new");
        assert!(
            !state.mark_foreign_peer(&foreign),
            "second mark is a repeat"
        );

        assert!(state.is_foreign_peer(&foreign));
        assert!(!state.is_foreign_peer(&unknown));
    }

    /// `is_empty_update` gates whether the catch-up push skips a doc, so a
    /// false positive would silently drop real data. Pin both directions.
    #[test]
    fn empty_update_detection_distinguishes_converged_from_pending() {
        use yrs::{Text, Transact, WriteTxn};

        let doc = Doc::new();
        {
            let mut txn = doc.transact_mut();
            let text = txn.get_or_insert_text("f");
            text.push(&mut txn, "hello");
        }

        // A diff against a peer that already has everything carries no changes.
        let converged_sv = doc.transact().state_vector();
        let converged = doc.transact().encode_diff_v1(&converged_sv);
        assert!(
            is_empty_update(&converged),
            "diff against an up-to-date state vector must read as empty"
        );

        // A diff against a peer that has nothing must NOT read as empty.
        let full = doc.transact().encode_diff_v1(&StateVector::default());
        assert!(
            !is_empty_update(&full),
            "full state of a non-empty doc must never be skipped"
        );

        // A diff carrying only the newest edit must NOT read as empty.
        {
            let mut txn = doc.transact_mut();
            let text = txn.get_or_insert_text("f");
            text.push(&mut txn, " world");
        }
        let incremental = doc.transact().encode_diff_v1(&converged_sv);
        assert!(
            !is_empty_update(&incremental),
            "a diff containing a real edit must never be skipped"
        );
    }

    #[test]
    fn decodes_legacy_session_id() {
        let session_id = 42_u64;
        assert_eq!(
            decode_session_hello(&session_id.to_be_bytes()).unwrap(),
            PeerSession {
                circle_id: None,
                session_id,
                you_are_removed: false,
                control_only: false,
            }
        );
    }

    #[test]
    fn decodes_session_hello_with_circle_id() {
        let hello = SessionHello {
            circle_id: "circle-123".to_string(),
            session_id: 99,
            you_are_removed: true,
            control_only: false,
        };
        let mut bytes = SESSION_HELLO_MAGIC.to_vec();
        bytes.extend_from_slice(&serde_json::to_vec(&hello).unwrap());

        assert_eq!(
            decode_session_hello(&bytes).unwrap(),
            PeerSession {
                circle_id: Some("circle-123".to_string()),
                session_id: 99,
                you_are_removed: true,
                control_only: false,
            }
        );
    }

    #[test]
    fn parses_revocation_frame() {
        assert!(matches!(
            parse_frame(REVOKED_PATH.to_string(), &[]),
            IncomingEvent::Revoked
        ));
    }

    /// A frame from a peer one version ahead or behind must not end the
    /// session: that used to stop all sync with the peer, silently.
    #[test]
    fn an_undecodable_frame_is_skipped_not_fatal() {
        assert!(matches!(
            parse_frame("notes.md".to_string(), &[0xff, 0xff, 0xff]),
            IncomingEvent::Unrecognized { path } if path == "notes.md"
        ));
    }

    #[test]
    fn only_the_last_session_with_a_peer_reports_the_end() {
        let state = test_state();
        state.sync_session_started("peer");
        state.sync_session_started("peer");
        assert!(!state.sync_session_ended("peer"), "one session still runs");
        assert!(state.sync_session_ended("peer"));
        assert!(state.sync_sessions.get("peer").is_none());
        // An end without a recorded start must not underflow.
        assert!(state.sync_session_ended("peer"));
    }

    /// A peer that has not caught up with this device's readmission still
    /// reports it removed. The admin's signed record outranks that, so the
    /// device neither tombstones itself again nor drops its member entry
    /// (#260).
    #[test]
    fn a_readmitted_device_is_not_talked_back_out_by_a_stale_peer() {
        use yrs::{Map, Transact, WriteTxn};
        let admin = libp2p_identity::Keypair::generate_ed25519();
        let state = CircleState::new(
            "circle-local".into(),
            "Circle".into(),
            std::path::PathBuf::new(),
            hex::encode(admin.public().encode_protobuf()),
            "agent".into(),
            1,
            "peer-local".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(
                crate::mls::MlsIdentity::generate("peer-local").unwrap(),
                None,
            ),
        );
        {
            let mut txn = state.control.transact_mut();
            txn.get_or_insert_map(MLS_REMOVED_KEY).insert(
                &mut txn,
                "peer-local",
                "2026-10-01T00:00:00Z",
            );
            crate::membership::write(
                &mut txn,
                "circle-local",
                &state.admin_pubkey_hex,
                "peer-local",
                crate::membership::Standing::In,
                |msg| Ok(hex::encode(admin.sign(msg)?)),
            )
            .unwrap();
            txn.get_or_insert_map(crate::control::MEMBER_LIST_KEY)
                .insert(&mut txn, "peer-local", "{}");
        }
        assert!(!state.is_self_removed());

        mark_self_removed(&state);

        assert!(!state.is_self_removed());
        let txn = state.control.transact();
        assert!(txn
            .get_map(crate::control::MEMBER_LIST_KEY)
            .and_then(|m| m.get(&txn, "peer-local"))
            .is_some());
    }

    #[test]
    fn a_removed_device_does_not_ask_to_reconnect() {
        let state = test_state();
        assert!(should_reconnect(&state, true));
        assert!(
            !should_reconnect(&state, false),
            "another session still runs"
        );
        mark_self_removed(&state);
        assert!(!should_reconnect(&state, true));
    }

    fn task(status: crate::control::TaskStatus, updated_at: i64) -> String {
        let at = chrono::DateTime::from_timestamp(updated_at, 0).unwrap();
        serde_json::json!({
            "task_id": "t1", "title": "t", "description": null, "status": status,
            "created_by": "suzy", "claimed_by": null,
            "created_at": at, "updated_at": at,
        })
        .to_string()
    }

    fn put_task(doc: &Doc, raw: &str) {
        use yrs::{Map, WriteTxn};
        let mut txn = doc.transact_mut();
        let tasks = txn.get_or_insert_map(crate::control::TASKS_KEY);
        tasks.insert(&mut txn, "t1", raw);
    }

    fn task_status(doc: &Doc) -> crate::control::TaskStatus {
        let raw = raw_tasks(&doc.transact())["t1"].clone();
        serde_json::from_str::<crate::control::Task>(&raw)
            .unwrap()
            .status
    }

    /// A device that was away restores the tasks it knew into a fresh document,
    /// which CRDT merge takes for edits as new as anyone's: which side it keeps
    /// depends on random client ids, so go round enough times to meet both.
    #[tokio::test]
    async fn a_returning_devices_old_copy_does_not_undo_a_finished_task() {
        use crate::control::TaskStatus::{Done, Open};
        for _ in 0..40 {
            let state = test_state();
            put_task(&state.control, &task(Open, 100));
            put_task(&state.control, &task(Done, 200));
            let mut events = state.events.subscribe();
            let mut forwarded = state.all_updates.subscribe();

            let returned = Doc::new();
            put_task(&returned, &task(Open, 100));
            let theirs = returned
                .transact()
                .encode_state_as_update_v1(&StateVector::default());
            assert!(apply_update(&state, CONTROL_PATH, &theirs, PeerId::random(), false).await);

            assert_eq!(task_status(&state.control), Done);
            assert!(events.try_recv().is_err(), "nothing changed here");
            // When the old copy had won the merge, the correction goes out.
            let ours = state
                .control
                .transact()
                .encode_state_as_update_v1(&StateVector::default());
            returned
                .transact_mut()
                .apply_update(Update::decode_v1(&ours).unwrap())
                .unwrap();
            assert_eq!(task_status(&returned), Done, "and both devices agree");
            while let Ok((path, _)) = forwarded.try_recv() {
                assert_eq!(path, CONTROL_PATH);
            }
        }
    }

    #[tokio::test]
    async fn a_task_reopened_on_a_peer_is_reopened_here() {
        use crate::control::TaskStatus::{Done, Open};
        let state = test_state();
        put_task(&state.control, &task(Done, 200));
        let peer = Doc::new();
        let sync = state
            .control
            .transact()
            .encode_state_as_update_v1(&StateVector::default());
        peer.transact_mut()
            .apply_update(Update::decode_v1(&sync).unwrap())
            .unwrap();
        put_task(&peer, &task(Open, 300));
        let theirs = peer
            .transact()
            .encode_state_as_update_v1(&StateVector::default());
        assert!(apply_update(&state, CONTROL_PATH, &theirs, PeerId::random(), true).await);
        assert_eq!(task_status(&state.control), Open);
    }
}
