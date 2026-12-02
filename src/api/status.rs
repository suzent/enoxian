use crate::{config, daemon::DaemonState};
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde_json::json;
use yrs::{ReadTxn, Transact};

pub async fn get_status(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None if daemon.start_error(&circle_id).is_some() => {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Json(json!({
                    "error": "circle is not running",
                    "reason": daemon.start_error(&circle_id),
                })),
            )
                .into_response()
        }
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let workspace = state.workspace.clone();
    let conflicts =
        tokio::task::spawn_blocking(move || crate::store::conflicts::scan_conflicts(&workspace))
            .await
            .unwrap_or_default();

    let direct_addrs = state
        .p2p_direct_addrs
        .read()
        .map(|v| v.clone())
        .unwrap_or_default();
    let home_relay = state
        .p2p_home_relay
        .read()
        .map(|v| v.clone())
        .unwrap_or_default();
    let endpoint_id = state
        .peer_id
        .parse()
        .ok()
        .and_then(|peer| crate::network::iroh_net::endpoint_id(&peer).ok())
        .map(|id| id.to_string());

    let (iroh_relays, force_relay) = config::load(&state.circle_id)
        .map(|c| (c.iroh_relays, c.force_relay))
        .unwrap_or_default();
    let relays = crate::network::iroh_net::relay_urls(&iroh_relays);

    // Recent connection failures (most recent first) — makes silent handshake
    // failures, such as a peer from another Circle, visible without trawling
    // daemon logs.
    let conn_errors: Vec<_> = state
        .recent_conn_errors
        .read()
        .map(|q| {
            q.iter()
                .rev()
                .map(|(ts, msg)| json!({"ts": ts, "error": msg}))
                .collect()
        })
        .unwrap_or_default();

    let upgrade_required = state
        .upgrade_notice
        .read()
        .map(|n| n.clone())
        .unwrap_or_default();

    let (device_label, user_handle) =
        crate::identity::read_identity_display().unwrap_or_else(|| (String::new(), None));
    let removed = match state.try_is_peer_removed(&state.peer_id) {
        Some(removed) => removed,
        None => return super::circle_busy(),
    };

    // Current lock holders, so a member can see who holds a path without
    // having to attempt a bind and read the conflict.
    let locks: Vec<_> = {
        let txn = match state.control.try_transact() {
            Ok(txn) => txn,
            Err(_) => return super::circle_busy(),
        };
        let mut holders: Vec<_> = txn
            .get_array(crate::control::LOCK_LOG_KEY)
            .map(|log| crate::control::arbitration::compute_lock_holders(&log, &txn))
            .unwrap_or_default()
            .into_iter()
            .collect();
        holders.sort_by(|a, b| a.0.cmp(&b.0));
        holders
            .into_iter()
            .map(|(path, holder)| {
                json!({
                    "path":     path,
                    "agent_id": holder.agent_id,
                    "peer_id":  holder.peer_id,
                    "run_id":   holder.run_id,
                    "expires_at": holder.expires_at,
                    "taken_over_from": holder.taken_over_from,
                })
            })
            .collect()
    };

    Json(json!({
        "circle_id":    state.circle_id,
        "circle_name":  state.circle_name,
        "workspace":    crate::config::display_path(&state.workspace),
        "agent_id":     state.agent_id,
        "removed":      removed,
        "upgrade_required": upgrade_required,
        "device_label": device_label,
        "user_handle":  user_handle,
        "docs":         state.docs.len(),
        "conflicts":    conflicts,
        "locks":        locks,
        "p2p": {
            "peer_id":          state.peer_id,
            "endpoint_id":      endpoint_id,
            "relays":           relays,
            "home_relay":       home_relay,
            "direct_addrs":     direct_addrs,
            "force_relay":      force_relay,
            "recent_conn_errors": conn_errors,
        },
    }))
    .into_response()
}
