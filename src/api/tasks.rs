use crate::control::{CircleEvent, Task, TaskStatus, TASKS_KEY};
use crate::daemon::DaemonState;
use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::IntoResponse,
    Json,
};
use serde::Deserialize;
use serde_json::json;
use yrs::{Any, Map, Out, ReadTxn, Transact, WriteTxn};

#[derive(Deserialize)]
pub struct TasksQuery {
    pub status: Option<String>,
}

pub async fn get_tasks(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Query(q): Query<TasksQuery>,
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
    let txn = match state.control.try_transact() {
        Ok(txn) => txn,
        Err(_) => return super::circle_busy(),
    };
    let Some(tasks_map) = txn.get_map(TASKS_KEY) else {
        return Json(Vec::<Task>::new()).into_response();
    };

    let mut result: Vec<Task> = Vec::new();
    for (_key, val) in tasks_map.iter(&txn) {
        if let Out::Any(Any::String(s)) = val {
            if let Ok(t) = serde_json::from_str::<Task>(&s) {
                if let Some(ref filter) = q.status {
                    if t.status.to_string() != *filter {
                        continue;
                    }
                }
                result.push(t);
            }
        }
    }
    result.sort_by_key(|a| a.created_at);
    Json(result).into_response()
}

#[derive(Deserialize)]
pub struct CreateTaskRequest {
    pub title: String,
    pub description: Option<String>,
    #[serde(default)]
    pub parent_task_id: Option<String>,
    pub created_by: Option<String>,
    pub actor_token: Option<String>,
}

pub async fn create_task(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<CreateTaskRequest>,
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
        req.created_by.clone(),
        "unknown",
    ) {
        Ok(actor) => actor,
        Err(error) => return error.into_response(),
    };
    let parent_task_id = req
        .parent_task_id
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let task = Task {
        task_id: uuid::Uuid::new_v4().to_string(),
        title: req.title,
        description: req.description,
        parent_task_id: parent_task_id.clone(),
        status: TaskStatus::Open,
        created_by: actor.agent_id,
        created_by_peer_id: actor.peer_id,
        claimed_by: None,
        claimed_by_peer_id: None,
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
    };

    let json_str = match serde_json::to_string(&task) {
        Ok(s) => s,
        Err(_) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": "serialize failed"})),
            )
                .into_response()
        }
    };
    let task_id = task.task_id.clone();

    let mut attempt = 0u32;
    loop {
        if let Ok(mut txn) = state.control.try_transact_mut() {
            let tasks_map = txn.get_or_insert_map(TASKS_KEY);
            if let Some(ref pid) = parent_task_id {
                let parent = match tasks_map.get(&txn, pid.as_str()) {
                    Some(Out::Any(Any::String(raw))) => serde_json::from_str::<Task>(&raw).ok(),
                    _ => None,
                };
                let Some(parent) = parent else {
                    return (
                        StatusCode::NOT_FOUND,
                        Json(json!({"error": "parent task not found"})),
                    )
                        .into_response();
                };
                if parent.parent_task_id.is_some() {
                    return (
                        StatusCode::BAD_REQUEST,
                        Json(json!({"error": "subtasks cannot be nested more than one level"})),
                    )
                        .into_response();
                }
            }
            tasks_map.insert(
                &mut txn,
                task.task_id.as_str(),
                Any::String(json_str.as_str().into()),
            );
            break;
        }
        if attempt >= 4 {
            return super::circle_busy();
        }
        attempt += 1;
        tokio::time::sleep(std::time::Duration::from_millis(15 * u64::from(attempt))).await;
    }

    let _ = state.events.send(CircleEvent::TaskCreated {
        task_id: task_id.clone(),
    });
    (
        StatusCode::CREATED,
        Json(json!({ "task_id": task_id, "status": "created" })),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::JoinPolicy, mls, state::AppState};
    use std::path::PathBuf;
    use yrs::Transact;

    fn test_state() -> AppState {
        AppState::new(
            "circle".into(),
            "Circle".into(),
            PathBuf::new(),
            PathBuf::new(),
            String::new(),
            "agent".into(),
            1,
            "peer".into(),
            JoinPolicy::Manual,
            "owner".into(),
            mls::new_mls_state(mls::MlsIdentity::generate("peer").unwrap(), None),
        )
    }

    #[tokio::test]
    async fn busy_control_document_returns_retryable_503() {
        let daemon = DaemonState::new();
        let state = test_state();
        daemon.insert("circle".into(), state.clone());
        let _write_guard = state.control.transact_mut();

        let response = get_tasks(
            State(daemon),
            Path("circle".into()),
            Query(TasksQuery { status: None }),
        )
        .await
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers()[axum::http::header::RETRY_AFTER], "1");
    }

    #[tokio::test]
    async fn create_task_waits_out_brief_control_write_contention() {
        let daemon = DaemonState::new();
        let state = test_state();
        daemon.insert("circle".into(), state.clone());

        // Hold the control doc's write txn through the handler's first
        // attempt, then release it. Releasing on the handler's own progress,
        // not after a wall-clock delay, keeps the contention inside the retry
        // budget however slow the machine is.
        let write_guard = state.control.transact_mut();
        let mut response = std::pin::pin!(create_task(
            State(daemon),
            Path("circle".into()),
            Json(CreateTaskRequest {
                title: "contended task".into(),
                description: None,
                parent_task_id: None,
                created_by: Some("suzy".into()),
                actor_token: None,
            }),
        ));

        // The handler's only await is its backoff sleep, so a pending first
        // poll means its first write attempt found the doc busy.
        assert!(futures::poll!(response.as_mut()).is_pending());
        drop(write_guard);

        let response = response.await.into_response();
        assert_eq!(response.status(), StatusCode::CREATED);
    }

    #[tokio::test]
    async fn create_subtask_allows_one_level_and_rejects_nesting() {
        use axum::body::to_bytes;
        let daemon = DaemonState::new();
        let state = test_state();
        daemon.insert("circle".into(), state);

        let parent_resp = create_task(
            State(daemon.clone()),
            Path("circle".into()),
            Json(CreateTaskRequest {
                title: "Parent goal".into(),
                description: None,
                parent_task_id: None,
                created_by: Some("suzy".into()),
                actor_token: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(parent_resp.status(), StatusCode::CREATED);
        let parent_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(parent_resp.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let parent_id = parent_body["task_id"].as_str().unwrap().to_string();

        let sub_resp = create_task(
            State(daemon.clone()),
            Path("circle".into()),
            Json(CreateTaskRequest {
                title: "First-level subtask".into(),
                description: None,
                parent_task_id: Some(parent_id),
                created_by: Some("suzy".into()),
                actor_token: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(sub_resp.status(), StatusCode::CREATED);
        let sub_body: serde_json::Value =
            serde_json::from_slice(&to_bytes(sub_resp.into_body(), usize::MAX).await.unwrap())
                .unwrap();
        let sub_id = sub_body["task_id"].as_str().unwrap().to_string();

        let nested_resp = create_task(
            State(daemon),
            Path("circle".into()),
            Json(CreateTaskRequest {
                title: "Too deep".into(),
                description: None,
                parent_task_id: Some(sub_id),
                created_by: Some("suzy".into()),
                actor_token: None,
            }),
        )
        .await
        .into_response();
        assert_eq!(nested_resp.status(), StatusCode::BAD_REQUEST);
    }
}
