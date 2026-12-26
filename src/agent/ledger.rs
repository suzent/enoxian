//! Which messages this device has already decided about, and what it decided.
//!
//! See `docs/development/architecture/internals.md`, "Agent Runtime". Ambient admission used to
//! ask "was this message authored in the last thirty seconds", comparing the
//! *author's* wall clock against this device's. A peer whose clock ran a minute
//! slow could therefore never trigger an ambient turn here — not "after a
//! delay", but never, because its messages were born stale. A peer that synced
//! after a short disconnection had correct timestamps discarded for the same
//! reason.
//!
//! Addressed mentions never had this problem, because they are deduplicated by
//! a durable set — `handled_mentions.log` plus the inbox's `Duplicate` — which
//! involves no clock and is why an `@mention` an hour late still runs. Ambient
//! reached for a clock instead only because its dedup key does not exist before
//! the decision is made: the decision *is* which agents get offered the message.
//!
//! This is that missing set. The invariant it buys:
//!
//! > An ambient turn is offered for a human message **the first time this
//! > device decides about it**, whenever that happens, and at most once.
//!
//! "First time this device decides" is local, observable and monotonic, so
//! arrival latency stops mattering by construction.
//!
//! What a clock does decide is whether an unaddressed message is still worth an
//! answer when this device first sees it: a remark from hours ago, met on
//! coming back online, is read and left alone. See [`AmbientLedger::is_late`].
//!
//! Not synced, like every other execution decision. What this machine spends is
//! its own business, and a peer replicating its ledger would be able to
//! suppress another device's turns.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// An unaddressed message older than this when the device first sees it is read
/// without spending a turn. Long enough for a clock a few minutes out, or a
/// short disconnection; an addressed message runs however old it is.
pub const LATE_AFTER_SECS: i64 = 600;

/// How long a decision outlives its message in the transcript. The saved
/// transcript can lack a message this device decided about, after a crash or
/// past chat retention, and a peer that still holds it syncs it back.
const KEEP_DECIDED_SECS: i64 = 60 * 86_400;

/// What this device decided about a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Offered to at least one listener.
    Offered,
    /// Eligible, but collapsed into a backlog whose tail carried the turn.
    Backlog,
    /// Already in the transcript when this device's agent loop first ran.
    ///
    /// The only decision that also suppresses an **addressed** mention, which
    /// is what lets it replace the `activated_at` timestamp comparison (§2.4):
    /// enabling agents in a Circle with history must not fire every `@mention`
    /// ever written in it, and "was this here when I started" is a set
    /// membership question, not a question about two machines' clocks.
    PreActivation,
    /// No agent reads this room, so there was nothing to offer it to.
    ///
    /// Distinct from [`Self::PreActivation`] precisely because it must *not*
    /// suppress an addressed mention: a Circle with no ambient listener still
    /// answers `@claude`.
    NoListener,
    /// Declined by a cheap gate, carrying the reason for diagnosis.
    Skipped(String),
}

impl Decision {
    fn encode(&self) -> String {
        match self {
            Self::Offered => "offered".into(),
            Self::Backlog => "backlog".into(),
            Self::PreActivation => "pre-activation".into(),
            Self::NoListener => "no-listener".into(),
            Self::Skipped(reason) => format!("skipped:{reason}"),
        }
    }

    fn decode(raw: &str) -> Option<Self> {
        match raw {
            "offered" => Some(Self::Offered),
            "backlog" => Some(Self::Backlog),
            "pre-activation" => Some(Self::PreActivation),
            "no-listener" => Some(Self::NoListener),
            other => other
                .strip_prefix("skipped:")
                .map(|reason| Self::Skipped(reason.to_string())),
        }
    }
}

fn path(circle_dir: &Path) -> PathBuf {
    circle_dir.join("ambient_decisions.log")
}

/// One line per message decision: `<message_id> <unix_ts> <decision>`.
///
/// A message may appear more than once — [`AmbientLedger::settle`] appends
/// rather than rewrites — and the **last** line for an id wins. Compaction on
/// load collapses the duplicates back to one.
///
/// The decision comes last because a skip carries its reason, and reasons have
/// spaces in them. Putting it at the end makes it the rest of the line, so
/// nothing needs escaping and a reason can be read back verbatim.
///
/// Append-only, and best-effort on write for the same reason as
/// [`super::handled`]: a lost line risks re-deciding one message after a
/// restart, which is a duplicate turn at worst and never a lost one.
pub struct AmbientLedger {
    file: PathBuf,
    decided: Mutex<HashMap<String, (Decision, i64)>>,
    /// The answers [`Self::is_late`] has given since this process started.
    late: Mutex<HashMap<String, bool>>,
}

impl AmbientLedger {
    /// Load the ledger, compacting it against the transcript.
    ///
    /// `transcript_ids` is every message id currently in the room, in order.
    /// Entries for messages that have left the transcript are dropped after
    /// [`KEEP_DECIDED_SECS`], which bounds the file; until then the message may
    /// sync back, and must not look new. [`Decision::PreActivation`] stays for
    /// good, since it is all that keeps an old mention from running; there are
    /// only as many as the transcript had messages at activation.
    ///
    /// When no ledger exists yet, every id in `transcript_ids` is recorded as
    /// [`Decision::PreActivation`]. That is what makes the upgrade a no-op: an
    /// existing Circle's whole history is already decided, so the first drain
    /// sees only genuinely new messages instead of collapsing years of chat
    /// into a turn nobody asked for.
    pub fn load(circle_dir: &Path, transcript_ids: &[String], now: i64) -> Self {
        let file = path(circle_dir);
        let known: std::collections::HashSet<&str> =
            transcript_ids.iter().map(String::as_str).collect();
        let raw = std::fs::read_to_string(&file);
        let seeding = raw.is_err();
        let decided: HashMap<String, (Decision, i64)> = raw
            .map(|text| {
                text.lines()
                    .filter_map(|line| {
                        let mut parts = line.splitn(3, ' ');
                        let id = parts.next()?;
                        let at: i64 = parts.next()?.parse().ok()?;
                        let decision = Decision::decode(parts.next()?)?;
                        let keep = known.contains(id)
                            || decision == Decision::PreActivation
                            || now - at < KEEP_DECIDED_SECS;
                        keep.then(|| (id.to_string(), (decision, at)))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ledger = Self {
            file,
            decided: Mutex::new(decided),
            late: Mutex::new(HashMap::new()),
        };
        if seeding {
            for id in transcript_ids {
                ledger.record(id, Decision::PreActivation, now);
            }
        } else {
            ledger.rewrite();
        }
        ledger
    }

    /// Was this message already in the room when this device started listening?
    ///
    /// The replacement for `message.ts < inbox.activated_at()`. Unlike that
    /// comparison it cannot be wrong about a peer whose clock disagrees, and it
    /// cannot silently drop that peer's mentions for the lifetime of the
    /// Circle.
    pub fn predates_activation(&self, message_id: &str) -> bool {
        self.decision(message_id) == Some(Decision::PreActivation)
    }

    pub fn decided(&self, message_id: &str) -> bool {
        self.decided.lock().unwrap().contains_key(message_id)
    }

    pub fn decision(&self, message_id: &str) -> Option<Decision> {
        self.decided
            .lock()
            .unwrap()
            .get(message_id)
            .map(|(d, _)| d.clone())
    }

    /// Whether an unaddressed message was already old, by [`LATE_AFTER_SECS`],
    /// when this process first asked. The first answer stands: a message that
    /// was fresh on arrival does not expire while it waits for a claim to run
    /// out or for the next listener to try.
    pub fn is_late(&self, message_id: &str, ts: i64, now: i64) -> bool {
        *self
            .late
            .lock()
            .unwrap()
            .entry(message_id.to_string())
            .or_insert(now - ts > LATE_AFTER_SECS)
    }

    /// When the decision was taken, not when the file was last compacted.
    pub fn decided_at(&self, message_id: &str) -> Option<i64> {
        self.decided
            .lock()
            .unwrap()
            .get(message_id)
            .map(|(_, at)| *at)
    }

    pub fn len(&self) -> usize {
        self.decided.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Record a decision, appending it durably.
    ///
    /// A message already decided keeps its first decision: re-deciding would
    /// defeat the point of the ledger, and the caller filtering on
    /// [`Self::decided`] means this only fires on a genuine race or a bug.
    pub fn record(&self, message_id: &str, decision: Decision, now: i64) -> bool {
        let mut decided = self.decided.lock().unwrap();
        if decided.contains_key(message_id) {
            return false;
        }
        decided.insert(message_id.to_string(), (decision, now));
        drop(decided);
        self.append(message_id);
        true
    }

    /// Append the current decision for `message_id` to the log.
    fn append(&self, message_id: &str) {
        let Some((decision, at)) = self.decided.lock().unwrap().get(message_id).cloned() else {
            return;
        };
        if let Some(parent) = self.file.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file)
        {
            Ok(mut f) => {
                let _ = writeln!(f, "{message_id} {at} {}", decision.encode());
            }
            Err(e) => tracing::warn!("[agent] could not persist an ambient decision: {e}"),
        }
    }

    /// Overwrite an existing decision.
    ///
    /// Used when a message that was offered turns out not to have been
    /// answered — every attempt failed, and the ledger should say so rather
    /// than keep claiming the room was served (§3.2).
    pub fn settle(&self, message_id: &str, decision: Decision, now: i64) {
        self.decided
            .lock()
            .unwrap()
            .insert(message_id.to_string(), (decision, now));
        // The file is append-only, and `load` keeps the *last* line for an id,
        // so appending the new decision is the overwrite.
        self.append(message_id);
    }

    /// Flush the compacted set back to disk, so entries dropped by [`Self::load`]
    /// do not accumulate in the file forever.
    ///
    /// Each line keeps the timestamp its decision was taken at. Stamping them
    /// with the compaction time instead — which this did — rewrote the whole
    /// file to "now" on every daemon start, so the one question the log exists
    /// to answer, *when was this decided*, could not be asked after a restart.
    fn rewrite(&self) {
        let decided = self.decided.lock().unwrap();
        let body: String = decided
            .iter()
            .map(|(id, (decision, at))| format!("{id} {at} {}\n", decision.encode()))
            .collect();
        drop(decided);
        // A failed compaction leaves the longer file in place, which is
        // correct, just larger. Never worth failing the reaction loop over.
        let temporary = self.file.with_extension("tmp");
        if std::fs::write(&temporary, body).is_ok() {
            let _ = std::fs::rename(&temporary, &self.file);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_new_ledger_treats_existing_history_as_already_decided() {
        // Otherwise upgrading an existing Circle collapses its whole
        // transcript into one ambient turn nobody asked for.
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &ids(&["m1", "m2", "m3"]), 100);
        assert_eq!(ledger.len(), 3);
        assert_eq!(ledger.decision("m2"), Some(Decision::PreActivation));
        assert!(!ledger.decided("m4"), "a message it has not seen is new");
    }

    #[test]
    fn a_decision_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let all = ids(&["m1", "m2"]);
        let ledger = AmbientLedger::load(dir.path(), &all, 100);
        assert!(ledger.record("m3", Decision::Offered, 101));
        assert!(
            !ledger.record("m3", Decision::Backlog, 102),
            "the first decision stands"
        );
        drop(ledger);

        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1", "m2", "m3"]), 200);
        assert_eq!(reloaded.decision("m3"), Some(Decision::Offered));
    }

    #[test]
    fn a_skip_keeps_its_reason_across_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &[], 100);
        ledger.record(
            "m1",
            Decision::Skipped("too short to be worth a turn".into()),
            100,
        );
        drop(ledger);
        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1"]), 200);
        assert_eq!(
            reloaded.decision("m1"),
            Some(Decision::Skipped("too short to be worth a turn".into()))
        );
    }

    #[test]
    fn a_decision_outlives_its_message_for_a_while() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &ids(&["before"]), 100);
        for id in ["m1", "m2", "m3"] {
            ledger.record(id, Decision::Offered, 100);
        }
        drop(ledger);

        // m2 is missing from the saved transcript, but a peer may sync it back.
        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1", "m3"]), 200);
        assert_eq!(reloaded.decision("m2"), Some(Decision::Offered));
        drop(reloaded);

        // Long after, it is dropped, from the file too. What was there at
        // activation is not: forgetting it would run its mentions.
        let much_later = 101 + KEEP_DECIDED_SECS;
        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1", "m3"]), much_later);
        assert!(!reloaded.decided("m2"));
        assert!(reloaded.predates_activation("before"));
        let text = std::fs::read_to_string(path(dir.path())).unwrap();
        assert_eq!(text.lines().count(), 3);
        assert!(!text.contains("m2"));
    }

    #[test]
    fn a_message_fresh_on_arrival_does_not_become_late() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &[], 0);
        assert!(!ledger.is_late("m1", 1_000, 1_000 + LATE_AFTER_SECS));
        assert!(!ledger.is_late("m1", 1_000, 1_000 + 10 * LATE_AFTER_SECS));
        assert!(ledger.is_late("m2", 1_000, 1_001 + LATE_AFTER_SECS));
    }

    #[test]
    fn settling_overwrites_the_earlier_decision_and_survives_a_restart() {
        // A message that was offered and then failed every attempt must stop
        // claiming the room was served.
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &[], 100);
        ledger.record("m1", Decision::Offered, 100);
        ledger.settle("m1", Decision::Skipped("every listener tried".into()), 101);
        assert_eq!(
            ledger.decision("m1"),
            Some(Decision::Skipped("every listener tried".into()))
        );
        drop(ledger);

        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1"]), 200);
        assert_eq!(
            reloaded.decision("m1"),
            Some(Decision::Skipped("every listener tried".into())),
            "the last line for an id wins"
        );
        // And compaction collapsed the duplicate away.
        assert_eq!(
            std::fs::read_to_string(path(dir.path()))
                .unwrap()
                .lines()
                .count(),
            1
        );
    }

    #[test]
    fn compaction_keeps_when_a_decision_was_taken() {
        // The log's whole purpose is answering "when was this decided". Stamping
        // every line with the load time on compaction erased that on each
        // restart, which is exactly when someone goes looking.
        let dir = tempfile::tempdir().unwrap();
        let ledger = AmbientLedger::load(dir.path(), &[], 100);
        ledger.record("m1", Decision::Offered, 1_000);
        ledger.record("m2", Decision::Backlog, 2_000);
        drop(ledger);

        let reloaded = AmbientLedger::load(dir.path(), &ids(&["m1", "m2"]), 9_999);
        assert_eq!(reloaded.decided_at("m1"), Some(1_000));
        assert_eq!(reloaded.decided_at("m2"), Some(2_000));
        assert!(
            !std::fs::read_to_string(path(dir.path()))
                .unwrap()
                .contains("9999"),
            "the compaction time must not replace the decision times"
        );

        // And settling stamps the new decision, not the old one.
        reloaded.settle(
            "m1",
            Decision::Skipped("every attempt failed".into()),
            3_000,
        );
        assert_eq!(reloaded.decided_at("m1"), Some(3_000));
    }

    #[test]
    fn a_corrupt_line_is_skipped_rather_than_fatal() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            path(dir.path()),
            "m1 100 offered\ngarbage\nm2 notanumber offered\nm3 100 backlog\n",
        )
        .unwrap();
        let ledger = AmbientLedger::load(dir.path(), &ids(&["m1", "m2", "m3"]), 200);
        assert_eq!(ledger.decision("m1"), Some(Decision::Offered));
        assert_eq!(ledger.decision("m3"), Some(Decision::Backlog));
        assert!(!ledger.decided("m2"), "an unknown tag is not a decision");
    }
}
