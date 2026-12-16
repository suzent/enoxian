use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;

use crate::{
    cli::{EnterArgs, InitArgs},
    commands::{enter, init},
    config,
    crypto::keypair_from_hex,
    daemon::DaemonState,
    invite::{self, InvitePayload},
};

#[derive(Deserialize)]
pub struct InitReq {
    pub name: String,
    pub dir: Option<String>,
    pub owner: Option<String>,
    pub join_policy: Option<String>,
}

#[derive(Deserialize)]
pub struct EnterReq {
    pub target: String,
    pub secret: Option<String>,
    pub peer: Option<String>,
    pub dir: Option<String>,
    pub owner: Option<String>,
}

pub async fn init_circle(
    State(daemon): State<DaemonState>,
    Json(payload): Json<InitReq>,
) -> impl IntoResponse {
    let args = InitArgs {
        name: payload.name.clone(),
        ttl: "7d".to_string(),
        dir: payload.dir.map(std::path::PathBuf::from),
        owner: payload.owner.clone(),
        join_policy: payload
            .join_policy
            .clone()
            .unwrap_or_else(|| "auto".to_string()),
    };

    match init::run(args).await {
        Ok(_) => {
            if let Ok(configs) = config::load_all() {
                if let Some(c) = configs.into_iter().find(|c| c.circle_name == payload.name) {
                    let circle_id = c.circle_id.clone();
                    if !daemon.is_active(&circle_id) {
                        // Run in a separate task so a panic inside spawn_circle becomes a
                        // JoinError rather than propagating to the handler as a 500.
                        // We still await the handle so the circle is registered before we
                        // respond — the frontend's reloadCircles() will see it immediately.
                        match tokio::spawn(crate::lifecycle::spawn_circle(c, daemon)).await {
                            Ok(Err(e)) => tracing::warn!("[api] init_circle spawn failed: {e}"),
                            Err(e) => tracing::warn!("[api] init_circle spawn panicked: {e}"),
                            Ok(Ok(())) => {}
                        }
                    }
                    return Json(json!({ "status": "ok", "circle_id": circle_id })).into_response();
                }
            }
            Json(json!({ "status": "ok" })).into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

pub async fn enter_circle(
    State(daemon): State<DaemonState>,
    Json(payload): Json<EnterReq>,
) -> impl IntoResponse {
    let http_client = reqwest::Client::new();
    // Resolve s1 before extracting the ID, then pass the resolved link to enter
    // so it is fetched only once and the joined Circle is started immediately.
    let target = match enter::resolve_target(payload.target.trim(), &http_client).await {
        Ok(target) => target,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({ "error": e.to_string() })),
            )
                .into_response()
        }
    };
    let circle_id_hint = if target.starts_with("enoxian://") {
        crate::invite::decode(&target).ok().map(|p| p.circle_id)
    } else {
        Some(target.clone())
    };

    let args = EnterArgs {
        target,
        secret: payload.secret,
        peer: payload.peer,
        rendezvous: None,
        dir: payload.dir.map(std::path::PathBuf::from),
        owner: payload.owner,
    };

    match enter_and_start(&daemon, args, circle_id_hint, &http_client).await {
        Ok(resolved_circle_id) => {
            Json(json!({ "status": "ok", "circle_id": resolved_circle_id })).into_response()
        }
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

/// Enter a Circle and start it in this daemon. Answers the Circle's id, when
/// it can be told from `circle_id_hint`.
pub(crate) async fn enter_and_start(
    daemon: &DaemonState,
    args: EnterArgs,
    circle_id_hint: Option<String>,
    http_client: &reqwest::Client,
) -> anyhow::Result<Option<String>> {
    enter::run(args, http_client).await?;
    let resolved_circle_id = circle_id_hint.as_deref().and_then(|hint| {
        config::load(hint)
            .ok()
            .map(|cfg| cfg.circle_id)
            .or_else(|| {
                config::load_all()
                    .ok()?
                    .into_iter()
                    .find(|cfg| cfg.circle_id.starts_with(hint) || cfg.circle_name == hint)
                    .map(|cfg| cfg.circle_id)
            })
    });
    if let Some(id) = resolved_circle_id.as_deref() {
        if let Ok(cfg) = config::load(id) {
            if !daemon.is_active(id) {
                match tokio::spawn(crate::lifecycle::spawn_circle(cfg, daemon.clone())).await {
                    Ok(Err(e)) => tracing::warn!("[api] enter_circle spawn failed: {e}"),
                    Err(e) => tracing::warn!("[api] enter_circle spawn panicked: {e}"),
                    Ok(Ok(())) => {}
                }
            }
        }
    }
    Ok(resolved_circle_id)
}

pub async fn generate_invite(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> impl IntoResponse {
    let config = match config::load(&circle_id) {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "circle not found" })),
            )
                .into_response()
        }
    };

    let psk_bytes = match hex::decode(&config.psk_hex) {
        Ok(b) => b,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "invalid psk" })),
            )
                .into_response()
        }
    };
    let psk: [u8; 32] = match psk_bytes.try_into() {
        Ok(p) => p,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": "invalid psk length" })),
            )
                .into_response()
        }
    };

    let ttl = std::time::Duration::from_secs(7 * 24 * 3600);
    let expires_at = chrono::Utc::now() + ttl;

    let admin_pubkey_bytes = config::circle_dir(&circle_id)
        .ok()
        .map(|d| d.join("admin.key"))
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|h| keypair_from_hex(h.trim()).ok())
        .map(|k| k.public().encode_protobuf());

    // ── Auto-embed the best address we have ──────────────────────────────────
    // A direct address the Iroh endpoint published (public IP > Tailscale >
    // RFC1918), or else this device's PeerId alone, which the joiner dials by
    // key through the relays.
    let direct_addr = daemon.get(&circle_id).and_then(|state| {
        let direct = state.p2p_direct_addrs.read().ok()?;
        invite::best_direct_addr(direct.as_slice()).map(String::from)
    });
    let peer_addr = direct_addr
        .clone()
        .or_else(|| invite::iroh_self_addr(&config.keypair_proto_hex));

    let iroh_relays = config.iroh_relays.clone();
    // The relays the joiner falls back on: the ones the invite names, or the
    // defaults when it names none.
    let relays = crate::network::iroh_net::relay_urls(&iroh_relays);

    // rendezvous_addr: from saved config, or fall back to the default server
    // (enoxian.com) so invites are WAN-capable even without manual configuration.
    let rendezvous_addr = if let Some(saved) = config.rendezvous_addrs.into_iter().next() {
        Some(saved)
    } else {
        crate::commands::rendezvous::resolve_default().await
    };

    // A server that is just the compiled-in default travels as a flag rather
    // than an address — see `commands::invite` for why the check is against the
    // address itself and not against which branch produced it.
    let rendezvous_is_default = rendezvous_addr
        .as_deref()
        .is_some_and(crate::commands::rendezvous::is_default_rendezvous);

    // Sign the invite with this member's own circle key. Every member has one,
    // so any member can still invite; the grant records which of them did.
    let grant = invite::sign_grant(&config.circle_id, &config.keypair_proto_hex, expires_at)
        .map_err(|e| {
            tracing::warn!("[invite] could not sign invite grant: {e}");
            e
        })
        .ok();
    let uri = match invite::encode(&InvitePayload {
        circle_id: config.circle_id.clone(),
        psk_bytes: psk,
        circle_name: Some(config.circle_name.clone()),
        expires_at,
        peer_addr: peer_addr.clone(),
        admin_pubkey_bytes,
        relay_addr: None,
        rendezvous_addr: rendezvous_addr.clone().filter(|_| !rendezvous_is_default),
        relay_is_default: false,
        rendezvous_is_default,
        grant,
        iroh_relays,
    }) {
        Ok(uri) => uri,
        Err(e) => {
            tracing::error!("[invite] could not encode invite: {e}");
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({ "error": format!("could not encode invite: {e}") })),
            )
                .into_response();
        }
    };

    // The API currently issues seven-day invites, within the relay's retention.
    let (shown, short_note) = short_or_full(&uri, rendezvous_addr.as_deref()).await;
    Json(json!({
        "invite_uri": shown,
        "long_invite_uri": uri,
        "short_note": short_note,
        // Tell the frontend what was embedded so it can show a connectivity hint
        "connectivity": {
            "direct_addr": direct_addr,
            "relays": relays,
        }
    }))
    .into_response()
}

/// Old or unavailable relays must not prevent users from sharing an invite.
async fn short_or_full(uri: &str, rendezvous: Option<&str>) -> (String, Option<&'static str>) {
    match crate::commands::invite::shorten(uri, rendezvous).await {
        Ok(short) => (short, None),
        Err(_) => (
            uri.to_owned(),
            Some("Short invite unavailable: the relay could not store it. Use this full invite instead."),
        ),
    }
}

pub async fn enable_circle(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> impl IntoResponse {
    let mut config = match config::load(&circle_id) {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "circle not found" })),
            )
                .into_response()
        }
    };

    config.disabled = false;
    if let Err(e) = config::save(&config) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    // Try to start it
    if !daemon.is_active(&circle_id) {
        if let Err(error) = crate::lifecycle::spawn_circle(config, daemon).await {
            if !error.is::<crate::lifecycle::AlreadyStarting>() {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    Json(json!({"error": error.to_string()})),
                )
                    .into_response();
            }
        }
    }

    Json(json!({ "status": "enabled" })).into_response()
}

pub async fn disable_circle(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> impl IntoResponse {
    let mut config = match config::load(&circle_id) {
        Ok(c) => c,
        Err(_) => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({ "error": "circle not found" })),
            )
                .into_response()
        }
    };

    config.disabled = true;
    if let Err(e) = config::save(&config) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({ "error": e.to_string() })),
        )
            .into_response();
    }

    daemon.stop_circle(&circle_id);

    Json(json!({ "status": "disabled" })).into_response()
}

#[derive(Deserialize, Default)]
pub struct LeaveRequest {
    /// Peer to hand the admin key to, instead of the automatic choice.
    #[serde(default)]
    pub admin_to: Option<String>,
    /// Leave even though no one takes the admin key over, giving admin up.
    #[serde(default)]
    pub force: bool,
    /// Also move this device's copy of the workspace folder to the trash, once
    /// the Circle has stopped. Other members keep theirs.
    #[serde(default)]
    pub delete_files: bool,
}

pub async fn leave_circle(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    body: Option<Json<LeaveRequest>>,
) -> impl IntoResponse {
    let req = body.map(|Json(req)| req).unwrap_or_default();

    // Decided before anything else happens, so a workspace that may not be
    // removed refuses the whole leave rather than half of it.
    let removable =
        if req.delete_files {
            let configs = config::load_all().unwrap_or_default();
            let Some(cfg) = configs.iter().find(|c| c.circle_id == circle_id) else {
                return (
                    StatusCode::NOT_FOUND,
                    Json(json!({ "error": format!("no circle {circle_id} on this device") })),
                )
                    .into_response();
            };
            match crate::workspace_removal::check(cfg, &configs) {
                Ok(removable) => Some(removable),
                Err(error) => return (
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": format!("not leaving, workspace files cannot be deleted: {error}")
                    })),
                )
                    .into_response(),
            }
        } else {
            None
        };

    let successor = match hand_over_admin(&daemon, &circle_id, &req).await {
        Ok(successor) => successor,
        Err(error) => {
            return (StatusCode::CONFLICT, Json(json!({ "error": error }))).into_response()
        }
    };

    let quiesced = match remove_circle_locally(&daemon, &circle_id).await {
        Ok(quiesced) => quiesced,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({
                    "error": format!("failed to remove local Circle configuration: {e}")
                })),
            )
                .into_response();
        }
    };

    // The device has left by now; a failure from here on is reported, not
    // turned into a failed leave.
    let (files, files_error) = match removable {
        None => (None, None),
        // A task still running may be the watcher, which would send the
        // deletion to every member. Keeping the files is the safe side.
        Some(_) if !quiesced => (
            None,
            Some(
                "the Circle's tasks had not all stopped, so the workspace files were kept"
                    .to_string(),
            ),
        ),
        Some(removable) => match crate::workspace_removal::remove(&removable) {
            Ok(outcome) => (Some(outcome.as_str()), None),
            Err(e) => (None, Some(format!("{e:#}"))),
        },
    };

    Json(json!({
        "status": "left",
        "admin_handed_to": successor,
        "files": files,
        "files_error": files_error,
    }))
    .into_response()
}

/// Leave a Circle without asking, giving admin up if no one takes it. For a
/// personal Circle this device was in twice over (`crate::device_offers`).
pub(crate) async fn leave_quietly(daemon: &DaemonState, circle_id: &str) -> anyhow::Result<()> {
    let req = LeaveRequest {
        force: true,
        ..Default::default()
    };
    hand_over_admin(daemon, circle_id, &req)
        .await
        .map_err(|e| anyhow::anyhow!(e))?;
    remove_circle_locally(daemon, circle_id).await?;
    Ok(())
}

/// How long leaving waits for a stopped Circle's tasks to exit.
const LEAVE_QUIESCE: std::time::Duration = std::time::Duration::from_secs(10);

/// Stop a Circle and delete its local state, once nothing is writing to it.
///
/// Stopping only cancels the Circle's tasks; several write into its directory
/// on the way out (the final control save, MLS and peer state). Deleting the
/// directory under them failed with "Directory not empty" and left most of it
/// behind — `config.toml` included, so the daemon's sweep started the Circle
/// again — and a write landing just after a successful delete brought back
/// stale membership state for the next time the device entered.
///
/// Returns whether every task of the Circle had exited before its state was
/// removed.
async fn remove_circle_locally(daemon: &DaemonState, circle_id: &str) -> anyhow::Result<bool> {
    let dir = config::circle_dir(circle_id)?;
    // Gone first, so the sweep that starts newly added Circles cannot start
    // this one again while it shuts down.
    match std::fs::remove_file(dir.join("config.toml")) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let state = daemon.get(circle_id);
    daemon.stop_circle(circle_id);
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
            tracing::warn!(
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

/// Leaving deletes `admin.key`, and nothing can make another. An admin that
/// leaves hands it to a member first, or the circle can never approve anyone
/// again. Returns who took it, or `None` when there was nothing to hand over.
async fn hand_over_admin(
    daemon: &DaemonState,
    circle_id: &str,
    req: &LeaveRequest,
) -> Result<Option<String>, String> {
    use crate::network::admin_handover;

    let key_path = config::circle_dir(circle_id)
        .map_err(|e| e.to_string())?
        .join("admin.key");
    // Only a missing file means this device is not the admin. Any other read
    // failure is recoverable, and deleting the directory on it would throw the
    // circle's only admin key away.
    let admin_key_hex = match std::fs::read_to_string(&key_path) {
        Ok(key) => key,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(format!(
                "could not read {}: {e} — not leaving, so the admin key is not lost",
                key_path.display()
            ))
        }
    };
    if req.force {
        tracing::warn!("[admin-handover] leaving {circle_id} without handing admin over (forced)");
        return Ok(None);
    }
    let Some(state) = daemon.get(circle_id) else {
        return Err(
            "this device is the circle's admin, and the circle is not running, so \
             the admin key cannot be handed over — enable the circle and try again, or \
             leave with --force to give admin up for good"
                .into(),
        );
    };
    let candidates = admin_handover::candidates(&state)
        .await
        .map_err(|e| e.to_string())?;
    // A circle with no other member strands no one.
    if candidates.is_empty() {
        return Ok(None);
    }
    let successor = admin_handover::choose_successor(&candidates, req.admin_to.as_deref())
        .inspect_err(|_| {
            // The refusal cannot say which condition each member missed, and
            // "not admitted yet" (a device that just rejoined) reads the same
            // to the user as "offline". Name it here for whoever debugs it.
            for c in &candidates {
                tracing::info!(
                    "[admin-handover] {} not eligible: admitted={} connected={}",
                    c.peer_id,
                    c.admitted,
                    c.connected
                );
            }
        })?;
    admin_handover::hand_over(&state, &successor, admin_key_hex.trim())
        .await
        .map_err(|e| format!("could not hand the admin key over: {e}"))?;
    tracing::info!("[admin-handover] handed admin of {circle_id} to {successor}");
    Ok(Some(successor))
}

#[cfg(test)]
mod short_invite_tests {
    use super::*;
    use axum::Router;

    async fn relay(app: Router) -> (String, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });
        (format!("/ip4/127.0.0.1/tcp/{}", addr.port()), server)
    }

    #[tokio::test]
    async fn short_invite_recovers_the_circle_id_and_same_full_invitation() {
        let dir = tempfile::tempdir().unwrap();
        let app = Router::new().nest(
            "/invite",
            crate::invite_blobs::router(
                crate::invite_blobs::BlobState::new(dir.path().to_owned()).unwrap(),
            ),
        );
        let (rdvz, server) = relay(app).await;
        let id = uuid::Uuid::new_v4().to_string();
        let full = invite::encode(&InvitePayload {
            circle_id: id.clone(),
            psk_bytes: [7; 32],
            circle_name: Some("test".into()),
            expires_at: chrono::Utc::now() + chrono::Duration::days(7),
            peer_addr: None,
            admin_pubkey_bytes: None,
            relay_addr: None,
            rendezvous_addr: None,
            relay_is_default: false,
            rendezvous_is_default: false,
            grant: None,
            iroh_relays: vec![],
        })
        .unwrap();
        let (short, note) = short_or_full(&full, Some(&rdvz)).await;
        assert!(invite::is_short(&short));
        assert!(note.is_none());
        let resolved = enter::resolve_target(&short, &reqwest::Client::new())
            .await
            .unwrap();
        assert_eq!(resolved, full);
        assert_eq!(invite::decode(&resolved).unwrap().circle_id, id);
        // enter::run receives the resolved link, so no second relay request is needed.
        server.abort();
        assert_eq!(
            enter::resolve_target(&resolved, &reqwest::Client::new())
                .await
                .unwrap(),
            full
        );
    }

    #[tokio::test]
    async fn short_invite_falls_back_when_old_relay_has_no_invite_endpoint() {
        let (rdvz, server) = relay(Router::new()).await;
        let (uri, note) = short_or_full("enoxian://v2/existing", Some(&rdvz)).await;
        assert_eq!(uri, "enoxian://v2/existing");
        assert!(note.is_some());
        server.abort();
    }

    #[tokio::test]
    async fn short_invite_invalid_input_returns_a_client_error() {
        let response = enter_circle(
            State(DaemonState::new()),
            Json(EnterReq {
                target: "enoxian://s1/invalid".into(),
                secret: None,
                peer: None,
                dir: None,
                owner: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }
}
