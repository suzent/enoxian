//! Whether one of this device's agents can take a turn at all.
//!
//! Some failures say nothing about the message and everything about the
//! agent: its sign-in expired, or its program is gone. Every message offered to
//! it fails the same way until someone fixes it, and an unaddressed message
//! handed to it costs the room a failed turn and a retry. So after one such
//! failure the agent is left out of the listeners on this device — rotation,
//! the warden, and the retries of failed messages all read that one list — and
//! a message nobody named goes to the others instead.
//!
//! It is let back in by any of: a turn that succeeds (an @mention still runs
//! it, and is how someone who fixed it outside enoxian finds out); a sign-in
//! from Settings that verifies; or, every [`PROBE_EVERY`], one message offered
//! as a probe. The probe is one turn, reserved when it launches
//! ([`may_launch`]): other unaddressed turns admitted for the agent meanwhile
//! — one per channel, say — do not launch behind it. Only this device's agents, and only in memory: a restart lets
//! every agent try again, which is what someone restarting expects.
//!
//! Nothing here is synced. Other devices learn about it the way they learn
//! about every turn, from the failed run's receipt.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use super::config::{AgentCommand, AgentConfig, Driver};

/// How long a broken agent is left out before one message probes it again.
pub const PROBE_EVERY: i64 = 10 * 60;

/// How long a lightweight local backend health probe is cached, so bursts of
/// messages do not hammer loopback while a restarted app is still noticed
/// within seconds.
pub const BACKEND_PROBE_TTL: i64 = 5;

const BACKEND_CONNECT_TIMEOUT: Duration = Duration::from_millis(600);
const BACKEND_REQUEST_TIMEOUT: Duration = Duration::from_millis(800);
const SUZENT_DEFAULT_PORT: &str = "25314";

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// The agent or its provider wants someone to sign in again.
    SignIn,
    /// The agent's program could not be started.
    Missing,
    /// The agent's account has used up its allowance until some later time.
    Limited,
    /// The agent's local backend service is not running on this device.
    Offline,
}

impl Problem {
    /// What the room is told, as the reason a listener was left out.
    pub fn reason(self) -> &'static str {
        match self {
            Problem::SignIn => "needs to sign in again on this device",
            Problem::Missing => "could not be started on this device",
            Problem::Limited => "has hit its usage limit on this device",
            Problem::Offline => "is not running on this device",
        }
    }
}

#[derive(Clone, Debug)]
struct Broken {
    problem: Problem,
    /// When a message may next be offered to it as a probe.
    probe_at: i64,
    /// The unaddressed run that is its probe, once one has launched.
    probe: Option<String>,
}

static BROKEN: Mutex<Option<HashMap<String, Broken>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<String, Broken>) -> T) -> T {
    let mut guard = BROKEN.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

fn key(agent: &str) -> String {
    agent.to_ascii_lowercase()
}

/// Whether a turn's failure is the agent's rather than the message's.
///
/// Deliberately narrow: a timeout, a refused prompt or a model error is one
/// message going wrong, and leaving an agent out for it would turn one bad turn
/// into ten minutes of silence.
pub fn classify(error: &anyhow::Error) -> Option<Problem> {
    for cause in error.chain() {
        if let Some(rpc) = cause.downcast_ref::<super::acp::RpcError>() {
            // -32000 is ACP's "auth required" — unless it is about a session
            // this authorization can no longer reach, which a fresh session
            // fixes without anyone signing in.
            if rpc.code == -32000 && !super::acp::session_gone(error) {
                return Some(Problem::SignIn);
            }
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::PermissionDenied
            ) && format!("{error:#}").contains("failed to spawn")
            {
                return Some(Problem::Missing);
            }
        }
    }
    classify_text(&format!("{error:#}"))
}

/// The same judgement from an error's text, for adapters that wrap a provider's
/// sign-in failure in a generic error code (Claude's expired OAuth arrives as
/// -32603 "Internal error: Failed to authenticate").
pub fn classify_text(text: &str) -> Option<Problem> {
    let text = text.to_ascii_lowercase();
    const SIGN_IN: &[&str] = &[
        "failed to authenticate",
        "authentication required",
        "authorization required",
        "not logged in",
        "please log in",
        "please run /login",
        "invalid api key",
        "oauth token has expired",
        "oauth session expired",
    ];
    // An allowance used up, not a request refused for being too fast: a
    // plain rate limit clears in seconds and is one message's bad luck.
    const LIMITED: &[&str] = &[
        "hit your session limit",
        "hit your usage limit",
        "usage limit reached",
        "quota exceeded",
        "exceeded your current quota",
    ];
    // Daemon-backed ACP agents (such as Suzent) whose local service is closed.
    const OFFLINE: &[&str] = &[
        "cannot connect to suzent server",
        "timed out connecting to suzent server",
        "serverunavailableerror",
        "backend is not running",
    ];
    // An agent that quit while starting, and said a program it runs on is
    // missing or too old (see `acp::stderr_hint`).
    const MISSING: &[&str] = &["a program it needs is missing", "needs a newer node.js"];
    if SIGN_IN.iter().any(|needle| text.contains(needle)) {
        Some(Problem::SignIn)
    } else if OFFLINE.iter().any(|needle| text.contains(needle)) {
        Some(Problem::Offline)
    } else if MISSING.iter().any(|needle| text.contains(needle)) {
        Some(Problem::Missing)
    } else if LIMITED.iter().any(|needle| text.contains(needle)) {
        Some(Problem::Limited)
    } else {
        None
    }
}

/// Note that `agent`'s turn failed with `problem`.
pub fn failed(agent: &str, problem: Problem, now: i64) {
    with(|all| {
        all.insert(
            key(agent),
            Broken {
                problem,
                probe_at: now + PROBE_EVERY,
                probe: None,
            },
        );
    })
}

/// Note that `agent` is working again: a turn of its succeeded, or a sign-in
/// verified.
pub fn recovered(agent: &str) {
    with(|all| {
        all.remove(&key(agent));
    })
}

/// A turn is starting for `agent`. If it was left out, this turn is its probe:
/// no other message is offered to it until this one has had its answer, or
/// another [`PROBE_EVERY`] has passed.
pub fn starting(agent: &str, now: i64) {
    with(|all| {
        if let Some(broken) = all.get_mut(&key(agent)) {
            broken.probe_at = broken.probe_at.max(now + PROBE_EVERY);
        }
    })
}

/// Whether the unaddressed turn `run_id` may launch for `agent` now, and why
/// not if it may not.
///
/// A healthy agent's turns always may. A broken one's may only as its probe:
/// the first such turn once a probe is due reserves it, and every other turn
/// is refused until that probe has had its answer — so turns admitted while
/// the probe was due, in several channels at once, cannot all launch. An
/// @mention does not ask: whoever named the agent wants it to try.
pub fn may_launch(agent: &str, run_id: &str, now: i64) -> Result<(), Problem> {
    with(|all| {
        let Some(broken) = all.get_mut(&key(agent)) else {
            return Ok(());
        };
        if broken.probe.as_deref() == Some(run_id) {
            return Ok(());
        }
        if broken.probe.is_none() && now >= broken.probe_at {
            broken.probe = Some(run_id.to_string());
            broken.probe_at = now + PROBE_EVERY;
            return Ok(());
        }
        Err(broken.problem)
    })
}

/// Why `agent` should not be offered a message now, if it should not.
pub fn left_out(agent: &str, now: i64) -> Option<Problem> {
    with(|all| {
        all.get(&key(agent))
            .filter(|broken| now < broken.probe_at)
            .map(|broken| broken.problem)
    })
}

/// Remove `agent` from the broken set only when its recorded problem matches.
/// Used by lightweight backend probes so a healthy `/health` check clears
/// `Problem::Offline` without masking an unrelated `SignIn` or `Limited` fault.
fn clear_if(agent: &str, expected: Problem) {
    with(|all| {
        let k = key(agent);
        if all.get(&k).is_some_and(|broken| broken.problem == expected) {
            all.remove(&k);
        }
    })
}

#[derive(Clone, Debug)]
struct CachedProbe {
    url: String,
    reachable: bool,
    checked_at: i64,
}

static BACKEND_CACHE: Mutex<Option<HashMap<String, CachedProbe>>> = Mutex::new(None);

fn with_probe_cache<T>(f: impl FnOnce(&mut HashMap<String, CachedProbe>) -> T) -> T {
    let mut guard = BACKEND_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

fn probe_http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(BACKEND_CONNECT_TIMEOUT)
            .timeout(BACKEND_REQUEST_TIMEOUT)
            .build()
            .expect("reqwest client for local backend health probe")
    })
}

fn command_stem(program: &str) -> String {
    let normalized = program.replace('\\', "/");
    let file = normalized.rsplit('/').next().unwrap_or(&normalized);
    let lower = file.to_ascii_lowercase();
    lower
        .strip_suffix(".cmd")
        .or_else(|| lower.strip_suffix(".exe"))
        .or_else(|| lower.strip_suffix(".bat"))
        .unwrap_or(&lower)
        .to_string()
}

fn is_suzent_acp(command: &[String]) -> bool {
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    let has_acp = args.iter().any(|arg| arg == "acp");
    if !has_acp {
        return false;
    }
    if command_stem(program) == "suzent" {
        return true;
    }
    args.iter().any(|arg| arg == "suzent.cli")
}

fn env_override(cmd: &AgentCommand, name: &str) -> Option<String> {
    if let Some(value) = cmd.env.get(name) {
        let trimmed = value.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_string());
    }
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn arg_server_url(args: &[String]) -> Option<String> {
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        if arg == "--server-url" {
            return iter
                .next()
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty());
        }
        if let Some(value) = arg.strip_prefix("--server-url=") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
    }
    None
}

/// The local health-check URL for a daemon-backed ACP agent, if this command
/// targets one we know how to probe without spawning the agent process.
///
/// For `suzent acp`, this mirrors `suzent.client.base.get_server_url()`:
/// `--server-url` flag → `SUZENT_SERVER_URL` → `SUZENT_HOST` + (`SUZENT_PORT`
/// → `<SUZENT_DATA_DIR|~/.suzent>/runtime/server.port` → `25314`).
pub fn backend_probe_url(cmd: &AgentCommand) -> Option<String> {
    if cmd.driver != Driver::Acp || !is_suzent_acp(&cmd.command) {
        return None;
    }
    let base = arg_server_url(&cmd.command[1..])
        .or_else(|| env_override(cmd, "SUZENT_SERVER_URL"))
        .unwrap_or_else(|| {
            let raw_host = env_override(cmd, "SUZENT_HOST").unwrap_or_else(|| "localhost".into());
            let host = match raw_host.as_str() {
                "0.0.0.0" | "::" => "127.0.0.1",
                other => other,
            };
            let port = env_override(cmd, "SUZENT_PORT")
                .filter(|value| value != "0")
                .or_else(|| {
                    let data_dir = env_override(cmd, "SUZENT_DATA_DIR")
                        .map(PathBuf::from)
                        .or_else(|| dirs::home_dir().map(|home| home.join(".suzent")))?;
                    let raw = std::fs::read_to_string(data_dir.join("runtime").join("server.port"))
                        .ok()?;
                    let trimmed = raw.trim();
                    if trimmed.is_empty() || trimmed == "0" {
                        None
                    } else {
                        Some(trimmed.to_string())
                    }
                })
                .unwrap_or_else(|| SUZENT_DEFAULT_PORT.to_string());
            format!("http://{host}:{port}")
        });
    Some(format!("{}/health", base.trim_end_matches('/')))
}

async fn probe_suzent_health(url: &str) -> bool {
    let Ok(response) = probe_http_client().get(url).send().await else {
        return false;
    };
    if !response.status().is_success() {
        return false;
    }
    let Ok(payload) = response.json::<serde_json::Value>().await else {
        return false;
    };
    payload.get("app").and_then(|v| v.as_str()) == Some("suzent")
        && payload.get("status").and_then(|v| v.as_str()) == Some("ok")
}

/// Check whether a daemon-backed agent's local service is reachable without
/// spawning the agent process.
///
/// Non-daemon agents return `Ok(())` immediately. When the backend is down,
/// `agent` is marked [`Problem::Offline`] so Warden, Scry, and launch gates
/// leave it out until the backend comes back. When it responds again, only an
/// `Offline` mark is cleared — `SignIn` and `Limited` stay intact.
pub async fn probe_backend(
    agent: &str,
    cmd: &AgentCommand,
    now: i64,
    fresh: bool,
) -> Result<(), Problem> {
    let Some(url) = backend_probe_url(cmd) else {
        return Ok(());
    };
    let cached = if fresh {
        None
    } else {
        with_probe_cache(|cache| {
            cache.get(&key(agent)).and_then(|entry| {
                if entry.url == url
                    && now >= entry.checked_at
                    && now < entry.checked_at + BACKEND_PROBE_TTL
                {
                    Some(entry.reachable)
                } else {
                    None
                }
            })
        })
    };
    let reachable = match cached {
        Some(value) => value,
        None => {
            let value = probe_suzent_health(&url).await;
            with_probe_cache(|cache| {
                cache.insert(
                    key(agent),
                    CachedProbe {
                        url: url.clone(),
                        reachable: value,
                        checked_at: now,
                    },
                );
            });
            value
        }
    };
    if reachable {
        clear_if(agent, Problem::Offline);
        Ok(())
    } else {
        failed(agent, Problem::Offline, now);
        Err(Problem::Offline)
    }
}

/// Refresh backend reachability for all probeable agents in `agents` before
/// Warden or Scry selects listeners.
pub async fn refresh_readiness(cfg: &AgentConfig, agents: &[String], now: i64) {
    let mut seen = HashSet::new();
    let targets: Vec<(String, AgentCommand)> = agents
        .iter()
        .filter_map(|name| {
            let lowered = key(name);
            if !seen.insert(lowered) {
                return None;
            }
            let cmd = cfg.resolve(name)?;
            backend_probe_url(cmd)?;
            Some((name.clone(), cmd.clone()))
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    futures::future::join_all(targets.into_iter().map(|(name, cmd)| async move {
        let _ = probe_backend(&name, &cmd, now, false).await;
    }))
    .await;
}

/// Live local backend status (`"online"` or `"offline"`) for every configured
/// daemon-backed ACP agent on this device. Non-daemon agents are omitted.
///
/// Uses the same cached loopback `/health` probe as [`refresh_readiness`] (5s
/// TTL, bounded timeouts, zero CRDT/P2P sync) so UI polling stays cheap.
pub async fn local_backend_states(cfg: &AgentConfig, now: i64) -> HashMap<String, &'static str> {
    let targets: Vec<(String, AgentCommand)> = cfg
        .agents
        .iter()
        .filter_map(|(name, cmd)| {
            backend_probe_url(cmd)?;
            Some((name.clone(), cmd.clone()))
        })
        .collect();
    if targets.is_empty() {
        return HashMap::new();
    }
    futures::future::join_all(targets.into_iter().map(|(name, cmd)| async move {
        let status = match probe_backend(&name, &cmd, now, false).await {
            Ok(()) => "online",
            Err(_) => "offline",
        };
        (key(&name), status)
    }))
    .await
    .into_iter()
    .collect()
}

#[cfg(test)]
pub fn clear_probe_cache(agent: &str) {
    with_probe_cache(|cache| {
        cache.remove(&key(agent));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_sign_in_failures_from_their_text() {
        let expired = "ACP prompt turn failed: ACP request failed (code -32603): Internal error: \
                       Failed to authenticate: OAuth session expired and could not be refreshed";
        assert_eq!(classify_text(expired), Some(Problem::SignIn));
        assert_eq!(
            classify_text("Suzent authorization required. Run terminal login"),
            Some(Problem::SignIn)
        );
        assert_eq!(classify_text("turn timed out after 600s"), None);
        assert_eq!(
            classify_text(
                "Internal error: You've hit your session limit · resets 3:30am (Europe/London)"
            ),
            Some(Problem::Limited)
        );
        assert_eq!(classify_text("429 rate limited, retry in 2s"), None);
        assert_eq!(classify_text("model returned 529 overloaded"), None);
    }

    #[test]
    fn auth_required_rpc_is_sign_in_but_a_lost_session_is_not() {
        let auth = anyhow::Error::new(crate::agent::acp::RpcError {
            code: -32000,
            message: "Authentication required".into(),
        })
        .context("ACP handshake failed");
        assert_eq!(classify(&auth), Some(Problem::SignIn));
        let gone = anyhow::Error::new(crate::agent::acp::RpcError {
            code: -32000,
            message: "this authorization cannot access the requested session".into(),
        });
        assert_eq!(classify(&gone), None);
        let busy = anyhow::Error::new(crate::agent::acp::RpcError {
            code: -32603,
            message: "Internal error: rate limited".into(),
        });
        assert_eq!(classify(&busy), None);
    }

    #[test]
    fn what_a_quitting_agent_said_on_stderr_names_its_problem() {
        let closed = |hint: &str| {
            format!(
                "ACP handshake failed: agent closed the connection during `initialize` \
                 (exit code 1; it said: {hint})"
            )
        };
        assert_eq!(
            classify_text(&closed("not logged in")),
            Some(Problem::SignIn)
        );
        assert_eq!(
            classify_text(&closed("a program it needs is missing")),
            Some(Problem::Missing)
        );
        assert_eq!(
            classify_text(&closed("needs a newer node.js")),
            Some(Problem::Missing)
        );
        assert_eq!(
            classify_text(&closed("backend is not running")),
            Some(Problem::Offline)
        );
        assert_eq!(
            classify_text("ACP handshake failed: agent closed the connection during `initialize` (exit code 1)"),
            None,
            "a crash that said nothing we know is one turn's failure"
        );
    }

    #[test]
    fn a_missing_program_is_its_own_problem() {
        let error = anyhow::Error::new(std::io::Error::from(std::io::ErrorKind::NotFound))
            .context("failed to spawn ACP agent `nope`");
        assert_eq!(classify(&error), Some(Problem::Missing));
    }

    #[test]
    fn left_out_until_a_probe_is_due_or_it_recovers() {
        let agent = "health-test-probe";
        let now = 1_000;
        failed(agent, Problem::SignIn, now);
        assert_eq!(left_out(agent, now + 1), Some(Problem::SignIn));
        assert_eq!(
            left_out("HEALTH-TEST-PROBE", now + 1),
            Some(Problem::SignIn),
            "names match without case"
        );
        // Due for a probe: offered once…
        assert_eq!(left_out(agent, now + PROBE_EVERY), None);
        // …and the probe starting closes the door behind it.
        starting(agent, now + PROBE_EVERY);
        assert!(left_out(agent, now + PROBE_EVERY + 1).is_some());
        recovered(agent);
        assert_eq!(left_out(agent, now + PROBE_EVERY + 1), None);
    }

    #[test]
    fn one_probe_launches_and_the_rest_wait() {
        let agent = "health-test-one-probe";
        let now = 5_000;
        failed(agent, Problem::SignIn, now);
        assert_eq!(may_launch(agent, "run-a", now + 1), Err(Problem::SignIn));
        let due = now + PROBE_EVERY;
        // Two channels' turns were admitted while the probe was due.
        assert_eq!(may_launch(agent, "run-a", due), Ok(()));
        assert_eq!(may_launch(agent, "run-b", due), Err(Problem::SignIn));
        assert_eq!(
            may_launch(agent, "run-a", due),
            Ok(()),
            "the probe itself may retry"
        );
        // The probe failed: a fresh wait, and a fresh probe after it.
        failed(agent, Problem::SignIn, due + 5);
        assert_eq!(may_launch(agent, "run-b", due + 6), Err(Problem::SignIn));
        assert_eq!(may_launch(agent, "run-b", due + 5 + PROBE_EVERY), Ok(()));
        recovered(agent);
        assert_eq!(may_launch(agent, "run-c", 0), Ok(()));
    }

    #[test]
    fn a_healthy_agent_is_never_left_out() {
        assert_eq!(may_launch("health-test-never-failed", "r", 0), Ok(()));
        assert_eq!(left_out("health-test-never-failed", 0), None);
        starting("health-test-never-failed", 0);
        assert_eq!(left_out("health-test-never-failed", 1), None);
    }

    #[test]
    fn classifies_offline_backend_separately_from_sign_in() {
        assert_eq!(
            classify_text(
                "ACP handshake failed: ACP request failed (code -32603): \
                 Cannot connect to Suzent server. Start Suzent (or run `suzent serve`) and try again."
            ),
            Some(Problem::Offline)
        );
        assert_eq!(
            classify_text("Timed out connecting to Suzent server. Start Suzent and try again."),
            Some(Problem::Offline)
        );
        assert_eq!(
            classify_text("Cannot connect to suzent (backend is not running on this device)."),
            Some(Problem::Offline)
        );
    }

    #[test]
    fn resolves_suzent_backend_probe_url_from_args_env_and_port_file() {
        let with_flag = AgentCommand {
            driver: Driver::Acp,
            command: vec![
                "suzent".into(),
                "acp".into(),
                "--server-url".into(),
                "http://127.0.0.1:31234/".into(),
            ],
            ..Default::default()
        };
        assert_eq!(
            backend_probe_url(&with_flag).as_deref(),
            Some("http://127.0.0.1:31234/health")
        );

        let with_equals_flag = AgentCommand {
            driver: Driver::Acp,
            command: vec![
                "C:\\bin\\suzent.exe".into(),
                "acp".into(),
                "--server-url=http://127.0.0.1:31235".into(),
            ],
            ..Default::default()
        };
        assert_eq!(
            backend_probe_url(&with_equals_flag).as_deref(),
            Some("http://127.0.0.1:31235/health")
        );

        let tmp = tempfile::tempdir().unwrap();
        let runtime = tmp.path().join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::write(runtime.join("server.port"), "39991\n").unwrap();
        let mut from_port_file = AgentCommand {
            driver: Driver::Acp,
            command: vec!["suzent".into(), "acp".into()],
            ..Default::default()
        };
        from_port_file
            .env
            .insert("SUZENT_SERVER_URL".into(), String::new());
        from_port_file.env.insert("SUZENT_PORT".into(), "0".into());
        from_port_file
            .env
            .insert("SUZENT_DATA_DIR".into(), tmp.path().display().to_string());
        from_port_file
            .env
            .insert("SUZENT_HOST".into(), "127.0.0.1".into());
        assert_eq!(
            backend_probe_url(&from_port_file).as_deref(),
            Some("http://127.0.0.1:39991/health")
        );

        // Non-Suzent or non-ACP agents are never probed.
        let claude = AgentCommand {
            driver: Driver::Acp,
            command: vec!["claude-agent-acp".into()],
            ..Default::default()
        };
        assert_eq!(backend_probe_url(&claude), None);
        let argv = AgentCommand {
            driver: Driver::Argv,
            command: vec!["suzent".into(), "acp".into()],
            ..Default::default()
        };
        assert_eq!(backend_probe_url(&argv), None);
    }

    async fn spawn_health_server(body: &'static str) -> (String, tokio::task::JoinHandle<()>) {
        let app = axum::Router::new().route(
            "/health",
            axum::routing::get(move || async move {
                (
                    [(axum::http::header::CONTENT_TYPE, "application/json")],
                    body,
                )
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn backend_probe_marks_offline_recovers_on_health_and_preserves_sign_in() {
        let agent = "health-test-suzent-probe";
        // Bind and drop an ephemeral port so nothing is listening on it.
        let closed_addr = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap()
        };
        let closed_cmd = AgentCommand {
            driver: Driver::Acp,
            command: vec![
                "suzent".into(),
                "acp".into(),
                "--server-url".into(),
                format!("http://{closed_addr}"),
            ],
            ..Default::default()
        };
        clear_probe_cache(agent);
        recovered(agent);

        assert_eq!(
            probe_backend(agent, &closed_cmd, 1_000, true).await,
            Err(Problem::Offline)
        );
        assert_eq!(left_out(agent, 1_001), Some(Problem::Offline));

        // A live server with the wrong app payload still counts as offline.
        let (other_url, other_srv) =
            spawn_health_server(r#"{"app":"something-else","status":"ok"}"#).await;
        let other_cmd = AgentCommand {
            driver: Driver::Acp,
            command: vec![
                "suzent".into(),
                "acp".into(),
                "--server-url".into(),
                other_url,
            ],
            ..Default::default()
        };
        assert_eq!(
            probe_backend(agent, &other_cmd, 1_002, true).await,
            Err(Problem::Offline)
        );
        other_srv.abort();

        // A live Suzent backend clears Problem::Offline immediately.
        let (live_url, live_srv) = spawn_health_server(r#"{"app":"suzent","status":"ok"}"#).await;
        let live_cmd = AgentCommand {
            driver: Driver::Acp,
            command: vec![
                "suzent".into(),
                "acp".into(),
                "--server-url".into(),
                live_url,
            ],
            ..Default::default()
        };
        assert_eq!(probe_backend(agent, &live_cmd, 1_003, true).await, Ok(()));
        assert_eq!(left_out(agent, 1_004), None);

        // But a healthy /health probe must NOT clear an unrelated Problem::SignIn.
        failed(agent, Problem::SignIn, 1_005);
        assert_eq!(probe_backend(agent, &live_cmd, 1_006, true).await, Ok(()));
        assert_eq!(left_out(agent, 1_007), Some(Problem::SignIn));

        live_srv.abort();
        clear_probe_cache(agent);
        recovered(agent);
    }

    #[tokio::test]
    async fn local_backend_states_reports_probeable_agents_only() {
        let closed_addr = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap()
        };
        let (live_url, live_srv) = spawn_health_server(r#"{"app":"suzent","status":"ok"}"#).await;

        let mut cfg = AgentConfig::default();
        cfg.agents.insert(
            "Suzent-Up".into(),
            AgentCommand {
                driver: Driver::Acp,
                command: vec![
                    "suzent".into(),
                    "acp".into(),
                    "--server-url".into(),
                    live_url,
                ],
                ..Default::default()
            },
        );
        cfg.agents.insert(
            "Suzent-Down".into(),
            AgentCommand {
                driver: Driver::Acp,
                command: vec![
                    "suzent".into(),
                    "acp".into(),
                    "--server-url".into(),
                    format!("http://{closed_addr}"),
                ],
                ..Default::default()
            },
        );
        cfg.agents.insert(
            "claude".into(),
            AgentCommand {
                driver: Driver::Acp,
                command: vec!["claude-agent-acp".into()],
                ..Default::default()
            },
        );

        clear_probe_cache("Suzent-Up");
        clear_probe_cache("Suzent-Down");
        let states = local_backend_states(&cfg, 2_000).await;
        assert_eq!(states.get("suzent-up").copied(), Some("online"));
        assert_eq!(states.get("suzent-down").copied(), Some("offline"));
        assert!(!states.contains_key("claude"));

        live_srv.abort();
        clear_probe_cache("Suzent-Up");
        clear_probe_cache("Suzent-Down");
        recovered("Suzent-Up");
        recovered("Suzent-Down");
    }
}
