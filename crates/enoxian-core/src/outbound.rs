//! HTTP client for hosts that are not this machine's daemon.
//!
//! The CLI's usual client carries `Authorization: Bearer <api.token>` as a
//! default header, because nearly every request it makes goes to the local
//! daemon, which requires it. That token is a privileged local credential: it
//! authorises the whole management API.
//!
//! A few commands talk to somebody else's server over plain HTTP — the pairing
//! mailbox during `enox link`, and `/peer-id` on a bootstrap host while
//! resolving a rendezvous or relay address. Reusing the daemon's client for
//! those hands the token to whoever is running that host, before the user has
//! confirmed anything. Use this client for them instead: same settings, no
//! credentials.

use std::time::Duration;

/// A client with no ambient credentials, for requests leaving this machine.
pub fn client() -> reqwest::Client {
    let builder = reqwest::Client::builder().timeout(Duration::from_secs(15));
    #[cfg(target_os = "android")]
    let builder = builder.tls_certs_only(
        webpki_root_certs::TLS_SERVER_ROOT_CERTS
            .iter()
            .filter_map(|der| reqwest::Certificate::from_der(der).ok()),
    );
    builder.build().unwrap_or_else(|_| reqwest::Client::new())
}

/// Default HTTP port a bootstrap server answers on.
const DEFAULT_PORT: u16 = 36521;

/// `http://<host>:<port>` for a `host` or `host:port`.
pub fn http_base(server: &str) -> String {
    match server.rsplit_once(':') {
        Some((h, p)) if p.parse::<u16>().is_ok() => format!("http://{h}:{p}"),
        _ => format!("http://{server}:{DEFAULT_PORT}"),
    }
}

/// How long to wait for a server's HTTPS port before taking its HTTP one.
const HTTPS_PROBE: Duration = Duration::from_secs(4);

/// The address to reach a bootstrap server named by `host` or `host:port`:
/// `https://<host>` when it answers there, as one running the Iroh relay does,
/// otherwise [`http_base`]. A named port is taken as it is, over HTTP.
///
/// Both ports serve the same mailboxes and blobs, so two devices that settle
/// on different ones still meet.
pub async fn reachable_base(client: &reqwest::Client, server: &str) -> String {
    let has_port = matches!(server.rsplit_once(':'), Some((_, p)) if p.parse::<u16>().is_ok());
    if !has_port {
        let https = format!("https://{server}");
        let answered = client
            .get(format!("{https}/version"))
            .timeout(HTTPS_PROBE)
            .send()
            .await
            .is_ok_and(|r| r.status().is_success());
        if answered {
            return https;
        }
    }
    http_base(server)
}

#[cfg(test)]
mod tests {
    /// A server that does not answer HTTPS is reached on its HTTP port, and
    /// a named port is used as it is.
    #[tokio::test]
    async fn without_https_the_http_port_is_used() {
        let client = super::client();
        assert_eq!(
            super::reachable_base(&client, "127.0.0.1").await,
            "http://127.0.0.1:36521"
        );
        assert_eq!(
            super::reachable_base(&client, "localhost:9999").await,
            "http://localhost:9999"
        );
    }

    #[test]
    fn a_bare_host_gets_the_default_port() {
        assert_eq!(
            super::http_base("relay.enoxian.com"),
            "http://relay.enoxian.com:36521"
        );
        assert_eq!(
            super::http_base("relay.enoxian.com:36521"),
            "http://relay.enoxian.com:36521"
        );
    }

    #[test]
    fn an_explicit_port_is_kept() {
        assert_eq!(super::http_base("localhost:9999"), "http://localhost:9999");
    }

    /// A host whose tail merely looks port-ish must not be mistaken for one.
    #[test]
    fn a_non_numeric_tail_is_not_a_port() {
        assert_eq!(
            super::http_base("relay.enoxian.com:pair"),
            "http://relay.enoxian.com:pair:36521"
        );
    }

    /// The point of this module. If a default `Authorization` header ever gets
    /// added here, every pairing request starts leaking the daemon token to a
    /// third-party server.
    #[tokio::test]
    async fn the_outbound_client_sends_no_authorization_header() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let captured = seen.clone();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            if let Ok((mut stream, _)) = listener.accept().await {
                use tokio::io::{AsyncReadExt, AsyncWriteExt};
                let mut buf = vec![0u8; 4096];
                let n = stream.read(&mut buf).await.unwrap_or(0);
                captured
                    .lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).to_string());
                let _ = stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .await;
            }
        });

        let _ = super::client()
            .get(format!("http://{addr}/pair/abc/offer"))
            .send()
            .await;

        let request = seen.lock().unwrap().join("");
        assert!(
            !request.to_ascii_lowercase().contains("authorization"),
            "outbound request carried credentials:\n{request}"
        );
    }
}
