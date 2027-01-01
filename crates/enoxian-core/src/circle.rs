//! Running a Circle on this device.
//!
//! A client calls [`open`], [`join`] and [`connect`], in that order. The state
//! [`open`] returns has no files, which is a client that only takes part in the
//! conversation; one that also keeps the Circle's workspace fills in
//! [`CircleState::files`] before going on.

use anyhow::Result;
use libp2p_identity::Keypair;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};
use yrs::Observable;

use crate::{
    admission::*,
    config::{self, CircleConfig, JoinPolicy},
    control::{
        MemberEntry, MemberRole, MlsCommitEntry, PendingEntry, MEMBER_LIST_KEY, MLS_COMMITS_KEY,
        MLS_KEY_PACKAGE_BINDINGS_KEY, MLS_PENDING_KEY, MLS_WELCOMES_KEY,
    },
    mls::{MlsGroupManager, MlsIdentity},
    presence,
    state::CircleState,
};

/// Load what this device keeps of a Circle. Nothing runs yet.
pub async fn open(config: &CircleConfig, keypair: &Keypair) -> Result<CircleState> {
    let peer_id = keypair.public().to_peer_id();
    let cdir = config::circle_dir(&config.circle_id)?;
    let session_id = crate::store::session::next_session_id(&cdir).await;

    let mls_identity = MlsIdentity::load_or_generate(&cdir, &peer_id.to_string())?;
    let mls_group = MlsGroupManager::load(&mls_identity, &cdir)?;

    let state = CircleState::new(
        config.circle_id.clone(),
        config.circle_name.clone(),
        cdir.clone(),
        config.admin_pubkey_hex.clone(),
        presence::local_agent_id(&peer_id),
        session_id,
        peer_id.to_string(),
        config.join_policy.clone(),
        config.owner.clone(),
        crate::mls::new_mls_state(mls_identity, mls_group),
    );

    // Restore persisted coordination state (chat / tasks / members) before
    // anything connects or observes it, so a cold-started circle keeps its
    // history even if no peer is online to re-sync. Restored chat carries its
    // original (old) timestamps, so an agent reaction loop's `ts` cutoff skips
    // it: a restored mention never re-triggers an agent.
    if let Err(e) = crate::store::control::restore(&cdir, &state.control) {
        warn!("[control] restore failed: {e}");
    }
    Ok(state)
}

/// Publish this device to the Circle and keep up with its MLS group: ask to be
/// admitted if it is not a member yet, take the Welcome and later Commits, and,
/// on the admin's device, admit others. `agents` are the agents this device
/// offers to run.
pub async fn join(
    state: &CircleState,
    config: &CircleConfig,
    keypair: &Keypair,
    agents: &[String],
    token: &CancellationToken,
) -> Result<()> {
    let peer_id = keypair.public().to_peer_id();
    // Publish MLS key package, with this peer's signature binding its MLS
    // signature key to its peer id.
    {
        use yrs::{Map, Transact, WriteTxn};
        // One KeyPackage per ciphersuite: the admin admits with the one that
        // matches its group (see `MLS_PQ_KEY_PACKAGES_KEY`).
        let (packages, binding) = {
            let mls_locked = state.mls.lock().await;
            let packages = own_key_packages(&mls_locked.identity)?;
            let binding = crate::identity::sign_key_package_binding(
                keypair,
                &config.circle_id,
                mls_locked.identity.signer.public(),
            )?;
            // The KeyPackages' private keys live in the group's storage; keep
            // them across a restart, so a Welcome made for them still opens.
            if let Err(e) = mls_locked.save(&state.circle_dir) {
                warn!("[mls] could not persist new KeyPackages: {e}");
            }
            (packages, binding)
        };
        let bindings_map = state
            .control
            .get_or_insert_map(MLS_KEY_PACKAGE_BINDINGS_KEY);
        let mut txn = state.control.transact_mut();
        for (key, kp_hex) in &packages {
            txn.get_or_insert_map(*key).insert(
                &mut txn,
                peer_id.to_string().as_str(),
                kp_hex.as_str(),
            );
        }
        bindings_map.insert(&mut txn, peer_id.to_string().as_str(), binding.as_str());
    }

    // Sign and publish owner claim
    {
        let device = crate::identity::DeviceIdentity::load().ok();
        let claim = owner_claim(&config.owner, &config.circle_id, keypair, device.as_ref());
        publish_owner_claim(state, &peer_id.to_string(), &claim, true);
    }

    // Auto-register local peer in the member list so `enox member list` shows all participants.
    // Only writes if no entry exists yet — preserves explicit removals across restarts.
    {
        use yrs::{Any, Map, Out, Transact};
        let map = state.control.get_or_insert_map(MEMBER_LIST_KEY);
        let is_local_admin = state.circle_dir.join("admin.key").exists();
        if !is_local_admin {
            let request = PendingEntry {
                peer_id: peer_id.to_string(),
                owner: config.owner.clone(),
                agent_id: state.agent_id.clone(),
                device_label: crate::identity::read_identity_display()
                    .map(|(label, _)| label)
                    .unwrap_or_default(),
                agents: agents.to_vec(),
                owner_sig: {
                    let owner_claim_msg = format!("owner:{}", config.owner);
                    keypair
                        .sign(owner_claim_msg.as_bytes())
                        .map(hex::encode)
                        .unwrap_or_default()
                },
                requested_at: chrono::Utc::now(),
                join_grant: config.join_grant.clone(),
            };
            *state.join_request.lock().unwrap() = serde_json::to_string(&request).ok();
        }
        settle_own_standing(state).await;
        // Not the member list: a device keeps its own entry there when it
        // learns of its removal over the bootstrap stream, and a readmitted
        // device restarting with that entry would never ask to join again
        // (#260). A device outside a live MLS group needs admission, whatever
        // the list says.
        let awaiting_admission = !is_local_admin
            && !state
                .mls
                .lock()
                .await
                .group
                .as_ref()
                .is_some_and(|group| group.is_active());
        let already_registered = {
            let txn = state.control.transact();
            matches!(
                map.get(&txn, peer_id.to_string().as_str()),
                Some(Out::Any(Any::String(_)))
            )
        };
        let write_pending = || {
            if let Some(json_str) = state.join_request.lock().unwrap().clone() {
                let pending_map = state.control.get_or_insert_map(MLS_PENDING_KEY);
                let mut txn = state.control.transact_mut();
                pending_map.insert(&mut txn, peer_id.to_string().as_str(), json_str.as_str());
            }
        };
        if !already_registered {
            let role = if is_local_admin {
                MemberRole::Admin
            } else {
                MemberRole::Member
            };
            let msg = format!("add:{peer_id}:{role}");
            let signature = keypair
                .sign(msg.as_bytes())
                .map(hex::encode)
                .unwrap_or_default();
            let device_label = crate::identity::read_identity_display()
                .map(|(label, _)| label)
                .unwrap_or_default();
            let agents = agents.to_vec();
            let entry = MemberEntry {
                peer_id: peer_id.to_string(),
                owner: config.owner.clone(),
                agent_id: state.agent_id.clone(),
                device_label,
                agents,
                ambient_agents: Vec::new(),
                role,
                added_at: chrono::Utc::now(),
                signature,
            };

            // Before inserting, evict any stale entries for this same device (same
            // agent_id, different peer_id). This happens when the user leaves and
            // rejoins: a new keypair is generated each time, leaving ghost entries.
            {
                use yrs::Out;
                let stale_keys: Vec<String> = {
                    let txn = state.control.transact();
                    map.iter(&txn)
                        .filter_map(|(key, val)| {
                            if key == peer_id.to_string().as_str() {
                                return None;
                            }
                            if let Out::Any(yrs::Any::String(s)) = val {
                                if let Ok(m) = serde_json::from_str::<MemberEntry>(&s) {
                                    if m.agent_id == state.agent_id {
                                        return Some(key.to_string());
                                    }
                                }
                            }
                            None
                        })
                        .collect()
                };
                if !stale_keys.is_empty() {
                    use yrs::WriteTxn;
                    let mut txn = state.control.transact_mut();
                    for key in &stale_keys {
                        map.remove(&mut txn, key.as_str());
                    }
                    // Also remove their pending entries in the same transaction
                    // (calling `state.control.get_or_insert_map` while `txn` is
                    // still alive would self-deadlock on the write lock).
                    let pending_map = txn.get_or_insert_map(MLS_PENDING_KEY);
                    for key in &stale_keys {
                        pending_map.remove(&mut txn, key.as_str());
                    }
                    info!(
                        "[member] evicted {} stale entr(ies) for device '{}' (device rejoined)",
                        stale_keys.len(),
                        state.agent_id
                    );
                }
            }

            if let Ok(json_str) = serde_json::to_string(&entry) {
                let mut txn = state.control.transact_mut();
                map.insert(&mut txn, peer_id.to_string().as_str(), json_str.as_str());
            }

            // Admins never queue themselves as pending — they bootstrap the MLS group.
            // Non-admins write a pending entry so the admin can issue a Welcome.
            if !is_local_admin {
                write_pending();
            }
        } else {
            // Already registered in member list — clean up any stale pending entry
            // that may have persisted from the first join (written before approval).
            // This handles the restart case: CRDT retained the old pending entry even
            // though we're already a member.
            use yrs::Out;
            let pending_map = state.control.get_or_insert_map(MLS_PENDING_KEY);
            let self_key = peer_id.to_string();
            if awaiting_admission {
                write_pending();
            } else {
                let txn = state.control.transact();
                if matches!(pending_map.get(&txn, self_key.as_str()), Some(Out::Any(_))) {
                    drop(txn);
                    let mut txn = state.control.transact_mut();
                    pending_map.remove(&mut txn, self_key.as_str());
                    info!("[member] removed stale pending entry for self (already a member)");
                }
            }

            // Refresh our advertised agents / device label if they've changed
            // since we joined (e.g. agents added to agents.toml after the first
            // join). Without this, a device that configured agents later would
            // keep advertising an empty list, so mentions couldn't target it.
            let self_key = peer_id.to_string();
            let current_agents = agents.to_vec();
            let current_label = crate::identity::read_identity_display()
                .map(|(label, _)| label)
                .unwrap_or_default();
            let existing: Option<MemberEntry> = {
                let txn = state.control.transact();
                match map.get(&txn, self_key.as_str()) {
                    Some(Out::Any(Any::String(s))) => serde_json::from_str(&s).ok(),
                    _ => None,
                }
            };
            if let Some(mut entry) = existing {
                if entry.agents != current_agents || entry.device_label != current_label {
                    entry.agents = current_agents;
                    entry.device_label = current_label;
                    if let Ok(json_str) = serde_json::to_string(&entry) {
                        let mut txn = state.control.transact_mut();
                        map.insert(&mut txn, self_key.as_str(), json_str.as_str());
                        info!("[member] refreshed advertised agents/label for self");
                    }
                }
            }
        }

        // If admin has no MLS group (e.g. circle predates M11 or group.json was lost),
        // bootstrap it now — admin is always leaf 0.
        let is_local_admin = state.circle_dir.join("admin.key").exists();
        if is_local_admin {
            let mut mls_locked = state.mls.lock().await;
            if mls_locked.group.is_none() {
                match MlsGroupManager::create(&mls_locked.identity) {
                    Ok(group) => {
                        if let Err(e) = group.save(&mls_locked.identity, &state.circle_dir) {
                            warn!("[mls] auto-bootstrap: failed to save group: {e}");
                        } else {
                            info!("[mls] auto-bootstrapped MLS group for pre-M11 circle");
                        }
                        mls_locked.group = Some(group);
                    }
                    Err(e) => warn!("[mls] auto-bootstrap: failed to create group: {e}"),
                }
            }
        }
    }

    // Admin: remove any stale pending entry for ourselves.
    //
    // There are TWO moments a stale entry can appear:
    //   1. It is already in the local Yjs doc at startup (e.g. written by an old
    //      binary before this guard existed). → Caught by the synchronous check below.
    //   2. It arrives via P2P sync AFTER startup (the remote peer's CRDT contains the
    //      entry and it replicates to us). → Caught by the observer below.
    //
    // Both cases must be handled; the observer alone misses case 1 because observers
    // only fire for new mutations, not for state already present at observe() time.
    let is_admin = state.circle_dir.join("admin.key").exists();
    if is_admin {
        use yrs::{Map, Transact};
        let pending_map = state.control.get_or_insert_map(MLS_PENDING_KEY);
        let self_peer_str = peer_id.to_string();

        // Case 1: already present locally.
        {
            use yrs::Out;
            let txn = state.control.transact();
            if matches!(
                pending_map.get(&txn, self_peer_str.as_str()),
                Some(Out::Any(_))
            ) {
                drop(txn);
                let mut txn = state.control.transact_mut();
                pending_map.remove(&mut txn, self_peer_str.as_str());
            }
        }

        // Case 2: arrives later via P2P sync. Observe and evict immediately.
        let state_for_self_evict = state.callback_handle();
        let self_evict_sub = pending_map.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }
                for (key, change) in event.keys(txn) {
                    if key.as_ref() != self_peer_str.as_str() {
                        continue;
                    }
                    if let yrs::types::EntryChange::Inserted(_) = change {
                        // Our own peer ID was just inserted by a remote — remove it.
                        let Some(s) = state_for_self_evict.get() else {
                            return;
                        };
                        let peer_str = self_peer_str.clone();
                        tokio::spawn(async move {
                            remove_pending_entry(&s, peer_str.as_str(), "self-evict").await;
                        });
                    }
                }
            },
        );
        std::mem::forget(self_evict_sub);
    }

    // Non-admin: observe member list for our own peer ID appearing (runtime approval
    // delivered via P2P sync). When the admin approves us, they write our entry into
    // the member list; the observer fires and we remove our own pending entry so it
    // stops showing us as "pending" in the UI.
    {
        let is_local_admin = state.circle_dir.join("admin.key").exists();
        if !is_local_admin {
            let member_map = state.control.get_or_insert_map(MEMBER_LIST_KEY);
            let self_peer_str = peer_id.to_string();
            let state_for_approval = state.callback_handle();
            let approval_sub = member_map.observe(
                move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                    let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                    if !is_p2p {
                        return;
                    }
                    for (key, change) in event.keys(txn) {
                        if key.as_ref() != self_peer_str.as_str() {
                            continue;
                        }
                        if approval_clears_pending(change) {
                            // The admin wrote our member entry via P2P sync — drop
                            // our own pending entry.
                            let Some(s) = state_for_approval.get() else {
                                return;
                            };
                            let peer_str = self_peer_str.clone();
                            tokio::spawn(async move {
                                remove_pending_entry(&s, peer_str.as_str(), "approved via P2P")
                                    .await;
                            });
                        }
                    }
                },
            );
            std::mem::forget(approval_sub);
        }
    }

    // Sweep immediately (including restored requests) and periodically. Pending
    // entries and key packages can arrive separately or be updated in place.
    //
    // Checked per tick, not once at start: a member can become admin while
    // running, when a leaving admin hands it the key.
    if config.join_policy == JoinPolicy::Auto {
        let approval_state = state.clone();
        let approval_token = token.clone();
        let admin_key = state.circle_dir.join("admin.key");
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(std::time::Duration::from_secs(5));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = approval_token.cancelled() => break,
                    _ = ticks.tick() => {
                        if admin_key.exists() {
                            retry_pending_approvals(&approval_state).await;
                        }
                    }
                }
            }
        });
    }

    // The admin moves a classical group to the post-quantum MLS suite once
    // every member runs a version that can follow, whatever the join policy.
    {
        let pq_state = state.clone();
        let pq_token = token.clone();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(std::time::Duration::from_secs(15));
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = pq_token.cancelled() => break,
                    _ = ticks.tick() => pq_upgrade_tick(&pq_state).await,
                }
            }
        });
    }

    // ── Welcome consumer ─────────────────────────────────────────────────────
    // Joiner: watch mls_welcomes for our own peer_id appearing (P2P-delivered).
    // Also handles the offline-approval case — initial full P2P sync fires the
    // observer for all pre-existing map entries.
    {
        let has_group = state.mls.lock().await.group.is_some();
        if !has_group {
            let welcomes_map = state.control.get_or_insert_map(MLS_WELCOMES_KEY);
            let our_peer_id_str = peer_id.to_string();
            let mls_w = state.mls.clone();
            let state_w = state.callback_handle();
            let welcome_sub = welcomes_map.observe(
                move |txn: &yrs::TransactionMut, event: &yrs::types::map::MapEvent| {
                    use yrs::types::EntryChange;
                    for (key, change) in event.keys(txn) {
                        if key.as_ref() != our_peer_id_str.as_str() {
                            continue;
                        }
                        if let EntryChange::Inserted(yrs::Out::Any(yrs::Any::String(s))) = change {
                            let welcome_hex = s.to_string();
                            let Some(state) = state_w.get() else {
                                return;
                            };
                            let mls = mls_w.clone();
                            tokio::spawn(async move {
                                consume_welcome(welcome_hex, mls, state).await;
                            });
                        }
                    }
                },
            );
            std::mem::forget(welcome_sub);
        }
    }

    // ── Commit watcher ────────────────────────────────────────────────────────
    // All peers: watch mls_commits for new entries and apply them to keep MLS
    // group state in sync with epoch advances (membership tracking; the
    // transport PSK is NOT rotated — see docs/concepts/security.md).
    //
    // Commits are fed through a serial channel to prevent concurrent MLS
    // operations from racing — multiple commits arriving in a single P2P sync
    // batch would otherwise spawn concurrent tasks fighting over the mutex.
    {
        use yrs::types::Change;
        let (commit_tx, mut commit_rx) = tokio::sync::mpsc::unbounded_channel::<MlsCommitEntry>();
        let commits_arr = state.control.get_or_insert_array(MLS_COMMITS_KEY);
        let commits_sub = commits_arr.observe(
            move |txn: &yrs::TransactionMut, event: &yrs::types::array::ArrayEvent| {
                let is_p2p = txn.origin().map(|o| o.as_ref() == b"p2p").unwrap_or(false);
                if !is_p2p {
                    return;
                }
                for change in event.delta(txn) {
                    #[allow(clippy::collapsible_match)]
                    if let Change::Added(values) = change {
                        for val in values {
                            if let yrs::Out::Any(yrs::Any::String(s)) = val {
                                if let Ok(entry) = serde_json::from_str::<MlsCommitEntry>(s) {
                                    let _ = commit_tx.send(entry);
                                }
                            }
                        }
                    }
                }
            },
        );
        std::mem::forget(commits_sub);

        let mls_c = state.mls.clone();
        let state_c = state.clone();
        let token_c = token.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = token_c.cancelled() => break,
                    entry = commit_rx.recv() => match entry {
                        Some(e) => apply_commit_entry(e, mls_c.clone(), state_c.clone()).await,
                        None => break,
                    },
                }
            }
        });
    }
    Ok(())
}

/// Show this device as online, keep the Circle saved, and connect to its
/// peers. On an error everything started for the Circle is stopped.
pub async fn connect(
    state: &CircleState,
    config: &CircleConfig,
    keypair: &Keypair,
    token: &CancellationToken,
) -> Result<()> {
    presence::spawn_presence(state.clone(), state.agent_id.clone(), token.clone());
    spawn_control_persist(state.clone(), token.clone());
    let started = match crate::crypto::psk_from_hex(&config.psk_hex) {
        Ok(psk) => {
            crate::network::iroh_net::spawn(config, state.clone(), keypair, psk, token.clone())
                .await
        }
        Err(error) => Err(error),
    };
    if started.is_err() {
        // Everything above is already running; stop it, or the caller's retry
        // starts a second copy alongside it.
        token.cancel();
    }
    started
}

/// Periodically persist the durable control-doc state (chat/tasks/members) to
/// disk, and once more on clean shutdown. Debounced by a fixed interval — the
/// control doc changes often (presence heartbeats), but those are excluded from
/// the snapshot, so a periodic full save is cheap and simple. See
/// `crate::store::control`.
/// How many times a save tries for the control document before giving up
/// until the next tick, and how long it waits between tries.
const CONTROL_SAVE_TRIES: u32 = 5;
const CONTROL_SAVE_RETRY: std::time::Duration = std::time::Duration::from_millis(200);

/// Save the control document, waiting out a write in progress.
///
/// A save reads the document, so it fails while sync, presence or the API
/// holds a write on it. One attempt every 30 seconds lost that race often
/// enough to log a warning every few minutes, and at shutdown it could drop
/// the last 30 seconds of state.
pub async fn save_control(state: &CircleState, circle_dir: &std::path::Path) -> anyhow::Result<()> {
    let removed = crate::store::control::compact_live(&state.control);
    if removed > 0 {
        info!(
            "[control] {} compacted {removed} duplicate item(s) before save",
            state.circle_name
        );
    }
    let mut tries = 0;
    loop {
        tries += 1;
        match crate::store::control::save(circle_dir, &state.control) {
            Ok(()) => return Ok(()),
            Err(e) if tries >= CONTROL_SAVE_TRIES => return Err(e),
            Err(_) => tokio::time::sleep(CONTROL_SAVE_RETRY).await,
        }
    }
}

fn spawn_control_persist(state: CircleState, token: CancellationToken) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
        interval.tick().await; // skip the immediate first tick
        loop {
            tokio::select! {
                _ = token.cancelled() => {
                    // Final save on shutdown so the latest state is durable.
                    if let Err(e) = save_control(&state, &state.circle_dir).await {
                        warn!("[control] {} shutdown save failed: {e}", state.circle_name);
                    }
                    // Observers outlive the Circle; cut them off from its
                    // state so a stopped Circle can be freed.
                    state.release_callbacks();
                    break;
                }
                _ = interval.tick() => {
                    if let Err(e) = save_control(&state, &state.circle_dir).await {
                        warn!("[control] {} periodic save failed: {e}", state.circle_name);
                    }
                }
            }
        }
    });
}

/// How long leaving waits for a stopped Circle's tasks to exit.
const LEAVE_QUIESCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Leave a Circle on this device: `stop` it and delete its local state, once
/// nothing is writing to it. `state` is the Circle's when it is running.
///
/// Stopping only cancels the Circle's tasks; several write into its directory
/// on the way out (the final control save, MLS and peer state). Deleting the
/// directory under them failed with "Directory not empty" and left most of it
/// behind — `config.toml` included, so the client's sweep started the Circle
/// again — and a write landing just after a successful delete brought back
/// stale membership state for the next time the device entered.
///
/// Returns whether every task of the Circle had exited before its state was
/// removed.
pub async fn forget(
    circle_id: &str,
    state: Option<CircleState>,
    stop: impl FnOnce(),
) -> Result<bool> {
    let dir = config::circle_dir(circle_id)?;
    // Gone first, so the sweep that starts newly added Circles cannot start
    // this one again while it shuts down.
    match std::fs::remove_file(dir.join("config.toml")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    stop();
    let mut quiesced = true;
    if let Some(state) = state {
        // Every task of the Circle holds a clone of its state. When only this
        // one is left, they have all exited and nothing will write again.
        let deadline = tokio::time::Instant::now() + LEAVE_QUIESCE;
        while std::sync::Arc::strong_count(&state.control) > 1
            && tokio::time::Instant::now() < deadline
        {
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        if std::sync::Arc::strong_count(&state.control) > 1 {
            quiesced = false;
            warn!(
                "[leave] {} still had tasks running after {}s; removing its state anyway",
                state.circle_name,
                LEAVE_QUIESCE.as_secs()
            );
        }
    }
    let mut tries = 0;
    loop {
        match std::fs::remove_dir_all(&dir) {
            Ok(()) => return Ok(quiesced),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(quiesced),
            Err(e) if tries >= 20 => return Err(e.into()),
            Err(_) => {
                tries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
        }
    }
}
