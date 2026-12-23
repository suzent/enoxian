//! Recipient-local durable execution inbox. Admission is not completion.
//!
//! Records are committed before acknowledgement or launch. Pending work survives
//! restart; running work becomes interrupted. An addressed run cut off by a
//! restart is resumed once while it is fresh (see [`RESUME_WITHIN_SECS`]);
//! anything else that was running is never automatically replayed.
//! The persisted activation timestamp prevents migration from replaying old chat.

use crate::control::{ChatMessage, Relay};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex,
    },
};

/// Requests one agent may have waiting, unless `max_queued_per_agent` in
/// agents.toml says otherwise.
pub const MAX_PENDING_PER_AGENT: usize = 4;
pub const MAX_PENDING_PER_CIRCLE: usize = 64;
pub const MAX_PENDING_PER_DEVICE: usize = 256;
static PENDING: std::sync::LazyLock<Mutex<BTreeMap<PathBuf, usize>>> =
    std::sync::LazyLock::new(|| Mutex::new(BTreeMap::new()));
fn pending_count(s: &Snapshot) -> usize {
    s.entries
        .iter()
        .filter(|e| e.status == Status::Pending)
        .count()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    pub agent: String,
    pub mention_key: String,
    pub message: ChatMessage,
    pub task: String,
    pub relay: Option<Relay>,
    pub implicit: bool,
    pub ambient: bool,
    /// Every agent offered this same message, when `ambient`. Recorded at
    /// selection rather than recomputed at launch: it is a fact about what this
    /// device decided, and config can change while the turn sits in the queue.
    /// Empty on an addressed turn and on entries written before this existed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub co_listeners: Vec<String>,
    /// What the warden asked of this turn, when it chose the listener. `None`
    /// for an addressed turn and for one rotation chose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warden: Option<super::warden::Assignment>,
    /// Set when a private message woke this turn: whom to answer, and with
    /// what trust (see [`crate::dm`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm: Option<crate::dm::model::Turn>,
}

impl Request {
    fn key(&self) -> String {
        // JSON tuple encoding avoids separator collisions. This inbox is local
        // to one device/Circle, so aliases naming one agent share a recipient.
        serde_json::to_string(&(&self.message.id, &self.agent)).unwrap()
    }

    pub fn delegated(&self) -> bool {
        !self.implicit
            && !self.ambient
            && self.relay.as_ref().and_then(super::relay::poster).is_some()
    }

    /// Woken by something an agent posted, by mention or through the warden.
    ///
    /// These spend their cascade's budget, which is what ends a conversation
    /// agents keep going among themselves: every such turn is charged to the
    /// human message at its root, whatever path or fan-out got it there.
    pub fn relayed(&self) -> bool {
        !self.implicit && self.relay.as_ref().and_then(super::relay::poster).is_some()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Pending,
    Running,
    Completed,
    Failed,
    Cancelled,
    Expired,
    Interrupted,
    LegacySuppressed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub run_id: String,
    pub request: Request,
    pub status: Status,
    pub detail: Option<String>,
    pub admitted_at: i64,
    pub updated_at: i64,
    /// What the attempt used, if its agent reported it. This device's own
    /// account: shown in its activity panel, never published with the receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<super::usage::TurnUsage>,
    /// What the agent answered, for a private delivery only: that answer goes
    /// back to whoever delivered it rather than to the room, so this is where
    /// it lives. Local like `usage`, and never published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<String>,
    /// The run a daemon restart cut off, when this attempt picks it up again.
    /// Its turn is told so, and it is never itself resumed a second time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumes: Option<String>,
}

/// How recently a cut-off run must have started for a restart to resume it.
///
/// A daemon restarted for an update is back within seconds, and whoever asked
/// is still waiting. One that was down for an hour is not resuming anything:
/// the room has moved on, and doing the work then would surprise it.
pub const RESUME_WITHIN_SECS: i64 = 15 * 60;

/// May a run the restart cut off be picked up again by itself?
///
/// Only an addressed one: someone asked for it and is owed an answer. An
/// unaddressed turn is the drain's to offer again (see `drain_ambient`), and
/// a private delivery's caller went with the daemon that took it. Once only,
/// and only while it is fresh.
fn resumable(entry: &Entry, now: i64) -> bool {
    !entry.request.ambient
        && entry.resumes.is_none()
        && !super::private::is_private(&entry.request.message.id)
        && now - entry.updated_at <= RESUME_WITHIN_SECS
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    version: u32,
    /// When this device first took ownership of the inbox here.
    ///
    /// Reported to the UI and used to explain what the execution panel is
    /// showing. **Not** an admission gate any more: comparing it against a
    /// message's `ts` compared this device's clock with the author's, which
    /// dropped a slow peer's mentions here for good. The boundary is now the
    /// set of messages present at activation — see
    /// [`crate::agent::ledger::AmbientLedger::predates_activation`].
    pub activated_at: i64,
    // In admission order; terminal entries retain dedup evidence.
    pub entries: Vec<Entry>,
    charges: BTreeMap<String, u8>,
}

pub struct Inbox {
    _owner: std::fs::File,
    path: PathBuf,
    snapshot: Mutex<Snapshot>,
    healthy: AtomicBool,
    /// The per-agent queue length, from this device's agents.toml. Set by
    /// whoever admits, since the file is re-read per request.
    per_agent: AtomicUsize,
    /// Addressed requests this open found cut off by a restart and did not
    /// resume, for the reaction loop to say so in the room once.
    unresumed: Mutex<Vec<Request>>,
}

pub enum Admission {
    Duplicate,
    Rejected(Entry),
    Accepted { entry: Entry, displaced: Vec<Entry> },
}

/// Which entries a queue limit counts.
type Queue<'a> = dyn Fn(&Entry) -> bool + 'a;

/// The pending entry in `queue` that gives way when it is full.
///
/// Unaddressed requests go first, oldest first: nobody asked for them, and an
/// addressed request is owed its turn. Only a queue holding nothing but
/// addressed requests displaces the oldest of those — and only for another
/// addressed request. `None` means the incoming unaddressed request is the one
/// to refuse.
fn make_room(
    entries: &[Entry],
    queue: &dyn Fn(&Entry) -> bool,
    incoming_ambient: bool,
) -> Option<usize> {
    let pending = |e: &Entry| e.status == Status::Pending && queue(e);
    entries
        .iter()
        .position(|e| pending(e) && e.request.ambient)
        .or_else(|| {
            (!incoming_ambient)
                .then(|| entries.iter().position(pending))
                .flatten()
        })
}

/// Take the exclusive owner lock, waiting out a departing owner's fork window.
///
/// `flock` belongs to the open file description, not the fd, so a child forked
/// between the owner's open and that child's `exec` keeps the lock alive after
/// the owner closes its own fd. `O_CLOEXEC` clears the fd at `exec`, but the
/// window before it is real, and this daemon forks constantly to launch agents,
/// so a restart can lose the race against its own predecessor's release. A
/// genuine second owner instead holds the lock for its whole lifetime, so only
/// this sub-millisecond window is worth waiting out before reporting a conflict.
///
/// The wait is synchronous, so callers on an async runtime must reach it through
/// `spawn_blocking` rather than holding a worker for up to a second.
fn take_ownership(owner: &std::fs::File) -> Result<()> {
    const ATTEMPTS: u32 = 100;
    const PAUSE: std::time::Duration = std::time::Duration::from_millis(10);
    for remaining in (0..ATTEMPTS).rev() {
        match owner.try_lock() {
            Ok(()) => return Ok(()),
            Err(std::fs::TryLockError::WouldBlock) if remaining > 0 => std::thread::sleep(PAUSE),
            Err(error) => {
                return Err(anyhow::Error::new(error)
                    .context("execution inbox already has an active owner"))
            }
        }
    }
    unreachable!("the final attempt either takes the lock or reports the conflict")
}

impl Inbox {
    pub fn path(circle_dir: &Path) -> PathBuf {
        circle_dir.join("execution_inbox.json")
    }

    pub fn read(circle_dir: &Path) -> Result<Option<Snapshot>> {
        match std::fs::read(Self::path(circle_dir)) {
            Ok(bytes) => {
                let mut snapshot: Snapshot =
                    serde_json::from_slice(&bytes).context("invalid execution inbox")?;
                if snapshot.version != 1 {
                    bail!("unsupported execution inbox version {}", snapshot.version);
                }
                // Earlier imports mistook an internal dedup marker for an
                // agent name. Repair metadata without replaying old observations.
                for entry in &mut snapshot.entries {
                    if let Some(agent) = entry.request.agent.strip_prefix("~ambient:") {
                        entry.request.agent = agent.to_string();
                        entry.request.ambient = true;
                        if entry.status == Status::Pending {
                            entry.status = Status::Cancelled;
                            entry.detail = Some(
                                "Older listening request; send a new message to ask again".into(),
                            );
                        }
                    }
                }
                Ok(Some(snapshot))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Called once by the owning reaction loop, never by read-only API callers.
    pub fn open(circle_dir: &Path, now: i64) -> Result<Self> {
        std::fs::create_dir_all(circle_dir)?;
        let owner = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(circle_dir.join("execution_inbox.lock"))?;
        take_ownership(&owner)?;
        let mut snapshot = Self::read(circle_dir)?.unwrap_or(Snapshot {
            version: 1,
            activated_at: now - 2,
            entries: Vec::new(),
            charges: BTreeMap::new(),
        });
        let mut resumed = Vec::new();
        let mut unresumed = Vec::new();
        for entry in &mut snapshot.entries {
            if entry.status == Status::Running && resumable(entry, now) {
                let mut again = entry.clone();
                again.run_id = uuid::Uuid::new_v4().to_string();
                again.status = Status::Pending;
                again.detail = Some(format!(
                    "resumed after the daemon restarted during {}",
                    entry.run_id
                ));
                again.admitted_at = now;
                again.updated_at = now;
                again.usage = None;
                again.resumes = Some(entry.run_id.clone());
                entry.status = Status::Interrupted;
                entry.detail = Some(format!(
                    "daemon restarted during execution; resumed as {}",
                    again.run_id
                ));
                entry.updated_at = now;
                // Not charged to the relay again: it is the same turn, which
                // was charged when it was admitted.
                resumed.push(again);
                continue;
            }
            // Said in the room, so never a private delivery: the room must not
            // learn one happened.
            if entry.status == Status::Running
                && !entry.request.ambient
                && !super::private::is_private(&entry.request.message.id)
            {
                unresumed.push(entry.request.clone());
            }
            let change = match entry.status {
                Status::Running => Some((
                    Status::Interrupted,
                    "daemon restarted during execution; not resumed",
                )),
                Status::Pending if entry.request.ambient => {
                    Some((Status::Expired, "ambient observation expired on restart"))
                }
                _ => None,
            };
            if let Some((status, detail)) = change {
                entry.status = status;
                entry.detail = Some(detail.into());
                entry.updated_at = now;
            }
        }
        snapshot.entries.extend(resumed);
        let inbox = Self {
            _owner: owner,
            path: Self::path(circle_dir),
            snapshot: Mutex::new(snapshot.clone()),
            healthy: AtomicBool::new(true),
            per_agent: AtomicUsize::new(MAX_PENDING_PER_AGENT),
            unresumed: Mutex::new(unresumed),
        };
        let mut aggregate = PENDING.lock().unwrap();
        let available = MAX_PENDING_PER_DEVICE.saturating_sub(aggregate.values().sum());
        // Within this Circle, keep addressed requests over unaddressed ones,
        // then oldest first. Only within it: Circles recover one at a time, and
        // this one gets whatever the ones opened before it left of the device
        // limit, so this is not an ordering across the device.
        let mut pending: Vec<usize> = (0..snapshot.entries.len())
            .filter(|&i| snapshot.entries[i].status == Status::Pending)
            .collect();
        pending.sort_by_key(|&i| (snapshot.entries[i].request.ambient, i));
        for &i in pending.iter().skip(available) {
            let entry = &mut snapshot.entries[i];
            entry.status = Status::Expired;
            entry.detail = Some("device queue capacity exceeded during recovery".into());
            entry.updated_at = now;
        }
        if let Err(error) = inbox.persist(&snapshot) {
            drop(aggregate);
            return Err(error);
        }
        *inbox.snapshot.lock().unwrap() = snapshot.clone();
        aggregate.insert(inbox.path.clone(), pending_count(&snapshot));
        drop(aggregate);
        Ok(inbox)
    }

    /// The addressed requests a restart cut off and this open did not resume.
    /// Handed out once: whoever takes them reports them.
    pub fn take_unresumed(&self) -> Vec<Request> {
        std::mem::take(&mut self.unresumed.lock().unwrap())
    }

    pub fn activated_at(&self) -> i64 {
        self.snapshot.lock().unwrap().activated_at
    }
    pub fn entries(&self) -> Vec<Entry> {
        self.snapshot.lock().unwrap().entries.clone()
    }
    pub fn contains(&self, request: &Request) -> bool {
        self.snapshot
            .lock()
            .unwrap()
            .entries
            .iter()
            .any(|e| e.request.key() == request.key())
    }

    /// Explicit retries create a new attempt; the old outcome remains visible.
    pub fn retry(&self, run_id: &str, max: u8, now: i64) -> Result<Entry> {
        let mut aggregate = PENDING.lock().unwrap();
        anyhow::ensure!(
            aggregate.values().sum::<usize>() < MAX_PENDING_PER_DEVICE,
            "device queue full"
        );
        let mut current = self.snapshot.lock().unwrap();
        let old = current
            .entries
            .iter()
            .find(|e| e.run_id == run_id)
            .context("unknown run")?;
        anyhow::ensure!(
            !(old.status == Status::LegacySuppressed && old.request.ambient),
            "older listening requests cannot be replayed; send a new message instead"
        );
        anyhow::ensure!(
            matches!(
                old.status,
                Status::Failed
                    | Status::Interrupted
                    | Status::Expired
                    | Status::Cancelled
                    | Status::LegacySuppressed
            ),
            "only unsuccessful terminal runs can be retried"
        );
        anyhow::ensure!(
            !current
                .entries
                .iter()
                .any(|e| e.request.key() == old.request.key()
                    && matches!(e.status, Status::Pending | Status::Running)),
            "a retry is already pending or running"
        );
        anyhow::ensure!(
            current
                .entries
                .iter()
                .filter(|e| e.status == Status::Pending && e.request.agent == old.request.agent)
                .count()
                < self.per_agent_limit(),
            "agent queue full"
        );
        anyhow::ensure!(
            current
                .entries
                .iter()
                .filter(|e| e.status == Status::Pending)
                .count()
                < MAX_PENDING_PER_CIRCLE,
            "Circle queue full"
        );
        let mut entry = old.clone();
        entry.run_id = uuid::Uuid::new_v4().to_string();
        entry.status = Status::Pending;
        entry.detail = Some(format!("explicit retry of {run_id}"));
        entry.admitted_at = now;
        entry.updated_at = now;
        entry.usage = None;
        let mut next = current.clone();
        if entry.request.relayed() {
            let relay = entry.request.relay.as_ref().unwrap();
            let spent = next.charges.entry(relay.root.clone()).or_default();
            anyhow::ensure!(
                super::relay::has_budget(relay, max)
                    && *spent < max.min(super::relay::RELAY_TURNS_CEILING),
                "relay budget spent"
            );
            *spent += 1;
        }
        next.entries.push(entry.clone());
        self.persist(&next)?;
        aggregate.insert(self.path.clone(), pending_count(&next));
        *current = next;
        Ok(entry)
    }

    pub fn record_suppressed(&self, request: Request, now: i64) -> Result<()> {
        let mut current = self.snapshot.lock().unwrap();
        if current
            .entries
            .iter()
            .any(|e| e.request.key() == request.key())
        {
            return Ok(());
        }
        let mut next = current.clone();
        next.entries.push(Entry {
            run_id: uuid::Uuid::new_v4().to_string(),
            request,
            status: Status::LegacySuppressed,
            detail: Some("legacy handled marker; execution outcome unknown".into()),
            admitted_at: now,
            updated_at: now,
            usage: None,
            reply: None,
            resumes: None,
        });
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    /// How many requests one agent may have waiting here, from now on.
    /// Clamped to 1 and the Circle's own queue.
    pub fn set_per_agent_limit(&self, limit: usize) {
        self.per_agent
            .store(limit.clamp(1, MAX_PENDING_PER_CIRCLE), Ordering::Relaxed);
    }

    fn per_agent_limit(&self) -> usize {
        self.per_agent.load(Ordering::Relaxed)
    }

    pub fn admit(&self, request: Request, max_relay_turns: u8, now: i64) -> Result<Admission> {
        self.admit_with_limit(request, max_relay_turns, now, MAX_PENDING_PER_DEVICE)
    }

    fn admit_with_limit(
        &self,
        request: Request,
        max_relay_turns: u8,
        now: i64,
        device_limit: usize,
    ) -> Result<Admission> {
        let mut aggregate = PENDING.lock().unwrap();
        let mut current = self.snapshot.lock().unwrap();
        if current
            .entries
            .iter()
            .any(|e| e.request.key() == request.key())
        {
            return Ok(Admission::Duplicate);
        }
        let mut next = current.clone();
        let mut entry = Entry {
            run_id: uuid::Uuid::new_v4().to_string(),
            request,
            status: Status::Pending,
            detail: None,
            admitted_at: now,
            updated_at: now,
            usage: None,
            reply: None,
            resumes: None,
        };
        let mut displaced = Vec::new();
        if aggregate.values().sum::<usize>() >= device_limit {
            entry.status = Status::Expired;
            entry.detail = Some("device queue capacity exceeded".into());
            next.entries.push(entry.clone());
            self.persist(&next)?;
            aggregate.insert(self.path.clone(), pending_count(&next));
            *current = next;
            return Ok(Admission::Rejected(entry));
        }
        let agent = entry.request.agent.clone();
        let limits: [(&Queue<'_>, usize, &str); 2] = [
            (
                &|e: &Entry| e.request.agent == agent,
                self.per_agent_limit(),
                "per-agent queue capacity exceeded",
            ),
            (
                &|_: &Entry| true,
                MAX_PENDING_PER_CIRCLE,
                "Circle queue capacity exceeded",
            ),
        ];
        for (queue, limit, reason) in limits {
            let queued = next
                .entries
                .iter()
                .filter(|e| e.status == Status::Pending && queue(e))
                .count();
            if queued < limit {
                continue;
            }
            match make_room(&next.entries, queue, entry.request.ambient) {
                Some(index) => {
                    let old = &mut next.entries[index];
                    old.status = Status::Expired;
                    old.detail = Some(reason.into());
                    old.updated_at = now;
                    displaced.push(old.clone());
                }
                // Full of addressed requests, and this one is not: it is the
                // one that gives way.
                None => {
                    entry.status = Status::Expired;
                    entry.detail = Some(reason.into());
                    let mut rejected = current.clone();
                    rejected.entries.push(entry.clone());
                    self.persist(&rejected)?;
                    aggregate.insert(self.path.clone(), pending_count(&rejected));
                    *current = rejected;
                    return Ok(Admission::Rejected(entry));
                }
            }
        }
        // Displaced pending turns never launched, so return their reservations.
        for old in &displaced {
            if old.request.relayed() {
                let root = &old.request.relay.as_ref().unwrap().root;
                if let Some(spent) = next.charges.get_mut(root) {
                    *spent = spent.saturating_sub(1);
                }
            }
        }
        if entry.request.relayed() {
            let relay = entry.request.relay.as_ref().unwrap();
            let max = max_relay_turns.min(super::relay::RELAY_TURNS_CEILING);
            let spent = next.charges.entry(relay.root.clone()).or_default();
            if !super::relay::has_budget(relay, max) || *spent >= max {
                entry.status = Status::Cancelled;
                entry.detail = Some("relay budget spent".into());
                next = current.clone();
                next.entries.push(entry.clone());
                self.persist(&next)?;
                aggregate.insert(self.path.clone(), pending_count(&next));
                *current = next;
                return Ok(Admission::Rejected(entry));
            }
            *spent += 1;
        }
        next.entries.push(entry.clone());
        self.persist(&next)?;
        aggregate.insert(self.path.clone(), pending_count(&next));
        *current = next;
        Ok(Admission::Accepted { entry, displaced })
    }

    pub fn annotate_running(&self, run_id: &str, detail: Option<String>) -> Result<()> {
        let mut current = self.snapshot.lock().unwrap();
        let mut next = current.clone();
        let Some(entry) = next
            .entries
            .iter_mut()
            .find(|e| e.run_id == run_id && e.status == Status::Running)
        else {
            return Ok(());
        };
        if entry.detail == detail {
            return Ok(());
        }
        entry.detail = detail;
        entry.updated_at = chrono::Utc::now().timestamp();
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    /// Record what a running attempt used. A no-op once it has ended.
    pub fn record_usage(&self, run_id: &str, usage: super::usage::TurnUsage) -> Result<()> {
        let mut current = self.snapshot.lock().unwrap();
        let mut next = current.clone();
        let Some(entry) = next
            .entries
            .iter_mut()
            .find(|e| e.run_id == run_id && e.status == Status::Running)
        else {
            return Ok(());
        };
        entry.usage = Some(usage);
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    /// Record what a running private turn replied. A no-op once it has ended.
    pub fn record_reply(&self, run_id: &str, reply: String) -> Result<()> {
        let mut current = self.snapshot.lock().unwrap();
        let mut next = current.clone();
        let Some(entry) = next
            .entries
            .iter_mut()
            .find(|e| e.run_id == run_id && e.status == Status::Running)
        else {
            return Ok(());
        };
        entry.reply = Some(reply);
        self.persist(&next)?;
        *current = next;
        Ok(())
    }

    pub fn transition(
        &self,
        run_id: &str,
        expected: Status,
        status: Status,
        detail: Option<String>,
        now: i64,
    ) -> Result<bool> {
        anyhow::ensure!(
            matches!(
                (expected, status),
                (
                    Status::Pending,
                    Status::Running | Status::Cancelled | Status::Expired
                ) | (
                    Status::Running,
                    // Cancelled: the turn was stopped while it ran.
                    Status::Completed
                        | Status::Failed
                        | Status::Interrupted
                        | Status::Pending
                        | Status::Cancelled
                )
            ),
            "invalid execution state transition"
        );
        let mut aggregate = PENDING.lock().unwrap();
        let mut current = self.snapshot.lock().unwrap();
        let mut next = current.clone();
        let Some(entry) = next
            .entries
            .iter_mut()
            .find(|e| e.run_id == run_id && e.status == expected)
        else {
            return Ok(false);
        };
        entry.status = status;
        entry.detail = detail;
        entry.updated_at = now;
        if status == Status::Pending {
            let agent = next
                .entries
                .iter()
                .find(|e| e.run_id == run_id)
                .unwrap()
                .request
                .agent
                .clone();
            if pending_count(&next) > MAX_PENDING_PER_CIRCLE
                || aggregate.values().sum::<usize>() >= MAX_PENDING_PER_DEVICE
                || next
                    .entries
                    .iter()
                    .filter(|e| e.status == Status::Pending && e.request.agent == agent)
                    .count()
                    > self.per_agent_limit()
            {
                let entry = next
                    .entries
                    .iter_mut()
                    .find(|e| e.run_id == run_id)
                    .unwrap();
                entry.status = Status::Expired;
                entry.detail =
                    Some("queue capacity exceeded while waiting for the conversation".into());
            }
        }
        self.persist(&next)?;
        aggregate.insert(self.path.clone(), pending_count(&next));
        *current = next;
        Ok(true)
    }

    pub fn is_healthy(&self) -> bool {
        self.healthy.load(Ordering::SeqCst)
    }

    fn persist(&self, snapshot: &Snapshot) -> Result<()> {
        use std::io::Write;
        let parent = self.path.parent().unwrap();
        std::fs::create_dir_all(parent)?;
        // Unique temporary file, durable data, atomic replacement. A failed
        // commit cannot acknowledge a request or mutate the in-memory snapshot.
        //
        // `healthy` is read here, not swapped. Swapping it false for the
        // duration of the write made every *successful* persist look like a
        // dead inbox to anyone asking concurrently — and `reaction::run`
        // asks, on another task, after every loop iteration. A write holds
        // two fsyncs, so the window is milliseconds wide and lands often in a
        // busy Circle: the loop would tear itself down, `Inbox::open` would
        // expire the queued ambient turns, the drain would put them back, and
        // the next persist would do it again. A five-second restart loop that
        // never restarted anything.
        //
        // Nothing is lost by reading instead. Concurrent persists cannot
        // happen — every caller holds `snapshot` across this — so the swap was
        // never excluding anything, and the flag's real job is to latch a
        // failure until an owner recovers.
        if !self.healthy.load(Ordering::SeqCst) {
            bail!("execution inbox persistence failed; owner recovery required before further execution");
        }
        let tmp_path = parent.join(format!(".inbox-{}.tmp", uuid::Uuid::new_v4()));
        let result = (|| -> Result<()> {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp_path)?;
            serde_json::to_writer(&mut file, snapshot)?;
            file.flush()?;
            file.sync_all()?;
            drop(file);
            std::fs::rename(&tmp_path, &self.path)?;
            #[cfg(unix)]
            std::fs::File::open(parent)?.sync_all()?;
            Ok(())
        })();
        if result.is_err() {
            self.healthy.store(false, Ordering::SeqCst);
            let _ = std::fs::remove_file(tmp_path);
        }
        result
    }
}

impl Drop for Inbox {
    fn drop(&mut self) {
        PENDING.lock().unwrap().remove(&self.path);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::control::Author;

    pub(crate) fn request(id: &str, agent: &str) -> Request {
        Request {
            co_listeners: Vec::new(),
            warden: None,
            dm: None,
            agent: agent.into(),
            mention_key: agent.into(),
            task: "do this".into(),
            message: ChatMessage {
                thread_root: None,
                id: id.into(),
                agent_id: "human".into(),
                text: "do this".into(),
                mentions: vec![agent.into()],
                ts: 100,
                peer_id: "sender".into(),
                attachments: vec![],
                relay: Some(crate::agent::relay::mint(id, "sender")),
                author: Author::Human,
                reply_to: None,
                channel: None,
            },
            relay: Some(crate::agent::relay::mint(id, "sender")),
            implicit: false,
            ambient: false,
        }
    }

    fn accepted(inbox: &Inbox, req: Request) -> Entry {
        match inbox.admit(req, 20, 100).unwrap() {
            Admission::Accepted { entry, .. } => entry,
            _ => panic!("expected admission"),
        }
    }

    fn usage(cost: f64) -> crate::agent::usage::TurnUsage {
        crate::agent::usage::TurnUsage {
            context_used: 1_000,
            context_size: 200_000,
            tokens: None,
            cost: Some(crate::agent::usage::Cost {
                amount: cost,
                currency: "USD".into(),
            }),
        }
    }

    #[test]
    fn usage_belongs_to_the_attempt_that_spent_it() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let entry = accepted(&inbox, request("m1", "claude"));
        // Nothing is running yet, so there is nothing to charge.
        inbox.record_usage(&entry.run_id, usage(9.0)).unwrap();
        assert_eq!(inbox.entries()[0].usage, None);

        inbox
            .transition(&entry.run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        inbox.record_usage(&entry.run_id, usage(0.03)).unwrap();
        inbox
            .transition(&entry.run_id, Status::Running, Status::Failed, None, 102)
            .unwrap();
        // Once ended, the figure stands, and it survives a restart.
        inbox.record_usage(&entry.run_id, usage(9.0)).unwrap();
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        assert_eq!(inbox.entries()[0].usage, Some(usage(0.03)));

        // A retry is a new attempt and starts with nothing spent.
        let retry = inbox.retry(&entry.run_id, 20, 201).unwrap();
        assert_eq!(retry.usage, None);
    }

    #[test]
    fn pending_survives_restart_and_completion_suppresses_replay() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let entry = accepted(&inbox, request("m1", "claude"));
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 900).unwrap();
        assert_eq!(
            inbox.activated_at(),
            98,
            "activation must not move on restart"
        );
        assert_eq!(inbox.entries()[0].status, Status::Pending);
        assert!(inbox
            .transition(&entry.run_id, Status::Pending, Status::Running, None, 901)
            .unwrap());
        assert!(inbox
            .transition(&entry.run_id, Status::Running, Status::Completed, None, 902)
            .unwrap());
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 1000).unwrap();
        assert_eq!(inbox.entries()[0].status, Status::Completed);
        assert!(matches!(
            inbox.admit(request("m1", "claude"), 20, 1001).unwrap(),
            Admission::Duplicate
        ));
    }

    #[test]
    fn a_successful_write_never_looks_like_a_dead_inbox_to_anyone_else() {
        // `reaction::run` asserts `is_healthy()` after every loop iteration,
        // from a different task than the one writing. While `persist` swapped
        // the flag false for the duration of the write — two fsyncs — that
        // assertion could land mid-write and tear the reaction loop down. The
        // loop then expired the queued ambient turns, the drain put them back,
        // and the next write did it again: a five-second restart loop that
        // never restarted anything, and the reason a Circle filled with
        // "ambient observation expired on restart" without anyone restarting.
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;
        let dir = tempfile::tempdir().unwrap();
        let inbox = Arc::new(Inbox::open(dir.path(), 100).unwrap());

        let stop = Arc::new(AtomicBool::new(false));
        let writer = {
            let (inbox, stop) = (inbox.clone(), stop.clone());
            std::thread::spawn(move || {
                for i in 0..40 {
                    let _ = inbox.admit(request(&format!("m{i}"), "claude"), 20, 100);
                }
                stop.store(true, Ordering::SeqCst);
            })
        };
        let mut seen_unhealthy = false;
        while !stop.load(Ordering::SeqCst) {
            if !inbox.is_healthy() {
                seen_unhealthy = true;
                break;
            }
        }
        writer.join().unwrap();
        assert!(
            !seen_unhealthy,
            "a write in progress must not read as an unhealthy inbox"
        );
        assert!(inbox.is_healthy());
    }

    #[test]
    fn a_fresh_addressed_run_is_resumed_once_and_old_ambient_is_not_work() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let active = accepted(&inbox, request("running", "claude"));
        inbox
            .transition(&active.run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        accepted(&inbox, request("pending", "codex"));
        let mut ambient = request("ambient", "suzent");
        ambient.ambient = true;
        accepted(&inbox, ambient);
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        let entries = inbox.entries();
        assert_eq!(
            entries.iter().map(|e| e.status).collect::<Vec<_>>(),
            [
                Status::Interrupted,
                Status::Pending,
                Status::Expired,
                Status::Pending
            ]
        );
        let again = &entries[3];
        assert_eq!(again.resumes.as_deref(), Some(active.run_id.as_str()));
        assert_eq!(again.request.message.id, "running");
        assert!(inbox.take_unresumed().is_empty());
        assert!(matches!(
            inbox.admit(request("running", "claude"), 20, 201).unwrap(),
            Admission::Duplicate
        ));

        // Cut off a second time: not resumed again, and reported instead.
        inbox
            .transition(&again.run_id, Status::Pending, Status::Running, None, 201)
            .unwrap();
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 300).unwrap();
        let entries = inbox.entries();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[3].status, Status::Interrupted);
        let reported = inbox.take_unresumed();
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0].message.id, "running");
        assert!(inbox.take_unresumed().is_empty(), "reported once");
    }

    #[test]
    fn a_run_cut_off_long_ago_is_reported_rather_than_resumed() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let active = accepted(&inbox, request("running", "claude"));
        inbox
            .transition(&active.run_id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        let mut ambient = request("overheard", "codex");
        ambient.ambient = true;
        let overheard = accepted(&inbox, ambient);
        inbox
            .transition(
                &overheard.run_id,
                Status::Pending,
                Status::Running,
                None,
                101,
            )
            .unwrap();
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 101 + RESUME_WITHIN_SECS + 1).unwrap();
        assert_eq!(
            inbox.entries().iter().map(|e| e.status).collect::<Vec<_>>(),
            [Status::Interrupted, Status::Interrupted]
        );
        // The unaddressed one is the drain's to offer again, not the room's
        // to be told about.
        let reported = inbox.take_unresumed();
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0].message.id, "running");
    }

    #[test]
    fn aliases_share_one_job_but_different_agents_do_not() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        accepted(&inbox, request("message", "claude"));
        let mut alias = request("message", "claude");
        alias.mention_key = "owner/device/claude".into();
        assert!(matches!(
            inbox.admit(alias, 20, 100).unwrap(),
            Admission::Duplicate
        ));
        accepted(&inbox, request("message", "codex"));
        assert_eq!(inbox.entries().len(), 2);
    }

    #[test]
    fn overflow_is_durable_and_preserves_other_agents_order() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        for i in 0..4 {
            accepted(&inbox, request(&format!("c{i}"), "claude"));
        }
        accepted(&inbox, request("x", "codex"));
        match inbox.admit(request("c4", "claude"), 20, 105).unwrap() {
            Admission::Accepted { displaced, .. } => {
                assert_eq!(displaced.len(), 1);
                assert_eq!(displaced[0].request.message.id, "c0");
                assert_eq!(displaced[0].status, Status::Expired);
            }
            _ => panic!("expected admission"),
        }
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        assert_eq!(
            inbox
                .entries()
                .iter()
                .filter(|e| e.status == Status::Pending)
                .map(|e| e.request.message.id.as_str())
                .collect::<Vec<_>>(),
            ["c1", "c2", "c3", "x", "c4"]
        );
        assert!(matches!(
            inbox.admit(request("c0", "claude"), 20, 201).unwrap(),
            Admission::Duplicate
        ));
    }

    #[test]
    fn ledger_survives_restart_and_duplicate_delivery_does_not_spend() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let mut req = request("m1", "codex");
        req.relay = Some(crate::agent::relay::extend(
            &crate::agent::relay::mint("root", "sender"),
            "claude",
        ));
        assert!(matches!(
            inbox.admit(req.clone(), 2, 100).unwrap(),
            Admission::Accepted { .. }
        ));
        for _ in 0..10 {
            assert!(matches!(
                inbox.admit(req.clone(), 2, 100).unwrap(),
                Admission::Duplicate
            ));
        }
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        req.message.id = "m2".into();
        assert!(matches!(
            inbox.admit(req.clone(), 2, 200).unwrap(),
            Admission::Accepted { .. }
        ));
        req.message.id = "m3".into();
        assert!(matches!(
            inbox.admit(req, 2, 201).unwrap(),
            Admission::Rejected(_)
        ));
    }

    #[test]
    fn aggregate_backlog_and_relay_hard_ceiling_remain_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        for i in 0..MAX_PENDING_PER_CIRCLE + 1 {
            accepted(&inbox, request(&format!("m{i}"), &format!("agent{i}")));
        }
        assert_eq!(
            inbox
                .entries()
                .iter()
                .filter(|e| e.status == Status::Pending)
                .count(),
            MAX_PENDING_PER_CIRCLE
        );
        assert_eq!(inbox.entries()[0].status, Status::Expired);
        let mut delegated = request("d0", "codex");
        delegated.relay = Some(crate::agent::relay::extend(
            &crate::agent::relay::mint("chain", "sender"),
            "claude",
        ));
        for i in 0..super::super::relay::RELAY_TURNS_CEILING {
            delegated.message.id = format!("d{i}");
            let Admission::Accepted { entry, .. } =
                inbox.admit(delegated.clone(), 250, 101).unwrap()
            else {
                panic!("expected admission");
            };
            inbox
                .transition(&entry.run_id, Status::Pending, Status::Running, None, 101)
                .unwrap();
            inbox
                .transition(&entry.run_id, Status::Running, Status::Completed, None, 101)
                .unwrap();
        }
        delegated.message.id = "over-budget".into();
        assert!(matches!(
            inbox.admit(delegated, 250, 102).unwrap(),
            Admission::Rejected(_)
        ));
    }

    #[test]
    fn only_one_owner_and_corruption_never_resets_history() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        assert!(Inbox::open(dir.path(), 100).is_err());
        drop(inbox);
        std::fs::write(Inbox::path(dir.path()), b"invalid json").unwrap();
        assert!(Inbox::open(dir.path(), 200).is_err());
        assert_eq!(
            std::fs::read(Inbox::path(dir.path())).unwrap(),
            b"invalid json"
        );
    }

    #[test]
    fn failed_persistence_cannot_acknowledge_or_launch_work() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        // Force atomic replacement to fail without relying on Unix permissions.
        std::fs::remove_file(Inbox::path(dir.path())).unwrap();
        std::fs::create_dir(Inbox::path(dir.path())).unwrap();
        assert!(inbox.admit(request("m", "claude"), 20, 100).is_err());
        assert!(inbox.entries().is_empty());
        std::fs::remove_dir(Inbox::path(dir.path())).unwrap();
        assert!(
            inbox.admit(request("n", "claude"), 20, 100).is_err(),
            "uncertain commits require recovery"
        );
    }
    #[test]
    fn retry_retains_failed_attempt_and_refuses_duplicate_retry() {
        let d = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(d.path(), 100).unwrap();
        inbox.admit(request("m", "a"), 20, 100).unwrap();
        let id = inbox.entries()[0].run_id.clone();
        inbox
            .transition(&id, Status::Pending, Status::Running, None, 101)
            .unwrap();
        inbox
            .transition(
                &id,
                Status::Running,
                Status::Failed,
                Some("exit 7".into()),
                102,
            )
            .unwrap();
        let retry = inbox.retry(&id, 20, 103).unwrap();
        assert_ne!(retry.run_id, id);
        assert_eq!(inbox.entries()[0].status, Status::Failed);
        assert!(inbox.retry(&id, 20, 104).is_err());
    }
    fn delegated(id: &str) -> Request {
        let mut req = request(id, "codex");
        req.relay = Some(crate::agent::relay::extend(
            &crate::agent::relay::mint("root", "sender"),
            "claude",
        ));
        req
    }

    fn aside(id: &str, agent: &str) -> Request {
        let mut req = request(id, agent);
        req.ambient = true;
        req.mention_key = format!("~ambient:{agent}");
        req
    }

    fn status_of(inbox: &Inbox, id: &str) -> Status {
        inbox
            .entries()
            .into_iter()
            .find(|e| e.request.message.id == id)
            .unwrap()
            .status
    }

    #[test]
    fn a_full_agent_queue_gives_up_an_unaddressed_request_before_an_older_addressed_one() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        for req in [
            request("a1", "claude"),
            aside("b1", "claude"),
            request("a2", "claude"),
            request("a3", "claude"),
        ] {
            accepted(&inbox, req);
        }

        let Admission::Accepted { displaced, .. } =
            inbox.admit(request("a4", "claude"), 20, 101).unwrap()
        else {
            panic!("an addressed request is admitted");
        };

        assert_eq!(displaced.len(), 1);
        assert_eq!(displaced[0].request.message.id, "b1");
        assert_eq!(
            status_of(&inbox, "a1"),
            Status::Pending,
            "the oldest addressed one stays"
        );
        assert_eq!(status_of(&inbox, "a4"), Status::Pending);
    }

    #[test]
    fn a_raised_per_agent_limit_queues_more_and_still_caps() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.set_per_agent_limit(6);
        for i in 0..6 {
            accepted(&inbox, request(&format!("a{i}"), "claude"));
        }
        for i in 0..6 {
            assert_eq!(status_of(&inbox, &format!("a{i}")), Status::Pending);
        }

        let Admission::Rejected(refused) = inbox.admit(aside("b", "claude"), 20, 101).unwrap()
        else {
            panic!("the seventh is past the limit");
        };
        assert_eq!(
            refused.detail.as_deref(),
            Some("per-agent queue capacity exceeded")
        );
    }

    #[test]
    fn the_per_agent_limit_stays_within_the_circle_queue() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox.set_per_agent_limit(0);
        assert_eq!(inbox.per_agent_limit(), 1);
        inbox.set_per_agent_limit(10_000);
        assert_eq!(inbox.per_agent_limit(), MAX_PENDING_PER_CIRCLE);
    }

    #[test]
    fn a_queue_full_of_addressed_requests_refuses_an_unaddressed_one() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        for i in 0..MAX_PENDING_PER_AGENT {
            accepted(&inbox, request(&format!("a{i}"), "claude"));
        }

        let Admission::Rejected(refused) = inbox.admit(aside("b", "claude"), 20, 101).unwrap()
        else {
            panic!("the aside is the one that gives way");
        };

        assert_eq!(refused.status, Status::Expired);
        assert_eq!(
            refused.detail.as_deref(),
            Some("per-agent queue capacity exceeded")
        );
        for i in 0..MAX_PENDING_PER_AGENT {
            assert_eq!(status_of(&inbox, &format!("a{i}")), Status::Pending);
        }
    }

    #[test]
    fn a_queue_full_of_addressed_requests_still_makes_room_for_a_newer_addressed_one() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        for i in 0..MAX_PENDING_PER_AGENT {
            accepted(&inbox, request(&format!("a{i}"), "claude"));
        }
        assert!(matches!(
            inbox.admit(request("new", "claude"), 20, 101).unwrap(),
            Admission::Accepted { .. }
        ));
        assert_eq!(status_of(&inbox, "a0"), Status::Expired);
        assert_eq!(status_of(&inbox, "new"), Status::Pending);
    }

    #[test]
    fn a_full_circle_queue_gives_up_an_unaddressed_request_first() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        // Filled to the Circle's limit, four per agent, one aside among them.
        for i in 0..MAX_PENDING_PER_CIRCLE {
            let agent = format!("agent{}", i / MAX_PENDING_PER_AGENT);
            let id = format!("m{i}");
            accepted(
                &inbox,
                if i == 9 {
                    aside(&id, &agent)
                } else {
                    request(&id, &agent)
                },
            );
        }

        let Admission::Accepted { displaced, .. } =
            inbox.admit(request("new", "latecomer"), 20, 101).unwrap()
        else {
            panic!("an addressed request is admitted");
        };

        assert_eq!(displaced.len(), 1);
        assert_eq!(displaced[0].request.message.id, "m9");
        assert_eq!(
            displaced[0].detail.as_deref(),
            Some("Circle queue capacity exceeded")
        );
        assert_eq!(status_of(&inbox, "m0"), Status::Pending);
    }

    #[test]
    fn rejected_capacity_does_not_spend_and_displacement_refunds() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let Admission::Rejected(rejected) = inbox
            .admit_with_limit(delegated("full"), 2, 100, 0)
            .unwrap()
        else {
            panic!("expected capacity rejection");
        };
        assert_eq!(inbox.snapshot.lock().unwrap().charges.get("root"), None);
        let retry = inbox.retry(&rejected.run_id, 2, 101).unwrap();
        assert_eq!(retry.status, Status::Pending);
        for i in 0..10 {
            assert!(matches!(
                inbox.admit(delegated(&format!("m{i}")), 5, 102).unwrap(),
                Admission::Accepted { .. }
            ));
        }
        assert_eq!(inbox.snapshot.lock().unwrap().charges["root"], 4);
    }

    #[test]
    fn retry_cannot_exceed_the_hard_relay_ceiling() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        let mut entry = accepted(&inbox, delegated("retry"));
        for attempt in 1..=crate::agent::relay::RELAY_TURNS_CEILING {
            inbox
                .transition(&entry.run_id, Status::Pending, Status::Running, None, 100)
                .unwrap();
            inbox
                .transition(&entry.run_id, Status::Running, Status::Failed, None, 100)
                .unwrap();
            if attempt < crate::agent::relay::RELAY_TURNS_CEILING {
                entry = inbox.retry(&entry.run_id, 250, 100).unwrap();
            }
        }
        assert!(inbox.retry(&entry.run_id, 250, 100).is_err());
        assert_eq!(
            inbox.snapshot.lock().unwrap().charges["root"],
            crate::agent::relay::RELAY_TURNS_CEILING
        );
    }
    #[test]
    fn previously_imported_ambient_names_are_repaired_without_replaying() {
        let dir = tempfile::tempdir().unwrap();
        let inbox = Inbox::open(dir.path(), 100).unwrap();
        inbox
            .record_suppressed(request("old", "~ambient:claude"), 100)
            .unwrap();
        inbox
            .admit(request("bad-retry", "~ambient:codex"), 20, 100)
            .unwrap();
        drop(inbox);
        let inbox = Inbox::open(dir.path(), 200).unwrap();
        let entries = inbox.entries();
        assert_eq!(entries[0].request.agent, "claude");
        assert_eq!(entries[0].status, Status::LegacySuppressed);
        assert_eq!(entries[1].request.agent, "codex");
        assert_eq!(entries[1].status, Status::Cancelled);
        assert!(entries.iter().all(|e| e.request.ambient));
    }
}
