//! A Circle as the daemon runs it: the state every client shares
//! ([`CircleState`]), plus its workspace on disk and the agents working in it.

pub use enoxian_core::state::*;

use crate::control::CircleEvent;
use crate::network::net::{PeerStream, Proto};
use dashmap::DashMap;
use futures::future::BoxFuture;
use libp2p_identity::PeerId;
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, RwLock};
use tokio::sync::broadcast;
use yrs::{Any, Doc, Map, Observable, Out, ReadTxn, Transact};

/// The Circle's workspace on this device, and what sync does with it.
pub struct WorkspaceFiles {
    pub dir: PathBuf,
    /// Paths written to disk by interactive surfaces (browser WS edits, P2P
    /// CRDT sync, UI file operations). The proposal engine folds these into
    /// its baseline without creating proposals — they are already
    /// user-visible live edits, not reviewable agent changes.
    /// Payload: (rel_path, author_label). author_label is None for local writes;
    /// for P2P writes it carries the remote peer's device_label so the proposal
    /// is attributed to the correct device instead of always stamping the local one.
    pub interactive_writes: broadcast::Sender<(String, Option<String>)>,
    /// Per-path flag: set to true before flush_to_disk writes, cleared by watcher on receipt.
    /// Shared between the file watcher and flush_to_disk so they operate on the same flag.
    pub self_write_flags: Arc<DashMap<String, Arc<AtomicBool>>>,
    /// Compiled ignore rules for this workspace. Rebuilt when an ignore file
    /// is written, so editing `.gitignore` takes effect without a restart.
    pub ignore_rules: Arc<RwLock<Arc<crate::ignore_rules::IgnoreRules>>>,
}

/// Shared state — Clone is cheap (all fields are Arc). Everything that is not
/// about this device's workspace or its agents is in [`CircleState`], which
/// this dereferences to.
#[derive(Clone)]
pub struct AppState {
    core: CircleState,
    pub workspace: PathBuf,
    pub workspace_files: Arc<WorkspaceFiles>,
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
    /// (path, expected blob hash) written by the proposal review API when a
    /// reject/revert restores files (None = path deleted). The engine folds
    /// matching changes into its baseline silently so review decisions never
    /// spawn follow-up proposals.
    pub review_writes: broadcast::Sender<(String, Option<String>)>,
    /// Agent turns running in this Circle on this device: what each is doing,
    /// and a way to stop it. Local and in memory; no peer needs it.
    pub live_runs: crate::agent::liveness::LiveRuns,
    /// Why the reaction loop did not act on a message. Local and in-memory for
    /// the same reason as `approval_errors`: these are this device's own
    /// reasons for declining to spend, and no peer needs them.
    pub admission_log: Arc<crate::agent::decisions::AdmissionLog>,
    /// The warden's in-flight decisions and blind-vote ballots here. Local.
    pub warden: Arc<crate::agent::warden::Runtime>,
    /// Set when this Circle's bootstrap server no longer serves this client
    /// version. Surfaced by the status API so the user is told to upgrade.
    pub upgrade_notice: Arc<RwLock<Option<crate::upgrade_check::UpgradeNotice>>>,
}

impl Deref for AppState {
    type Target = CircleState;

    fn deref(&self) -> &CircleState {
        &self.core
    }
}

impl DerefMut for AppState {
    fn deref_mut(&mut self) -> &mut CircleState {
        &mut self.core
    }
}

impl AppState {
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
        let core = CircleState::new(
            circle_id,
            circle_name,
            circle_dir,
            admin_pubkey_hex,
            agent_id,
            session_id,
            peer_id,
            join_policy,
            owner,
            mls,
        );
        Self::with_workspace(core, workspace)
    }

    /// Give a Circle's shared state a workspace on this device. From here on
    /// sync covers its files too, so this comes before anything connects.
    pub fn with_workspace(mut core: CircleState, workspace: PathBuf) -> Self {
        let (interactive_writes, _) = broadcast::channel(EVENT_CAPACITY);
        let (review_writes, _) = broadcast::channel(EVENT_CAPACITY);
        let workspace_files = Arc::new(WorkspaceFiles {
            dir: workspace.clone(),
            interactive_writes,
            self_write_flags: Arc::new(DashMap::new()),
            ignore_rules: Arc::new(RwLock::new(Arc::new(
                crate::ignore_rules::IgnoreRules::defaults_only(),
            ))),
        });
        core.files = Some(workspace_files.clone());

        // Private messages from peers: wake the delivery loop now rather than
        // at its next tick.
        let dm_map = core
            .control
            .get_or_insert_map(crate::control::DM_ENVELOPES_KEY);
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
        let deletions_map = core
            .control
            .get_or_insert_map(crate::control::DELETIONS_KEY);
        let events_for_deletions = core.events.clone();
        let workspace_for_deletions = workspace.clone();
        let docs_for_deletions = core.docs.clone();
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

        // Proposals are not replicated through the control doc. They sync via
        // the dedicated pull protocol (`crate::network::proposal_sync`), which
        // reconciles the disk store directly on each peer connection — keeping
        // the (in-memory, fully-replicated) control doc free of unbounded
        // proposal history.

        Self {
            core,
            workspace,
            workspace_files,
            actor_tokens: crate::actor_token::ActorTokenRegistry::default(),
            active_agent_tasks: Arc::new(RwLock::new(HashMap::new())),
            execution_inbox: Arc::new(RwLock::new(None)),
            execution_wake: Arc::new(tokio::sync::Notify::new()),
            review_writes,
            live_runs: Default::default(),
            admission_log: Arc::new(crate::agent::decisions::AdmissionLog::new()),
            warden: Arc::new(crate::agent::warden::Runtime::default()),
            upgrade_notice: Arc::new(RwLock::new(None)),
        }
    }

    /// The part of this state every client shares, for the parts of
    /// `enoxian_core` that keep a copy of it.
    pub fn circle(&self) -> CircleState {
        self.core.clone()
    }

    /// Whether `rel_path` is excluded from syncing.
    pub fn is_ignored(&self, rel_path: &str) -> bool {
        self.workspace_files.is_ignored(rel_path)
    }

    /// Recompile the ignore rules from the workspace.
    pub fn reload_ignore_rules(&self) {
        let rules = Arc::new(crate::ignore_rules::IgnoreRules::build(&self.workspace));
        match self.workspace_files.ignore_rules.write() {
            Ok(mut guard) => *guard = rules,
            Err(poisoned) => *poisoned.into_inner() = rules,
        }
    }

    /// Forget the doc at `rel_path` and everything tracked for it.
    pub fn remove_doc(&self, rel_path: &str) {
        self.workspace_files.forget(&self.core, rel_path);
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
}

impl WorkspaceFiles {
    /// Whether `rel_path` is excluded from syncing.
    pub fn is_ignored(&self, rel_path: &str) -> bool {
        let rules = match self.ignore_rules.read() {
            Ok(guard) => guard.clone(),
            // A poisoned lock must not silently start syncing a build tree.
            Err(poisoned) => poisoned.into_inner().clone(),
        };
        rules.is_ignored(rel_path)
    }

    /// Forget the doc at `rel_path` and the write flag kept for it.
    pub fn forget(&self, state: &CircleState, rel_path: &str) {
        state.remove_doc(rel_path);
        self.self_write_flags.remove(rel_path);
    }

    /// A copy sharing every handle, for a future that outlives the borrow.
    fn share(&self) -> Self {
        Self {
            dir: self.dir.clone(),
            interactive_writes: self.interactive_writes.clone(),
            self_write_flags: self.self_write_flags.clone(),
            ignore_rules: self.ignore_rules.clone(),
        }
    }
}

impl Files for WorkspaceFiles {
    fn is_ignored(&self, path: &str) -> bool {
        WorkspaceFiles::is_ignored(self, path)
    }

    fn changed(
        &self,
        state: &CircleState,
        path: &str,
        author: Option<String>,
    ) -> BoxFuture<'static, ()> {
        let (files, state, path) = (self.share(), state.clone(), path.to_string());
        Box::pin(async move { crate::store::fs::flush(&state, &files, &path, author).await })
    }

    fn deleted(&self, state: &CircleState, path: &str) -> BoxFuture<'static, ()> {
        let (files, state, path) = (self.share(), state.clone(), path.to_string());
        Box::pin(async move {
            files.forget(&state, &path);
            crate::store::crdt::delete(&files.dir, &path).await;

            let full_path = files
                .dir
                .join(path.replace('/', std::path::MAIN_SEPARATOR_STR));
            if tokio::fs::remove_file(&full_path).await.is_ok() {
                // Folder deletion arrives as one frame per contained file, so
                // without this the emptied tree survives on every peer but the
                // one that deleted it.
                crate::deletions::prune_empty_parents(&files.dir, &full_path).await;
            }

            let _ = state.events.send(CircleEvent::FileDeleted { path });
        })
    }

    /// Saves the pre-merge version as `<path>.conflict.<agent_id>`.
    fn conflicted(&self, state: &CircleState, path: &str, content: &str) -> BoxFuture<'static, ()> {
        let conflict_rel = crate::store::conflicts::conflict_rel_path(path, &state.agent_id);
        let full_path = self
            .dir
            .join(conflict_rel.replace('/', std::path::MAIN_SEPARATOR_STR));
        let (path, content) = (path.to_string(), content.to_string());
        Box::pin(async move {
            if let Some(parent) = full_path.parent() {
                let _ = tokio::fs::create_dir_all(parent).await;
            }
            let _ = tokio::fs::write(&full_path, content).await;
            tracing::info!("[sync] conflict copy saved: {path} → {conflict_rel}");
        })
    }

    fn reconcile_deletions(&self, state: &CircleState) -> BoxFuture<'static, usize> {
        let (files, state) = (self.share(), state.clone());
        Box::pin(async move { crate::deletions::reconcile(&state, &files).await })
    }

    fn serve(
        &self,
        proto: Proto,
        peer: PeerId,
        stream: PeerStream,
        state: CircleState,
        initiator: bool,
    ) -> BoxFuture<'static, ()> {
        use crate::network::{event_sync, proposal_sync};
        let dir = self.dir.clone();
        Box::pin(async move {
            match proto {
                Proto::Proposals => proposal_sync::run(peer, stream, state, dir, initiator).await,
                Proto::Events => event_sync::run(peer, stream, state, dir, initiator).await,
                // Every client runs the others itself.
                Proto::MlsBootstrap | Proto::AdminHandover | Proto::Sync => {}
            }
        })
    }
}

/// Apply a peer's deletion to local state and disk.
///
/// Free function rather than a method: the control-doc observer that calls this
/// is installed while `CircleState` is still being constructed, so it captures the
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
