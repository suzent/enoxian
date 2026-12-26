//! Ambient proposal engine.
//!
//! Subscribes to the circle event stream (`FileUpdated` / `FileDeleted`,
//! which the watcher emits only for external disk edits — self-writes from
//! WS/P2P sync are suppressed upstream) and groups dirty paths into
//! proposals when an idle window closes:
//!
//! ```text
//! baseline S0 (taken at startup)
//!   -> file events mark paths dirty
//!   -> no events for IDLE_WINDOW
//!   -> dirty paths re-read from disk into snapshot S1
//!   -> diff S0 -> S1 becomes accepted proposal history
//!   -> S1 becomes the new baseline
//! ```
//!
//! Offline edits are handled at startup: if a baseline exists from a previous
//! run and the workspace differs from it, that difference becomes a proposal
//! before the live loop starts.

use super::diff::SnapshotDiff;
use super::model::{Proposal, ProposalSource, ProposalStatus};
use super::session::LocalChangeSession;
use super::snapshot::{FileEntry, Snapshot};
use super::store::ProposalStore;
use crate::control::CircleEvent;
use crate::state::AppState;
use crate::workspace_event::{append_local_event, WorkspaceEventKind};
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

/// A dirty window closes after this long without further file events.
const IDLE_WINDOW: Duration = Duration::from_secs(3);
/// The first wait before restarting an engine that failed; it doubles on each
/// failure in a row, up to [`MAX_RESTART_DELAY`].
const RESTART_DELAY: Duration = Duration::from_secs(5);
const MAX_RESTART_DELAY: Duration = Duration::from_secs(300);
/// An engine that ran this long before failing starts the backoff over.
const HEALTHY_RUN: Duration = Duration::from_secs(600);

/// Run the engine for the life of the Circle, restarting it after an error.
///
/// Errors here are mostly transient I/O — running out of file descriptors
/// while a workspace scan or snapshot write was in flight — and an engine that
/// stopped for good left the Circle without proposals until the daemon was
/// restarted. A restart reloads the baseline and folds in whatever changed
/// meanwhile, as at startup.
pub fn spawn_engine(state: AppState, token: CancellationToken) {
    tokio::spawn(async move {
        let mut delay = RESTART_DELAY;
        loop {
            let started = std::time::Instant::now();
            let Err(e) = run(state.clone(), token.clone()).await else {
                return;
            };
            if token.is_cancelled() {
                return;
            }
            if started.elapsed() >= HEALTHY_RUN {
                delay = RESTART_DELAY;
            }
            tracing::warn!(
                "[proposal] engine stopped: {e:#}; restarting in {}s",
                delay.as_secs()
            );
            tokio::select! {
                _ = token.cancelled() => return,
                _ = tokio::time::sleep(delay) => {}
            }
            delay = (delay * 2).min(MAX_RESTART_DELAY);
        }
    });
}

async fn run(state: AppState, token: CancellationToken) -> anyhow::Result<()> {
    let store = ProposalStore::open(&state.workspace)?;
    let device_label = crate::identity::DeviceIdentity::load_or_generate(None)
        .map(|d| d.device_label)
        .unwrap_or_default();

    // Establish the baseline. A pre-existing baseline whose content differs
    // from the current workspace means offline edits — record them as accepted
    // history. The edits are already live on disk, so "pending" would not gate
    // anything; the proposal preserves attribution, diff, and revert instead.
    // Replay durable write evidence before looking at disk, including writes
    // completed immediately before a daemon crash.
    let prior = store
        .baseline_id()
        .and_then(|id| store.load_snapshot(&id).ok());
    let prior = match prior {
        Some(baseline) => Some(recover_unadvanced_baseline(
            &store,
            &state.peer_id,
            baseline,
        )?),
        None => None,
    };
    let prior = match prior {
        Some(mut baseline) => {
            consume_write_evidence(&state, &store, &mut baseline, &device_label)?;
            Some(baseline)
        }
        None => None,
    };
    let scan_started = chrono::Utc::now();
    let disk = snapshot_workspace(&state, &store)?;
    let mut baseline = match prior {
        Some(prev) => {
            let diff = SnapshotDiff::between(&prev, &disk);
            if diff.is_empty() {
                prev
            } else {
                store.save_snapshot(&disk)?;
                create_proposal(
                    &state,
                    &store,
                    &prev,
                    &disk,
                    diff.changed_paths(),
                    &device_label,
                    ProposalSource::Ambient,
                    if crate::proposal::runs::ambient_review_required(&state.circle_dir)? {
                        ProposalStatus::Pending
                    } else {
                        ProposalStatus::Accepted
                    },
                    None,
                )?;
                store.set_baseline(&disk.id)?;
                disk
            }
        }
        None => {
            store.save_snapshot(&disk)?;
            store.set_baseline(&disk.id)?;
            disk
        }
    };
    crate::proposal::runs::consume_finished(&state.circle_dir, scan_started)?;
    tracing::info!("[proposal] engine started, baseline {}", baseline.id);

    let mut events = state.events.subscribe();
    let mut interactive_rx = state.workspace_files.interactive_writes.subscribe();
    let mut review_rx = state.review_writes.subscribe();
    let mut dirty: BTreeSet<String> = BTreeSet::new();

    // Paths written by interactive surfaces (browser editor, P2P CRDT sync,
    // UI file operations). These are live edits the user already saw happen —
    // they become auto-accepted proposals (history + revert, no review).
    // Interactive membership wins over watcher dirtiness because UI file
    // operations trigger both.
    // Value is the author label: None = local device, Some(label) = remote peer.
    let mut interactive: BTreeMap<String, Option<String>> = BTreeMap::new();
    // Snapshot captured when the first interactive write of a *settled* batch
    // arrives, and held across idle windows until the burst goes quiet.
    // Interactive paths diff against this rather than the rolling baseline, and
    // emission is deferred until a path has been quiet for a full window. The
    // two together collapse a round-trip — e.g. add-line then revert arriving
    // more than one IDLE_WINDOW apart over slow P2P sync — into nothing,
    // instead of one proposal per window. See `settle` logic in the idle arm.
    let mut interactive_baseline: Option<Snapshot> = None;
    // Interactive paths written during the window that is currently open. On
    // each idle fire, paths NOT in this set have been quiet for a full window
    // and are ready to emit; freshly-written paths carry over to coalesce
    // further. Drained into `interactive` membership each window.
    let mut interactive_fresh: BTreeSet<String> = BTreeSet::new();
    let mut rescan = false;
    // Paths the review API restored (reject/revert), mapped to the exact blob
    // hash the restoration wrote (None = path deleted). Changes that land on
    // the announced content fold into the baseline without a proposal —
    // otherwise every review decision would spawn a follow-up proposal.
    let mut expected: BTreeMap<String, Option<String>> = BTreeMap::new();

    loop {
        tokio::select! {
            _ = token.cancelled() => break,
            evt = events.recv() => match evt {
                Ok(CircleEvent::FileUpdated { path }) | Ok(CircleEvent::FileDeleted { path }) => {
                    dirty.insert(path);
                }
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("[proposal] event stream lagged by {n}, scheduling full rescan");
                    rescan = true;
                    // Force the idle branch to run even with no named dirty paths.
                    dirty.insert(String::new());
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            msg = interactive_rx.recv() => match msg {
                Ok((path, author)) => {
                    if interactive_baseline.is_none() {
                        interactive_baseline = Some(baseline.clone());
                    }
                    interactive.entry(path.clone()).or_insert(author);
                    // Mark written-this-window so the idle arm defers its
                    // emission and keeps coalescing until the path goes quiet.
                    interactive_fresh.insert(path);
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    // Unknown interactive writes were dropped; a rescan will
                    // preserve them as accepted history — noisy but never lossy.
                    tracing::warn!("[proposal] interactive stream lagged by {n}");
                    rescan = true;
                    dirty.insert(String::new());
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            announced = review_rx.recv() => match announced {
                Ok((path, hash)) => { expected.insert(path, hash); }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("[proposal] review stream lagged by {n}");
                    rescan = true;
                    dirty.insert(String::new());
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            // Re-armed on every loop iteration, so this fires only after
            // IDLE_WINDOW of event silence — a debounce since the last event.
            _ = tokio::time::sleep(IDLE_WINDOW) => {
                let evidenced = consume_write_evidence(&state, &store, &mut baseline, &device_label)?;
                // The interactive stream names paths, not operation versions.
                // Mixed paths cannot safely credit an entire window to a human.
                for path in &evidenced { interactive.remove(path); interactive_fresh.remove(path); }
                let interactive_keys: BTreeSet<String> = interactive.keys().cloned().collect();
                let touched: BTreeSet<String> = dirty.union(&interactive_keys).cloned().collect();
                let scan_started = chrono::Utc::now();
                let finishing = crate::proposal::runs::list(&state.circle_dir)?.iter().any(|r| !r.writes_consumed && !r.session.is_open());
                let result = if rescan || finishing {
                    snapshot_workspace(&state, &store)?
                } else {
                    snapshot_dirty(&state, &store, &baseline, &touched)?
                };
                rescan = false;
                dirty.clear();

                // Interactive paths written during the window that just closed
                // are still "in flight" — defer them so a round-trip spanning
                // multiple windows keeps coalescing. Paths quiet for a full
                // window are ready to emit. Fresh marks are consumed here.
                let still_coalescing: BTreeSet<String> =
                    std::mem::take(&mut interactive_fresh)
                        .into_iter()
                        .filter(|p| interactive.contains_key(p))
                        .collect();

                // For ambient (agent) paths diff against the rolling baseline.
                // For interactive paths diff against the baseline captured when
                // the burst began, held across windows — so the net of an
                // add-then-revert is empty no matter how the writes are spread
                // across idle windows.
                let ibas = interactive_baseline
                    .clone()
                    .unwrap_or_else(|| baseline.clone());
                let agent_diff = SnapshotDiff::between(&baseline, &result);
                let interactive_diff = SnapshotDiff::between(&ibas, &result);

                if agent_diff.is_empty() && interactive_diff.is_empty() {
                    expected.clear();
                    interactive.clear();
                    interactive_baseline = None;
                    crate::proposal::runs::consume_finished(&state.circle_dir, scan_started)?;
                    continue;
                }

                let WindowPlan { folded, interactive_by_author, agent_paths } = classify_window(
                    &agent_diff,
                    &interactive_diff,
                    &result,
                    &interactive,
                    &still_coalescing,
                    &expected,
                );
                expected.clear();
                // Settled interactive paths are done; coalescing ones stay so a
                // later window can fold their round-trip against the same `ibas`.
                interactive.retain(|p, _| still_coalescing.contains(p));
                if still_coalescing.is_empty() {
                    // Burst is fully quiet — start the next one fresh.
                    interactive_baseline = None;
                }

                store.save_snapshot(&result)?;
                for (author, paths) in interactive_by_author {
                    let label = author.as_deref().unwrap_or(&device_label);
                    create_proposal(
                        &state, &store, &ibas, &result, paths, label,
                        ProposalSource::Interactive, ProposalStatus::Accepted,
                        None,
                    )?;
                }
                if !agent_paths.is_empty() {
                    // Watcher timestamps cannot identify a writer. Supported
                    // native writes were consumed above; remaining changes are
                    // unknown, even when a managed process happened to be live.
                    let ambiguous_ambient = crate::proposal::runs::ambient_review_required(&state.circle_dir)?;
                    create_proposal(
                        &state, &store, &baseline, &result, agent_paths, &device_label,
                        ProposalSource::Ambient,
                        if ambiguous_ambient { ProposalStatus::Pending } else { ProposalStatus::Accepted }, None,
                    )?;
                }
                if folded > 0 {
                    tracing::info!("[proposal] folded {folded} review-restored paths into baseline");
                }
                store.set_baseline(&result.id)?;
                baseline = result;
                crate::proposal::runs::consume_finished(&state.circle_dir, scan_started)?;
            }
        }
    }
    Ok(())
}

/// Commit each evidenced operation independently, so two writes to one file
/// remain separately reviewable. The rolling checkpoint also makes recovery
/// idempotent if the process dies between committing and removing the journal.
/// Move the baseline past changes a previous run recorded but did not adopt.
///
/// The engine saves a result snapshot, records this device's proposals that
/// end in it, and only then moves the baseline to it. A run that failed in
/// between — the engine restarts after errors, and the daemon can stop at any
/// point — left proposals ending in a snapshot newer than the baseline. Taking
/// the baseline from there keeps the next run from recording the same change
/// a second time under a new proposal id.
fn recover_unadvanced_baseline(
    store: &ProposalStore,
    local_peer: &str,
    baseline: Snapshot,
) -> anyhow::Result<Snapshot> {
    let newest = store
        .list_proposals()
        .into_iter()
        .filter(|p| {
            p.origin_peer_id == local_peer
                && matches!(
                    p.source,
                    ProposalSource::Ambient | ProposalSource::Interactive
                )
                && p.result_snapshot != baseline.id
        })
        .filter_map(|p| store.load_snapshot(&p.result_snapshot).ok())
        .filter(|result| result.created_at > baseline.created_at)
        .max_by_key(|result| result.created_at);
    let Some(result) = newest else {
        return Ok(baseline);
    };
    tracing::info!(
        "[proposal] baseline {} → {}: already recorded by an earlier run",
        baseline.id,
        result.id
    );
    store.set_baseline(&result.id)?;
    Ok(result)
}

fn consume_write_evidence(
    state: &AppState,
    store: &ProposalStore,
    baseline: &mut Snapshot,
    device: &str,
) -> anyhow::Result<BTreeSet<String>> {
    let mut touched = BTreeSet::new();
    let _order = crate::proposal::evidence::WRITE_ORDER
        .lock()
        .map_err(|_| anyhow::anyhow!("write journal poisoned"))?;
    let _file_order = crate::proposal::evidence::file_order(&state.workspace)?;
    let pending = crate::proposal::evidence::pending(&state.circle_dir)?;
    let committed = pending
        .iter()
        .position(|(_, e)| e.checkpoint == baseline.id);
    for (index, (path, e)) in pending.into_iter().enumerate() {
        touched.insert(e.path.clone());
        if committed.is_some_and(|last| index <= last) {
            std::fs::remove_file(path)?;
            continue;
        }
        // Preserve any intervening unmediated edit before this operation.
        let before_entry = e.before.files.get(&e.path);
        if baseline.files.get(&e.path) != before_entry {
            let mut gap = baseline.clone();
            gap.id = uuid::Uuid::new_v4().to_string();
            match before_entry {
                Some(v) => {
                    gap.files.insert(e.path.clone(), v.clone());
                }
                None => {
                    gap.files.remove(&e.path);
                }
            }
            store.save_snapshot(&gap)?;
            create_proposal(
                state,
                store,
                baseline,
                &gap,
                vec![e.path.clone()],
                device,
                ProposalSource::Ambient,
                if e.session.mode == crate::proposal::session::SessionMode::AmbientTriggered
                    || crate::proposal::runs::ambient_review_required(&state.circle_dir)?
                {
                    ProposalStatus::Pending
                } else {
                    ProposalStatus::Accepted
                },
                None,
            )?;
            *baseline = gap;
        }
        store.save_snapshot(&e.before)?;
        store.save_snapshot(&e.after)?;
        if store.load_proposal(&e.id).is_err() {
            let mut proposal = Proposal::ambient(
                state.circle_id.clone(),
                e.before.id.clone(),
                e.after.id.clone(),
                vec![e.path.clone()],
            );
            proposal.id = e.id.clone();
            proposal.source = ProposalSource::ManagedProcess;
            proposal.status =
                if e.session.mode == crate::proposal::session::SessionMode::AmbientTriggered {
                    ProposalStatus::Pending
                } else {
                    ProposalStatus::Accepted
                };
            proposal.origin_peer_id = state.peer_id.clone();
            proposal.origin_device = device.to_string();
            apply_session_attribution(&mut proposal, &e.session);
            proposal.confidence = crate::proposal::model::Confidence::VerifiedProcess;
            store.save_proposal(&proposal)?;
            append_local_event(
                state,
                device,
                WorkspaceEventKind::ProposalCreated {
                    proposal_id: proposal.id.clone(),
                    base_snapshot: proposal.base_snapshot.clone(),
                    result_snapshot: proposal.result_snapshot.clone(),
                    changed_paths: proposal.changed_paths.clone(),
                    initial_status: proposal.status,
                },
            )?;
            let _ = state.events.send(CircleEvent::ProposalCreated {
                proposal_id: proposal.id,
            });
        }
        match e.after.files.get(&e.path) {
            Some(v) => {
                baseline.files.insert(e.path.clone(), v.clone());
            }
            None => {
                baseline.files.remove(&e.path);
            }
        }
        baseline.id = e.checkpoint;
        store.save_snapshot(baseline)?;
        store.set_baseline(&baseline.id)?;
        std::fs::remove_file(path)?;
    }
    Ok(touched)
}

/// The decision for one idle window: which paths fold silently, which become
/// interactive proposals (grouped by author), and which become accepted ambient
/// history. Pure given the diffs and state — see `classify_window`.
struct WindowPlan {
    folded: usize,
    interactive_by_author: BTreeMap<Option<String>, Vec<String>>,
    agent_paths: Vec<String>,
}

/// Classify a window's changed paths into fold / interactive / agent buckets.
///
/// Three rules, in order of precedence per path:
///   1. A path still coalescing (written during the window that just closed) is
///      held back entirely — neither emitted nor folded — so a multi-window
///      round-trip keeps accumulating against the same interactive baseline.
///   2. A path whose result matches the content a review restoration announced
///      (`expected`) folds silently — a reject/revert landing where it said it
///      would, not a new proposal.
///   3. Otherwise: interactive paths become auto-accepted proposals grouped by
///      author; ambient paths become accepted proposal history.
///
/// Interactive paths are classified from `interactive_diff` (against the held
/// burst baseline) so an add-then-revert whose net is empty never appears here.
/// Agent paths come from `agent_diff` (against the rolling baseline) and exclude
/// anything already owned by an interactive author.
fn classify_window(
    agent_diff: &SnapshotDiff,
    interactive_diff: &SnapshotDiff,
    result: &Snapshot,
    interactive: &BTreeMap<String, Option<String>>,
    still_coalescing: &BTreeSet<String>,
    expected: &BTreeMap<String, Option<String>>,
) -> WindowPlan {
    let mut folded = 0usize;
    let mut interactive_by_author: BTreeMap<Option<String>, Vec<String>> = BTreeMap::new();
    let mut agent_paths: Vec<String> = Vec::new();

    let is_restored = |path: &str| {
        expected
            .get(path)
            .is_some_and(|want| result.files.get(path).map(|e| &e.hash) == want.as_ref())
    };

    for path in interactive_diff.changed_paths() {
        if still_coalescing.contains(&path) {
            continue;
        }
        if is_restored(&path) {
            folded += 1;
        } else if let Some(author) = interactive.get(&path) {
            interactive_by_author
                .entry(author.clone())
                .or_default()
                .push(path);
        }
    }

    for path in agent_diff.changed_paths() {
        if interactive.contains_key(&path) {
            continue; // owned by the interactive bucket above
        }
        if is_restored(&path) {
            folded += 1;
        } else {
            agent_paths.push(path);
        }
    }

    WindowPlan {
        folded,
        interactive_by_author,
        agent_paths,
    }
}

#[allow(clippy::too_many_arguments)]
fn create_proposal(
    state: &AppState,
    store: &ProposalStore,
    base: &Snapshot,
    result: &Snapshot,
    changed_paths: Vec<String>,
    device_label: &str,
    source: ProposalSource,
    status: ProposalStatus,
    session: Option<&LocalChangeSession>,
) -> anyhow::Result<()> {
    let mut proposal = Proposal::ambient(
        state.circle_id.clone(),
        base.id.clone(),
        result.id.clone(),
        changed_paths,
    );
    proposal.source = source;
    proposal.status = status;
    proposal.origin_peer_id = state.peer_id.clone();
    proposal.origin_device = device_label.to_string();
    if let Some(session) = session {
        apply_session_attribution(&mut proposal, session);
    }
    store.save_proposal(&proposal)?;
    let snapshot_event = append_local_event(
        state,
        device_label,
        WorkspaceEventKind::SnapshotRecorded {
            snapshot_id: result.id.clone(),
            parent_snapshot: Some(base.id.clone()),
        },
    )?;
    let proposal_event = append_local_event(
        state,
        device_label,
        WorkspaceEventKind::ProposalCreated {
            proposal_id: proposal.id.clone(),
            base_snapshot: base.id.clone(),
            result_snapshot: result.id.clone(),
            changed_paths: proposal.changed_paths.clone(),
            initial_status: proposal.status,
        },
    )?;
    tracing::info!(
        "[proposal] created {} ({:?}/{:?}, {} paths)",
        proposal.id,
        source,
        status,
        proposal.changed_paths.len()
    );
    tracing::debug!(
        "[workspace-event] recorded snapshot={} proposal={}",
        snapshot_event.id,
        proposal_event.id
    );
    // Proposal payloads still reconcile on connect for backwards compatibility;
    // the event log streams the immutable decision history live (M15).
    let _ = state.events.send(CircleEvent::ProposalCreated {
        proposal_id: proposal.id,
    });
    Ok(())
}

fn apply_session_attribution(proposal: &mut Proposal, session: &LocalChangeSession) {
    proposal.actor_id = session.actor_id.clone();
    proposal.actor_hint = session.actor_hint.clone();
    proposal.confidence = session.confidence;
    proposal.trigger_id = session.trigger_id.clone();
    proposal.session_id = Some(session.session_id.clone());
    proposal.relay_path = session.relay_path.clone();
}

/// Full workspace walk — used for the startup baseline and lag recovery.
pub(crate) fn snapshot_workspace(
    state: &AppState,
    store: &ProposalStore,
) -> anyhow::Result<Snapshot> {
    let mut files = BTreeMap::new();
    let mut stack = vec![state.workspace.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let rel = match path.strip_prefix(&state.workspace) {
                Ok(r) => r.to_string_lossy().replace('\\', "/"),
                Err(_) => continue,
            };
            if state.is_ignored(&rel) {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(data) = std::fs::read(&path) {
                let hash = store.blobs.put(&data)?;
                files.insert(
                    rel,
                    FileEntry {
                        hash,
                        size: data.len() as u64,
                    },
                );
            }
        }
    }
    Ok(Snapshot::new(files))
}

/// Cheap incremental snapshot: clone the baseline manifest and re-read only
/// the dirty paths from disk.
fn snapshot_dirty(
    state: &AppState,
    store: &ProposalStore,
    baseline: &Snapshot,
    dirty: &BTreeSet<String>,
) -> anyhow::Result<Snapshot> {
    let mut files = baseline.files.clone();
    for rel in dirty {
        if rel.is_empty() || state.is_ignored(rel) {
            continue;
        }
        let abs = state.workspace.join(rel);
        match std::fs::read(&abs) {
            Ok(data) => {
                let hash = store.blobs.put(&data)?;
                files.insert(
                    rel.clone(),
                    FileEntry {
                        hash,
                        size: data.len() as u64,
                    },
                );
            }
            Err(_) => {
                files.remove(rel);
            }
        }
    }
    Ok(Snapshot::new(files))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::proposal::snapshot::FileEntry;

    /// Build a snapshot from (path, content-hash) pairs. Hashes stand in for
    /// content; classify_window only compares hashes, never reads blobs.
    fn snap(entries: &[(&str, &str)]) -> Snapshot {
        let mut files = BTreeMap::new();
        for (path, hash) in entries {
            files.insert(
                path.to_string(),
                FileEntry {
                    hash: (*hash).into(),
                    size: 1,
                },
            );
        }
        Snapshot::new(files)
    }

    fn interactive(paths: &[(&str, Option<&str>)]) -> BTreeMap<String, Option<String>> {
        paths
            .iter()
            .map(|(p, a)| (p.to_string(), a.map(|s| s.to_string())))
            .collect()
    }

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|s| s.to_string()).collect()
    }

    /// A run that recorded a change but stopped before moving the baseline
    /// must not record it again on restart; another device's proposals and
    /// older ones are not followed.
    #[test]
    fn a_restart_adopts_a_result_already_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let store = ProposalStore::open(dir.path()).unwrap();
        let base = snap(&[("a.txt", "h1")]);
        store.save_snapshot(&base).unwrap();
        store.set_baseline(&base.id).unwrap();

        let record = |peer: &str, source, from: &Snapshot, to: &Snapshot| {
            let mut p = Proposal::ambient("circle".into(), from.id.clone(), to.id.clone(), vec![]);
            p.origin_peer_id = peer.into();
            p.source = source;
            store.save_proposal(&p).unwrap();
        };

        // Nothing recorded past the baseline: it stays.
        let mut older = snap(&[("a.txt", "h0")]);
        older.created_at = base.created_at - chrono::Duration::seconds(10);
        store.save_snapshot(&older).unwrap();
        record("me", ProposalSource::Ambient, &older, &older);
        let elsewhere = snap(&[("a.txt", "h9")]);
        store.save_snapshot(&elsewhere).unwrap();
        record("them", ProposalSource::Ambient, &base, &elsewhere);
        let kept = recover_unadvanced_baseline(&store, "me", base.clone()).unwrap();
        assert_eq!(kept.id, base.id);

        // Two windows recorded, the baseline moved for neither.
        let first = snap(&[("a.txt", "h2")]);
        store.save_snapshot(&first).unwrap();
        record("me", ProposalSource::Interactive, &base, &first);
        let mut second = snap(&[("a.txt", "h3")]);
        second.created_at = first.created_at + chrono::Duration::seconds(1);
        store.save_snapshot(&second).unwrap();
        record("me", ProposalSource::Ambient, &first, &second);

        let adopted = recover_unadvanced_baseline(&store, "me", base).unwrap();
        assert_eq!(adopted.id, second.id);
        assert_eq!(store.baseline_id().as_deref(), Some(second.id.as_str()));
    }

    #[test]
    fn managed_session_supplies_verified_actor_metadata() {
        let mut proposal = Proposal::ambient(
            "circle".into(),
            "before".into(),
            "after".into(),
            vec!["src/lib.rs".into()],
        );
        let mut session = LocalChangeSession::start(
            "circle".into(),
            "before".into(),
            crate::proposal::session::SessionMode::ManagedProcess,
        );
        session.actor_id = Some("hermes".into());
        apply_session_attribution(&mut proposal, &session);

        assert_eq!(proposal.actor_id.as_deref(), Some("hermes"));
        assert_eq!(
            proposal.session_id.as_deref(),
            Some(session.session_id.as_str())
        );
        assert_eq!(
            proposal.confidence,
            crate::proposal::model::Confidence::VerifiedProcess
        );
    }

    // An interactive edit that has gone quiet emits one proposal for its author.
    #[test]
    fn settled_interactive_edit_emits_for_its_author() {
        let ibas = snap(&[("hi.txt", "v0")]);
        let result = snap(&[("hi.txt", "v1")]);
        let idiff = SnapshotDiff::between(&ibas, &result);
        let adiff = SnapshotDiff::between(&result, &result); // no agent baseline change

        let plan = classify_window(
            &adiff,
            &idiff,
            &result,
            &interactive(&[("hi.txt", Some("macbook"))]),
            &set(&[]), // not coalescing — quiet for a full window
            &BTreeMap::new(),
        );

        assert_eq!(plan.agent_paths.len(), 0);
        assert_eq!(plan.folded, 0);
        let by_author = &plan.interactive_by_author[&Some("macbook".to_string())];
        assert_eq!(by_author, &vec!["hi.txt".to_string()]);
    }

    // The core cross-window fix: a path whose net change against the held burst
    // baseline is zero (add then revert) produces NOTHING — no proposal, no
    // fold-count — because it never appears in the interactive diff.
    #[test]
    fn net_zero_round_trip_emits_nothing() {
        let ibas = snap(&[("hi.txt", "v0")]);
        let result = snap(&[("hi.txt", "v0")]); // reverted back to origin
        let idiff = SnapshotDiff::between(&ibas, &result);
        assert!(idiff.is_empty(), "net change is empty");

        let plan = classify_window(
            &SnapshotDiff::default(),
            &idiff,
            &result,
            &interactive(&[("hi.txt", None)]),
            &set(&[]),
            &BTreeMap::new(),
        );

        assert_eq!(plan.interactive_by_author.len(), 0);
        assert_eq!(plan.agent_paths.len(), 0);
        assert_eq!(plan.folded, 0);
    }

    // A path written during the just-closed window is held back: even though it
    // shows a net change now, it is neither emitted nor folded this window.
    #[test]
    fn coalescing_path_is_held_back() {
        let ibas = snap(&[("hi.txt", "v0")]);
        let result = snap(&[("hi.txt", "v1")]); // changed, but still in flight
        let idiff = SnapshotDiff::between(&ibas, &result);

        let plan = classify_window(
            &SnapshotDiff::default(),
            &idiff,
            &result,
            &interactive(&[("hi.txt", Some("suk"))]),
            &set(&["hi.txt"]), // written this window — defer
            &BTreeMap::new(),
        );

        assert_eq!(plan.interactive_by_author.len(), 0, "deferred, not emitted");
        assert_eq!(plan.agent_paths.len(), 0);
    }

    // Agent/non-interactive paths become accepted history via the ambient diff.
    #[test]
    fn agent_path_is_classified_as_ambient_history() {
        let baseline = snap(&[("gen.txt", "g0")]);
        let result = snap(&[("gen.txt", "g1")]);
        let adiff = SnapshotDiff::between(&baseline, &result);

        let plan = classify_window(
            &adiff,
            &SnapshotDiff::default(),
            &result,
            &BTreeMap::new(), // no interactive paths
            &set(&[]),
            &BTreeMap::new(),
        );

        assert_eq!(plan.agent_paths, vec!["gen.txt".to_string()]);
        assert_eq!(plan.interactive_by_author.len(), 0);
    }

    // A review restoration landing on its announced content folds silently.
    #[test]
    fn review_restored_path_folds() {
        let ibas = snap(&[("hi.txt", "v0")]);
        let result = snap(&[("hi.txt", "restored")]);
        let idiff = SnapshotDiff::between(&ibas, &result);
        let mut expected = BTreeMap::new();
        expected.insert("hi.txt".to_string(), Some("restored".to_string()));

        let plan = classify_window(
            &SnapshotDiff::default(),
            &idiff,
            &result,
            &interactive(&[("hi.txt", None)]),
            &set(&[]),
            &expected,
        );

        assert_eq!(plan.folded, 1);
        assert_eq!(plan.interactive_by_author.len(), 0);
    }
    #[test]
    fn operation_proposals_preserve_intervening_human_content_and_ambient_review() {
        let workspace = tempfile::tempdir().unwrap();
        let records = tempfile::tempdir().unwrap();
        let state = AppState::new(
            "c".into(),
            "c".into(),
            workspace.path().into(),
            records.path().into(),
            String::new(),
            "human".into(),
            1,
            "local".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("local").unwrap(), None),
        );
        let file = workspace.path().join("shared.txt");
        std::fs::write(&file, "original").unwrap();
        let store = ProposalStore::open(workspace.path()).unwrap();
        let mut baseline = snapshot_workspace(&state, &store).unwrap();
        store.save_snapshot(&baseline).unwrap();
        store.set_baseline(&baseline.id).unwrap();
        for (agent, mode) in [
            ("a", crate::proposal::session::SessionMode::ManagedProcess),
            ("b", crate::proposal::session::SessionMode::AmbientTriggered),
        ] {
            if agent == "b" {
                std::fs::write(&file, "intervening human edit").unwrap();
            }
            let mut session = LocalChangeSession::start("c".into(), baseline.id.clone(), mode);
            session.actor_id = Some(agent.into());
            crate::proposal::evidence::write(
                workspace.path(),
                records.path(),
                &session,
                &file,
                agent.as_bytes(),
            )
            .unwrap();
        }
        consume_write_evidence(&state, &store, &mut baseline, "device").unwrap();
        let proposals = store.list_proposals();
        assert_eq!(proposals.len(), 3);
        let b = proposals
            .iter()
            .find(|p| p.actor_id.as_deref() == Some("b"))
            .unwrap();
        assert_eq!(b.status, ProposalStatus::Pending);
        let before = store.load_snapshot(&b.base_snapshot).unwrap();
        assert_eq!(
            store.blobs.get(&before.files["shared.txt"].hash).unwrap(),
            b"intervening human edit"
        );
        assert_eq!(
            baseline.files["shared.txt"].hash,
            crate::proposal::blob::BlobStore::hash(b"b")
        );
        consume_write_evidence(&state, &store, &mut baseline, "device").unwrap();
        assert_eq!(store.list_proposals().len(), 3);
    }
}
