//! An Iroh relay inside `enox bootstrap serve`, behind `iroh-relay-server`.
//!
//! Members of an Iroh Circle meet through a relay before they can punch a
//! direct path, and fall back to it when they cannot. Running it here keeps a
//! self-hosted Circle at one server and one binary, as with libp2p.
//!
//! In production this server owns HTTPS on 443 with a Let's Encrypt
//! certificate (TLS-ALPN-01, so nothing else may hold 443). There the relay's
//! WebSocket (`/relay`) goes to the Iroh relay, and every other path to the
//! bootstrap site, so `enox link` and Suzent reach `/pair` and `/invite` over
//! TLS at the same address as the relay. Plain HTTP on 80 answers Iroh's
//! captive-portal probe, and QUIC address discovery runs on 7842 with the same
//! certificate. Dev mode serves the relay alone over plain HTTP on one port and
//! is for local testing only.

use std::{convert::Infallible, net::Ipv4Addr, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    body::Body,
    extract::ConnectInfo,
    http::{header, HeaderMap, Method, Request, Response, StatusCode},
    response::IntoResponse,
    routing::get,
    Router,
};
use hyper::{body::Incoming, server::conn::http1, service::Service as _};
use hyper_util::rt::TokioIo;
use iroh_relay::{
    server::{
        http_server::{Handlers, RelayService, RelayServiceWithNotify},
        streams::MaybeTlsStream,
        AllowAll, Metrics, QuicConfig, RelayConfig, Server, ServerConfig,
    },
    tls::default_provider,
    KeyCache,
};
use tokio::{net::TcpListener, sync::Notify, task::JoinSet};
use tower::ServiceExt as _;
use tracing::{debug, info, warn};

/// Where Iroh clients open the relay's WebSocket and probe its latency, for a
/// relay served at the root of its URL.
const RELAY_PATH: &str = "/relay";
const RELAY_PROBE_PATH: &str = "/ping";

/// How to run the relay, from `enox bootstrap serve` flags.
#[derive(Debug, Clone)]
pub enum RelayMode {
    /// Plain HTTP on this port, no TLS. Local testing only.
    Dev { port: u16 },
    /// HTTPS with a Let's Encrypt certificate for `domain`.
    Production {
        domain: String,
        https_port: u16,
        http_port: u16,
        quic_port: Option<u16>,
        contact: Option<String>,
        /// Let's Encrypt's staging directory: untrusted certificates, but no
        /// production rate limits while a deployment is being tried out.
        staging: bool,
    },
}

/// A running relay and the URL clients reach it at. Dropping it stops it.
pub struct Relay {
    pub url: String,
    _server: Option<Server>,
    _tasks: JoinSet<()>,
}

/// The URL the relay in `mode` is reached at, known before it starts so the
/// site it serves can name it.
pub fn url_of(mode: &RelayMode) -> Option<String> {
    match mode {
        RelayMode::Dev { .. } => None,
        RelayMode::Production {
            domain, https_port, ..
        } => Some(if *https_port == 443 {
            format!("https://{domain}")
        } else {
            format!("https://{domain}:{https_port}")
        }),
    }
}

/// Start the relay. In production `site` is served on the HTTPS port beside
/// it; in dev mode the site keeps its own plain HTTP port only.
pub async fn start(mode: RelayMode, site: Router) -> Result<Relay> {
    // The server builds rustls configs from the process-wide provider.
    let _ = default_provider().as_ref().clone().install_default();
    let url = url_of(&mode);
    match mode {
        RelayMode::Dev { port } => {
            let mut config = ServerConfig::default();
            config.relay = Some(RelayConfig::new((Ipv4Addr::UNSPECIFIED, port)));
            let server = Server::spawn(config)
                .await
                .context("starting the Iroh relay")?;
            let addr = server.http_addr().context("relay has no HTTP address")?;
            let url = format!("http://{}:{}", Ipv4Addr::LOCALHOST, addr.port());
            info!("  Iroh relay (dev, plain HTTP): {url}");
            Ok(Relay {
                url,
                _server: Some(server),
                _tasks: JoinSet::new(),
            })
        }
        RelayMode::Production {
            domain,
            https_port,
            http_port,
            quic_port,
            contact,
            staging,
        } => {
            let url = url.expect("production has a URL");
            let cache = crate::config::enoxian_dir()?.join("acme");
            std::fs::create_dir_all(&cache).context("creating the ACME cache directory")?;
            let mut acme = tokio_rustls_acme::AcmeConfig::new([domain.clone()])
                .directory_lets_encrypt(!staging)
                .cache(tokio_rustls_acme::caches::DirCache::new(cache));
            if let Some(contact) = contact {
                acme = acme.contact_push(format!("mailto:{contact}"));
            }
            let mut state = acme.state();
            let tls = server_tls(state.resolver());
            let acceptor = Tls::Acme(state.acceptor(), Arc::new(tls.clone()));

            let mut tasks = JoinSet::new();
            tasks.spawn(async move {
                use futures::StreamExt as _;
                while let Some(event) = state.next().await {
                    match event {
                        Ok(ok) => debug!("acme: {ok:?}"),
                        Err(err) => warn!("acme: {err:?}"),
                    }
                }
            });
            let https = TcpListener::bind((Ipv4Addr::UNSPECIFIED, https_port))
                .await
                .with_context(|| format!("binding HTTPS on port {https_port}"))?;
            tasks.spawn(serve_https(https, acceptor, relay_service(), site));
            let http = TcpListener::bind((Ipv4Addr::UNSPECIFIED, http_port))
                .await
                .with_context(|| format!("binding HTTP on port {http_port}"))?;
            tasks.spawn(async move {
                if let Err(err) = axum::serve(http, captive_portal()).await {
                    warn!("captive-portal service stopped: {err}");
                }
            });
            let server = match quic_port {
                Some(port) => {
                    let mut config = ServerConfig::default();
                    let mut quic = QuicConfig::new((Ipv4Addr::UNSPECIFIED, port));
                    quic.server_config = Some(tls);
                    config.quic = Some(quic);
                    Some(
                        Server::spawn(config)
                            .await
                            .context("starting QUIC address discovery")?,
                    )
                }
                None => None,
            };
            info!(
                "  Iroh relay, /pair and /invite: {url} (Let's Encrypt{})",
                if staging { " staging" } else { "" }
            );
            Ok(Relay {
                url,
                _server: server,
                _tasks: tasks,
            })
        }
    }
}

/// TLS for the HTTPS port and QUIC, with certificates from `resolver`.
fn server_tls(resolver: Arc<dyn rustls::server::ResolvesServerCert>) -> rustls::ServerConfig {
    let mut config = rustls::ServerConfig::builder_with_provider(default_provider())
        .with_safe_default_protocol_versions()
        .expect("the provider supports the default protocol versions")
        .with_no_client_auth()
        .with_cert_resolver(resolver);
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config
}

fn relay_service() -> RelayService {
    let mut headers = HeaderMap::new();
    headers.insert(
        header::STRICT_TRANSPORT_SECURITY,
        "max-age=63072000; includeSubDomains".parse().unwrap(),
    );
    RelayService::new(
        Handlers::default(),
        headers,
        None,
        KeyCache::new(1024),
        Arc::new(AllowAll),
        Arc::new(Metrics::default()),
    )
}

/// How the HTTPS port terminates TLS.
enum Tls {
    /// Let's Encrypt; answers TLS-ALPN-01 challenges itself.
    Acme(tokio_rustls_acme::AcmeAcceptor, Arc<rustls::ServerConfig>),
    /// A fixed certificate, for tests.
    #[cfg_attr(not(test), allow(dead_code))]
    Manual(tokio_rustls::TlsAcceptor),
}

/// Serve HTTPS: the relay's WebSocket to the relay, the rest to `site`.
async fn serve_https(listener: TcpListener, tls: Tls, relay: RelayService, site: Router) {
    let tls = Arc::new(tls);
    let site = site.merge(relay_pages());
    loop {
        let (tcp, peer) = match listener.accept().await {
            Ok(accepted) => accepted,
            Err(err) => {
                warn!("HTTPS accept failed: {err}");
                continue;
            }
        };
        let (tls, relay, site) = (tls.clone(), relay.clone(), site.clone());
        tokio::spawn(async move {
            let stream = match &*tls {
                Tls::Acme(acceptor, config) => match acceptor.accept(tcp).await {
                    Ok(Some(start)) => start.into_stream(config.clone()).await,
                    // A TLS-ALPN-01 challenge, answered by the acceptor.
                    Ok(None) => return,
                    Err(err) => Err(err),
                },
                Tls::Manual(acceptor) => acceptor.accept(tcp).await,
            };
            let stream = match stream {
                Ok(stream) => stream,
                Err(err) => {
                    debug!("TLS handshake with {peer} failed: {err}");
                    return;
                }
            };
            let relay = RelayServiceWithNotify::new(relay, Arc::new(Notify::new()));
            let service = hyper::service::service_fn(move |mut request: Request<Incoming>| {
                let relay = relay.clone();
                let site = site.clone();
                async move {
                    if request.method() == Method::GET && request.uri().path() == RELAY_PATH {
                        return Ok::<_, Infallible>(match relay.call(request).await {
                            Ok(response) => response.map(Body::new),
                            Err(err) => {
                                debug!("relay request failed: {err}");
                                StatusCode::INTERNAL_SERVER_ERROR.into_response()
                            }
                        });
                    }
                    request.extensions_mut().insert(ConnectInfo(peer));
                    site.oneshot(request.map(Body::new)).await
                }
            });
            // The relay takes over the connection after the WebSocket upgrade,
            // and expects to find this stream type underneath.
            let io = TokioIo::new(MaybeTlsStream::Tls(stream));
            if let Err(err) = http1::Builder::new()
                .serve_connection(io, service)
                .with_upgrades()
                .await
            {
                debug!("HTTPS connection from {peer} ended: {err}");
            }
        });
    }
}

/// What the Iroh relay serves besides its WebSocket: clients probe latency at
/// `/ping`.
fn relay_pages() -> Router {
    Router::new()
        .route(
            RELAY_PROBE_PATH,
            get(|| async { ([(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")], "") }),
        )
        .route("/healthz", get(|| async { r#"{"status":"ok"}"# }))
}

/// Plain HTTP for Iroh's captive-portal check: it expects 204 and its
/// challenge echoed back.
fn captive_portal() -> Router {
    Router::new().route(
        "/generate_204",
        get(|headers: HeaderMap| async move {
            let mut response = Response::new(Body::empty());
            *response.status_mut() = StatusCode::NO_CONTENT;
            if let Some(challenge) = headers
                .get("X-Iroh-Challenge")
                .and_then(|c| c.to_str().ok())
                .filter(|c| {
                    !c.is_empty()
                        && c.len() < 64
                        && c.chars()
                            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
                })
            {
                if let Ok(value) = format!("response {challenge}").parse() {
                    response.headers_mut().insert("X-Iroh-Response", value);
                }
            }
            response
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::{
        endpoint::{presets, PortmapperConfig},
        Endpoint, EndpointAddr, RelayMode as ClientRelayMode, RelayUrl, SecretKey,
    };

    /// A self-signed certificate for `localhost`, and the TLS that serves it.
    fn self_signed() -> (rustls::pki_types::CertificateDer<'static>, Tls) {
        let _ = default_provider().as_ref().clone().install_default();
        let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()]).unwrap();
        let der = cert.cert.der().clone();
        let key =
            rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();
        let mut config = rustls::ServerConfig::builder_with_provider(default_provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![der.clone()], key)
            .unwrap();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        (
            der,
            Tls::Manual(tokio_rustls::TlsAcceptor::from(Arc::new(config))),
        )
    }

    /// The HTTPS port serves the pairing mailbox and the relay together, and
    /// a device on it meets one on the plain-HTTP port in the same mailbox.
    #[tokio::test]
    async fn the_https_port_serves_pairing_and_the_relay() {
        const ALPN: &[u8] = b"enoxian-relay-test";
        let (root, tls) = self_signed();
        let site = Router::new().nest(
            "/pair",
            crate::pair_mailbox::router(crate::pair_mailbox::MailboxState::new()),
        );
        let https = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = https.local_addr().unwrap().port();
        tokio::spawn(serve_https(https, tls, relay_service(), site.clone()));
        let plain = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let plain_port = plain.local_addr().unwrap().port();
        tokio::spawn(async move {
            axum::serve(
                plain,
                site.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
        });

        let client = reqwest::Client::builder()
            .add_root_certificate(reqwest::Certificate::from_der(&root).unwrap())
            .no_proxy()
            .build()
            .unwrap();
        let base = format!("https://localhost:{port}");
        let id = "ab".repeat(crate::pair_mailbox::ID_LEN);
        let put = client
            .post(format!("{base}/pair/{id}/hello"))
            .body("sealed")
            .send()
            .await
            .unwrap();
        assert!(put.status().is_success(), "{}", put.status());
        let got = client
            .get(format!("http://127.0.0.1:{plain_port}/pair/{id}/hello"))
            .send()
            .await
            .unwrap();
        assert_eq!(got.bytes().await.unwrap(), "sealed");
        let ping = client.get(format!("{base}/ping")).send().await.unwrap();
        assert_eq!(ping.status(), reqwest::StatusCode::OK);

        let url: RelayUrl = format!("{base}/").parse().unwrap();
        let endpoint = || async {
            Endpoint::builder(presets::Minimal)
                .secret_key(SecretKey::generate())
                .alpns(vec![ALPN.to_vec()])
                .relay_mode(ClientRelayMode::custom([url.clone()]))
                .ca_tls_config(iroh_relay::tls::CaTlsConfig::custom_roots([root.clone()]))
                .portmapper_config(PortmapperConfig::Disabled)
                .clear_ip_transports()
                .bind()
                .await
                .unwrap()
        };
        let (a, b) = (endpoint().await, endpoint().await);
        tokio::time::timeout(std::time::Duration::from_secs(10), a.online())
            .await
            .expect("endpoint never registered with the relay over HTTPS");
        let server = a.clone();
        tokio::spawn(async move {
            let conn = server.accept().await.unwrap().await.unwrap();
            let (mut send, mut recv) = conn.accept_bi().await.unwrap();
            let got = recv.read_to_end(64).await.unwrap();
            send.write_all(&got).await.unwrap();
            send.finish().unwrap();
            conn.closed().await;
        });
        let conn = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            b.connect(EndpointAddr::new(a.id()).with_relay_url(url.clone()), ALPN),
        )
        .await
        .expect("connecting through the HTTPS relay timed out")
        .unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(b"over https").await.unwrap();
        send.finish().unwrap();
        assert_eq!(recv.read_to_end(64).await.unwrap(), b"over https");
        conn.close(0u32.into(), b"done");
        b.close().await;
        a.close().await;
    }

    /// Two endpoints that can only meet through the embedded relay do meet.
    #[tokio::test]
    async fn iroh_endpoints_connect_through_the_embedded_relay() {
        const ALPN: &[u8] = b"enoxian-relay-test";
        let relay = start(RelayMode::Dev { port: 0 }, Router::new())
            .await
            .unwrap();
        let url: RelayUrl = relay.url.parse().unwrap();
        let endpoint = || async {
            Endpoint::builder(presets::Minimal)
                .secret_key(SecretKey::generate())
                .alpns(vec![ALPN.to_vec()])
                .relay_mode(ClientRelayMode::custom([url.clone()]))
                .portmapper_config(PortmapperConfig::Disabled)
                .clear_ip_transports()
                .bind()
                .await
                .unwrap()
        };
        let (a, b) = (endpoint().await, endpoint().await);
        tokio::time::timeout(std::time::Duration::from_secs(10), a.online())
            .await
            .expect("endpoint never registered with the relay");

        let server = a.clone();
        tokio::spawn(async move {
            let conn = server.accept().await.unwrap().await.unwrap();
            let (mut send, mut recv) = conn.accept_bi().await.unwrap();
            let got = recv.read_to_end(64).await.unwrap();
            send.write_all(&got).await.unwrap();
            send.finish().unwrap();
            conn.closed().await;
        });

        let conn = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            b.connect(EndpointAddr::new(a.id()).with_relay_url(url.clone()), ALPN),
        )
        .await
        .expect("connecting through the relay timed out")
        .unwrap();
        let (mut send, mut recv) = conn.open_bi().await.unwrap();
        send.write_all(b"through the relay").await.unwrap();
        send.finish().unwrap();
        assert_eq!(recv.read_to_end(64).await.unwrap(), b"through the relay");
        assert!(conn.paths().iter().all(|path| path.is_relay()));
        conn.close(0u32.into(), b"done");
        b.close().await;
        a.close().await;
    }
}
