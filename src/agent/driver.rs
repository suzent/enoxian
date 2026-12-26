//! Local execution layer: run a permitted agent in the workspace.
//!
//! Two drivers behind one entry point (`launch`):
//!
//! - **argv** — spawn the command with `{{task}}` substituted and wait. The
//!   agent touches the workspace directly; the ambient proposal engine captures
//!   the result. Universal fallback: the agent needs to know nothing about
//!   enoxian.
//! - **acp** — drive the agent over the Agent Client Protocol (`super::acp`).
//!   Gives a real prompt-turn lifecycle and, when the agent uses client fs
//!   methods, mediated per-write access.
//!
//! Every run has a durable change record and per-agent conversation lease.
//! Supported ACP writes carry operation evidence; unmediated writes remain
//! unattributed history. Conversation IDs are persisted before releasing the lease.

use super::acp::{agent_message_text, AcpSession, ClientHooks, PermissionDecision};
use super::config::{AgentCommand, Driver};
use crate::proposal::session::{LocalChangeSession, SessionMode};
use anyhow::{Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Where the run was initiated from — decides the session mode and, downstream,
/// the acceptance policy origin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Initiator {
    /// A local chat mention this device chose to react to (push policy), or a
    /// local `enox agent run`.
    Local,
    /// Another circle member's mention this device chose to react to.
    RemoteMember,
    /// An unaddressed turn this device volunteered for (engagement spec §2).
    /// Nobody asked, so whatever it writes is held for review rather than
    /// accepted outright.
    Ambient,
}

impl From<Initiator> for crate::dm::model::Trust {
    fn from(initiator: Initiator) -> Self {
        match initiator {
            Initiator::Local => Self::Local,
            Initiator::RemoteMember => Self::Remote,
            Initiator::Ambient => Self::Ambient,
        }
    }
}

/// Outcome of a launch.
#[derive(Debug, Clone)]
pub struct LaunchOutcome {
    pub session_id: String,
    pub mode: SessionMode,
    /// For ACP runs, the turn's stop reason; for argv, the process exit status.
    pub detail: String,
    /// The agent's streamed text reply, if any (ACP driver only). The caller
    /// posts this to chat so the mention reads like a conversation.
    pub reply: Option<String>,
    /// The ACP session id after this run (ACP driver only). Persist it so the
    /// next mention of this agent can resume the conversation.
    pub acp_session_id: Option<String>,
    /// Set when the turn was stopped rather than finished: by hand, or to let
    /// an addressed request for the same agent go first. Nothing is posted for
    /// a stopped turn, and its conversation is still kept, so the next turn
    /// picks up where this one stopped.
    pub stopped: Option<super::liveness::StopCause>,
    /// What the turn used, if the agent reported it (ACP driver only).
    pub usage: Option<super::usage::TurnUsage>,
}

/// Permission hook that defers every ACP permission request to a fixed policy
/// decision. This gates the agent's in-turn actions; filesystem changes it
/// makes are recorded afterward as accepted, revertible proposal history.
/// Segments the streamed assistant output into discrete messages. ACP streams
/// one assistant message as many `agent_message_chunk`s; a *different* kind of
/// update (a tool call, a user-message echo, a resumed-history user turn) marks
/// the boundary between messages. We keep each completed message separately so
/// the final reply is the agent's *last* message — its actual answer — not a
/// concatenation of every "let me look…" preamble and any replayed history.
#[derive(Default)]
struct ReplyBuf {
    /// Completed messages, in order.
    messages: Vec<String>,
    /// The message currently being streamed.
    current: String,
}

impl ReplyBuf {
    fn push_chunk(&mut self, text: &str) {
        self.current.push_str(text);
    }
    /// A non-agent-message update arrived — close the current message.
    fn boundary(&mut self) {
        let done = std::mem::take(&mut self.current);
        if !done.trim().is_empty() {
            self.messages.push(done);
        }
    }
    /// The reply to post: the last non-empty message (the agent's final answer).
    fn into_reply(mut self) -> Option<String> {
        self.boundary(); // flush any trailing in-progress message
        self.messages
            .into_iter()
            .rev()
            .find(|m| !m.trim().is_empty())
            .map(|m| m.trim().to_string())
    }
}

struct PolicyHooks {
    workspace: PathBuf,
    circle_dir: PathBuf,
    session: LocalChangeSession,
    coordination: Option<crate::state::AppState>,
    allow: bool,
    /// Segmented capture of the agent's streamed messages. `&self`-only trait,
    /// hence the shared mutable cell.
    reply: Arc<Mutex<ReplyBuf>>,
    /// When false, streamed text is ignored (during `session/load` history
    /// replay, before the current prompt turn).
    capturing: Arc<AtomicBool>,
    /// The agent's `usage_update` reports, split at the prompt.
    usage: Arc<Mutex<super::usage::Meter>>,
}

impl ClientHooks for PolicyHooks {
    fn on_spawn(&self, pid: u32) -> Result<()> {
        crate::proposal::runs::atomic_json(
            &self
                .circle_dir
                .join("managed_runs")
                .join(format!("{}.json", self.session.session_id)),
            &crate::proposal::runs::RunRecord {
                writes_consumed: false,
                session: self.session.clone(),
                owner_pid: std::process::id(),
                child_pid: Some(pid),
                interrupted: false,
            },
        )
    }
    fn run_id(&self) -> Option<&str> {
        Some(&self.session.session_id)
    }
    fn channel(&self) -> Option<&str> {
        self.session.channel.as_deref()
    }
    fn write_file(&self, path: &Path, content: &[u8]) -> Result<()> {
        use yrs::{ReadTxn, Transact};
        let _order = crate::proposal::evidence::WRITE_ORDER
            .lock()
            .map_err(|_| anyhow::anyhow!("write journal poisoned"))?;
        let annotate = |detail| {
            if let Some(state) = &self.coordination {
                if let Some(inbox) = state
                    .execution_inbox
                    .read()
                    .unwrap()
                    .as_ref()
                    .and_then(std::sync::Weak::upgrade)
                {
                    let _ = inbox.annotate_running(&self.session.session_id, detail);
                }
            }
        };
        let authorize = || {
            let txn = self
                .coordination
                .as_ref()
                .map(|state| state.control.try_transact())
                .transpose()
                .map_err(|_| anyhow::anyhow!("Circle busy; retry write"))?;
            if let (Some(state), Some(reader)) = (&self.coordination, &txn) {
                let rel = path
                    .strip_prefix(&self.workspace)?
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(log) = reader.get_array(crate::control::LOCK_LOG_KEY) {
                    if crate::control::arbitration::is_locked_by_other_run(
                        &log,
                        reader,
                        &rel,
                        self.session.actor_id.as_deref().unwrap_or(""),
                        &state.peer_id,
                        Some(&self.session.session_id),
                    ) {
                        drop(txn);
                        annotate(Some(format!("waiting for file lock: {rel}")));
                        anyhow::bail!("file locked by another agent or run: {rel}");
                    }
                }
            }
            Ok(txn)
        };
        drop(authorize()?);
        annotate(None);
        crate::proposal::evidence::write_ordered(
            &self.workspace,
            &self.circle_dir,
            &self.session,
            path,
            content,
            authorize,
        )
    }
    fn on_permission(&self, tool: &Value) -> PermissionDecision {
        tracing::info!("[agent] permission requested: {}", compact(tool));
        if self.allow {
            PermissionDecision::Allow
        } else {
            PermissionDecision::Deny
        }
    }
    fn on_update(&self, update: &Value) {
        // Usage is bookkeeping, not output: it neither ends the message being
        // streamed (it can arrive between two chunks of the final answer) nor
        // waits for capture, since a report replayed by `session/load` is the
        // baseline the turn's own cost is measured from.
        if let Some(report) = super::usage::parse(update) {
            if let Ok(mut meter) = self.usage.lock() {
                meter.observe(report, self.capturing.load(Ordering::Relaxed));
            }
            return;
        }
        if !self.capturing.load(Ordering::Relaxed) {
            return;
        }
        if let Some(text) = agent_message_text(update) {
            if let Ok(mut buf) = self.reply.lock() {
                buf.push_chunk(&text);
            }
        } else {
            // Any non-message update ends the current assistant message.
            if let Ok(mut buf) = self.reply.lock() {
                buf.boundary();
            }
            tracing::debug!(
                "[agent] session update: {:?}",
                crate::agent::acp::update_kind(update)
            );
        }
    }
}

/// One agent run request.
pub struct LaunchRequest<'a> {
    pub run_id: Option<&'a str>,
    pub trigger_id: Option<&'a str>,
    pub coordination: Option<crate::state::AppState>,
    pub agent_name: &'a str,
    pub cmd: &'a AgentCommand,
    /// The full prompt handed to the agent (task + any injected world context).
    pub task: &'a str,
    pub workspace: &'a Path,
    pub base_snapshot: &'a str,
    pub circle_id: &'a str,
    pub circle_dir: &'a Path,
    /// Token issued by this Circle's daemon for coordination CLI calls made
    /// from the managed process tree. It is never placed in the prompt.
    pub actor_token: Option<&'a str>,
    pub initiator: Initiator,
    /// Agents that relayed this work, innermost last; empty when a person
    /// asked directly. Recorded on the resulting proposal.
    pub relay_path: Vec<String>,
    /// Prior ACP session id to resume, if one is remembered for this agent.
    pub resume: Option<&'a str>,
    /// Chat lines the prompt left out because `resume` was expected to carry
    /// them. Used only when the resume fails; see `context::recovery_context`.
    pub withheld: &'a [String],
    /// Channel this turn belongs to; `None` is `#general`. Selects which of the
    /// agent's per-channel conversations is resumed and saved.
    pub channel: Option<&'a str>,
    /// The private conversation this turn answers (`crate::dm`), which keeps
    /// its own agent conversation apart from the room's. `None` for a room
    /// turn, which resumes the channel's.
    pub conversation: Option<&'a str>,
    /// Where the person's request sits in `task`, for agents that show their
    /// conversation; `None` sends the prompt as one block.
    pub shape: Option<super::acp::PromptShape>,
}

#[derive(Clone, Copy)]
struct ManagedActor<'a> {
    agent_id: &'a str,
    circle_id: &'a str,
    token: Option<&'a str>,
}

fn resumable_session<'a>(
    memory: Option<&'a super::memory::Record>,
    fallback: Option<&'a str>,
) -> Option<&'a str> {
    memory
        .map(|r| r.session_id.as_str())
        .filter(|id| !id.is_empty())
        .or(fallback.filter(|id| !id.is_empty()))
}

/// Launch a permitted agent, running the given task under a change session.
/// Returns once the agent finishes its work.
pub async fn launch(req: LaunchRequest<'_>) -> Result<LaunchOutcome> {
    launch_cancellable(req, &tokio_util::sync::CancellationToken::new()).await
}

pub async fn launch_cancellable(
    req: LaunchRequest<'_>,
    cancel: &tokio_util::sync::CancellationToken,
) -> Result<LaunchOutcome> {
    let mode = match req.initiator {
        // A managed run enoxian owns the process tree for → verified process.
        Initiator::Local | Initiator::RemoteMember => SessionMode::ManagedProcess,
        // Still a managed process, but one nobody asked for. The distinct mode
        // is what lets the proposal engine hold its writes for review.
        Initiator::Ambient => SessionMode::AmbientTriggered,
    };
    let mut session = LocalChangeSession::start(
        req.circle_id.to_string(),
        req.base_snapshot.to_string(),
        mode,
    );
    if let Some(id) = req.run_id {
        crate::proposal::validate_storage_id("run", id)?;
        session.session_id = id.into();
    }
    session.trigger_id = req.trigger_id.map(str::to_string);
    session.requested_agent = Some(req.agent_name.to_string());
    session.relay_path = req.relay_path.clone();
    session.channel = req.channel.map(str::to_string);
    session.actor_id = Some(req.agent_name.to_string());
    let mut lease = crate::proposal::runs::RunLease::acquire(req.circle_dir, session.clone())?;
    if let (Some(state), Some(token)) = (&req.coordination, req.actor_token) {
        state.actor_tokens.bind_run(token, &session.session_id);
    }
    // Listed from here until it returns, so it can be watched and stopped —
    // including while it waits for a device slot, which can take a while.
    let live = match (&req.coordination, req.run_id) {
        (Some(state), Some(run_id)) => Some(state.live_runs.register(
            run_id,
            req.agent_name,
            req.channel,
            req.initiator == Initiator::Ambient,
            chrono::Utc::now().timestamp(),
        )),
        _ => None,
    };
    let live_run = live.as_ref().map(|guard| guard.run().clone());
    let stopped_early = || {
        let cause = live_run.as_ref().and_then(|run| run.stop_cause());
        anyhow::Error::new(super::liveness::TurnStopped(
            cause.unwrap_or(super::liveness::StopCause::Requested),
        ))
    };
    let never = tokio_util::sync::CancellationToken::new();
    let stop_requested = live_run.as_ref().map_or(&never, |run| run.stop_token());
    let slots = crate::proposal::runs::device_slots_dir()?;
    let record = req
        .circle_dir
        .join("managed_runs")
        .join(format!("{}.json", session.session_id));
    let _device = tokio::select! {
        device = crate::proposal::runs::DeviceLease::acquire_cancellable(
            &slots,
            &record,
            super::config::AgentConfig::load().max_concurrent_runs,
            cancel,
            std::time::Duration::from_secs(30),
        ) => device?,
        // Stopped before it had a slot: no agent was started. Close the run
        // record as finished; dropping it open would record an interruption.
        _ = stop_requested.cancelled() => {
            lease.finish()?;
            return Err(stopped_early());
        }
    };
    tracing::info!(
        "[agent] launching `{}` ({:?}) session={} resume={:?} task_len={}",
        req.agent_name,
        req.cmd.driver,
        session.session_id,
        req.resume,
        req.task.len()
    );

    let run_dir = working_dir(req.workspace, req.cmd.working_dir.as_deref());
    let actor = ManagedActor {
        agent_id: req.agent_name,
        circle_id: req.circle_id,
        token: req.actor_token,
    };

    let memory_key = req.conversation.or(req.channel);
    let memory = super::memory::load(req.circle_dir, req.agent_name, memory_key);
    let resume = resumable_session(memory.as_ref(), req.resume);
    let stop = live_run
        .as_ref()
        .map(|run| run.stop_token().clone())
        .unwrap_or_default();
    let run_result = match req.cmd.driver {
        Driver::Argv => run_argv(req.cmd, req.task, &run_dir, actor, &mut lease, &stop)
            .await
            .map(|detail| (detail, None, None, None)),
        Driver::Acp => run_acp(
            req.cmd,
            req.initiator,
            req.trigger_id,
            req.task,
            &run_dir,
            resume,
            req.withheld,
            req.shape.as_ref(),
            actor,
            &mut lease,
            req.workspace,
            req.circle_dir,
            req.coordination.clone(),
            live_run.clone(),
        )
        .await
        .map(|r| (r.detail, r.reply, r.acp_session_id, r.usage)),
    };

    if let Ok((_, _, Some(sid), _)) = &run_result {
        super::memory::save_session(req.circle_dir, req.agent_name, memory_key, sid)?;
    }
    lease.finish()?;
    if let Some(state) = &req.coordination {
        if let Err(error) = crate::proposal::runs::release_finished_locks(state) {
            tracing::warn!("lock cleanup deferred: {error}");
        }
    }
    let stopped = live_run.as_ref().and_then(|run| run.stop_cause());
    let (detail, reply, acp_session_id, usage) = run_result?;
    Ok(LaunchOutcome {
        session_id: session.session_id,
        mode,
        detail,
        reply: if stopped.is_some() { None } else { reply },
        acp_session_id,
        stopped,
        usage,
    })
}

struct AcpRun {
    detail: String,
    reply: Option<String>,
    acp_session_id: Option<String>,
    usage: Option<super::usage::TurnUsage>,
}

struct ProcessTree(u32);
impl Drop for ProcessTree {
    fn drop(&mut self) {
        super::spawn::kill_tree(self.0);
    }
}

async fn run_argv(
    cmd: &AgentCommand,
    task: &str,
    run_dir: &Path,
    actor: ManagedActor<'_>,
    lease: &mut crate::proposal::runs::RunLease,
    stop: &tokio_util::sync::CancellationToken,
) -> Result<String> {
    let rendered = cmd.render(task);
    let (program, args) = rendered.split_first().context("empty agent command")?;
    let mut command = super::spawn::command(program, args);
    command.envs(&cmd.env);
    super::spawn::apply_actor_env(&mut command, actor.agent_id, actor.circle_id, actor.token);
    command.env("ENOXIAN_RUN_ID", &lease.record.session.session_id);
    if let Some(channel) = &lease.record.session.channel {
        command.env("ENOXIAN_CHANNEL", channel);
    }
    let mut child = command
        .current_dir(run_dir)
        .kill_on_drop(true)
        .spawn()
        .with_context(|| format!("failed to spawn agent `{program}`"))?;
    let _tree = ProcessTree(child.id().context("child PID missing")?);
    lease.child(_tree.0)?;
    // An argv agent has no protocol to be asked to stop through; stopping one
    // ends its process tree (`_tree` on return).
    let status = tokio::select! {
        status = child.wait() => status?,
        _ = stop.cancelled() => return Ok("stopped".into()),
    };
    anyhow::ensure!(status.success(), "agent `{program}` exited with {status}");
    Ok(format!("exit {status}"))
}

#[allow(clippy::too_many_arguments)] // Explicit per-run context stays scoped to this adapter.
async fn run_acp(
    cmd: &AgentCommand,
    initiator: Initiator,
    trigger_id: Option<&str>,
    task: &str,
    run_dir: &Path,
    resume: Option<&str>,
    withheld: &[String],
    shape: Option<&super::acp::PromptShape>,
    actor: ManagedActor<'_>,
    lease: &mut crate::proposal::runs::RunLease,
    workspace: &Path,
    circle_dir: &Path,
    coordination: Option<crate::state::AppState>,
    live: Option<std::sync::Arc<super::liveness::LiveRun>>,
) -> Result<AcpRun> {
    // Always allow the agent to act *within the workspace* — that is its job,
    // and enoxian captures whatever it writes as accepted proposal history.
    // Deny-at-tool-call would just make a mentioned agent unable to do anything.
    let reply = Arc::new(Mutex::new(ReplyBuf::default()));
    // Start with capture OFF so the history replayed during session/load is not
    // mistaken for the current reply. Turned on just before we prompt.
    let capturing = Arc::new(AtomicBool::new(false));
    let usage = live
        .as_ref()
        .map(|run| run.usage.clone())
        .unwrap_or_default();
    let hooks = PolicyHooks {
        coordination: coordination.clone(),
        workspace: workspace.canonicalize()?,
        circle_dir: circle_dir.to_path_buf(),
        session: lease.record.session.clone(),
        allow: true,
        reply: reply.clone(),
        capturing: capturing.clone(),
        usage: usage.clone(),
    };

    // No time limit on the turn. An unaddressed one that holds this agent's
    // conversation is stopped when an addressed request for the agent arrives
    // (`LiveRuns::preempt_ambient`), which is what the old limit was for.
    let stop = live
        .as_ref()
        .map(|run| run.stop_token().clone())
        .unwrap_or_default();

    // A stop during the handshake ends it there, rather than after it: the
    // handshake has its own limits, far longer than a stop should take.
    // Dropping the half-started session ends the agent's process tree.
    let started = tokio::select! {
        started = AcpSession::start(
            cmd,
            run_dir,
            hooks,
            resume,
            actor.agent_id,
            actor.circle_id,
            actor.token,
        ) => started,
        _ = stop.cancelled() => {
            return Ok(AcpRun {
                detail: "stop_reason=cancelled (before the agent finished starting)".into(),
                reply: None,
                acp_session_id: None,
                usage: None,
            });
        }
    };
    let mut acp = started.context("ACP handshake failed")?;
    // Kept for the agent's card, which shows what the agent says it runs.
    super::cards::record_reported(circle_dir, actor.agent_id, acp.reported());
    if let Some(run) = &live {
        acp.set_activity(run.activity.clone());
    }

    if let Some(pid) = acp.process_id() {
        lease.child(pid)?;
    }

    // Now capture only the reply to *this* prompt.
    capturing.store(true, Ordering::Relaxed);
    let prompt = if resume.is_some() && !acp.was_resumed() {
        match coordination.as_ref() {
            Some(state) => super::context::recover(state, actor.agent_id, lease.record.session.channel.as_deref(), withheld, task),
            None => format!("Previous ACP session could not be restored; private conversation memory is unavailable. Retrieve Circle chat if needed.\n\n{task}"),
        }
    } else {
        task.to_string()
    };
    // Replies already in the room when the turn starts were in front of the
    // agent as it wrote; only one that arrives meanwhile is news to it.
    let answered_at_start = match (&coordination, trigger_id) {
        (Some(state), Some(message_id)) => {
            super::reaction::answering_agents(state, message_id).len()
        }
        _ => 0,
    };
    let result = acp.prompt_shaped_until(&prompt, shape, &stop).await;
    if let Ok(turn) = &result {
        usage.lock().unwrap().add_tokens(turn.tokens);
    }
    // The reply is the agent's final message this turn (see ReplyBuf).
    let draft = std::mem::take(&mut *reply.lock().unwrap()).into_reply();

    // The room may have moved while the agent was writing. This is the last
    // moment it can be asked about that: the session is shut down on the next
    // line, and nothing downstream has anyone to ask. See
    // `docs/development/read-the-room.md` §2.
    let held = match result.as_ref().ok().and(draft.as_deref()) {
        // A stopped turn posts nothing, so there is no draft to hold.
        Some(text) if !stop.is_cancelled() => {
            hold_draft(
                &mut acp,
                &reply,
                &usage,
                initiator,
                trigger_id,
                coordination.as_ref(),
                text,
                answered_at_start,
                &stop,
            )
            .await
        }
        _ => None,
    };

    let acp_session_id = acp.session_id().map(str::to_string);
    let usage = usage.lock().unwrap().turn();
    // Recorded here rather than by the caller, so a turn that fails below is
    // still charged for what it spent; a stopped one or a PASS is recorded the
    // same way.
    if let (Some(state), Some(usage)) = (&coordination, &usage) {
        super::reaction::record_usage(state, &lease.record.session.session_id, usage.clone());
    }
    if let Some(state) = &coordination {
        let stop_reason = match &result {
            Ok(turn) => turn.stop_reason.clone(),
            Err(_) if stop.is_cancelled() => "cancelled".into(),
            Err(_) => "error".into(),
        };
        let _ = state.events.send(crate::control::CircleEvent::TurnEnd {
            agent_id: actor.agent_id.to_string(),
            run_id: lease.record.session.session_id.clone(),
            stop_reason,
            usage: usage.clone(),
        });
    }
    acp.shutdown().await;
    let turn = match result {
        // Stopped, and killed for not winding down in time. Still a stop: the
        // conversation is kept so whoever goes next can resume it.
        Err(error) if stop.is_cancelled() => super::acp::TurnResult {
            stop_reason: format!("cancelled ({error})"),
            tokens: None,
        },
        result => result.context("ACP prompt turn failed")?,
    };

    let (posted, outcome) = match held {
        // Withdrawing is reported as a pass, because to the room it is one: the
        // existing PASS path suppresses the post, advances the seen-mark, and
        // shows "considered and passed" rather than silence. Which of the two
        // it was stays in `detail`, which is what the choice distribution is
        // counted from — see read-the-room.md §2.3.
        Some(super::ambient::Held::Withdrawn) => (
            Some(super::ambient::PASS_TOKEN.to_string()),
            " hold=withdrawn",
        ),
        Some(super::ambient::Held::Unchanged) => (draft, " hold=unchanged"),
        Some(super::ambient::Held::Revised(text)) => (Some(text), " hold=revised"),
        None => (draft, ""),
    };
    Ok(AcpRun {
        detail: format!("stop_reason={}{outcome}", turn.stop_reason),
        reply: posted,
        acp_session_id,
        usage,
    })
}

/// Ask the agent what to do with a draft the room has overtaken.
///
/// `None` when no hold applies, which is the overwhelmingly common case: the
/// turn was addressed, nothing answered the message, or the draft was already a
/// decline. One hold per turn — a second would let a busy room livelock a
/// conversational aside on rewrite → hold → rewrite, and chasing a room that
/// keeps moving is not worth the budget.
#[allow(clippy::too_many_arguments)]
async fn hold_draft<H: super::acp::ClientHooks>(
    acp: &mut AcpSession<H>,
    reply: &Arc<Mutex<ReplyBuf>>,
    usage: &Arc<Mutex<super::usage::Meter>>,
    initiator: Initiator,
    trigger_id: Option<&str>,
    coordination: Option<&crate::state::AppState>,
    draft: &str,
    answered_at_start: usize,
    stop: &tokio_util::sync::CancellationToken,
) -> Option<super::ambient::Held> {
    // Addressed work is exempt: naming an agent means you are owed its answer,
    // whatever anyone else said in the meantime.
    if initiator != Initiator::Ambient || super::ambient::is_pass(draft) {
        return None;
    }
    let (state, message_id) = (coordination?, trigger_id?);
    // Usually nothing had answered when the turn started — the queue refuses a
    // turn whose message was already answered — but a turn asked to check an
    // answer starts with one in front of it. Only an answer that arrived while
    // this agent was writing is a reason to hold its draft.
    let answers = super::reaction::answering_agents(state, message_id);
    if answers.len() <= answered_at_start {
        return None;
    }
    tracing::info!(
        "[agent] holding draft: {} answered {message_id} first",
        answers
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    );
    match acp
        .prompt_until(&super::ambient::hold_instruction(&answers), stop)
        .await
    {
        Ok(turn) => Some({
            // The hold is part of the turn, and so is what it cost.
            usage.lock().unwrap().add_tokens(turn.tokens);
            super::ambient::hold_decision(
                &std::mem::take(&mut *reply.lock().unwrap())
                    .into_reply()
                    .unwrap_or_default(),
            )
        }),
        // A failed hold must not swallow a reply the agent already wrote.
        Err(error) => {
            tracing::debug!("[agent] hold turn failed, posting the draft: {error}");
            None
        }
    }
}

pub(super) fn working_dir(workspace: &Path, rel: Option<&str>) -> PathBuf {
    match rel {
        Some(r) if !r.is_empty() => workspace.join(r),
        _ => workspace.to_path_buf(),
    }
}

fn compact(v: &Value) -> String {
    serde_json::to_string(v).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_is_final_message_not_concatenation() {
        let mut buf = ReplyBuf::default();
        // A greeting message (streamed as chunks), then a boundary, then the
        // real answer. The reply must be the answer, not "greeting...answer".
        buf.push_chunk("Hello! ");
        buf.push_chunk("What can I do for you?");
        buf.boundary(); // e.g. a tool call happened
        buf.push_chunk("Done — I created ");
        buf.push_chunk("test.txt.");
        assert_eq!(
            buf.into_reply().as_deref(),
            Some("Done — I created test.txt.")
        );
    }

    #[test]
    fn single_message_survives() {
        let mut buf = ReplyBuf::default();
        buf.push_chunk("just one message");
        assert_eq!(buf.into_reply().as_deref(), Some("just one message"));
    }

    #[test]
    fn empty_trailing_messages_ignored() {
        let mut buf = ReplyBuf::default();
        buf.push_chunk("the answer");
        buf.boundary();
        buf.push_chunk("   "); // whitespace-only trailing message
        assert_eq!(buf.into_reply().as_deref(), Some("the answer"));
    }

    #[test]
    fn no_output_is_none() {
        assert_eq!(ReplyBuf::default().into_reply(), None);
    }
    #[test]
    fn seen_only_memory_does_not_attempt_an_empty_resume() {
        let dir = tempfile::tempdir().unwrap();
        super::super::memory::save_seen(dir.path(), "a", None, "message", Vec::new()).unwrap();
        let memory = super::super::memory::load(dir.path(), "a", None).unwrap();
        assert_eq!(resumable_session(Some(&memory), Some("")), None);
        assert_eq!(
            resumable_session(Some(&memory), Some("fallback")),
            Some("fallback")
        );
    }

    /// A usage report in the middle of the answer is recorded, and does not
    /// cut the answer in two: the reply is the agent's last message, so a
    /// report treated as a message boundary would post only "wer".
    #[tokio::test]
    async fn usage_is_recorded_and_does_not_split_the_reply() {
        let dir = tempfile::tempdir().unwrap();
        let cmd: AgentCommand = serde_json::from_value(serde_json::json!({
            "command": super::super::acp::tests::fake_agent_command(),
            "driver": "acp",
        }))
        .unwrap();
        let agent = "fake-acp:metered";
        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            launch(LaunchRequest {
                run_id: None,
                trigger_id: None,
                coordination: None,
                agent_name: agent,
                cmd: &cmd,
                task: "ask",
                workspace: dir.path(),
                base_snapshot: "",
                circle_id: "c1",
                circle_dir: dir.path(),
                actor_token: None,
                relay_path: vec![],
                initiator: Initiator::Local,
                resume: None,
                withheld: &[],
                channel: None,
                conversation: None,
                shape: None,
            }),
        )
        .await
        .expect("the turn ends")
        .unwrap();

        assert_eq!(outcome.reply.as_deref(), Some("the answer"));
        let usage = outcome.usage.expect("the agent reported usage");
        assert_eq!((usage.context_used, usage.context_size), (41_000, 200_000));
        // Nothing was reported before the prompt, so all of it is this turn's.
        let usd = super::super::usage::Cost {
            amount: 0.03,
            currency: "USD".into(),
        };
        assert_eq!(usage.cost, Some(usd));
        assert_eq!(usage.tokens.map(|t| t.total), Some(31_524));
    }

    /// A turn that fails after spending is still charged for it: the error
    /// leaves no outcome to carry the usage, so the driver records it itself.
    #[tokio::test]
    async fn a_failed_turn_keeps_what_it_spent() {
        use super::super::inbox::{Inbox, Status};
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::AppState::new(
            "c1".into(),
            "circle".into(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            String::new(),
            "label".into(),
            1,
            "peer".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("peer").unwrap(), None),
        );
        let inbox = Arc::new(Inbox::open(dir.path(), 100).unwrap());
        *state.execution_inbox.write().unwrap() = Some(Arc::downgrade(&inbox));
        inbox
            .admit(
                super::super::inbox::tests::request("m", "fake-acp:metered-fail"),
                20,
                100,
            )
            .unwrap();
        let run_id = inbox.entries()[0].run_id.clone();
        inbox
            .transition(&run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        let cmd: AgentCommand = serde_json::from_value(serde_json::json!({
            "command": super::super::acp::tests::fake_agent_command(),
            "driver": "acp",
        }))
        .unwrap();

        let result = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            launch(LaunchRequest {
                run_id: Some(&run_id),
                trigger_id: None,
                coordination: Some(state.clone()),
                agent_name: "fake-acp:metered-fail",
                cmd: &cmd,
                task: "ask",
                workspace: dir.path(),
                base_snapshot: "",
                circle_id: "c1",
                circle_dir: dir.path(),
                actor_token: None,
                relay_path: vec![],
                initiator: Initiator::Local,
                resume: None,
                withheld: &[],
                channel: None,
                conversation: None,
                shape: None,
            }),
        )
        .await
        .expect("the turn ends");

        assert!(result.is_err(), "the turn failed");
        let cost = inbox.entries()[0].usage.clone().and_then(|u| u.cost);
        assert_eq!(cost.map(|c| c.amount), Some(0.8));
    }

    /// End to end through the driver, against the fake ACP agent: a turn
    /// stopped mid-tool-call comes back stopped — not failed, nothing to post —
    /// and keeps its conversation id, so the turn that stopped it can resume.
    #[tokio::test]
    async fn a_stopped_turn_posts_nothing_and_keeps_its_conversation() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::AppState::new(
            "c1".into(),
            "circle".into(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            String::new(),
            "label".into(),
            1,
            "peer".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("peer").unwrap(), None),
        );
        let cmd: AgentCommand = serde_json::from_value(serde_json::json!({
            "command": super::super::acp::tests::fake_agent_command(),
            "driver": "acp",
        }))
        .unwrap();
        let agent = "fake-acp:cooperative";
        let run_id = uuid::Uuid::new_v4().to_string();
        let stopper = {
            let run_id = run_id.clone();
            let runs = state.live_runs.clone();
            tokio::spawn(async move {
                loop {
                    if let Some(run) = runs.get(&run_id) {
                        if !run.activity.lock().unwrap().open_tools.is_empty() {
                            run.request_stop(super::super::liveness::StopCause::Preempted);
                            return;
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
        };

        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            launch(LaunchRequest {
                run_id: Some(&run_id),
                trigger_id: None,
                coordination: Some(state.clone()),
                agent_name: agent,
                cmd: &cmd,
                task: "build it",
                workspace: dir.path(),
                base_snapshot: "",
                circle_id: "c1",
                circle_dir: dir.path(),
                actor_token: None,
                relay_path: vec![],
                initiator: Initiator::Ambient,
                resume: None,
                withheld: &[],
                channel: None,
                conversation: None,
                shape: None,
            }),
        )
        .await
        .expect("the stop ends the turn")
        .unwrap();

        stopper.await.unwrap();
        assert_eq!(
            outcome.stopped,
            Some(super::super::liveness::StopCause::Preempted)
        );
        assert_eq!(outcome.reply, None);
        assert_eq!(outcome.acp_session_id.as_deref(), Some("fake-session"));
        assert!(outcome.detail.contains("cancelled"), "{}", outcome.detail);
        assert!(state.live_runs.get(&run_id).is_none(), "no longer listed");
        let memory = super::super::memory::load(dir.path(), agent, None).unwrap();
        assert_eq!(memory.session_id, "fake-session");
    }

    /// A stop while the agent is still starting ends the run there — not after
    /// the handshake's own 45-second limit — and ends it as stopped, not as a
    /// failed handshake.
    #[tokio::test]
    async fn a_stop_during_the_handshake_ends_the_run_as_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let state = crate::state::AppState::new(
            "c1".into(),
            "circle".into(),
            dir.path().to_path_buf(),
            dir.path().to_path_buf(),
            String::new(),
            "label".into(),
            1,
            "peer".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(crate::mls::MlsIdentity::generate("peer").unwrap(), None),
        );
        let cmd: AgentCommand = serde_json::from_value(serde_json::json!({
            "command": super::super::acp::tests::fake_agent_command(),
            "driver": "acp",
        }))
        .unwrap();
        let run_id = uuid::Uuid::new_v4().to_string();
        // Stop once the agent's process is running, so the stop lands in the
        // handshake rather than before a slot is taken.
        let stopper = {
            let (runs, run_id) = (state.live_runs.clone(), run_id.clone());
            let record = dir
                .path()
                .join("managed_runs")
                .join(format!("{run_id}.json"));
            tokio::spawn(async move {
                loop {
                    let spawned = std::fs::read(&record)
                        .ok()
                        .and_then(|raw| serde_json::from_slice::<serde_json::Value>(&raw).ok())
                        .is_some_and(|r| !r["child_pid"].is_null());
                    if let (true, Some(run)) = (spawned, runs.get(&run_id)) {
                        run.request_stop(super::super::liveness::StopCause::Requested);
                        return;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            })
        };
        let started = std::time::Instant::now();

        let outcome = tokio::time::timeout(
            std::time::Duration::from_secs(60),
            launch(LaunchRequest {
                run_id: Some(&run_id),
                trigger_id: None,
                coordination: Some(state.clone()),
                agent_name: "fake-acp:mute",
                cmd: &cmd,
                task: "build it",
                workspace: dir.path(),
                base_snapshot: "",
                circle_id: "c1",
                circle_dir: dir.path(),
                actor_token: None,
                relay_path: vec![],
                initiator: Initiator::Local,
                resume: None,
                withheld: &[],
                channel: None,
                conversation: None,
                shape: None,
            }),
        )
        .await
        .expect("the stop ends the run")
        .expect("a stopped handshake is not a failed one");

        stopper.await.unwrap();
        assert_eq!(
            outcome.stopped,
            Some(super::super::liveness::StopCause::Requested)
        );
        assert!(
            outcome
                .detail
                .contains("before the agent finished starting"),
            "{}",
            outcome.detail
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(40),
            "waited out the handshake: {:?}",
            started.elapsed()
        );
    }
}
