//! `Host` header allowlist — the defence against DNS rebinding.
//!
//! The token (see [`super::auth`]) keeps cross-origin pages out of the API, and
//! the frontend gets that token injected into the HTML served at `/app`. A
//! cross-origin page cannot read that HTML — unless it stops being
//! cross-origin. In a DNS rebinding attack a site the operator visits points
//! its own name at `127.0.0.1` once the page has loaded; its scripts then fetch
//! `http://attacker.example:36521/app` as a *same-origin* request, read the
//! injected token, and drive the whole control plane. CORS does not apply,
//! because nothing is cross-origin any more.
//!
//! What the attacker cannot change is the name in the URL, which the browser
//! sends as `Host`. So every request — API, WebSocket, and static frontend
//! alike — must name this daemon by a host it answers to:
//!
//! - an IP literal (`127.0.0.1`, `[::1]`, a LAN address under `--bind-lan`):
//!   rebinding needs a DNS name, so a literal address is never the attack;
//! - `localhost` or any `*.localhost` name, which resolve only to loopback
//!   (RFC 6761) — this is what lets the webapp live at `enoxian.localhost`;
//! - a name the operator allowed with `--allow-host` (for example a machine's
//!   `.local` or tailnet name when the API is bound beyond loopback).
//!
//! A request with no `Host` at all is let through: every browser sends one, so
//! only non-browser clients (HTTP/1.0 tools) omit it, and those were never the
//! threat.

use axum::{
    body::Body,
    extract::State,
    http::{header, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::IpAddr;
use std::sync::Arc;

/// The extra host names, beyond IP literals and `*.localhost`, this daemon
/// answers to.
#[derive(Debug, Clone, Default)]
pub struct HostPolicy {
    extra: Vec<String>,
}

impl HostPolicy {
    pub fn new<I, S>(extra: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        Self {
            extra: extra
                .into_iter()
                .map(|h| normalize(h.as_ref()).to_string())
                .filter(|h| !h.is_empty())
                .collect(),
        }
    }

    /// Whether a `Host` header value (`name`, `name:port`, `[v6]:port`) names
    /// this daemon.
    pub fn allows(&self, host_header: &str) -> bool {
        let Some(host) = strip_port(host_header.trim()) else {
            return false;
        };
        if let Some(v6) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
            return v6.parse::<std::net::Ipv6Addr>().is_ok();
        }
        if host.parse::<IpAddr>().is_ok() {
            return true;
        }
        let name = normalize(host);
        if name == "localhost" || name.ends_with(".localhost") {
            return true;
        }
        self.extra.contains(&name)
    }
}

/// Lowercase, and drop one trailing dot (`localhost.` is `localhost`).
fn normalize(host: &str) -> String {
    let h = host.trim().to_ascii_lowercase();
    h.strip_suffix('.').map(str::to_string).unwrap_or(h)
}

/// Split the port off a `Host` value. `None` when the value is malformed.
fn strip_port(host: &str) -> Option<&str> {
    if host.is_empty() {
        return None;
    }
    if host.starts_with('[') {
        // `[v6]` or `[v6]:port`
        let end = host.find(']')?;
        let rest = &host[end + 1..];
        if !rest.is_empty() && !is_port(rest.strip_prefix(':')?) {
            return None;
        }
        return Some(&host[..=end]);
    }
    match host.rsplit_once(':') {
        // A bare IPv6 address is not a valid `Host`; more than one colon is junk.
        Some((name, _)) if name.contains(':') => None,
        Some((name, port)) if is_port(port) && !name.is_empty() => Some(name),
        Some(_) => None,
        None => Some(host),
    }
}

fn is_port(s: &str) -> bool {
    !s.is_empty() && s.len() <= 5 && s.bytes().all(|b| b.is_ascii_digit())
}

/// Middleware: refuse any request whose `Host` this daemon does not answer to.
pub async fn require_known_host(
    State(policy): State<Arc<HostPolicy>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .map(|v| v.to_str().unwrap_or(""))
        .or_else(|| req.uri().authority().map(|a| a.as_str()));
    match host {
        Some(h) if !policy.allows(h) => (
            StatusCode::FORBIDDEN,
            format!(
                "enoxian: refusing request for host '{h}'. Open the app at \
                 http://localhost:<port>/app, or start the daemon with \
                 --allow-host <name> to answer to this name.\n"
            ),
        )
            .into_response(),
        _ => next.run(req).await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_ip_literals_and_localhost_names() {
        let p = HostPolicy::default();
        for h in [
            "127.0.0.1",
            "127.0.0.1:36521",
            "192.168.1.20:36521",
            "[::1]",
            "[::1]:36521",
            "localhost",
            "localhost:36521",
            "LOCALHOST.:36521",
            "enoxian.localhost:36521",
            "circle-a.enoxian.localhost",
        ] {
            assert!(p.allows(h), "{h} should be allowed");
        }
    }

    #[test]
    fn refuses_other_names_and_junk() {
        let p = HostPolicy::default();
        for h in [
            "attacker.example",
            "attacker.example:36521",
            "localhost.attacker.example",
            "notlocalhost",
            "enoxian.local:36521",
            "",
            ":36521",
            "::1",
            "[::1",
            "[::1]x",
            "[nope]:1",
            "localhost:port",
            "127.0.0.1:36521:1",
        ] {
            assert!(!p.allows(h), "{h:?} should be refused");
        }
    }

    #[test]
    fn allows_operator_configured_names() {
        let p = HostPolicy::new(["MyMac.local", "box.tailnet.ts.net."]);
        assert!(p.allows("mymac.local:36521"));
        assert!(p.allows("box.tailnet.ts.net"));
        assert!(!p.allows("other.local:36521"));
    }

    #[tokio::test]
    async fn middleware_guards_every_route() {
        use axum::{routing::get, Router};
        use tower::ServiceExt;

        let app = Router::new().route("/app", get(|| async { "ok" })).layer(
            axum::middleware::from_fn_with_state(
                Arc::new(HostPolicy::default()),
                require_known_host,
            ),
        );
        let req = |host: Option<&str>| {
            let mut b = Request::builder().uri("/app");
            if let Some(h) = host {
                b = b.header(header::HOST, h);
            }
            b.body(Body::empty()).unwrap()
        };

        let ok = app
            .clone()
            .oneshot(req(Some("127.0.0.1:36521")))
            .await
            .unwrap();
        assert_eq!(ok.status(), StatusCode::OK);
        let rebound = app
            .clone()
            .oneshot(req(Some("attacker.example:36521")))
            .await
            .unwrap();
        assert_eq!(rebound.status(), StatusCode::FORBIDDEN);
        let no_host = app.oneshot(req(None)).await.unwrap();
        assert_eq!(no_host.status(), StatusCode::OK);
    }
}
