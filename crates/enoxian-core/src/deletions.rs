//! Durable path deletions.
//!
//! A deletion used to exist only as a `\0delete/` frame on the live sync
//! stream. That made it unrecoverable: a peer disconnected at that moment never
//! learned, the `all_deletes` broadcast silently dropped the overflow of a bulk
//! delete, and — worst — the forgetful peer still advertised the file in the
//! next handshake, so it was re-created on the device that deleted it. Absence
//! from a doc set is indistinguishable from "hasn't synced yet".
//!
//! Deletions therefore live in the control doc as a CRDT map, replicating and
//! reconciling like any other state. The live frame is kept as a latency
//! optimisation, not as the source of truth.
//!
//! Tombstones here are **supersedable**, unlike the member-removal tombstone:
//! re-creating a path clears its entry, because files are routinely deleted and
//! re-created under the same name.

use crate::control::{Deletion, DELETIONS_KEY};
use crate::state::CircleState;
use yrs::{Any, Map, MapRef, Out, ReadTxn, Transact, WriteTxn};

/// How long a tombstone is retained.
///
/// It only has to outlive the longest realistic peer absence: once every peer
/// has applied it, the entry is dead weight in a fully-replicated document. A
/// peer offline for longer than this re-uploads the file, which is a visible
/// and recoverable outcome — unlike an unbounded map that every device carries
/// forever.
pub const RETENTION_MS: i64 = 90 * 24 * 60 * 60 * 1000;

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn map(txn: &impl ReadTxn) -> Option<MapRef> {
    txn.get_map(DELETIONS_KEY)
}

/// Record `path` as deleted. Returns false if the control doc was busy — the
/// caller keeps the live broadcast, so a miss here degrades to the old
/// behaviour rather than failing the delete.
pub fn record(state: &CircleState, path: &str) -> bool {
    let entry = Deletion {
        path: path.to_string(),
        ts: now_ms(),
        peer_id: state.peer_id.clone(),
    };
    let Ok(json) = serde_json::to_string(&entry) else {
        return false;
    };
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return false;
    };
    let m = txn.get_or_insert_map(DELETIONS_KEY);
    m.insert(&mut txn, path.to_string(), Any::String(json.into()));
    true
}

/// Drop the tombstone for `path`, because the path exists again.
///
/// Called when the watcher sees a create or write. Without this a re-created
/// file would be deleted again on the next reconcile.
pub fn clear(state: &CircleState, path: &str) -> bool {
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return false;
    };
    let m = txn.get_or_insert_map(DELETIONS_KEY);
    m.remove(&mut txn, path);
    true
}

/// The tombstone for `path`, if any.
pub fn get(state: &CircleState, path: &str) -> Option<Deletion> {
    let txn = state.control.try_transact().ok()?;
    let m = map(&txn)?;
    match m.get(&txn, path) {
        Some(Out::Any(Any::String(s))) => serde_json::from_str(&s).ok(),
        _ => None,
    }
}

/// Whether `path` is currently tombstoned, directly or by an ancestor.
///
/// A peer may record a deletion against a *directory* rather than each file in
/// it — a folder moved to the Trash surfaces as one rename of the folder, not
/// one event per file. Exact-key matching would then delete nothing, because
/// no document is keyed `repo` while 1713 are keyed `repo/...`. Walking the
/// ancestors also lets a device heal from a directory tombstone recorded by a
/// peer that predates the expansion below.
pub fn is_deleted(state: &CircleState, path: &str) -> bool {
    if get(state, path).is_some() {
        return true;
    }
    let Ok(txn) = state.control.try_transact() else {
        return false;
    };
    let Some(m) = map(&txn) else {
        return false;
    };
    let mut rest = path;
    while let Some(cut) = rest.rfind('/') {
        rest = &rest[..cut];
        if m.get(&txn, rest).is_some() {
            return true;
        }
    }
    false
}

/// When the newest tombstone covering `path` was written: one on the path
/// itself or on any folder above it. `None` when nothing covers it.
pub fn covering_ts(state: &CircleState, path: &str) -> Option<i64> {
    let txn = state.control.try_transact().ok()?;
    let m = map(&txn)?;
    let ts_of = |key: &str| match m.get(&txn, key) {
        Some(Out::Any(Any::String(s))) => serde_json::from_str::<Deletion>(&s).ok().map(|d| d.ts),
        _ => None,
    };
    let mut newest = ts_of(path);
    let mut rest = path;
    while let Some(cut) = rest.rfind('/') {
        rest = &rest[..cut];
        newest = newest.max(ts_of(rest));
    }
    newest
}

/// Every tracked document at or beneath `path`.
///
/// `path` is a directory prefix; `repo` matches `repo/a.rs` but never
/// `repository.rs`.
pub fn docs_under(state: &CircleState, path: &str) -> Vec<String> {
    let prefix = format!("{path}/");
    state
        .docs
        .iter()
        .map(|e| e.key().clone())
        .filter(|k| k == path || k.starts_with(&prefix))
        .collect()
}

/// Every live tombstone.
pub fn all(state: &CircleState) -> Vec<Deletion> {
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(m) = map(&txn) else {
        return Vec::new();
    };
    m.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<Deletion>(&s).ok(),
            _ => None,
        })
        .collect()
}

/// Drop tombstones past [`RETENTION_MS`], so the fully-replicated control doc
/// does not grow without bound.
pub fn prune(state: &CircleState) -> usize {
    let cutoff = now_ms() - RETENTION_MS;
    let stale: Vec<String> = all(state)
        .into_iter()
        .filter(|d| d.ts < cutoff)
        .map(|d| d.path)
        .collect();
    if stale.is_empty() {
        return 0;
    }
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return 0;
    };
    let m = txn.get_or_insert_map(DELETIONS_KEY);
    for path in &stale {
        m.remove(&mut txn, path.as_str());
    }
    stale.len()
}
