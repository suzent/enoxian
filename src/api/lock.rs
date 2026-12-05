use crate::control::{
    arbitration::{append_lock_entry, DEFAULT_LOCK_SECS, MAX_LOCK_SECS},
    CircleEvent, LockAction, LockEntry, Task, TaskStatus, LOCK_LOG_KEY, TASKS_KEY,
};
use crate::daemon::DaemonState;
use crate::state::AppState;
use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use yrs::{Any, Map, Out, ReadTxn, Transact, WriteTxn};

// ── File locking ──────────────────────────────────────────────────────────

#[derive(Deserialize)]
pub struct PathRequest {
    pub run_id: Option<String>,
    pub path: String,
    pub agent_id: Option<String>,
    pub actor_token: Option<String>,
    /// Seconds the lock lasts. Clamped; see [`MAX_LOCK_SECS`].
    #[serde(default)]
    pub ttl: Option<i64>,
    /// Take the lock even though someone else holds it.
    #[serde(default)]
    pub takeover: bool,
}

pub async fn bind_path(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(mut req): Json<PathRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    req.path = match crate::proposal::canonical_workspace_path(
        &state.workspace,
        std::path::Path::new(&req.path),
    ) {
        Ok(path) => match state.workspace.canonicalize().ok().and_then(|root| {
            path.strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        }) {
            Some(path) => path,
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };
    let mut actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id.clone(),
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = attach_run(&state, &mut actor, req.run_id.as_deref(), false) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": error.to_string()})),
        )
            .into_response();
    }
    write_bind(&state, req, actor).await
}

/// Record the lock. Advisory: nothing on disk changes, so the holder's own
/// tools can still write the file, and so can anyone else's — the lock is
/// how they know not to. Binding a path you hold renews its lease.
async fn write_bind(
    state: &AppState,
    req: PathRequest,
    actor: crate::actor_token::ActorIdentity,
) -> axum::response::Response {
    let agent_id = actor.agent_id.clone();
    let now = chrono::Utc::now();
    let ttl = req
        .ttl
        .unwrap_or(DEFAULT_LOCK_SECS)
        .clamp(30, MAX_LOCK_SECS);
    let expires_at = now + chrono::Duration::seconds(ttl);
    let recorded = 'record: {
        let mut entry = LockEntry {
            run_id: actor.run_id.clone(),
            entry_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent_id.clone(),
            peer_id: actor.peer_id,
            path: req.path.clone(),
            action: LockAction::Acquire,
            ts: now,
            expires_at: Some(expires_at),
            takeover: false,
            taken_over_from: None,
            taken_over_from_peer_id: None,
        };
        let Ok(mut txn) = state.control.try_transact_mut() else {
            return super::circle_busy();
        };
        let lock_log = txn.get_or_insert_array(LOCK_LOG_KEY);
        let current =
            crate::control::arbitration::compute_lock_holders(&lock_log, &txn).remove(&req.path);
        let mut displaced = None;
        if let Some(holder) = current {
            let held_by_other = holder.agent_id != agent_id
                || (!holder.peer_id.is_empty() && holder.peer_id != entry.peer_id)
                || holder.run_id != entry.run_id;
            if held_by_other {
                if !req.takeover {
                    break 'record Err(holder);
                }
                entry.takeover = true;
                entry.taken_over_from = Some(holder.agent_id.clone());
                entry.taken_over_from_peer_id = Some(holder.peer_id);
                displaced = Some(holder.agent_id);
            } else {
                // A renewal: the lock stays the one it was, including who it
                // was taken from.
                entry.taken_over_from = holder.taken_over_from;
                entry.taken_over_from_peer_id = holder.taken_over_from_peer_id;
            }
        }
        let _ = append_lock_entry(&lock_log, &mut txn, &entry);
        Ok(displaced)
    };
    let taken_over_from = match recorded {
        Ok(displaced) => displaced,
        // Named once the control doc is free again: the roster reads it.
        Err(holder) => {
            let held_by =
                crate::agent::label::Roster::load(state).agent(&holder.agent_id, &holder.peer_id);
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": format!("path is bound by {held_by}; use --takeover to take it over"),
                    "held_by": held_by,
                    "expires_at": holder.expires_at,
                })),
            )
                .into_response();
        }
    };

    let _ = state.events.send(CircleEvent::LockAcquired {
        path: req.path.clone(),
        agent_id: agent_id.clone(),
        expires_at,
        taken_over_from: taken_over_from.clone(),
    });

    let mut body = json!({
        "status": "bound",
        "path": req.path,
        "agent_id": agent_id,
        "expires_at": expires_at,
    });
    if let Some(previous) = taken_over_from {
        body["taken_over_from"] = json!(previous);
    }
    (StatusCode::OK, Json(body)).into_response()
}

pub async fn release_path(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(mut req): Json<PathRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    req.path = match crate::proposal::canonical_workspace_path(
        &state.workspace,
        std::path::Path::new(&req.path),
    ) {
        Ok(path) => match state.workspace.canonicalize().ok().and_then(|root| {
            path.strip_prefix(root)
                .ok()
                .map(|p| p.to_string_lossy().replace('\\', "/"))
        }) {
            Some(path) => path,
            None => return StatusCode::BAD_REQUEST.into_response(),
        },
        Err(error) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };
    let mut actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    if let Err(error) = attach_run(&state, &mut actor, req.run_id.as_deref(), true) {
        return (
            StatusCode::CONFLICT,
            Json(json!({"error": error.to_string()})),
        )
            .into_response();
    }
    let agent_id = actor.agent_id.clone();

    {
        let entry = LockEntry {
            run_id: actor.run_id.clone(),
            entry_id: uuid::Uuid::new_v4().to_string(),
            agent_id: agent_id.clone(),
            peer_id: actor.peer_id,
            path: req.path.clone(),
            action: LockAction::Release,
            ts: chrono::Utc::now(),
            expires_at: None,
            takeover: false,
            taken_over_from: None,
            taken_over_from_peer_id: None,
        };
        let mut txn = match state.control.try_transact_mut() {
            Ok(txn) => txn,
            Err(_) => return super::circle_busy(),
        };
        let lock_log = txn.get_or_insert_array(LOCK_LOG_KEY);
        if crate::control::arbitration::is_locked_by_other_run(
            &lock_log,
            &txn,
            &req.path,
            &agent_id,
            &entry.peer_id,
            entry.run_id.as_deref(),
        ) {
            return (
                StatusCode::CONFLICT,
                Json(json!({"error": "path belongs to another agent or run"})),
            )
                .into_response();
        }
        let _ = append_lock_entry(&lock_log, &mut txn, &entry);
    }

    let _ = state.events.send(CircleEvent::LockReleased {
        path: req.path.clone(),
        agent_id: agent_id.clone(),
    });

    (
        StatusCode::OK,
        Json(json!({ "status": "released", "path": req.path })),
    )
        .into_response()
}

fn attach_run(
    state: &AppState,
    actor: &mut crate::actor_token::ActorIdentity,
    id: Option<&str>,
    releasing: bool,
) -> anyhow::Result<()> {
    let Some(id) = id else {
        return Ok(());
    };
    crate::proposal::validate_storage_id("run", id)?;
    anyhow::ensure!(
        actor.run_id.as_deref().is_none_or(|bound| bound == id),
        "token belongs to another run"
    );
    let record: crate::proposal::runs::RunRecord = serde_json::from_slice(&std::fs::read(
        state
            .circle_dir
            .join("managed_runs")
            .join(format!("{id}.json")),
    )?)?;
    anyhow::ensure!(
        record.session.circle_id == state.circle_id
            && record.session.actor_id.as_deref() == Some(actor.agent_id.as_str()),
        "run belongs to another actor"
    );
    anyhow::ensure!(releasing || record.session.is_open(), "run has finished");
    actor.run_id = Some(id.to_string());
    Ok(())
}

// ── Task claiming / completion ─────────────────────────────────────────────

#[derive(Deserialize)]
pub struct TaskRequest {
    pub task_id: String,
    pub agent_id: Option<String>,
    pub actor_token: Option<String>,
    /// Claim the task even though someone else holds it.
    #[serde(default)]
    pub takeover: bool,
    /// Return a claimed task to the open pool even though someone else holds it.
    #[serde(default)]
    pub force: bool,
}

pub async fn claim_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<TaskRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    let agent_id = actor.agent_id.clone();
    let transition = if req.takeover {
        Transition::Takeover
    } else {
        Transition::Claim
    };
    match update_task_status(&state, &req.task_id, transition, &actor).await {
        Ok(taken_over_from) => {
            if actor.peer_id == state.peer_id {
                state.set_agent_active_task(&agent_id, Some(req.task_id.clone()));
            }
            let _ = state.events.send(CircleEvent::TaskClaimed {
                task_id: req.task_id.clone(),
                agent_id,
                taken_over_from: taken_over_from.clone(),
            });
            let mut body = json!({ "status": "claimed", "task_id": req.task_id });
            if let Some(previous) = taken_over_from {
                body["taken_over_from"] = json!(previous);
            }
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(error) => {
            if let Some(TaskTransitionError::AlreadyClaimed { agent, peer_id }) =
                error.downcast_ref::<TaskTransitionError>()
            {
                let held_by = crate::agent::label::Roster::load(&state).agent(agent, peer_id);
                return (
                    StatusCode::CONFLICT,
                    Json(json!({
                        "error": format!(
                            "task is already claimed by {held_by}; use --takeover to take it over"
                        ),
                        "held_by": held_by,
                    })),
                )
                    .into_response();
            }
            let status = error
                .downcast_ref::<TaskTransitionError>()
                .map(TaskTransitionError::status_code)
                .unwrap_or(StatusCode::NOT_FOUND);
            (status, Json(json!({ "error": error.to_string() }))).into_response()
        }
    }
}

pub async fn unclaim_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<TaskRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    let agent_id = actor.agent_id.clone();
    let transition = if req.force {
        Transition::ForceUnclaim
    } else {
        Transition::Unclaim
    };
    match update_task_status(&state, &req.task_id, transition, &actor).await {
        Ok(released_from) => {
            state.clear_agent_active_task_if(&agent_id, &req.task_id);
            if let Some(ref previous) = released_from {
                state.clear_agent_active_task_if(previous, &req.task_id);
            }
            let _ = state.events.send(CircleEvent::TaskUnclaimed {
                task_id: req.task_id.clone(),
                agent_id,
            });
            let mut body = json!({ "status": "open", "task_id": req.task_id });
            if let Some(previous) = released_from {
                body["released_from"] = json!(previous);
            }
            (StatusCode::OK, Json(body)).into_response()
        }
        Err(error) => {
            let status = error
                .downcast_ref::<TaskTransitionError>()
                .map(TaskTransitionError::status_code)
                .unwrap_or(StatusCode::NOT_FOUND);
            (status, Json(json!({ "error": error.to_string() }))).into_response()
        }
    }
}

pub async fn done_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<TaskRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    match update_task_status(&state, &req.task_id, Transition::Done, &actor).await {
        Ok(_) => {
            state.clear_agent_active_task_if(&actor.agent_id, &req.task_id);
            let _ = state.events.send(CircleEvent::TaskDone {
                task_id: req.task_id.clone(),
            });
            (
                StatusCode::OK,
                Json(json!({ "status": "done", "task_id": req.task_id })),
            )
                .into_response()
        }
        Err(error) => {
            let status = error
                .downcast_ref::<TaskTransitionError>()
                .map(TaskTransitionError::status_code)
                .unwrap_or(StatusCode::NOT_FOUND);
            (status, Json(json!({ "error": error.to_string() }))).into_response()
        }
    }
}

pub async fn reopen_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<TaskRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    let agent_id = actor.agent_id.clone();
    match update_task_status(&state, &req.task_id, Transition::Reopen, &actor).await {
        Ok(_) => {
            let _ = state.events.send(CircleEvent::TaskUnclaimed {
                task_id: req.task_id.clone(),
                agent_id,
            });
            (
                StatusCode::OK,
                Json(json!({ "status": "open", "task_id": req.task_id })),
            )
                .into_response()
        }
        Err(error) => {
            let status = error
                .downcast_ref::<TaskTransitionError>()
                .map(TaskTransitionError::status_code)
                .unwrap_or(StatusCode::NOT_FOUND);
            (status, Json(json!({ "error": error.to_string() }))).into_response()
        }
    }
}

#[derive(Deserialize)]
pub struct AssignTaskRequest {
    pub task_id: String,
    /// Target member or agent name. Omit or pass empty string to unassign back to open.
    #[serde(default)]
    pub assignee: Option<String>,
    /// Target device peer_id for `assignee`.
    #[serde(default)]
    pub assignee_peer_id: Option<String>,
    /// Optional channel ID where the assignment system notice should be posted.
    #[serde(default)]
    pub channel: Option<String>,
    pub agent_id: Option<String>,
    pub actor_token: Option<String>,
}

/// Resolve whether `(assignee, assignee_peer_id)` names an agent on a Circle
/// member device, returning its canonical `@owner/device/agent` mention handle.
fn resolve_assigned_agent_handle_in_txn<T: yrs::ReadTxn>(
    txn: &T,
    assignee: &str,
    assignee_peer_id: Option<&str>,
) -> Option<String> {
    let members_map = txn.get_map(crate::control::MEMBER_LIST_KEY)?;
    let mut matched: Option<crate::control::MemberEntry> = None;
    for (_, val) in members_map.iter(txn) {
        if let Out::Any(Any::String(raw)) = val {
            if let Ok(member) = serde_json::from_str::<crate::control::MemberEntry>(&raw) {
                if let Some(peer_id) = assignee_peer_id {
                    if member.peer_id == peer_id {
                        matched = Some(member);
                        break;
                    }
                } else if member
                    .agents
                    .iter()
                    .any(|agent| agent.eq_ignore_ascii_case(assignee))
                {
                    matched = Some(member);
                    break;
                }
            }
        }
    }
    let member = matched?;
    let is_device_human = member.agent_id.eq_ignore_ascii_case(assignee);
    let is_listed_agent = member
        .agents
        .iter()
        .any(|agent| agent.eq_ignore_ascii_case(assignee));
    if is_device_human || !is_listed_agent {
        return None;
    }
    if !member.owner.is_empty() && !member.device_label.is_empty() {
        Some(format!(
            "@{}/{}/{}",
            member.owner, member.device_label, assignee
        ))
    } else {
        Some(format!("@{assignee}"))
    }
}

fn assigner_display_name_in_txn<T: yrs::ReadTxn>(
    txn: &T,
    actor: &crate::actor_token::ActorIdentity,
) -> String {
    if let Some(members_map) = txn.get_map(crate::control::MEMBER_LIST_KEY) {
        for (_, val) in members_map.iter(txn) {
            if let Out::Any(Any::String(raw)) = val {
                if let Ok(member) = serde_json::from_str::<crate::control::MemberEntry>(&raw) {
                    if member.peer_id == actor.peer_id && member.agent_id == actor.agent_id {
                        if !member.owner.trim().is_empty() {
                            return member.owner;
                        }
                        break;
                    }
                }
            }
        }
    }
    actor.agent_id.clone()
}

pub async fn assign_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<AssignTaskRequest>,
) -> impl IntoResponse {
    let state = match daemon.get(&circle_id) {
        Some(s) => s,
        None => {
            return (
                StatusCode::NOT_FOUND,
                Json(json!({"error": "circle not found"})),
            )
                .into_response()
        }
    };
    let actor = match super::actor::resolve_actor(
        &state,
        req.actor_token.as_deref(),
        req.agent_id,
        "anonymous",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    let target_assignee = req
        .assignee
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let target_peer = req
        .assignee_peer_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    let (json_str, agent_handle, assigner_name) = {
        let mut attempt = 0u32;
        loop {
            let outcome = {
                match state.control.try_transact() {
                    Ok(txn) => {
                        let raw = txn.get_map(TASKS_KEY).and_then(|tasks_map| {
                            match tasks_map.get(&txn, req.task_id.as_str()) {
                                Some(Out::Any(Any::String(s))) => Some(s.to_string()),
                                _ => None,
                            }
                        });
                        match raw {
                            Some(raw) => {
                                let handle = target_assignee.as_deref().and_then(|assignee| {
                                    resolve_assigned_agent_handle_in_txn(
                                        &txn,
                                        assignee,
                                        target_peer.as_deref(),
                                    )
                                });
                                let assigner = assigner_display_name_in_txn(&txn, &actor);
                                Ok(Some((raw, handle, assigner)))
                            }
                            None => Ok(None),
                        }
                    }
                    Err(_) => Err(()),
                }
            };
            match outcome {
                Ok(Some(found)) => break found,
                Ok(None) => {
                    return (
                        StatusCode::NOT_FOUND,
                        Json(json!({"error": "task not found"})),
                    )
                        .into_response()
                }
                Err(()) if attempt < 4 => {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_millis(15 * u64::from(attempt)))
                        .await;
                }
                Err(()) => return super::circle_busy(),
            }
        }
    };

    let mut task: Task = match serde_json::from_str(&json_str) {
        Ok(task) => task,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };

    let displaced = match apply_task_assign(
        &mut task,
        target_assignee
            .as_deref()
            .map(|a| (a, target_peer.as_deref())),
        &actor,
    ) {
        Ok(displaced) => displaced,
        Err(error) => {
            return (
                error.status_code(),
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };

    let updated_json = match serde_json::to_string(&task) {
        Ok(s) => s,
        Err(error) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": error.to_string()})),
            )
                .into_response()
        }
    };
    {
        let mut attempt = 0u32;
        loop {
            if let Ok(mut txn) = state.control.try_transact_mut() {
                let tasks_map = txn.get_or_insert_map(TASKS_KEY);
                tasks_map.insert(
                    &mut txn,
                    req.task_id.as_str(),
                    Any::String(updated_json.as_str().into()),
                );
                break;
            }
            if attempt >= 4 {
                return super::circle_busy();
            }
            attempt += 1;
            tokio::time::sleep(std::time::Duration::from_millis(15 * u64::from(attempt))).await;
        }
    }

    if let Some(ref prev) = displaced {
        state.clear_agent_active_task_if(prev, &req.task_id);
    }

    let mut woken_handle: Option<String> = None;
    if let Some(ref assignee) = target_assignee {
        let _ = state.events.send(CircleEvent::TaskClaimed {
            task_id: req.task_id.clone(),
            agent_id: assignee.clone(),
            taken_over_from: displaced.clone(),
        });
        if let Some(handle) = agent_handle {
            let safe_title = task.title.replace('`', "'");
            let notice = format!(
                "{assigner_name} assigned `enox-ref:task:{} {safe_title}` to {handle}",
                task.task_id
            );
            let mut post_attempt = 0u32;
            loop {
                let posted = crate::api::chat::post_in_channel(
                    &state,
                    "system".to_string(),
                    notice.clone(),
                    vec![],
                    crate::api::chat::Trigger::System,
                    None,
                    req.channel.clone(),
                )
                .map_err(|e| e.to_string());
                match posted {
                    Ok(_) => {
                        woken_handle = Some(handle);
                        break;
                    }
                    Err(ref msg) if msg.contains("state busy") && post_attempt < 6 => {
                        post_attempt += 1;
                        tokio::time::sleep(std::time::Duration::from_millis(
                            20 * u64::from(post_attempt),
                        ))
                        .await;
                    }
                    Err(msg) => {
                        tracing::warn!(
                            "[task] failed to post assignment system notice for {}: {msg}",
                            task.task_id
                        );
                        break;
                    }
                }
            }
        }
        let mut body = json!({
            "status": "claimed",
            "task_id": req.task_id,
            "assignee": assignee,
        });
        if let Some(handle) = woken_handle {
            body["notified"] = json!(handle);
        }
        if let Some(prev) = displaced {
            body["taken_over_from"] = json!(prev);
        }
        (StatusCode::OK, Json(body)).into_response()
    } else {
        let _ = state.events.send(CircleEvent::TaskUnclaimed {
            task_id: req.task_id.clone(),
            agent_id: actor.agent_id,
        });
        let mut body = json!({ "status": "open", "task_id": req.task_id });
        if let Some(prev) = displaced {
            body["released_from"] = json!(prev);
        }
        (StatusCode::OK, Json(body)).into_response()
    }
}

async fn update_task_status(
    state: &AppState,
    task_id: &str,
    transition: Transition,
    actor: &crate::actor_token::ActorIdentity,
) -> anyhow::Result<Option<String>> {
    let json_str = {
        let txn = state
            .control
            .try_transact()
            .map_err(|_| anyhow::anyhow!("circle state busy; retry shortly"))?;
        let tasks_map = txn
            .get_map(TASKS_KEY)
            .ok_or_else(|| anyhow::anyhow!("task not found"))?;
        match tasks_map.get(&txn, task_id) {
            Some(Out::Any(Any::String(s))) => s.to_string(),
            _ => return Err(anyhow::anyhow!("task not found")),
        }
    };

    let mut task: Task = serde_json::from_str(&json_str)?;
    let taken_over_from = apply_task_status(&mut task, transition, actor)?;

    let updated_json = serde_json::to_string(&task)?;
    let mut txn = state
        .control
        .try_transact_mut()
        .map_err(|_| anyhow::anyhow!("circle state busy; retry shortly"))?;
    let tasks_map = txn.get_or_insert_map(TASKS_KEY);
    tasks_map.insert(&mut txn, task_id, Any::String(updated_json.as_str().into()));
    Ok(taken_over_from)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Transition {
    /// `open → claimed`; refused while someone else holds the task.
    Claim,
    /// `claimed → claimed` for a new holder, recording who was displaced, so
    /// a task held by an agent that went away does not stay stuck.
    Takeover,
    /// `claimed → open`, by the claimant only.
    Unclaim,
    /// `claimed → open`, even when held by another actor/device, so a human
    /// member can release a task held by a stalled or finished agent.
    ForceUnclaim,
    /// `claimed → done`, by the claimant only.
    Done,
    /// `done → open`, returning a completed task to the open pool.
    Reopen,
}

#[derive(Debug, thiserror::Error)]
enum TaskTransitionError {
    #[error("task is not currently claimed")]
    NotClaimed,
    #[error("task is not done")]
    NotDone,
    #[error("only the agent that claimed this task can do that")]
    NotClaimant,
    /// Carries the claimant's agent and device; the handler names them with
    /// their machine, which needs the roster this pure transition cannot read.
    #[error("task is already claimed by {agent}; use --takeover to take it over")]
    AlreadyClaimed { agent: String, peer_id: String },
    #[error("task is already done")]
    AlreadyDone,
}

impl TaskTransitionError {
    fn status_code(&self) -> StatusCode {
        match self {
            Self::NotClaimed | Self::NotDone | Self::AlreadyClaimed { .. } | Self::AlreadyDone => {
                StatusCode::CONFLICT
            }
            Self::NotClaimant => StatusCode::FORBIDDEN,
        }
    }
}

/// Apply an explicit human/coordinator assignment (or unassignment when
/// `assignee` is `None`). Returns the displaced holder's `agent_id`, if any.
fn apply_task_assign(
    task: &mut Task,
    assignee: Option<(&str, Option<&str>)>,
    actor: &crate::actor_token::ActorIdentity,
) -> Result<Option<String>, TaskTransitionError> {
    if task.status == TaskStatus::Done {
        return Err(TaskTransitionError::AlreadyDone);
    }
    let mut displaced = None;
    match assignee {
        None => {
            if task.status == TaskStatus::Claimed {
                displaced = task.claimed_by.clone();
                task.claimed_by = None;
                task.claimed_by_peer_id = None;
                task.assigned_by = None;
                task.assigned_by_peer_id = None;
                task.taken_over_from = None;
                task.taken_over_from_peer_id = None;
                task.unclaimed_by = Some(actor.agent_id.clone());
                task.unclaimed_by_peer_id = Some(actor.peer_id.clone());
                task.status = TaskStatus::Open;
            }
        }
        Some((target_agent, target_peer)) => {
            let same_target = task.status == TaskStatus::Claimed
                && task.claimed_by.as_deref() == Some(target_agent)
                && task.claimed_by_peer_id.as_deref() == target_peer;
            if task.status == TaskStatus::Claimed && !same_target {
                displaced = task.claimed_by.clone();
                task.taken_over_from = task.claimed_by.take();
                task.taken_over_from_peer_id = task.claimed_by_peer_id.take();
            } else if task.status == TaskStatus::Open {
                task.taken_over_from = None;
                task.taken_over_from_peer_id = None;
            }
            task.claimed_by = Some(target_agent.to_string());
            task.claimed_by_peer_id = target_peer.map(str::to_string);
            task.assigned_by = Some(actor.agent_id.clone());
            task.assigned_by_peer_id = Some(actor.peer_id.clone());
            task.unclaimed_by = None;
            task.unclaimed_by_peer_id = None;
            task.status = TaskStatus::Claimed;
        }
    }
    task.updated_at = chrono::Utc::now();
    Ok(displaced)
}

/// Apply `transition` to `task`. Returns the claimant a takeover displaced.
fn apply_task_status(
    task: &mut Task,
    transition: Transition,
    actor: &crate::actor_token::ActorIdentity,
) -> Result<Option<String>, TaskTransitionError> {
    let same_agent = task.claimed_by.as_deref() == Some(actor.agent_id.as_str());
    let same_device = task
        .claimed_by_peer_id
        .as_deref()
        .is_none_or(|peer_id| peer_id == actor.peer_id);
    let is_claimant = same_agent && same_device;
    let mut taken_over_from = None;
    match transition {
        Transition::Unclaim | Transition::ForceUnclaim | Transition::Done => {
            if task.status != TaskStatus::Claimed {
                return Err(TaskTransitionError::NotClaimed);
            }
            if transition != Transition::ForceUnclaim && !is_claimant {
                return Err(TaskTransitionError::NotClaimant);
            }
            if matches!(transition, Transition::Unclaim | Transition::ForceUnclaim) {
                if !is_claimant {
                    taken_over_from = task.claimed_by.clone();
                }
                task.claimed_by = None;
                task.claimed_by_peer_id = None;
                task.taken_over_from = None;
                task.taken_over_from_peer_id = None;
                task.unclaimed_by = Some(actor.agent_id.clone());
                task.unclaimed_by_peer_id = Some(actor.peer_id.clone());
                task.status = TaskStatus::Open;
            } else {
                task.completed_by = Some(actor.agent_id.clone());
                task.completed_by_peer_id = Some(actor.peer_id.clone());
                task.status = TaskStatus::Done;
            }
        }
        Transition::Claim | Transition::Takeover => {
            if task.status == TaskStatus::Done {
                return Err(TaskTransitionError::AlreadyDone);
            }
            let held_by_other = task.status == TaskStatus::Claimed && !is_claimant;
            if held_by_other {
                // Re-claiming your own task stays idempotent; taking someone
                // else's has to be asked for, so nobody is replaced silently.
                if transition == Transition::Claim {
                    let holder = task.claimed_by.clone().unwrap_or_default();
                    return Err(TaskTransitionError::AlreadyClaimed {
                        agent: holder,
                        peer_id: task.claimed_by_peer_id.clone().unwrap_or_default(),
                    });
                }
                taken_over_from = task.claimed_by.clone();
                task.taken_over_from = task.claimed_by.take();
                task.taken_over_from_peer_id = task.claimed_by_peer_id.take();
            } else if task.status == TaskStatus::Open {
                task.taken_over_from = None;
                task.taken_over_from_peer_id = None;
            }
            task.claimed_by = Some(actor.agent_id.clone());
            task.claimed_by_peer_id = Some(actor.peer_id.clone());
            task.status = TaskStatus::Claimed;
        }
        Transition::Reopen => {
            if task.status != TaskStatus::Done {
                return Err(TaskTransitionError::NotDone);
            }
            task.claimed_by = None;
            task.claimed_by_peer_id = None;
            task.assigned_by = None;
            task.assigned_by_peer_id = None;
            task.completed_by = None;
            task.completed_by_peer_id = None;
            task.taken_over_from = None;
            task.taken_over_from_peer_id = None;
            task.unclaimed_by = Some(actor.agent_id.clone());
            task.unclaimed_by_peer_id = Some(actor.peer_id.clone());
            task.status = TaskStatus::Open;
        }
    }
    task.updated_at = chrono::Utc::now();
    Ok(taken_over_from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(claimed_by: Option<&str>, claimed_by_peer_id: Option<&str>) -> Task {
        Task {
            task_id: "task-1".into(),
            title: "Test".into(),
            description: None,
            parent_task_id: None,
            status: TaskStatus::Claimed,
            created_by: "creator".into(),
            created_by_peer_id: "creator-peer".into(),
            claimed_by: claimed_by.map(str::to_owned),
            claimed_by_peer_id: claimed_by_peer_id.map(str::to_owned),
            assigned_by: None,
            assigned_by_peer_id: None,
            unclaimed_by: None,
            unclaimed_by_peer_id: None,
            completed_by: None,
            completed_by_peer_id: None,
            taken_over_from: None,
            taken_over_from_peer_id: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        }
    }

    fn actor(agent_id: &str, peer_id: &str) -> crate::actor_token::ActorIdentity {
        let now = chrono::Utc::now();
        crate::actor_token::ActorIdentity {
            run_id: None,
            registration_id: "registration".into(),
            agent_id: agent_id.into(),
            circle_id: "circle".into(),
            peer_id: peer_id.into(),
            issued_at: now,
            expires_at: now + chrono::Duration::hours(1),
            managed_run: None,
        }
    }

    #[test]
    fn claimant_can_return_task_to_open_pool() {
        let mut task = task(Some("codex"), Some("device-a"));

        apply_task_status(&mut task, Transition::Unclaim, &actor("codex", "device-a")).unwrap();

        assert_eq!(task.status, TaskStatus::Open);
        assert_eq!(task.claimed_by, None);
        assert_eq!(task.claimed_by_peer_id, None);
        assert_eq!(task.unclaimed_by.as_deref(), Some("codex"));
        assert_eq!(task.unclaimed_by_peer_id.as_deref(), Some("device-a"));
    }

    #[test]
    fn another_actor_cannot_unclaim_task() {
        let mut task = task(Some("codex"), Some("device-a"));

        let error = apply_task_status(&mut task, Transition::Unclaim, &actor("hermes", "device-a"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::NotClaimant));
        assert_eq!(task.status, TaskStatus::Claimed);
    }

    #[test]
    fn same_label_on_another_device_cannot_unclaim_task() {
        let mut task = task(Some("codex"), Some("device-a"));

        let error = apply_task_status(&mut task, Transition::Unclaim, &actor("codex", "device-b"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::NotClaimant));
    }

    #[test]
    fn matching_legacy_claim_without_peer_id_can_be_unclaimed() {
        let mut task = task(Some("codex"), None);

        apply_task_status(&mut task, Transition::Unclaim, &actor("codex", "device-a")).unwrap();

        assert_eq!(task.status, TaskStatus::Open);
    }

    #[test]
    fn open_task_cannot_be_unclaimed_again() {
        let mut task = task(None, None);
        task.status = TaskStatus::Open;

        let error = apply_task_status(&mut task, Transition::Unclaim, &actor("codex", "device-a"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::NotClaimed));
    }

    #[test]
    fn another_actor_cannot_claim_a_claimed_task() {
        let mut task = task(Some("codex"), Some("device-a"));

        let error = apply_task_status(&mut task, Transition::Claim, &actor("hermes", "device-b"))
            .unwrap_err();

        assert!(
            matches!(error, TaskTransitionError::AlreadyClaimed { ref agent, ref peer_id }
                if agent == "codex" && peer_id == "device-a")
        );
        assert_eq!(task.claimed_by.as_deref(), Some("codex"));
        assert_eq!(task.claimed_by_peer_id.as_deref(), Some("device-a"));
    }

    #[test]
    fn same_label_on_another_device_cannot_claim_a_claimed_task() {
        let mut task = task(Some("codex"), Some("device-a"));

        let error = apply_task_status(&mut task, Transition::Claim, &actor("codex", "device-b"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::AlreadyClaimed { .. }));
        assert_eq!(task.claimed_by_peer_id.as_deref(), Some("device-a"));
    }

    #[test]
    fn claimant_can_reclaim_its_own_task() {
        let mut task = task(Some("codex"), Some("device-a"));

        apply_task_status(&mut task, Transition::Claim, &actor("codex", "device-a")).unwrap();

        assert_eq!(task.status, TaskStatus::Claimed);
        assert_eq!(task.claimed_by.as_deref(), Some("codex"));
    }

    #[test]
    fn open_task_can_be_claimed() {
        let mut task = task(None, None);
        task.status = TaskStatus::Open;

        apply_task_status(&mut task, Transition::Claim, &actor("hermes", "device-b")).unwrap();

        assert_eq!(task.status, TaskStatus::Claimed);
        assert_eq!(task.claimed_by.as_deref(), Some("hermes"));
        assert_eq!(task.claimed_by_peer_id.as_deref(), Some("device-b"));
    }

    #[test]
    fn takeover_replaces_claimant_and_records_who_was_displaced() {
        let mut task = task(Some("codex"), Some("device-a"));

        let displaced = apply_task_status(
            &mut task,
            Transition::Takeover,
            &actor("hermes", "device-b"),
        )
        .unwrap();

        assert_eq!(displaced.as_deref(), Some("codex"));
        assert_eq!(task.claimed_by.as_deref(), Some("hermes"));
        assert_eq!(task.claimed_by_peer_id.as_deref(), Some("device-b"));
        assert_eq!(task.taken_over_from.as_deref(), Some("codex"));
        assert_eq!(task.taken_over_from_peer_id.as_deref(), Some("device-a"));
    }

    #[test]
    fn takeover_of_own_or_open_task_displaces_nobody() {
        let mut held = task(Some("codex"), Some("device-a"));
        let displaced =
            apply_task_status(&mut held, Transition::Takeover, &actor("codex", "device-a"))
                .unwrap();
        assert_eq!(displaced, None);

        let mut open = task(None, None);
        open.status = TaskStatus::Open;
        let displaced = apply_task_status(
            &mut open,
            Transition::Takeover,
            &actor("hermes", "device-b"),
        )
        .unwrap();
        assert_eq!(displaced, None);
        assert_eq!(open.claimed_by.as_deref(), Some("hermes"));
    }

    #[test]
    fn claimant_can_mark_task_done() {
        let mut task = task(Some("codex"), Some("device-a"));

        apply_task_status(&mut task, Transition::Done, &actor("codex", "device-a")).unwrap();

        assert_eq!(task.status, TaskStatus::Done);
        assert_eq!(task.completed_by.as_deref(), Some("codex"));
    }

    #[test]
    fn another_actor_cannot_mark_task_done() {
        let mut task = task(Some("codex"), Some("device-a"));

        let error = apply_task_status(&mut task, Transition::Done, &actor("hermes", "device-b"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::NotClaimant));
        assert_eq!(task.status, TaskStatus::Claimed);
    }

    #[test]
    fn unclaimed_task_cannot_be_marked_done() {
        let mut task = task(None, None);
        task.status = TaskStatus::Open;

        let error = apply_task_status(&mut task, Transition::Done, &actor("codex", "device-a"))
            .unwrap_err();

        assert!(matches!(error, TaskTransitionError::NotClaimed));
    }

    #[test]
    fn done_task_cannot_be_claimed_or_taken_over() {
        for transition in [Transition::Claim, Transition::Takeover] {
            let mut task = task(Some("codex"), Some("device-a"));
            task.status = TaskStatus::Done;

            let error =
                apply_task_status(&mut task, transition, &actor("hermes", "device-b")).unwrap_err();

            assert!(matches!(error, TaskTransitionError::AlreadyDone));
            assert_eq!(task.status, TaskStatus::Done);
        }
    }

    #[test]
    fn force_unclaim_releases_another_actors_claim_to_open_pool() {
        let mut task = task(Some("claude"), Some("device-a"));
        task.taken_over_from = Some("codex".into());
        task.taken_over_from_peer_id = Some("device-c".into());

        let released_from = apply_task_status(
            &mut task,
            Transition::ForceUnclaim,
            &actor("suzy", "device-b"),
        )
        .unwrap();

        assert_eq!(released_from.as_deref(), Some("claude"));
        assert_eq!(task.status, TaskStatus::Open);
        assert_eq!(task.claimed_by, None);
        assert_eq!(task.claimed_by_peer_id, None);
        assert_eq!(task.taken_over_from, None);
        assert_eq!(task.taken_over_from_peer_id, None);
        assert_eq!(task.unclaimed_by.as_deref(), Some("suzy"));
        assert_eq!(task.unclaimed_by_peer_id.as_deref(), Some("device-b"));
    }

    #[test]
    fn force_unclaim_of_own_claim_displaces_nobody() {
        let mut task = task(Some("suzy"), Some("device-a"));

        let released_from = apply_task_status(
            &mut task,
            Transition::ForceUnclaim,
            &actor("suzy", "device-a"),
        )
        .unwrap();

        assert_eq!(released_from, None);
        assert_eq!(task.status, TaskStatus::Open);
    }

    #[test]
    fn force_unclaim_rejects_open_or_done_task() {
        for status in [TaskStatus::Open, TaskStatus::Done] {
            let mut task = task(None, None);
            task.status = status.clone();

            let error = apply_task_status(
                &mut task,
                Transition::ForceUnclaim,
                &actor("suzy", "device-b"),
            )
            .unwrap_err();

            assert!(matches!(error, TaskTransitionError::NotClaimed));
            assert_eq!(task.status, status);
        }
    }

    #[test]
    fn reopen_returns_done_task_to_open_pool() {
        let mut t = task(Some("claude"), Some("device-a"));
        t.status = TaskStatus::Done;
        t.completed_by = Some("claude".into());

        apply_task_status(&mut t, Transition::Reopen, &actor("suzy", "device-b")).unwrap();

        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.claimed_by, None);
        assert_eq!(t.completed_by, None);
        assert_eq!(t.unclaimed_by.as_deref(), Some("suzy"));
    }

    #[test]
    fn reopen_rejects_non_done_task() {
        let mut t = task(Some("claude"), Some("device-a"));
        let err =
            apply_task_status(&mut t, Transition::Reopen, &actor("suzy", "device-b")).unwrap_err();
        assert!(matches!(err, TaskTransitionError::NotDone));
    }

    #[test]
    fn assign_delegates_replaces_and_unassigns() {
        let mut t = task(None, None);
        t.status = TaskStatus::Open;

        let displaced = apply_task_assign(
            &mut t,
            Some(("claude", Some("device-mac"))),
            &actor("suzy", "device-win"),
        )
        .unwrap();
        assert_eq!(displaced, None);
        assert_eq!(t.status, TaskStatus::Claimed);
        assert_eq!(t.claimed_by.as_deref(), Some("claude"));
        assert_eq!(t.claimed_by_peer_id.as_deref(), Some("device-mac"));
        assert_eq!(t.assigned_by.as_deref(), Some("suzy"));

        let displaced = apply_task_assign(
            &mut t,
            Some(("suzent", Some("device-win"))),
            &actor("suzy", "device-win"),
        )
        .unwrap();
        assert_eq!(displaced.as_deref(), Some("claude"));
        assert_eq!(t.claimed_by.as_deref(), Some("suzent"));
        assert_eq!(t.taken_over_from.as_deref(), Some("claude"));

        let displaced = apply_task_assign(&mut t, None, &actor("suzy", "device-win")).unwrap();
        assert_eq!(displaced.as_deref(), Some("suzent"));
        assert_eq!(t.status, TaskStatus::Open);
        assert_eq!(t.claimed_by, None);
        assert_eq!(t.assigned_by, None);
    }
}
