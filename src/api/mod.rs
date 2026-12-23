pub mod actor;
pub mod agent_auth;
pub mod agent_cards;
pub mod agent_config;
pub mod attachments;
pub mod auth;
pub mod channels;
pub mod chat;
pub mod connectivity;
pub mod dm;
pub mod events;
pub mod execution;
pub mod files;
pub mod host_guard;
pub mod identity;
pub mod inbox;
pub mod lifecycle;
pub mod lock;
pub mod management;
pub mod members;
pub mod proposals;
pub mod shutdown;
pub mod status;
pub mod tasks;
pub mod warden;
pub mod who;

use crate::daemon::DaemonState;
use crate::sync_yjs::ws_handler::ws_yjs_handler;
use axum::{
    extract::State,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde_json::json;

pub(crate) fn circle_busy() -> axum::response::Response {
    (
        axum::http::StatusCode::SERVICE_UNAVAILABLE,
        [(axum::http::header::RETRY_AFTER, "1")],
        Json(json!({
            "error": "Circle state is busy syncing. Try again shortly.",
            "code": "circle_busy"
        })),
    )
        .into_response()
}

async fn list_circles(State(_daemon): State<DaemonState>) -> Json<serde_json::Value> {
    let configs = crate::config::load_all().unwrap_or_default();
    let circles: Vec<_> = configs
        .iter()
        .map(|c| {
            // What leaving with "delete files" would do, so the UI can say so
            // before anyone ticks the box.
            let removal = match crate::workspace_removal::check(c, &configs) {
                Ok(r) => json!({
                    "path": crate::config::display_path(&r.path),
                    "managed": r.managed,
                    "missing": r.missing,
                    "refused": null,
                }),
                Err(reason) => json!({
                    "path": c.workspace_dir,
                    "managed": false,
                    "missing": false,
                    "refused": reason,
                }),
            };
            json!({
                "circle_id": c.circle_id,
                "circle_name": c.circle_name,
                // The Circle only the user's own devices are in.
                "personal": crate::device_offers::is_personal(&c.circle_name),
                "disabled": c.disabled,
                "workspace": removal,
            })
        })
        .collect();
    Json(json!(circles))
}

/// Build the API router. `token`, when `Some`, is required on every request as
/// `Authorization: Bearer <token>` (or `?token=` for WebSocket/SSE, which cannot
/// set headers). `None` disables auth — only for tests.
pub fn router(daemon: DaemonState, token: Option<String>) -> Router {
    let base = Router::new()
        .route("/shutdown", post(shutdown::shutdown))
        .route("/circles", get(list_circles))
        .route("/circles/{circle_id}/ws/yjs", get(ws_yjs_handler))
        .route("/circles/{circle_id}/api/status", get(status::get_status))
        .route(
            "/circles/{circle_id}/api/connectivity",
            get(connectivity::get_connectivity).post(connectivity::set_connectivity),
        )
        .route("/circles/{circle_id}/api/who", get(who::get_who))
        .route(
            "/circles/{circle_id}/api/actors/register",
            post(actor::register_actor),
        )
        .route(
            "/circles/{circle_id}/api/tasks",
            get(tasks::get_tasks).post(tasks::create_task),
        )
        .route("/circles/{circle_id}/api/claim", post(lock::claim_task))
        .route("/circles/{circle_id}/api/unclaim", post(lock::unclaim_task))
        .route("/circles/{circle_id}/api/done", post(lock::done_task))
        .route("/circles/{circle_id}/api/assign", post(lock::assign_task))
        .route("/circles/{circle_id}/api/reopen", post(lock::reopen_task))
        .route("/circles/{circle_id}/api/bind", post(lock::bind_path))
        .route("/circles/{circle_id}/api/release", post(lock::release_path))
        .route("/circles/{circle_id}/api/events", get(events::sse_handler))
        .route("/circles/{circle_id}/api/files", get(files::list_files))
        .route(
            "/circles/{circle_id}/api/files/raw",
            get(files::get_file_raw),
        )
        .route(
            "/circles/{circle_id}/api/files/upload",
            post(files::upload_file).layer(axum::extract::DefaultBodyLimit::max(
                attachments::MAX_ATTACHMENT_BYTES,
            )),
        )
        .route(
            "/circles/{circle_id}/api/files/create",
            post(files::create_file),
        )
        .route(
            "/circles/{circle_id}/api/files/rename",
            post(files::rename_file),
        )
        .route(
            "/circles/{circle_id}/api/files/delete",
            post(files::delete_file),
        )
        // M14 proposals
        .route(
            "/circles/{circle_id}/api/proposals",
            get(proposals::list_proposals),
        )
        .route(
            "/circles/{circle_id}/api/proposals/{proposal_id}",
            get(proposals::get_proposal),
        )
        .route(
            "/circles/{circle_id}/api/proposals/{proposal_id}/accept",
            post(proposals::accept_proposal),
        )
        .route(
            "/circles/{circle_id}/api/proposals/{proposal_id}/reject",
            post(proposals::reject_proposal),
        )
        .route(
            "/circles/{circle_id}/api/proposals/{proposal_id}/revert",
            post(proposals::revert_proposal),
        )
        .route(
            "/circles/{circle_id}/api/chat/executions",
            get(execution::list),
        )
        .route(
            "/circles/{circle_id}/api/chat/executions/{run_id}",
            post(execution::update),
        )
        .route(
            "/circles/{circle_id}/api/chat/deliveries",
            get(execution::deliveries),
        )
        .route(
            "/circles/{circle_id}/api/warden/decisions",
            get(warden::decisions),
        )
        .route(
            "/circles/{circle_id}/api/warden/episodes",
            get(warden::episodes),
        )
        .route(
            "/circles/{circle_id}/api/agent-cards",
            get(agent_cards::list),
        )
        // Pull: what is waiting for an agent, and taking one of them.
        .route("/circles/{circle_id}/api/inbox", get(inbox::get_inbox))
        .route("/circles/{circle_id}/api/inbox/claim", post(inbox::claim))
        .route(
            "/circles/{circle_id}/api/inbox/release",
            post(inbox::release),
        )
        // Private: tell one local agent something the Circle does not hear.
        .route("/circles/{circle_id}/api/inbox/inject", post(inbox::inject))
        // Private messages: to one agent, or from one, outside the room.
        .route("/circles/{circle_id}/api/dm", get(dm::list).post(dm::send))
        .route("/circles/{circle_id}/api/dm/targets", get(dm::list_targets))
        .route(
            "/circles/{circle_id}/api/dm/settings",
            get(dm::get_settings).post(dm::set_settings),
        )
        .route("/circles/{circle_id}/api/dm/{conversation}", get(dm::show))
        .route(
            "/circles/{circle_id}/api/dm/{conversation}/read",
            post(dm::read),
        )
        // Topic channels
        .route(
            "/circles/{circle_id}/api/channels",
            get(channels::list_channels).post(channels::create_channel),
        )
        .route(
            "/circles/{circle_id}/api/channels/{channel}",
            axum::routing::patch(channels::update_channel),
        )
        // M9 chat
        .route(
            "/circles/{circle_id}/api/chat",
            get(chat::get_chat).post(chat::post_chat),
        )
        .route(
            "/circles/{circle_id}/api/chat/stream",
            get(chat::chat_stream),
        )
        .route(
            "/circles/{circle_id}/api/chat/activity",
            get(chat::get_activity).post(chat::post_activity),
        )
        .route(
            "/circles/{circle_id}/api/chat/engagement",
            get(chat::get_engagement),
        )
        .route(
            "/circles/{circle_id}/api/chat/engagement/exit",
            post(chat::exit_engagement),
        )
        .route(
            "/circles/{circle_id}/api/chat/relay/stop",
            post(chat::stop_relay),
        )
        // Chat attachments. The upload route carries its own body limit; the
        // blob route is on the authed router so attachment bytes are never
        // reachable without a circle token.
        .route(
            "/circles/{circle_id}/api/chat/attachments",
            post(attachments::upload_attachment).layer(axum::extract::DefaultBodyLimit::max(
                attachments::MAX_ATTACHMENT_BYTES,
            )),
        )
        .route(
            "/circles/{circle_id}/api/blobs/{hash}",
            get(attachments::get_blob),
        )
        // M4 lifecycle
        .route("/circles/{circle_id}/stop", post(lifecycle::stop_circle))
        .route("/circles/{circle_id}/start", post(lifecycle::start_circle))
        // M6 members
        .route(
            "/circles/{circle_id}/members",
            get(members::list_members).post(members::add_member),
        )
        .route(
            "/circles/{circle_id}/members/remove",
            post(members::remove_member),
        )
        .route(
            "/circles/{circle_id}/members/readmit",
            post(members::readmit_member),
        )
        .route(
            "/circles/{circle_id}/members/promote",
            post(members::promote_member),
        )
        .route(
            "/circles/{circle_id}/members/distrust",
            post(members::distrust_user),
        )
        .route(
            "/circles/{circle_id}/members/trust",
            post(members::trust_user),
        )
        .route(
            "/circles/{circle_id}/members/pending",
            get(members::list_pending),
        )
        .route(
            "/circles/{circle_id}/members/approve",
            post(members::approve_member),
        )
        .route(
            "/circles/{circle_id}/members/reject",
            post(members::reject_member),
        )
        // Identity (global, no circle required)
        .route("/api/agent-config", get(agent_config::get_agent_config))
        .route(
            "/api/agent-config/discover",
            get(agent_config::discover_agents),
        )
        .route("/api/agent-auth", get(agent_auth::states))
        .route(
            "/api/agent-auth/{id}",
            post(agent_auth::start).delete(agent_auth::cancel),
        )
        .route("/api/agent-plugins", get(agent_config::list_plugins))
        .route(
            "/api/agent-plugins/{plugin_id}/install",
            post(agent_config::install_plugin),
        )
        .route(
            "/api/agent-plugins/{plugin_id}/uninstall",
            post(agent_config::uninstall_plugin),
        )
        .route("/api/agent-icons", get(agent_config::agent_icons))
        .route("/api/agent-icons/{id}", get(agent_config::agent_icon))
        .route(
            "/api/agent-registry/refresh",
            post(agent_config::refresh_registry),
        )
        .route(
            "/api/agent-config/reaction",
            post(agent_config::set_reaction),
        )
        .route(
            "/api/agent-config/engagement",
            post(agent_config::set_engagement),
        )
        .route("/api/agent-config/agents", post(agent_config::add_agent))
        .route(
            "/api/agent-config/readvertise",
            post(agent_config::readvertise),
        )
        .route("/api/warden", get(warden::get))
        .route("/api/warden/models", get(warden::models))
        .route("/api/warden/config", post(warden::set_config))
        .route("/api/warden/key", post(warden::set_key))
        .route("/api/warden/spec", post(warden::set_spec))
        .route("/api/warden/spec/reset", post(warden::reset_spec))
        .route("/api/warden/test", post(warden::test))
        .route(
            "/api/agent-config/agents/remove",
            post(agent_config::remove_agent),
        )
        .route(
            "/api/identity",
            get(identity::get_identity).post(identity::set_identity),
        )
        .route("/api/identity/link", post(identity::link_device))
        .route("/api/identity/suzent", post(identity::link_suzent))
        .route("/api/identity/devices", get(identity::list_devices))
        .route("/api/identity/devices/offer", post(identity::offer_circle))
        .route(
            "/api/identity/devices/offer/cancel",
            post(identity::cancel_offer),
        )
        .route("/api/identity/local-join", post(identity::local_join))
        .route(
            "/api/identity/create-user",
            post(identity::create_user_identity),
        )
        .route(
            "/api/identity/constellation",
            post(identity::ensure_constellation),
        )
        // M7 management
        .route("/api/init", post(management::init_circle))
        .route("/api/enter", post(management::enter_circle))
        .route(
            "/circles/{circle_id}/api/invite",
            post(management::generate_invite),
        )
        .route(
            "/circles/{circle_id}/api/enable",
            post(management::enable_circle),
        )
        .route(
            "/circles/{circle_id}/api/disable",
            post(management::disable_circle),
        )
        .route(
            "/circles/{circle_id}/api/leave",
            post(management::leave_circle),
        )
        .with_state(daemon);

    // CORS: allow only local origins (the frontend served from this daemon, and
    // localhost dev servers). A permissive policy would let any website's
    // scripts read authenticated responses from this control plane.
    let cors = tower_http::cors::CorsLayer::new()
        .allow_origin(tower_http::cors::AllowOrigin::predicate(|origin, _req| {
            origin.to_str().map(is_local_origin).unwrap_or(false)
        }))
        .allow_methods(tower_http::cors::Any)
        .allow_headers(tower_http::cors::Any);

    // Token auth via `route_layer`: applies ONLY to the routes defined in this
    // router, so when the caller merges an (un-authed) frontend router the static
    // assets are not affected. `None` (tests only) skips auth.
    let base = match token {
        Some(t) => base.route_layer(axum::middleware::from_fn_with_state(
            std::sync::Arc::new(t),
            auth::require_token,
        )),
        None => base,
    };

    base.layer(cors)
}

/// Whether an `Origin` header value is a local address (loopback host, any
/// port/scheme). Used by the CORS allowlist.
fn is_local_origin(origin: &str) -> bool {
    // Strip scheme.
    let host = origin
        .split_once("://")
        .map(|(_, rest)| rest)
        .unwrap_or(origin);
    // Strip port.
    let host = host.split(':').next().unwrap_or(host);
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")
        || host.to_ascii_lowercase().ends_with(".localhost")
}
