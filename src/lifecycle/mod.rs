//! Per-circle spawn logic — called at daemon startup, on hot-reload, and from the
//! `POST /circles/<id>/start` API endpoint.

pub use enoxian_core::admission::*;
pub use enoxian_core::circle::save_control;

use anyhow::Result;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::{
    config::CircleConfig,
    control::{MemberEntry, MEMBER_LIST_KEY},
    crypto::{keypair_from_hex, psk_from_hex},
    daemon::DaemonState,
    state::AppState,
    sync_yjs::watcher::spawn_watcher,
};

#[derive(Debug, thiserror::Error)]
#[error("circle already running or starting")]
pub(crate) struct AlreadyStarting;

pub async fn spawn_circle(config: CircleConfig, daemon: DaemonState) -> Result<()> {
    let _start = daemon
        .begin_start(&config.circle_id)
        .ok_or(AlreadyStarting)?;
    let keypair = keypair_from_hex(&config.keypair_proto_hex)?;
    let peer_id = keypair.public().to_peer_id();
    // Checked before anything starts; `circle::connect` is what uses it.
    psk_from_hex(&config.psk_hex)?;

    let workspace = if config.workspace_dir.is_empty() {
        crate::config::circle_dir(&config.circle_id)?.join("files")
    } else {
        std::path::PathBuf::from(&config.workspace_dir)
    };
    let workspace = crate::config::normalize_workspace_dir(&workspace)?;
    // Claim the directory before doing any loading. Scanning the active set
    // instead only worked while circles started one at a time: a circle is
    // absent from that set until it has finished, so two circles sharing a
    // workspace could both find it unclaimed and both start watching and
    // syncing the same files.
    let workspace_claim = daemon
        .claim_workspace(crate::config::workspace_key(&workspace)?, &config.circle_id)
        .map_err(|owner| {
            let name = daemon
                .get(&owner)
                .map(|active| active.circle_name.clone())
                .unwrap_or_else(|| owner.clone());
            anyhow::anyhow!(
                "workspace {} is already active in circle '{}' ({})",
                workspace.display(),
                name,
                owner
            )
        })?;
    tokio::fs::create_dir_all(&workspace).await?;

    info!(
        "  Circle '{}' ({}) — PeerID: {} — Workspace: {}",
        config.circle_name,
        config.circle_id,
        peer_id,
        workspace.display()
    );

    let core = enoxian_core::circle::open(&config, &keypair).await?;
    let state = AppState::with_workspace(core, workspace.clone());
    let token = CancellationToken::new();
    enoxian_core::circle::join(
        &state,
        &config,
        &keypair,
        &crate::identity::read_local_agents(),
        &token,
    )
    .await?;

    // ── Upgrade check ────────────────────────────────────────────────────────
    // Ask the Circle's bootstrap server whether it still serves this version,
    // so a transport change old clients cannot follow is reported, not silent.
    {
        let notice_state = state.clone();
        let notice_token = token.clone();
        let hosts = crate::upgrade_check::hosts(&config.rendezvous_addrs);
        let cid = config.circle_id.clone();
        tokio::spawn(async move {
            let mut ticks = tokio::time::interval(crate::upgrade_check::INTERVAL);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    _ = notice_token.cancelled() => break,
                    _ = ticks.tick() => {
                        let notice = crate::upgrade_check::check(&hosts).await;
                        if let Some(n) = &notice {
                            warn!(
                                "[{cid}] {} requires enox {} or newer (this is {}); upgrade with `enox update`",
                                n.server, n.min_version, crate::version::VERSION
                            );
                        }
                        *notice_state.upgrade_notice.write().unwrap() = notice;
                    }
                }
            }
        });
    }

    // Before anything opens a store. A store that creates its directory first
    // would leave the migration with nowhere to move the old one to, so this
    // stays ahead of the watcher and the proposal/event stores below rather
    // than relying on their internal ordering.
    let moved = crate::store::layout::migrate_legacy_layout(&state.workspace);
    if moved > 0 {
        info!("[layout] consolidated {moved} legacy state director(ies) under .enox/");
    }

    spawn_watcher(state.clone(), workspace, token.clone()).await?;
    // Upgrade pre-M15 proposal history into the append-only event log before
    // any peer event stream starts. Fresh proposals append events themselves.
    match (
        crate::proposal::store::ProposalStore::open(&state.workspace),
        crate::workspace_event::EventStore::open(&state.workspace, state.circle_id.clone()),
    ) {
        (Ok(proposals), Ok(events)) => {
            let device = crate::identity::read_identity_display()
                .and_then(|(_, device_label)| device_label)
                .unwrap_or_else(|| state.agent_id.clone());
            if let Err(error) = events.backfill_proposals(&proposals, &state.peer_id, &device) {
                warn!("[workspace-event] proposal backfill failed: {error}");
            }
        }
        (Err(error), _) | (_, Err(error)) => {
            warn!("[workspace-event] store initialization failed: {error}");
        }
    }
    if let Err(error) = crate::proposal::runs::migrate_legacy(&state.circle_dir) {
        warn!(
            "[{}] managed run migration failed: {error}",
            state.circle_id
        );
    }
    crate::proposal::engine::spawn_engine(state.clone(), token.clone());
    crate::agent::reaction::spawn_reaction(state.clone(), token.clone());
    spawn_storage_gc(state.clone(), token.clone());

    // Presence, saving, and the network: one Iroh endpoint for this Circle.
    enoxian_core::circle::connect(&state, &config, &keypair, &token).await?;

    daemon.insert_circle(config.circle_id.clone(), state, token);
    // The circle is live; the claim now belongs to it until `stop_circle`.
    workspace_claim.retain();
    Ok(())
}

/// Periodically reclaim storage that nothing refers to any more.
///
/// Runs on a long interval rather than on every change: collection walks the
/// blob directory, and the space it reclaims is not urgent. The first pass is
/// delayed so it never competes with startup — a device that has just come
/// online is busy reconciling, and that is also when blobs are most likely to
/// be about to become reachable again.
fn spawn_storage_gc(state: AppState, token: CancellationToken) {
    tokio::spawn(async move {
        // Six hours: often enough that storage cannot run away, rare enough to
        // be invisible.
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(6 * 60 * 60));
        interval.tick().await; // skip the immediate first tick
        loop {
            tokio::select! {
                _ = token.cancelled() => break,
                _ = interval.tick() => {
                    let workspace = state.workspace.clone();
                    let proposal_report = tokio::task::spawn_blocking(move || {
                        let store = crate::proposal::store::ProposalStore::open(&workspace)?;
                        crate::proposal::gc::collect(&store)
                    })
                    .await;
                    match proposal_report {
                        Ok(Ok(report)) if !report.is_empty() => info!(
                            "[gc] reclaimed {} proposal(s), {} snapshot(s), {} blob(s) ({:.1} MB)",
                            report.proposals_removed,
                            report.snapshots_removed,
                            report.blobs_removed,
                            report.bytes_reclaimed as f64 / 1_048_576.0,
                        ),
                        Ok(Ok(_)) => {}
                        Ok(Err(e)) => warn!("[gc] proposal collection failed: {e}"),
                        Err(e) => warn!("[gc] proposal collection panicked: {e}"),
                    }

                    match crate::api::attachments::collect_unreferenced_blobs(&state) {
                        Ok((0, _)) => {}
                        Ok((count, bytes)) => info!(
                            "[gc] reclaimed {count} chat attachment(s) ({:.1} MB)",
                            bytes as f64 / 1_048_576.0,
                        ),
                        Err(e) => warn!("[gc] attachment collection failed: {e}"),
                    }
                }
            }
        }
    });
}

/// Re-publish this device's advertised agents / label into every active
/// circle's member list, so a change to `agents.toml` (e.g. an agent added via
/// the settings API) becomes visible to peers without a daemon restart.
///
/// Startup already syncs the self-entry once during join (see the refresh block
/// in `spawn_circle`); this is the same update triggered on demand. It is a
/// no-op for any circle where we don't yet have a member entry (still pending),
/// and for entries already in sync.
pub fn readvertise_local_agents(daemon: &DaemonState) {
    use yrs::{Any, Map, Out, ReadTxn, Transact, WriteTxn};

    let current_agents = crate::identity::read_local_agents();
    // Which of them read the room is a per-Circle answer now, so it is
    // resolved inside the loop below rather than once for every Circle.
    let cfg = crate::agent::config::AgentConfig::load();
    let current_label = crate::identity::read_identity_display()
        .map(|(label, _)| label)
        .unwrap_or_default();

    for state in daemon.list() {
        let self_key = state.peer_id.clone();
        // Advertised so every peer can see who is listening here, not just the
        // device that opted in (§2.6).
        let current_ambient: Vec<String> = cfg
            .resolved(&state.circle_id)
            .ambient
            .into_iter()
            .filter(|name| cfg.agents.contains_key(name))
            .collect();

        let existing: Option<MemberEntry> = {
            let Ok(txn) = state.control.try_transact() else {
                continue;
            };
            match txn
                .get_map(MEMBER_LIST_KEY)
                .and_then(|map| map.get(&txn, self_key.as_str()))
            {
                Some(Out::Any(Any::String(s))) => serde_json::from_str(&s).ok(),
                _ => None,
            }
        };

        if let Some(mut entry) = existing {
            if entry.agents != current_agents
                || entry.device_label != current_label
                || entry.ambient_agents != current_ambient
            {
                entry.agents = current_agents.clone();
                entry.ambient_agents = current_ambient.clone();
                entry.device_label = current_label.clone();
                if let Ok(json_str) = serde_json::to_string(&entry) {
                    {
                        let Ok(mut txn) = state.control.try_transact_mut() else {
                            continue;
                        };
                        let map = txn.get_or_insert_map(MEMBER_LIST_KEY);
                        map.insert(&mut txn, self_key.as_str(), json_str.as_str());
                    }
                    // Nudge subscribers (incl. this device's own chat stream) to
                    // re-fetch the roster so mention pickers show the new agent.
                    let _ = state.events.send(crate::control::CircleEvent::MemberAdded {
                        peer_id: self_key.clone(),
                    });
                    info!(
                        "[member] re-advertised agents/label for self in {}",
                        state.circle_id
                    );
                }
            }
        }
    }
}

/// Re-sign and re-publish this device's owner claim in every open circle.
///
/// Needed whenever the device's user identity changes — a chain adopted from
/// another device, or dropped — since the claim is otherwise only written when
/// a circle starts. Returns the circles that were updated.
pub fn republish_owner_claims(daemon: &DaemonState) -> Vec<String> {
    let device = crate::identity::DeviceIdentity::load().ok();
    let configs = crate::config::load_all().unwrap_or_default();
    let mut updated = Vec::new();
    for state in daemon.list() {
        let Some(config) = configs.iter().find(|c| c.circle_id == state.circle_id) else {
            continue;
        };
        let Ok(keypair) = keypair_from_hex(&config.keypair_proto_hex) else {
            continue;
        };
        if keypair.public().to_peer_id().to_string() != state.peer_id {
            continue;
        }
        let claim = owner_claim(&config.owner, &config.circle_id, &keypair, device.as_ref());
        if publish_owner_claim(&state, &state.peer_id, &claim, false) {
            let _ = state.events.send(crate::control::CircleEvent::MemberAdded {
                peer_id: state.peer_id.clone(),
            });
            info!("[member] re-published owner claim in {}", state.circle_id);
            updated.push(state.circle_id.clone());
        } else {
            warn!(
                "[member] control doc busy; owner claim in {} not re-published",
                state.circle_id
            );
        }
    }
    updated
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn spawn_honors_an_existing_start_reservation_before_loading() {
        let daemon = super::DaemonState::new();
        let _guard = daemon.begin_start("test").unwrap();
        let config = serde_json::from_value(serde_json::json!({"circle_id":"test","circle_name":"test","keypair_proto_hex":"","psk_hex":""})).unwrap();
        let err = super::spawn_circle(config, daemon).await.unwrap_err();
        assert!(err.is::<super::AlreadyStarting>());
    }
}
