use anyhow::{Context, Result};
use std::net::SocketAddr;
use std::time::Duration;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

#[cfg(not(debug_assertions))]
#[derive(rust_embed::Embed)]
#[folder = "static/"]
struct FrontendAssets;

use crate::{
    agent, api, cli::ServeArgs, config, daemon::DaemonState, identity::DeviceIdentity, lifecycle,
};

const SHUTDOWN_GRACE_PERIOD: Duration = Duration::from_secs(5);

/// Start one circle in its own task, at most one start at a time.
///
/// The reservation is what makes concurrent startup safe: a circle stays out of
/// the active set for as long as it takes to load, so without it the initial
/// pass and the hot-reload sweep would each start their own copy.
fn start_circle_detached(cfg: config::CircleConfig, daemon: DaemonState) {
    let name = cfg.circle_name.clone();
    let id = cfg.circle_id.clone();
    tokio::spawn(async move {
        if let Err(e) = lifecycle::spawn_circle(cfg, daemon.clone()).await {
            if e.is::<lifecycle::AlreadyStarting>() {
                return;
            }
            warn!("Failed to start circle '{name}': {e}");
            daemon.record_start_error(&id, format!("{e:#}"));
        }
    });
}

pub async fn run(args: ServeArgs) -> Result<()> {
    raise_open_file_limit();

    // Managed services (launchd, systemd --user) start with a bare PATH, so
    // pull in what the user's login shell resolves before any agent-adapter
    // probing or spawning happens. See `agent::probe::adopt_login_shell_path`.
    tokio::task::spawn_blocking(agent::probe::adopt_login_shell_path)
        .await
        .ok();

    // Keep installed agent skills in step with this binary, so `enox update`
    // and `brew upgrade` refresh them. Only existing copies are rewritten.
    tokio::task::spawn_blocking(crate::commands::skills::refresh_installed)
        .await
        .ok();

    // ── Device identity: first-run setup ─────────────────────────────────────
    // On first launch, prompt for a device label. Subsequent starts auto-load
    // the saved identity silently. The identity is used to derive stable
    // per-circle keypairs (see docs/concepts/security.md).
    let device = ensure_identity()?;
    info!(
        "Device identity: {} ({})",
        device.device_label,
        device.user_handle.as_deref().unwrap_or("no user linked")
    );

    let all_configs = config::load_all().unwrap_or_default();

    let active: Vec<_> = all_configs
        .iter()
        .filter(|c| !c.disabled)
        .cloned()
        .collect();
    info!(
        "Starting Enoxian — {} circle(s) found ({} active)",
        all_configs.len(),
        active.len()
    );
    if all_configs.is_empty() {
        info!("No circles yet — waiting for `enox init` or POST /api/init via the frontend.");
    }

    let daemon = DaemonState::new();
    // Join the user's Suzent identity when Suzent runs on this computer.
    crate::suzent_link::spawn(daemon.clone());
    {
        let circles = daemon.clone();
        crate::roster_sync::spawn(
            move || crate::lifecycle::circles(&circles),
            daemon.shutdown_token.clone(),
        );
    }
    crate::device_offers::spawn(daemon.clone());
    crate::dm::spawn(daemon.clone());

    // Local API auth token — generated on first start, presented by the CLI and
    // the frontend. The API is a privileged control plane; the token stops a
    // local process (e.g. a malicious webpage) from driving it. See api::auth.
    let token = api::auth::load_or_create().context("initializing API token")?;
    info!("API token at {}", api::auth::token_path()?.display());

    // The API router is token-guarded. The frontend static assets must NOT be
    // (the browser loads them before it has the token), so they are built as a
    // separate un-authed router and merged. The token defense for the browser is
    // that the token is injected into the served HTML, which a cross-origin page
    // cannot read — not that the HTML itself is auth-gated.
    let api_app = api::router(daemon.clone(), Some(token.clone()));

    let mut app = api_app;

    // Release binaries embed the production frontend so the one-file installer
    // can always serve /app. Debug builds retain the on-disk lookup used by the
    // Vite/local development workflow.
    #[cfg(not(debug_assertions))]
    {
        use axum::{
            body::Body,
            http::{header, StatusCode, Uri},
            response::{Html, IntoResponse, Response},
            routing::get,
        };

        let index_html = FrontendAssets::get("index.html")
            .context("release binary is missing embedded frontend/index.html")?;
        let index_html = String::from_utf8(index_html.data.into_owned())
            .context("embedded frontend/index.html is not UTF-8")?;
        let injected = inject_frontend_token(&index_html, &token);
        let index_route = || {
            get({
                let html = injected.clone();
                // The page carries this device's API token: never keep a copy.
                move || async move { ([(header::CACHE_CONTROL, "no-store")], Html(html)) }
            })
        };

        async fn embedded_asset(uri: Uri) -> Response {
            let path = uri.path().trim_start_matches('/');
            let Some(asset) = FrontendAssets::get(path) else {
                return StatusCode::NOT_FOUND.into_response();
            };
            Response::builder()
                .header(header::CONTENT_TYPE, frontend_content_type(path))
                .header(header::CACHE_CONTROL, frontend_cache_control(path))
                .body(Body::from(asset.data.into_owned()))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
        }

        app = app
            .route("/app", index_route())
            .route("/app/", index_route())
            .fallback(embedded_asset);
        info!("Serving embedded frontend at /app");
    }

    #[cfg(debug_assertions)]
    {
        // Serve the compiled frontend at /app when it exists on disk. Try the
        // crate-root static dir first, then the parent workspace layout.
        let manifest = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let static_dir = [
            manifest.join("static"),
            manifest
                .parent()
                .map(|p| p.join("static"))
                .unwrap_or_default(),
        ]
        .into_iter()
        .find(|p| p.join("index.html").exists())
        .unwrap_or_else(|| manifest.join("static"));
        if static_dir.join("index.html").exists() {
            use tower_http::services::ServeDir;
            let index_html =
                std::fs::read_to_string(static_dir.join("index.html")).unwrap_or_default();
            let injected = inject_frontend_token(&index_html, &token);
            let index_route = || {
                axum::routing::get({
                    let html = injected.clone();
                    move || async move { axum::response::Html(html) }
                })
            };
            // Built assets use absolute root paths (/assets/…, /logo.svg).
            app = app
                .route("/app", index_route())
                .route("/app/", index_route())
                .fallback_service(ServeDir::new(&static_dir));
            info!("Serving frontend at /app from {}", static_dir.display());
        }
    }

    // Bind to loopback by default — the API is a privileged control plane, not
    // a public endpoint. `--bind <ip>` or `--bind-lan` opt into wider exposure.
    let ip = match args.bind {
        Some(ip) => ip,
        None if args.bind_lan => std::net::IpAddr::from([0, 0, 0, 0]),
        None => std::net::IpAddr::from([127, 0, 0, 1]),
    };
    if !ip.is_loopback() {
        warn!(
            "API bound to {ip} (non-loopback) — this control plane is now reachable off-host. \
             Ensure the network is trusted; the API token is required but exposure widens risk."
        );
    }
    // Refuse requests that name any host but this daemon's — covers the
    // un-authed frontend too, whose HTML carries the token. See api::host_guard.
    let app = app.layer(axum::middleware::from_fn_with_state(
        std::sync::Arc::new(api::host_guard::HostPolicy::new(&args.allow_hosts)),
        api::host_guard::require_known_host,
    ));

    let http_addr = SocketAddr::new(ip, args.port);
    let listener = tokio::net::TcpListener::bind(http_addr)
        .await
        .with_context(|| format!("failed to bind HTTP server on {http_addr}"))?;
    info!("HTTP/WS listening on {http_addr}");

    // Circle startup preloads the workspace and may take a while for large
    // trees. Keep that work off the server startup path so the control API
    // (especially /shutdown) is reachable as soon as the port is bound.
    {
        let d = daemon.clone();
        tokio::spawn(async move {
            // Each circle starts in its own task. Serially awaiting them let a
            // single circle that stalls in startup (a large workspace, an
            // oversized control snapshot) strand every circle after it and
            // keep the hot-reload sweep below from ever running.
            for circle_config in active {
                start_circle_detached(circle_config, d.clone());
            }

            // Hot-reload: periodically check for new circles added while the
            // daemon is running. The start reservation, not ordering, is what
            // keeps this from starting a circle the initial pass already has.
            let mut interval = tokio::time::interval(Duration::from_secs(10));
            loop {
                tokio::select! {
                    _ = d.shutdown_token.cancelled() => break,
                    _ = interval.tick() => {
                        let Ok(cfgs) = config::load_all() else {
                            continue;
                        };
                        for cfg in cfgs {
                            if !cfg.disabled && !d.is_active(&cfg.circle_id) {
                                start_circle_detached(cfg, d.clone());
                            }
                        }
                    }
                }
            }
        });
    }

    stop_on_signal(daemon.clone());

    serve_with_shutdown(
        listener,
        app,
        daemon.shutdown_token.clone(),
        SHUTDOWN_GRACE_PERIOD,
    )
    .await?;

    // The per-Circle savers also save when cancelled, but in detached tasks
    // the process can exit under. Save here, where the exit waits for it.
    for state in daemon.list() {
        if let Err(e) = crate::lifecycle::save_control(&state, &state.circle_dir).await {
            warn!("[control] {} final save failed: {e}", state.circle_name);
        }
    }

    info!("Enoxian stopped");
    Ok(())
}

/// Stop as `enox stop` does when the system asks: a service manager or a
/// shutdown sends SIGTERM and a terminal Ctrl-C, and dying on the spot would
/// lose everything since the last periodic save.
fn stop_on_signal(daemon: DaemonState) {
    tokio::spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let mut terminate = match signal(SignalKind::terminate()) {
                Ok(terminate) => terminate,
                Err(e) => return warn!("cannot listen for SIGTERM: {e}"),
            };
            tokio::select! {
                _ = terminate.recv() => {}
                Ok(()) = tokio::signal::ctrl_c() => {}
            }
        }
        #[cfg(not(unix))]
        if tokio::signal::ctrl_c().await.is_err() {
            return;
        }
        info!("Asked to stop; saving");
        daemon.shutdown();
    });
}

async fn serve_with_shutdown(
    listener: tokio::net::TcpListener,
    app: axum::Router,
    shutdown: CancellationToken,
    grace_period: Duration,
) -> Result<()> {
    let server_shutdown = shutdown.clone();
    let server = std::future::IntoFuture::into_future(
        axum::serve(listener, app).with_graceful_shutdown(async move {
            server_shutdown.cancelled().await;
        }),
    );
    tokio::pin!(server);

    tokio::select! {
        result = &mut server => result.context("axum server error"),
        _ = shutdown.cancelled() => {
            match tokio::time::timeout(grace_period, &mut server).await {
                Ok(result) => result.context("axum server error"),
                Err(_) => {
                    warn!(
                        "graceful shutdown exceeded {}s; closing remaining connections",
                        grace_period.as_secs_f64()
                    );
                    Ok(())
                }
            }
        }
    }
}

fn inject_frontend_token(index_html: &str, token: &str) -> String {
    index_html.replacen(
        "</head>",
        &format!("<script>window.__ENOX_TOKEN__=\"{token}\";</script></head>"),
        1,
    )
}

#[cfg(not(debug_assertions))]
fn frontend_content_type(path: &str) -> &'static str {
    match std::path::Path::new(path)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
    {
        "css" => "text/css; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "wasm" => "application/wasm",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

/// Files under `assets/` carry a content hash in their name (Vite), so a
/// browser can keep them for good: a new build links new names. Anything else
/// (logo.svg, favicon.svg) keeps its name across builds, so the browser checks
/// back each time instead of reloading the whole 2 MB frontend on every visit.
#[cfg(not(debug_assertions))]
fn frontend_cache_control(path: &str) -> &'static str {
    if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    }
}

/// Load the device identity or run a first-time setup prompt.
/// When running non-interactively (no TTY / ENOXIAN_DEVICE_LABEL set),
/// auto-generates with the hostname as the label.
fn ensure_identity() -> Result<DeviceIdentity> {
    if DeviceIdentity::exists() {
        return DeviceIdentity::load();
    }

    // Check env-var override first (for automated / headless setups).
    let label_from_env = std::env::var("ENOXIAN_DEVICE_LABEL")
        .ok()
        .filter(|s| !s.is_empty());

    let label = if let Some(l) = label_from_env {
        eprintln!("enoxian: first run — creating device identity '{l}'");
        l
    } else if !is_interactive() {
        // Non-interactive: auto-generate from hostname.
        let label = hostname_label();
        eprintln!("enoxian: first run — creating device identity '{label}' (set ENOXIAN_DEVICE_LABEL to override)");
        label
    } else {
        // Interactive TTY: prompt the user.
        let default = hostname_label();
        eprint!("enoxian: first run!\nDevice label [{default}]: ");
        let mut input = String::new();
        let _ = std::io::stdin().read_line(&mut input);
        let trimmed = input.trim().to_string();
        if trimmed.is_empty() {
            default
        } else {
            trimmed
        }
    };

    let device = DeviceIdentity::generate(label);
    device.save()?;
    eprintln!(
        "enoxian: identity saved to ~/.enoxian/identity.toml\n\
         Run `enox identity` to view or link a user account."
    );
    Ok(device)
}

fn is_interactive() -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        extern "C" {
            fn isatty(fd: std::os::raw::c_int) -> std::os::raw::c_int;
        }
        unsafe { isatty(std::io::stdin().as_raw_fd()) != 0 }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn hostname_label() -> String {
    std::process::Command::new("hostname")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| {
            s.trim()
                .split('.')
                .next()
                .unwrap_or("device")
                .to_lowercase()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "device".to_string())
}

/// The soft open-file limit the daemon raises itself to, capped by the hard
/// limit. macOS refuses anything above `OPEN_MAX` (10240) here even when the
/// hard limit reads "unlimited".
#[cfg(unix)]
const OPEN_FILE_TARGET: libc::rlim_t = 10_240;

/// Raise the soft open-file limit towards the hard one.
///
/// launchd starts services with a soft limit of 256. Each Circle holds an
/// Iroh endpoint (UDP sockets, relay connections, address probes), sync and
/// API sockets, and the files a workspace scan has open, so a few Circles
/// starting or catching up at once went past it: the proposal engine stopped
/// and the API refused connections with "Too many open files".
#[cfg(unix)]
fn raise_open_file_limit() {
    let mut limit = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: getrlimit/setrlimit only read and write the struct passed in.
    if unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) } != 0 {
        return;
    }
    let target = OPEN_FILE_TARGET.min(limit.rlim_max);
    if limit.rlim_cur >= target {
        return;
    }
    let before = limit.rlim_cur;
    limit.rlim_cur = target;
    if unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limit) } == 0 {
        info!("Open-file limit raised from {before} to {target}");
    } else {
        tracing::warn!(
            "could not raise the open-file limit from {before}: {}",
            std::io::Error::last_os_error()
        );
    }
}

#[cfg(not(unix))]
fn raise_open_file_limit() {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use tokio::sync::Notify;

    #[test]
    fn frontend_token_is_injected_before_head_closes() {
        let html = "<html><head><title>Enoxian</title></head><body></body></html>";
        let injected = inject_frontend_token(html, "abc123");
        assert!(injected.contains("<script>window.__ENOX_TOKEN__=\"abc123\";</script></head>"));
    }

    #[tokio::test]
    async fn shutdown_drops_connections_after_the_grace_period() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let request_started = Arc::new(Notify::new());
        let app = axum::Router::new().route(
            "/hold",
            axum::routing::get({
                let request_started = request_started.clone();
                move || {
                    let request_started = request_started.clone();
                    async move {
                        request_started.notify_one();
                        std::future::pending::<&'static str>().await
                    }
                }
            }),
        );
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve_with_shutdown(
            listener,
            app,
            shutdown.clone(),
            Duration::from_millis(25),
        ));
        let request = tokio::spawn(reqwest::get(format!("http://{address}/hold")));

        tokio::time::timeout(Duration::from_secs(1), request_started.notified())
            .await
            .expect("request did not reach the server");
        shutdown.cancel();

        let result = tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .expect("server exceeded its shutdown deadline")
            .expect("server task panicked");
        assert!(result.is_ok());
        request.abort();
    }

    #[cfg(not(debug_assertions))]
    #[test]
    fn release_frontend_contains_entry_point_and_assets() {
        assert!(FrontendAssets::get("index.html").is_some());
        assert!(FrontendAssets::get("logo.svg").is_some());
        assert_eq!(
            frontend_content_type("assets/app.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(
            frontend_content_type("assets/app.css"),
            "text/css; charset=utf-8"
        );
        assert_eq!(frontend_content_type("assets/font.woff2"), "font/woff2");
        assert_eq!(
            frontend_cache_control("assets/index-abc123.js"),
            "public, max-age=31536000, immutable"
        );
        assert_eq!(frontend_cache_control("logo.svg"), "no-cache");
    }
}
