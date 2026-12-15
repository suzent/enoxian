//! Durable persistence for the coordination state in the `__control__` CRDT.
//!
//! The control doc (chat, tasks, members, presence, MLS scratch) is otherwise
//! in-memory only: an all-offline restart loses it, since nothing wrote it to
//! disk and no peer remains to re-sync from. This persists the **durable**
//! subset so a cold-started circle keeps its history. See
//! `docs/development/architecture/storage.md`.
//!
//! Selective durability (Tier A):
//!
//! - **tasks**, **member_list** — persisted in full (bounded, system-of-record).
//! - **chat** — persisted, time-windowed to the last [`CHAT_RETENTION_DAYS`]
//!   days so it never grows without bound. A member offline longer than the
//!   window misses those messages (documented trade-off — there is no per-member
//!   read cursor yet).
//! - **presence** — never persisted (stale-on-restore is wrong; it must be
//!   rebuilt by live heartbeats).
//! - **MLS scratch** — never persisted here (key material follows its own
//!   lifecycle via `group.save`).
//!
//! Mechanism (option 4a): serialize the durable key-sets to JSON and restore by
//! writing them back into the live doc through normal transactions. This sidesteps
//! CRDT-state-encoding subtleties and gives a natural point to window chat. The
//! Map entries are restored by key. Chat uses an append array, so snapshots are
//! deduplicated by stable message ID before restore and save; without that,
//! independently restored peers create distinct Yjs items for the same message
//! and multiply duplicates whenever their control docs merge.
//!
//! Restore runs before the swarm connects. The recipient-local execution inbox
//! reconciles eligible addressed work against its activation boundary and durable
//! delivery states; restoring a transcript is not evidence that work completed.
//!
//! At-rest note: chat is written **plaintext** (like workspace files). Content
//! encryption is M17; until then this is a known at-rest exposure, documented in
//! `docs/concepts/security.md`.

use crate::control::{
    CHANNELS_KEY, CHANNEL_CHAT_KEY, CHAT_KEY, MEMBER_LIST_KEY, MLS_REMOVED_KEY, TASKS_KEY,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use yrs::{Any, Array, Map, Out, ReadTxn, Transact, WriteTxn};

/// Chat older than this many days is dropped at save time.
const CHAT_RETENTION_DAYS: i64 = 30;
/// A busy or automated circle can produce far more messages than a time-only
/// window can safely restore during daemon startup.
const CHAT_RETENTION_MESSAGES: usize = 10_000;

fn path(circle_dir: &Path) -> PathBuf {
    circle_dir.join("control.json")
}

/// The persisted subset of the control doc.
#[derive(Debug, Default, Serialize, Deserialize)]
struct ControlSnapshot {
    #[serde(default)]
    lock_log: Vec<String>,
    #[serde(default)]
    execution_receipts: std::collections::BTreeMap<String, String>,
    /// Chat messages (JSON strings, as stored in the CRDT array), time-windowed.
    #[serde(default)]
    chat: Vec<String>,
    /// Messages in channels other than `#general`, windowed like `chat` but
    /// with the message cap applied per channel, so a busy channel cannot push
    /// a quiet one's history out.
    #[serde(default)]
    channel_chat: Vec<String>,
    /// channel id -> ChannelInfo JSON. Channels are archived, never deleted.
    #[serde(default)]
    channels: std::collections::BTreeMap<String, String>,
    /// task_id → task JSON string.
    #[serde(default)]
    tasks: std::collections::BTreeMap<String, String>,
    /// peer_id → member entry JSON string.
    #[serde(default)]
    members: std::collections::BTreeMap<String, String>,
    /// peer_id -> removal timestamp. This authorization boundary must survive
    /// restarts while the transport PSK remains stable.
    #[serde(default)]
    removed: std::collections::BTreeMap<String, String>,
    /// `{peer_id}#{gen}#{in|out}` -> MembershipRecord JSON. Supersedes
    /// `removed`, so it is the same kind of boundary and has to survive the
    /// same way: a readmission lost on restart would lock the device out
    /// again, and a lost removal would let it back in.
    #[serde(default)]
    membership: std::collections::BTreeMap<String, String>,
    /// user_pubkey_hex -> DistrustEntry JSON. An authorization boundary, so it
    /// has to outlive every device being offline at once: without it, a circle
    /// that all restarts forgets who it disowned, and a compromised identity
    /// walks back in.
    #[serde(default)]
    distrusted_users: std::collections::BTreeMap<String, String>,
    /// rel_path -> deletion JSON string. Without this a tombstone would not
    /// survive a restart, and the restarted device would re-advertise the file
    /// and resurrect it on the peer that deleted it.
    #[serde(default)]
    deletions: std::collections::BTreeMap<String, String>,
    /// Stop decisions cannot expire while a peer may have offline work.
    #[serde(default)]
    relay_stops: std::collections::BTreeMap<String, i64>,
    /// offer id -> Offer JSON, unexpired only. The device an offer is for may
    /// be offline for days, and in a Circle of two the sender is the only
    /// place it is kept.
    #[serde(default)]
    device_offers: std::collections::BTreeMap<String, String>,
}

/// A `ChatMessage` is stored as a JSON string in the array; we only need its
/// timestamp to window, so parse minimally.
#[derive(Deserialize)]
struct TsOnly {
    ts: i64,
}

#[derive(Deserialize)]
struct IdOnly {
    id: String,
}

/// Read the durable subset from the live control doc, windowing chat, and write
/// it to `<circle_dir>/control.json`. Called on a debounced timer and at clean
/// shutdown.
pub fn save(circle_dir: &Path, control: &yrs::Doc) -> anyhow::Result<()> {
    // API stop acknowledgements and the background saver may overlap. Acquire
    // before taking a snapshot so an older snapshot cannot replace a newer one.
    static SAVE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = SAVE_LOCK
        .lock()
        .map_err(|_| anyhow::anyhow!("control saver poisoned"))?;
    let cutoff = chrono::Utc::now().timestamp() - CHAT_RETENTION_DAYS * 86_400;
    let (
        raw_chat,
        raw_channel_chat,
        mut lock_log,
        execution_receipts,
        relay_stops,
        channels,
        tasks,
        members,
        removed,
        membership,
        distrusted_users,
        deletions,
        device_offers,
    ) = {
        let txn = control
            .try_transact()
            .map_err(|_| anyhow::anyhow!("circle state busy; persistence deferred"))?;

        let raw_chat: Vec<std::sync::Arc<str>> = txn
            .get_array(CHAT_KEY)
            .into_iter()
            .flat_map(|chat| chat.iter(&txn))
            .filter_map(|v| match v {
                Out::Any(Any::String(s)) => Some(s),
                _ => None,
            })
            .collect();
        let raw_channel_chat: Vec<std::sync::Arc<str>> = txn
            .get_array(CHANNEL_CHAT_KEY)
            .into_iter()
            .flat_map(|chat| chat.iter(&txn))
            .filter_map(|v| match v {
                Out::Any(Any::String(s)) => Some(s),
                _ => None,
            })
            .collect();
        let channels = txn
            .get_map(CHANNELS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();

        let tasks = txn
            .get_map(TASKS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let members = txn
            .get_map(MEMBER_LIST_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let removed = txn
            .get_map(MLS_REMOVED_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let membership = txn
            .get_map(crate::control::MEMBERSHIP_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let distrusted_users = txn
            .get_map(crate::control::DISTRUSTED_USERS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let deletions = txn
            .get_map(crate::control::DELETIONS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();

        let relay_stops = txn
            .get_map(crate::control::RELAY_STOPS_KEY)
            .map(|map| {
                map.iter(&txn)
                    .filter_map(|(key, value)| match value {
                        Out::Any(Any::BigInt(ts)) => Some((key.to_string(), ts)),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let lock_log: Vec<String> = txn
            .get_array(crate::control::LOCK_LOG_KEY)
            .map(|log| {
                log.iter(&txn)
                    .filter_map(|v| {
                        if let Out::Any(Any::String(s)) = v {
                            Some(s.to_string())
                        } else {
                            None
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let execution_receipts = txn
            .get_map(crate::api::execution::RECEIPTS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        let device_offers = txn
            .get_map(crate::control::DEVICE_OFFERS_KEY)
            .map(|map| map_strings(&map, &txn))
            .unwrap_or_default();
        (
            raw_chat,
            raw_channel_chat,
            lock_log,
            execution_receipts,
            relay_stops,
            channels,
            tasks,
            members,
            removed,
            membership,
            distrusted_users,
            deletions,
            device_offers,
        )
    };

    // Window, deduplicate and compact outside the CRDT read transaction so JSON
    // parsing never blocks concurrent chat/sync/presence writers.
    let mut chat: Vec<String> = raw_chat
        .into_iter()
        .filter(|s| {
            serde_json::from_str::<TsOnly>(s)
                .map(|m| m.ts >= cutoff)
                .unwrap_or(true) // keep unparseable rather than lose data
        })
        .map(|s| s.to_string())
        .collect();
    deduplicate_messages(&mut chat);
    retain_latest_messages(&mut chat);

    let mut channel_chat: Vec<String> = raw_channel_chat
        .into_iter()
        .filter(|s| {
            serde_json::from_str::<TsOnly>(s)
                .map(|m| m.ts >= cutoff)
                .unwrap_or(true)
        })
        .map(|s| s.to_string())
        .collect();
    deduplicate_messages(&mut channel_chat);
    retain_latest_per_channel(&mut channel_chat);

    // The live doc compacts as it appends; this covers a doc merged from a
    // peer still running a build without that, so the file stays bounded.
    crate::control::arbitration::compact_persisted_lock_log(&mut lock_log);

    let snap = ControlSnapshot {
        lock_log,
        execution_receipts,
        relay_stops,
        chat,
        channel_chat,
        channels,
        tasks,
        members,
        removed,
        membership,
        distrusted_users,
        deletions,
        device_offers: crate::device_offers::unexpired(device_offers, chrono::Utc::now()),
    };

    let json = serde_json::to_string(&snap)?;
    std::fs::create_dir_all(circle_dir)?;
    // Write atomically: temp file + rename, so a crash mid-write can't truncate
    // the last good snapshot.
    let tmp = path(circle_dir).with_extension("json.tmp");
    {
        use std::io::Write;
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(&tmp, path(circle_dir))?;
    #[cfg(unix)]
    std::fs::File::open(circle_dir)?.sync_all()?;
    Ok(())
}

/// Restore the persisted subset into the live control doc. Existing keys are
/// overwritten with the persisted value. Chat is deduplicated by message ID and
/// only appended if the array is currently empty. Call once at startup, before
/// the swarm connects.
pub fn restore(circle_dir: &Path, control: &yrs::Doc) -> anyhow::Result<()> {
    let Ok(text) = std::fs::read_to_string(path(circle_dir)) else {
        return Ok(()); // nothing persisted yet
    };
    let mut snap: ControlSnapshot = serde_json::from_str(&text)?;
    let persisted_chat_count = snap.chat.len();
    deduplicate_messages(&mut snap.chat);
    retain_latest_messages(&mut snap.chat);
    deduplicate_messages(&mut snap.channel_chat);
    retain_latest_per_channel(&mut snap.channel_chat);
    if persisted_chat_count > snap.chat.len() {
        tracing::warn!(
            "[control] loading the latest {} of {} persisted chat messages",
            snap.chat.len(),
            persisted_chat_count
        );
    }
    // Restore replays the log entry by entry into the doc, so a log written
    // before compaction existed can stall startup long enough that the circle
    // never registers as active. Settle it here rather than inheriting it.
    let persisted_lock_count = snap.lock_log.len();
    crate::control::arbitration::compact_persisted_lock_log(&mut snap.lock_log);
    if persisted_lock_count > snap.lock_log.len() {
        tracing::warn!(
            "[control] compacted persisted lock log from {} to {} entries",
            persisted_lock_count,
            snap.lock_log.len()
        );
    }

    // One write transaction for everything, avoiding any read/write interleave.
    {
        let mut txn = control.transact_mut();
        let tasks = txn.get_or_insert_map(TASKS_KEY);
        let members = txn.get_or_insert_map(MEMBER_LIST_KEY);
        let removed = txn.get_or_insert_map(MLS_REMOVED_KEY);
        let membership = txn.get_or_insert_map(crate::control::MEMBERSHIP_KEY);
        let distrusted = txn.get_or_insert_map(crate::control::DISTRUSTED_USERS_KEY);
        let deletions = txn.get_or_insert_map(crate::control::DELETIONS_KEY);
        let channel_chat = txn.get_or_insert_array(CHANNEL_CHAT_KEY);
        let channels = txn.get_or_insert_map(CHANNELS_KEY);
        for (k, v) in &snap.channels {
            channels.insert(&mut txn, k.as_str(), v.as_str());
        }
        let chat = txn.get_or_insert_array(CHAT_KEY);
        let locks = txn.get_or_insert_array(crate::control::LOCK_LOG_KEY);
        if locks.len(&txn) == 0 {
            for entry in &snap.lock_log {
                locks.push_back(&mut txn, entry.as_str());
            }
        }
        let receipts = txn.get_or_insert_map(crate::api::execution::RECEIPTS_KEY);
        for (id, value) in &snap.execution_receipts {
            receipts.insert(&mut txn, id.as_str(), value.as_str());
        }
        let relay_stops = txn.get_or_insert_map(crate::control::RELAY_STOPS_KEY);
        for (root, ts) in &snap.relay_stops {
            relay_stops.insert(&mut txn, root.as_str(), Any::BigInt(*ts));
        }
        for (k, v) in &snap.tasks {
            tasks.insert(&mut txn, k.as_str(), v.as_str());
        }
        for (k, v) in &snap.members {
            members.insert(&mut txn, k.as_str(), v.as_str());
        }
        for (k, v) in &snap.removed {
            removed.insert(&mut txn, k.as_str(), v.as_str());
        }
        for (k, v) in &snap.membership {
            membership.insert(&mut txn, k.as_str(), v.as_str());
        }
        for (k, v) in &snap.distrusted_users {
            distrusted.insert(&mut txn, k.as_str(), v.as_str());
        }
        for (k, v) in &snap.deletions {
            deletions.insert(&mut txn, k.as_str(), v.as_str());
        }
        let offers = txn.get_or_insert_map(crate::control::DEVICE_OFFERS_KEY);
        for (k, v) in
            &crate::device_offers::unexpired(snap.device_offers.clone(), chrono::Utc::now())
        {
            offers.insert(&mut txn, k.as_str(), v.as_str());
        }
        // Chat: only seed if the live array is empty. If a peer already re-synced
        // the history, don't append a second copy on top of it.
        if chat.len(&txn) == 0 && !snap.chat.is_empty() {
            for msg in &snap.chat {
                chat.push_back(&mut txn, Any::String(msg.as_str().into()));
            }
        }
        if channel_chat.len(&txn) == 0 && !snap.channel_chat.is_empty() {
            for msg in &snap.channel_chat {
                channel_chat.push_back(&mut txn, Any::String(msg.as_str().into()));
            }
        }
    }

    tracing::info!(
        "[control] restored {} chat, {} tasks, {} members, {} removals, {} distrusted, {} deletions from disk",
        snap.chat.len(),
        snap.tasks.len(),
        snap.members.len(),
        snap.removed.len(),
        snap.distrusted_users.len(),
        snap.deletions.len()
    );
    Ok(())
}

/// Keep the latest [`CHAT_RETENTION_MESSAGES`] of each channel, preserving order.
fn retain_latest_per_channel(chat: &mut Vec<String>) {
    #[derive(Deserialize)]
    struct ChannelOnly {
        #[serde(default)]
        channel: Option<String>,
    }
    let mut counts: std::collections::HashMap<Option<String>, usize> = Default::default();
    let mut keep = vec![false; chat.len()];
    for (i, raw) in chat.iter().enumerate().rev() {
        let channel = serde_json::from_str::<ChannelOnly>(raw)
            .map(|m| m.channel)
            .unwrap_or(None);
        let count = counts.entry(channel).or_default();
        *count += 1;
        keep[i] = *count <= CHAT_RETENTION_MESSAGES;
    }
    let mut keep = keep.into_iter();
    chat.retain(|_| keep.next().unwrap_or(true));
}

fn retain_latest_messages(chat: &mut Vec<String>) {
    if chat.len() > CHAT_RETENTION_MESSAGES {
        chat.drain(..chat.len() - CHAT_RETENTION_MESSAGES);
    }
}

fn message_dedup_key(raw: &str) -> String {
    serde_json::from_str::<IdOnly>(raw)
        .map(|message| format!("id:{}", message.id))
        .unwrap_or_else(|_| format!("raw:{raw}"))
}

fn deduplicate_messages(chat: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    chat.retain(|raw| seen.insert(message_dedup_key(raw)));
}

fn has_duplicate_messages(items: &[std::sync::Arc<str>]) -> bool {
    let mut seen = std::collections::HashSet::with_capacity(items.len());
    items.iter().any(|raw| !seen.insert(message_dedup_key(raw)))
}

fn compact_chat_array(arr: &yrs::ArrayRef, txn: &mut yrs::TransactionMut) -> usize {
    let mut seen = std::collections::HashSet::new();
    let keep: Vec<bool> = arr
        .iter(&*txn)
        .map(|item| match item {
            Out::Any(Any::String(s)) => seen.insert(message_dedup_key(&s)),
            _ => true,
        })
        .collect();
    if keep.len() != arr.len(txn) as usize || keep.iter().all(|&k| k) {
        return 0;
    }
    let mut removed = 0usize;
    let mut end = keep.len();
    while end > 0 {
        if keep[end - 1] {
            end -= 1;
            continue;
        }
        let mut start = end;
        while start > 0 && !keep[start - 1] {
            start -= 1;
        }
        arr.remove_range(txn, start as u32, (end - start) as u32);
        removed += end - start;
        end = start;
    }
    removed
}

/// Remove duplicate chat items and settled lock-log entries from the live
/// control CRDT.
///
/// Cold-started peers restore `control.json` into a fresh `Doc::new()` before
/// connecting to the swarm, minting new Yjs array items for existing message
/// IDs. Keeping the leftmost item in Yjs's deterministic total sequence order
/// and deleting later copies guarantees the globally earliest item for each
/// message ID can never be deleted by any peer under concurrent compaction,
/// while propagating a compact `DeleteSet` so all peers shed the duplicates.
pub fn compact_live(control: &yrs::Doc) -> usize {
    let (chat_raw, channel_raw, lock_needs_compact) = {
        let Ok(txn) = control.try_transact() else {
            return 0;
        };
        let raw_array = |key: &str| -> Vec<std::sync::Arc<str>> {
            txn.get_array(key)
                .into_iter()
                .flat_map(|arr| arr.iter(&txn))
                .filter_map(|v| match v {
                    Out::Any(Any::String(s)) => Some(s),
                    _ => None,
                })
                .collect()
        };
        let lock_needs_compact = txn
            .get_array(crate::control::LOCK_LOG_KEY)
            .is_some_and(|log| crate::control::arbitration::needs_compaction(&log, &txn));
        (
            raw_array(CHAT_KEY),
            raw_array(CHANNEL_CHAT_KEY),
            lock_needs_compact,
        )
    };
    let chat_dup = has_duplicate_messages(&chat_raw);
    let channel_dup = has_duplicate_messages(&channel_raw);
    drop(chat_raw);
    drop(channel_raw);
    if !chat_dup && !channel_dup && !lock_needs_compact {
        return 0;
    }
    let Ok(mut txn) = control.try_transact_mut() else {
        return 0;
    };
    let mut removed = 0usize;
    if chat_dup {
        if let Some(arr) = txn.get_array(CHAT_KEY) {
            removed += compact_chat_array(&arr, &mut txn);
        }
    }
    if channel_dup {
        if let Some(arr) = txn.get_array(CHANNEL_CHAT_KEY) {
            removed += compact_chat_array(&arr, &mut txn);
        }
    }
    if lock_needs_compact {
        if let Some(log) = txn.get_array(crate::control::LOCK_LOG_KEY) {
            removed += crate::control::arbitration::compact_lock_log(&log, &mut txn) as usize;
        }
    }
    removed
}

/// Collect a control-doc map's `key → String` entries.
fn map_strings(
    map: &yrs::MapRef,
    txn: &yrs::Transaction,
) -> std::collections::BTreeMap<String, String> {
    map.iter(txn)
        .filter_map(|(k, v)| match v {
            Out::Any(Any::String(s)) => Some((k.to_string(), s.to_string())),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::Doc;

    fn msg(id: &str, ts: i64) -> String {
        format!(r#"{{"id":"{id}","agent_id":"a","text":"hi","mentions":[],"ts":{ts}}}"#)
    }

    /// A tombstone that does not survive a restart is worse than useless: the
    /// restarted device re-advertises the file and resurrects it on the peer
    /// that deleted it.
    #[test]
    fn deletions_survive_save_and_restore() {
        let tmp = std::env::temp_dir().join(format!("enox-del-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let src = Doc::new();
        {
            let deletions = src.get_or_insert_map(crate::control::DELETIONS_KEY);
            let mut txn = src.transact_mut();
            deletions.insert(
                &mut txn,
                "repo/src/main.rs",
                r#"{"path":"repo/src/main.rs","ts":1789000000000,"peer_id":"p1"}"#,
            );
        }
        save(&tmp, &src).unwrap();

        let dst = Doc::new();
        restore(&tmp, &dst).unwrap();
        let deletions = dst.get_or_insert_map(crate::control::DELETIONS_KEY);
        let txn = dst.transact();
        assert_eq!(deletions.len(&txn), 1);
        match deletions.get(&txn, "repo/src/main.rs") {
            Some(Out::Any(Any::String(raw))) => {
                let d: crate::control::Deletion = serde_json::from_str(&raw).unwrap();
                assert_eq!(d.path, "repo/src/main.rs");
                assert_eq!(d.peer_id, "p1");
            }
            other => panic!("tombstone lost across restart: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// Distrust is an authorization boundary, so it has to outlive every device
    /// in the circle being offline at once. Without it in the snapshot, a
    /// circle that all restarts forgets who it disowned and the compromised
    /// identity walks back in — while the CLI still reported it as distrusted.
    #[test]
    fn distrust_survives_a_restart() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();

        let record = r#"{"user_pubkey_hex":"0801122000112233","at":"2026-08-11T00:00:00Z","admin_signature":"ab12"}"#;

        let src = Doc::new();
        {
            let distrusted = src.get_or_insert_map(crate::control::DISTRUSTED_USERS_KEY);
            let mut txn = src.transact_mut();
            distrusted.insert(&mut txn, "0801122000112233", record);
        }
        save(&tmp, &src).unwrap();

        let dst = Doc::new();
        restore(&tmp, &dst).unwrap();
        let distrusted = dst.get_or_insert_map(crate::control::DISTRUSTED_USERS_KEY);
        let txn = dst.transact();
        match distrusted.get(&txn, "0801122000112233") {
            Some(Out::Any(Any::String(raw))) => {
                let entry: crate::control::DistrustEntry = serde_json::from_str(&raw).unwrap();
                assert_eq!(entry.user_pubkey_hex, "0801122000112233");
                // The signature has to survive too: without it the restored
                // record would be refused as unsigned, which is the same as
                // losing it.
                assert_eq!(entry.admin_signature, "ab12");
            }
            other => panic!("distrust lost across restart: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A readmission is what keeps a device in after its tombstone; losing it
    /// on restart would lock the device out again (#260).
    #[test]
    fn membership_records_survive_a_restart() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let record = r#"{"peer_id":"p1","standing":"in","gen":2,"at":"2026-10-01T00:00:00Z","admin_signature":"ab12"}"#;

        let src = Doc::new();
        {
            let membership = src.get_or_insert_map(crate::control::MEMBERSHIP_KEY);
            let mut txn = src.transact_mut();
            membership.insert(&mut txn, "p1#2#in", record);
        }
        save(&tmp, &src).unwrap();

        let dst = Doc::new();
        restore(&tmp, &dst).unwrap();
        let membership = dst.get_or_insert_map(crate::control::MEMBERSHIP_KEY);
        let txn = dst.transact();
        match membership.get(&txn, "p1#2#in") {
            Some(Out::Any(Any::String(raw))) => assert_eq!(&*raw, record),
            other => panic!("membership record lost across restart: {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn save_windows_chat_and_restore_roundtrips() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let now = chrono::Utc::now().timestamp();

        // Source doc with fresh + stale chat, a task, a member, and an
        // authorization tombstone.
        let src = Doc::new();
        {
            let chat = src.get_or_insert_array(CHAT_KEY);
            let tasks = src.get_or_insert_map(TASKS_KEY);
            let members = src.get_or_insert_map(MEMBER_LIST_KEY);
            let removed = src.get_or_insert_map(MLS_REMOVED_KEY);
            let mut txn = src.transact_mut();
            chat.push_back(&mut txn, Any::String(msg("fresh", now).as_str().into()));
            chat.push_back(
                &mut txn,
                Any::String(msg("stale", now - 40 * 86_400).as_str().into()),
            );
            tasks.insert(&mut txn, "t1", r#"{"task_id":"t1"}"#);
            members.insert(&mut txn, "p1", r#"{"peer_id":"p1"}"#);
            removed.insert(&mut txn, "removed-peer", "2026-08-11T00:00:00Z");
        }
        save(&tmp, &src).unwrap();

        // Restore into a fresh doc.
        let dst = Doc::new();
        restore(&tmp, &dst).unwrap();
        // Resolve refs BEFORE opening the read txn (get_or_insert under a held
        // txn deadlocks).
        let chat = dst.get_or_insert_array(CHAT_KEY);
        let tasks = dst.get_or_insert_map(TASKS_KEY);
        let members = dst.get_or_insert_map(MEMBER_LIST_KEY);
        let removed = dst.get_or_insert_map(MLS_REMOVED_KEY);
        let txn = dst.transact();
        // Only the fresh message survived the 30-day window.
        assert_eq!(chat.len(&txn), 1);
        if let Some(Out::Any(Any::String(s))) = chat.get(&txn, 0) {
            assert!(s.contains("fresh"));
        } else {
            panic!("expected fresh message");
        }
        assert_eq!(tasks.len(&txn), 1);
        assert_eq!(members.len(&txn), 1);
        assert_eq!(removed.len(&txn), 1);

        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn restore_does_not_double_seed_nonempty_chat() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let now = chrono::Utc::now().timestamp();

        let src = Doc::new();
        {
            let chat = src.get_or_insert_array(CHAT_KEY);
            let mut txn = src.transact_mut();
            chat.push_back(&mut txn, Any::String(msg("m1", now).as_str().into()));
        }
        save(&tmp, &src).unwrap();

        // Destination already has chat (as if a peer synced it) — restore skips.
        let dst = Doc::new();
        {
            let chat = dst.get_or_insert_array(CHAT_KEY);
            let mut txn = dst.transact_mut();
            chat.push_back(&mut txn, Any::String(msg("existing", now).as_str().into()));
        }
        restore(&tmp, &dst).unwrap();
        let chat = dst.get_or_insert_array(CHAT_KEY);
        let txn = dst.transact();
        assert_eq!(chat.len(&txn), 1, "no double-seed");

        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn restore_missing_file_is_ok() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        let dst = Doc::new();
        assert!(restore(&tmp, &dst).is_ok());
    }

    #[test]
    fn save_alone_writes_file() {
        let tmp = std::env::temp_dir().join(format!("enox-ctrl-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let now = chrono::Utc::now().timestamp();
        let src = Doc::new();
        {
            let chat = src.get_or_insert_array(CHAT_KEY);
            let mut txn = src.transact_mut();
            chat.push_back(&mut txn, Any::String(msg("a", now).as_str().into()));
        }
        save(&tmp, &src).unwrap();
        assert!(super::path(&tmp).exists());
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn message_retention_keeps_the_latest_entries() {
        let mut chat = (0..CHAT_RETENTION_MESSAGES + 3)
            .map(|i| i.to_string())
            .collect::<Vec<_>>();

        retain_latest_messages(&mut chat);

        assert_eq!(chat.len(), CHAT_RETENTION_MESSAGES);
        assert_eq!(chat.first().map(String::as_str), Some("3"));
        let expected_last = (CHAT_RETENTION_MESSAGES + 2).to_string();
        assert_eq!(
            chat.last().map(String::as_str),
            Some(expected_last.as_str())
        );
    }

    #[test]
    fn message_deduplication_uses_stable_message_ids() {
        let mut chat = vec![
            r#"{"id":"one","text":"first"}"#.to_string(),
            r#"{"id":"two","text":"second"}"#.to_string(),
            r#"{"id":"one","text":"duplicate CRDT item"}"#.to_string(),
        ];

        deduplicate_messages(&mut chat);

        assert_eq!(chat.len(), 2);
        assert!(chat[0].contains("first"));
        assert!(chat[1].contains("second"));
    }

    #[test]
    fn live_compaction_removes_restart_merge_duplicates_and_propagates_to_peers() {
        use yrs::updates::decoder::Decode;
        use yrs::{StateVector, Update};

        let tmp = std::env::temp_dir().join(format!("enox-compact-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&tmp).unwrap();
        let now = chrono::Utc::now().timestamp();

        let seed = Doc::new();
        {
            let chat = seed.get_or_insert_array(CHAT_KEY);
            let mut txn = seed.transact_mut();
            for id in ["m1", "m2", "m3"] {
                chat.push_back(&mut txn, Any::String(msg(id, now).as_str().into()));
            }
        }
        save(&tmp, &seed).unwrap();

        // Simulate an always-online peer accumulating duplicate restored arrays
        // across five cold restarts of other devices.
        let online_peer = Doc::new();
        for _ in 0..5 {
            let restarted = Doc::new();
            restore(&tmp, &restarted).unwrap();
            let diff = restarted.transact().encode_diff_v1(&StateVector::default());
            online_peer
                .transact_mut()
                .apply_update(Update::decode_v1(&diff).unwrap())
                .unwrap();
        }
        assert_eq!(
            online_peer
                .get_or_insert_array(CHAT_KEY)
                .len(&online_peer.transact()),
            15
        );

        // An upgraded node merges from `online_peer`, compacts, and sends the
        // resulting diff back so the uncompacted peer heals too.
        let upgraded = Doc::new();
        restore(&tmp, &upgraded).unwrap();
        let peer_diff = online_peer
            .transact()
            .encode_diff_v1(&upgraded.transact().state_vector());
        upgraded
            .transact_mut_with("p2p")
            .apply_update(Update::decode_v1(&peer_diff).unwrap())
            .unwrap();

        let removed = compact_live(&upgraded);
        assert_eq!(removed, 15);
        assert_eq!(compact_live(&upgraded), 0);

        let heal_diff = upgraded
            .transact()
            .encode_diff_v1(&online_peer.transact().state_vector());
        online_peer
            .transact_mut_with("p2p")
            .apply_update(Update::decode_v1(&heal_diff).unwrap())
            .unwrap();

        for doc in [&upgraded, &online_peer] {
            let arr = doc.get_or_insert_array(CHAT_KEY);
            let txn = doc.transact();
            assert_eq!(arr.len(&txn), 3);
            let ids: Vec<String> = arr
                .iter(&txn)
                .filter_map(|v| match v {
                    Out::Any(Any::String(s)) => {
                        serde_json::from_str::<IdOnly>(&s).ok().map(|m| m.id)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(ids, vec!["m1", "m2", "m3"]);
        }

        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn concurrent_live_compaction_on_partitioned_peers_never_drops_a_message() {
        use yrs::updates::decoder::Decode;
        use yrs::{StateVector, Update};

        let now = chrono::Utc::now().timestamp();
        let mk_copy = || {
            let d = Doc::new();
            {
                let chat = d.get_or_insert_array(CHAT_KEY);
                let mut txn = d.transact_mut();
                for id in ["m1", "m2", "m3"] {
                    chat.push_back(&mut txn, Any::String(msg(id, now).as_str().into()));
                }
            }
            let diff = d.transact().encode_diff_v1(&StateVector::default());
            diff
        };

        let c1 = mk_copy();
        let c2 = mk_copy();
        let c3 = mk_copy();

        // Peer A sees {c1, c3} and compacts; Peer B sees {c2, c3} and compacts
        // independently while partitioned.
        let peer_a = Doc::new();
        peer_a
            .transact_mut()
            .apply_update(Update::decode_v1(&c1).unwrap())
            .unwrap();
        peer_a
            .transact_mut()
            .apply_update(Update::decode_v1(&c3).unwrap())
            .unwrap();
        assert_eq!(compact_live(&peer_a), 3);

        let peer_b = Doc::new();
        peer_b
            .transact_mut()
            .apply_update(Update::decode_v1(&c2).unwrap())
            .unwrap();
        peer_b
            .transact_mut()
            .apply_update(Update::decode_v1(&c3).unwrap())
            .unwrap();
        assert_eq!(compact_live(&peer_b), 3);

        // Now they exchange states and compact again.
        let a_to_b = peer_a.transact().encode_diff_v1(&StateVector::default());
        let b_to_a = peer_b.transact().encode_diff_v1(&StateVector::default());
        peer_a
            .transact_mut()
            .apply_update(Update::decode_v1(&b_to_a).unwrap())
            .unwrap();
        peer_b
            .transact_mut()
            .apply_update(Update::decode_v1(&a_to_b).unwrap())
            .unwrap();

        compact_live(&peer_a);
        compact_live(&peer_b);
        let final_a = peer_a.transact().encode_diff_v1(&StateVector::default());
        let final_b = peer_b.transact().encode_diff_v1(&StateVector::default());
        peer_a
            .transact_mut()
            .apply_update(Update::decode_v1(&final_b).unwrap())
            .unwrap();
        peer_b
            .transact_mut()
            .apply_update(Update::decode_v1(&final_a).unwrap())
            .unwrap();

        for doc in [&peer_a, &peer_b] {
            let arr = doc.get_or_insert_array(CHAT_KEY);
            let txn = doc.transact();
            let mut ids: Vec<String> = arr
                .iter(&txn)
                .filter_map(|v| match v {
                    Out::Any(Any::String(s)) => {
                        serde_json::from_str::<IdOnly>(&s).ok().map(|m| m.id)
                    }
                    _ => None,
                })
                .collect();
            ids.sort();
            assert_eq!(ids, vec!["m1", "m2", "m3"]);
        }
    }
}
