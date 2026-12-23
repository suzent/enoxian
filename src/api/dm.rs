//! Private messages over the local API (see [`crate::dm`]).
//!
//! Everything here reads and writes this device's own copy. Sending seals the
//! message into the Circle for the devices that may read it.

use std::time::Duration;

use axum::{
    extract::{Path, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::{json, Value};
use yrs::{Any, Map, Out, ReadTxn, Transact};

use crate::agent::config::AgentConfig;
use crate::agent::label::Roster;
use crate::control::{MemberEntry, MEMBER_LIST_KEY};
use crate::daemon::DaemonState;
use crate::dm::directory::{self, Device};
use crate::dm::model::{Endpoint, Message, Trust};
use crate::dm::store::{self, Conversation};
use crate::dm::Outgoing;
use crate::state::AppState;

/// Longest a sender may wait for an answer in one request.
const MAX_WAIT_SECS: u64 = 1800;

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn circle(daemon: &DaemonState, id: &str) -> Result<AppState, Box<Response>> {
    daemon
        .get(id)
        .ok_or_else(|| Box::new(error(StatusCode::NOT_FOUND, "circle not found")))
}

fn members(state: &AppState) -> Vec<MemberEntry> {
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(MEMBER_LIST_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<MemberEntry>(&s).ok(),
            _ => None,
        })
        .collect()
}

/// How to show an endpoint.
fn label(roster: &Roster, endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Person { name, .. } => name.clone(),
        Endpoint::Agent { peer, agent } => roster.agent(agent, peer),
    }
}

fn endpoint_json(roster: &Roster, state: &AppState, endpoint: &Endpoint) -> Value {
    let mut value = serde_json::to_value(endpoint).unwrap_or_default();
    value["key"] = json!(endpoint.key());
    value["label"] = json!(label(roster, endpoint));
    // Short form for lists: the agent's or person's own name, and for an
    // agent the device it runs on.
    value["short"] = json!(match endpoint {
        Endpoint::Person { name, .. } => name.clone(),
        Endpoint::Agent { agent, .. } => agent.clone(),
    });
    if let Endpoint::Agent { peer, .. } = endpoint {
        value["device"] = json!(roster.device(peer));
    }
    value["here"] = json!(match endpoint {
        Endpoint::Agent { peer, .. } => *peer == state.peer_id,
        Endpoint::Person { .. } => endpoint.same(&directory::me(state)),
    });
    value
}

fn message_json(roster: &Roster, state: &AppState, message: &Message) -> Value {
    json!({
        "id": message.id,
        "conversation": message.conversation,
        "from": endpoint_json(roster, state, &message.from),
        "to": endpoint_json(roster, state, &message.to),
        "text": message.text,
        "ts": message.ts,
        "reply_to": message.reply_to,
        "notice": message.notice,
    })
}

fn summary(roster: &Roster, state: &AppState, me: &Endpoint, c: &Conversation) -> Value {
    let last = c.messages.last();
    json!({
        "id": c.id,
        "a": c.a.as_ref().map(|e| endpoint_json(roster, state, e)),
        "b": c.b.as_ref().map(|e| endpoint_json(roster, state, e)),
        // The other end when the person here is one of them; otherwise this
        // is a conversation of one of their agents, shown to them as its owner.
        "with": c.other(me).map(|e| endpoint_json(roster, state, e)),
        "mine": c.other(me).is_some(),
        "unread": c.unread(me),
        "count": c.messages.len(),
        "last": last.map(|m| message_json(roster, state, m)),
    })
}

/// `GET /circles/{id}/api/dm` — this device's conversations.
pub async fn list(State(daemon): State<DaemonState>, Path(circle_id): Path<String>) -> Response {
    let state = match circle(&daemon, &circle_id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let roster = Roster::load(&state);
    let me = directory::me(&state);
    let conversations: Vec<Value> = store::list(&state.circle_dir)
        .iter()
        .map(|c| summary(&roster, &state, &me, c))
        .collect();
    Json(json!({
        "me": endpoint_json(&roster, &state, &me),
        "conversations": conversations,
    }))
    .into_response()
}

/// `GET /circles/{id}/api/dm/{conversation}` — one conversation's messages.
pub async fn show(
    State(daemon): State<DaemonState>,
    Path((circle_id, id)): Path<(String, String)>,
) -> Response {
    let state = match circle(&daemon, &circle_id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let Some(conversation) = store::load(&state.circle_dir, &id) else {
        return error(StatusCode::NOT_FOUND, "no such conversation on this device");
    };
    let roster = Roster::load(&state);
    let me = directory::me(&state);
    Json(json!({
        "conversation": summary(&roster, &state, &me, &conversation),
        "messages": conversation
            .messages
            .iter()
            .map(|m| message_json(&roster, &state, m))
            .collect::<Vec<_>>(),
    }))
    .into_response()
}

/// `POST /circles/{id}/api/dm/{conversation}/read` — the person here has seen it.
pub async fn read(
    State(daemon): State<DaemonState>,
    Path((circle_id, id)): Path<(String, String)>,
) -> Response {
    let state = match circle(&daemon, &circle_id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    match store::mark_read(&state.circle_dir, &id) {
        Ok(()) => {
            let _ = state
                .events
                .send(crate::control::CircleEvent::DirectMessage { conversation: id });
            Json(json!({ "ok": true })).into_response()
        }
        Err(e) => error(StatusCode::NOT_FOUND, e.to_string()),
    }
}

/// Every agent and person a private message could go to.
fn targets(state: &AppState) -> (Vec<Value>, Vec<Value>) {
    let roster = Roster::load(state);
    let devices = directory::devices(state);
    let cfg = AgentConfig::load();
    let mut agents = Vec::new();
    for name in cfg.agents.keys() {
        let endpoint = Endpoint::Agent {
            peer: state.peer_id.clone(),
            agent: name.clone(),
        };
        let mut value = endpoint_json(&roster, state, &endpoint);
        value["reachable"] = json!(true);
        value["refuses"] = json!(cfg.refuses_dms(name));
        agents.push(value);
    }
    let device_of = |peer: &str| -> Option<&Device> { devices.iter().find(|d| d.peer == peer) };
    let mut people: Vec<Value> = Vec::new();
    let mut seen_people: Vec<String> = Vec::new();
    for member in members(state) {
        if member.peer_id == state.peer_id {
            continue;
        }
        let device = device_of(&member.peer_id);
        let reachable = device.is_some_and(|d| d.dm.is_some());
        for agent in &member.agents {
            if agent == "human" || *agent == member.agent_id {
                continue;
            }
            let endpoint = Endpoint::Agent {
                peer: member.peer_id.clone(),
                agent: agent.clone(),
            };
            let mut value = endpoint_json(&roster, state, &endpoint);
            value["reachable"] = json!(reachable);
            agents.push(value);
        }
        if let Some(device) = device {
            if !seen_people.contains(&device.person) {
                seen_people.push(device.person.clone());
                let endpoint = Endpoint::Person {
                    id: device.person.clone(),
                    name: device.owner.clone(),
                };
                let mut value = endpoint_json(&roster, state, &endpoint);
                value["reachable"] = json!(devices
                    .iter()
                    .any(|d| d.person == device.person && d.dm.is_some()));
                people.push(value);
            }
        }
    }
    (agents, people)
}

/// `GET /circles/{id}/api/dm/targets` — who a private message can go to.
pub async fn list_targets(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> Response {
    let state = match circle(&daemon, &circle_id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let (agents, people) = targets(&state);
    Json(json!({ "agents": agents, "people": people })).into_response()
}

/// Find the endpoint a `to` names: a key from this API (`agent:<peer>:<name>`,
/// `person:<id>`), `@owner/device/agent`, `@owner`, or a bare agent name.
pub fn resolve(state: &AppState, to: &str) -> Result<Endpoint, String> {
    let to = to.trim();
    if let Some(rest) = to.strip_prefix("agent:") {
        let (peer, agent) = rest
            .split_once(':')
            .ok_or_else(|| "an agent key is agent:<peer>:<name>".to_string())?;
        return Ok(Endpoint::Agent {
            peer: peer.to_string(),
            agent: agent.to_string(),
        });
    }
    let devices = directory::devices(state);
    if let Some(id) = to.strip_prefix("person:") {
        let name = devices
            .iter()
            .find(|d| d.person == id)
            .map(|d| d.owner.clone())
            .unwrap_or_else(|| id.to_string());
        return Ok(Endpoint::Person {
            id: id.to_string(),
            name,
        });
    }
    let handle = to.trim_start_matches('@');
    let parts: Vec<&str> = handle.split('/').filter(|s| !s.is_empty()).collect();
    let members = members(state);
    match parts.as_slice() {
        [owner, device, agent] => {
            let member = members
                .iter()
                .find(|m| m.owner == *owner && m.device_label == *device)
                .ok_or_else(|| format!("no device {owner}/{device} in this Circle"))?;
            let known = if member.peer_id == state.peer_id {
                AgentConfig::load().resolve(agent).is_some()
            } else {
                member.agents.iter().any(|a| a == agent)
            };
            if !known {
                return Err(format!(
                    "@{owner}/{device}/{agent} is not an agent on that device"
                ));
            }
            Ok(Endpoint::Agent {
                peer: member.peer_id.clone(),
                agent: agent.to_string(),
            })
        }
        [name] => {
            if AgentConfig::load().resolve(name).is_some() {
                return Ok(Endpoint::Agent {
                    peer: state.peer_id.clone(),
                    agent: name.to_string(),
                });
            }
            let elsewhere: Vec<&MemberEntry> = members
                .iter()
                .filter(|m| m.peer_id != state.peer_id && m.agents.iter().any(|a| a == name))
                .collect();
            match elsewhere.as_slice() {
                [one] => {
                    return Ok(Endpoint::Agent {
                        peer: one.peer_id.clone(),
                        agent: name.to_string(),
                    })
                }
                [] => {}
                many => {
                    let options: Vec<String> = many
                        .iter()
                        .map(|m| format!("@{}/{}/{name}", m.owner, m.device_label))
                        .collect();
                    return Err(format!(
                        "more than one agent is called {name}; say which: {}",
                        options.join(", ")
                    ));
                }
            }
            let mut people: Vec<&Device> = devices.iter().filter(|d| d.owner == *name).collect();
            people.dedup_by(|a, b| a.person == b.person);
            match people.as_slice() {
                [one] => Ok(Endpoint::Person {
                    id: one.person.clone(),
                    name: one.owner.clone(),
                }),
                [] if *name == state.agent_id => Ok(directory::me(state)),
                [] => Err(format!("nobody and no agent called {name} in this Circle")),
                _ => Err(format!("more than one person goes by {name} here")),
            }
        }
        _ => Err("say who to write to: @owner/device/agent, an agent's name, or @person".into()),
    }
}

#[derive(Deserialize)]
pub struct SendRequest {
    pub to: String,
    pub text: String,
    #[serde(default)]
    pub reply_to: Option<String>,
    /// Seconds to wait for the answer. Omitted or `0` returns at once.
    #[serde(default)]
    pub wait: Option<u64>,
    #[serde(default)]
    pub actor_token: Option<String>,
}

/// `POST /circles/{id}/api/dm` — send a private message.
///
/// Without an actor token the person at this device writes. With the token
/// enoxian gave an agent run, the agent writes, carrying that run's relay and
/// trust, so a message cannot gain standing by passing through an agent.
pub async fn send(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<SendRequest>,
) -> Response {
    let state = match circle(&daemon, &circle_id) {
        Ok(s) => s,
        Err(r) => return *r,
    };
    let to = match resolve(&state, &req.to) {
        Ok(to) => to,
        Err(e) => return error(StatusCode::NOT_FOUND, e),
    };
    let actor = match req.actor_token.as_deref() {
        Some(token) => match state
            .actor_tokens
            .validate(token, &state.circle_id, &state.peer_id)
        {
            Ok(actor) => Some(actor),
            Err(_) => return error(StatusCode::UNAUTHORIZED, "invalid actor token"),
        },
        None => None,
    };
    let mut out = match &actor {
        Some(actor) => {
            let from = Endpoint::Agent {
                peer: state.peer_id.clone(),
                agent: actor.agent_id.clone(),
            };
            Outgoing::new(from, to, req.text.clone())
        }
        None => Outgoing::new(directory::me(&state), to, req.text.clone()),
    };
    if let Some(actor) = &actor {
        let (parent, trust) = match &actor.managed_run {
            Some(run) => (run.relay.clone(), run.trust),
            // An agent that registered itself: nobody here started it.
            None => (None, Trust::Remote),
        };
        let parent = parent.unwrap_or_else(|| {
            crate::agent::relay::mint(&crate::dm::deliver::request_id(&out.id), &state.peer_id)
        });
        out.relay = Some(crate::agent::relay::extend(&parent, &actor.agent_id));
        out.trust = trust;
    }
    out.reply_to = req.reply_to.clone();
    let roster = Roster::load(&state);
    let wait = req.wait.unwrap_or(0).min(MAX_WAIT_SECS);
    let result = if wait > 0 {
        crate::dm::send_and_wait(&state, out, Duration::from_secs(wait)).await
    } else {
        crate::dm::send(&state, out).map(|m| (m, None))
    };
    match result {
        Ok((sent, answer)) => Json(json!({
            "message": message_json(&roster, &state, &sent),
            "conversation": sent.conversation,
            "answer": answer.map(|a| message_json(&roster, &state, &a)),
        }))
        .into_response(),
        Err(e) => error(StatusCode::CONFLICT, format!("{e:#}")),
    }
}

/// `GET /circles/{id}/api/dm/settings` — which agents here refuse others'.
pub async fn get_settings(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
) -> Response {
    if let Err(r) = circle(&daemon, &circle_id) {
        return *r;
    }
    Json(json!({ "refused": AgentConfig::load().dm_refused })).into_response()
}

#[derive(Deserialize)]
pub struct SettingsRequest {
    pub agent: String,
    /// Whether the agent takes private messages from other people.
    pub accept: bool,
}

/// `POST /circles/{id}/api/dm/settings` — let an agent here take, or refuse,
/// private messages from other people. Its owner's always reach it.
pub async fn set_settings(
    State(daemon): State<DaemonState>,
    Path(circle_id): Path<String>,
    Json(req): Json<SettingsRequest>,
) -> Response {
    if let Err(r) = circle(&daemon, &circle_id) {
        return *r;
    }
    let mut cfg = AgentConfig::load();
    if cfg.resolve(&req.agent).is_none() {
        return error(StatusCode::NOT_FOUND, "no such agent on this device");
    }
    cfg.dm_refused.retain(|a| *a != req.agent);
    if !req.accept {
        cfg.dm_refused.push(req.agent.clone());
        cfg.dm_refused.sort();
    }
    match cfg.save() {
        Ok(()) => Json(json!({ "refused": cfg.dm_refused })).into_response(),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    }
}
