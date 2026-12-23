use clap::Parser;
use enoxian::cli::{AgentCli, AgentCommands, BootstrapAction, DaemonAction};

use enoxian::commands::daemon_root;
use enoxian::commands::overview::Scoped;
use enoxian::resolve::{Choice, CircleRef};

/// Circles known to this device: from the running daemon's `GET /circles`
/// first, so sandboxed agents (which may not be able to read secret
/// `~/.enoxian/circles/*/config.toml` files on disk) resolve circles
/// identically to `enox circles`, else from local disk configs.
async fn known_circles(client: &reqwest::Client, root: &str) -> Vec<CircleRef> {
    let mut circles: Vec<CircleRef> = Vec::new();
    if let Ok(resp) = client.get(format!("{root}/circles")).send().await {
        if resp.status().is_success() {
            if let Ok(serde_json::Value::Array(arr)) = resp.json::<serde_json::Value>().await {
                for item in arr {
                    if let (Some(id), Some(name)) =
                        (item["circle_id"].as_str(), item["circle_name"].as_str())
                    {
                        circles.push(CircleRef {
                            circle_id: id.to_string(),
                            circle_name: name.to_string(),
                            disabled: item["disabled"].as_bool().unwrap_or(false),
                            workspace: item["workspace"]["path"]
                                .as_str()
                                .unwrap_or_default()
                                .to_string(),
                        });
                    }
                }
            }
        }
    }

    if circles.is_empty() {
        if let Ok(configs) = enoxian::config::load_all() {
            circles = configs.iter().map(CircleRef::from).collect();
        }
    }
    circles
}

fn api_base(root: &str, circle_id: &str) -> String {
    format!("{root}/circles/{circle_id}/api")
}

/// What a per-circle command acts on.
enum Target {
    /// The per-circle API base URL, e.g. http://127.0.0.1:36521/circles/<uuid>/api
    One(String),
    /// No circle was named and several are running.
    Several(Vec<Scoped>),
}

async fn resolve_target(
    client: &reqwest::Client,
    root: &str,
    circle_hint: Option<&str>,
) -> anyhow::Result<Target> {
    let circles = known_circles(client, root).await;
    if let Some(hint) = circle_hint {
        if circles.is_empty() && uuid::Uuid::parse_str(hint).is_ok() {
            return Ok(Target::One(api_base(root, hint)));
        }
        if !circles.is_empty() {
            let circle = enoxian::resolve::resolve_refs(hint, &circles)?;
            return Ok(Target::One(api_base(root, &circle.circle_id)));
        }
    }
    let cwd = std::env::current_dir().ok();
    Ok(
        match enoxian::resolve::choose_default(&circles, cwd.as_deref())? {
            Choice::One(circle) => Target::One(api_base(root, &circle.circle_id)),
            Choice::Several(several) => Target::Several(
                several
                    .into_iter()
                    .map(|circle| Scoped {
                        base: api_base(root, &circle.circle_id),
                        circle: circle.clone(),
                    })
                    .collect(),
            ),
        },
    )
}

impl Target {
    /// The per-circle API base URL of the one circle a command acts on, or an
    /// error naming the circles it could mean.
    fn single(self) -> anyhow::Result<String> {
        match self {
            Target::One(base) => Ok(base),
            Target::Several(several) => {
                let circles: Vec<_> = several.iter().map(|s| &s.circle).collect();
                Err(enoxian::resolve::ambiguous(&circles))
            }
        }
    }
}

async fn resolve_api_base(
    client: &reqwest::Client,
    root: &str,
    circle_hint: Option<&str>,
) -> anyhow::Result<String> {
    resolve_target(client, root, circle_hint).await?.single()
}

/// Read-only commands run against every circle when no circle was named and
/// several are running. `None` when `cmd` is not one of them.
async fn overview(
    client: &reqwest::Client,
    circles: &[Scoped],
    cmd: &AgentCommands,
    json: bool,
) -> Option<anyhow::Result<()>> {
    use enoxian::commands::{inbox, overview, proposals, runs, status, tasks, who};
    Some(match cmd {
        AgentCommands::Status => {
            let results =
                overview::fetch_all(circles, |b| async move { status::fetch(client, &b).await })
                    .await;
            overview::print(&results, json, |v| println!("{}", status::summary(v)))
        }
        AgentCommands::Who => {
            let results =
                overview::fetch_all(circles, |b| async move { who::fetch(client, &b).await }).await;
            overview::print(&results, json, who::render)
        }
        AgentCommands::Tasks { status: filter } => {
            let filter = filter.as_deref();
            let results = overview::fetch_all(circles, |b| async move {
                tasks::fetch(client, &b, filter).await
            })
            .await;
            overview::print(&results, json, tasks::render)
        }
        AgentCommands::Runs(args) if args.action.is_none() => {
            let results =
                overview::fetch_all(circles, |b| async move { runs::fetch(client, &b).await })
                    .await;
            overview::print(&results, json, runs::render).map(|()| {
                if !json {
                    println!("\nStop one with: enox --circle <name> runs stop <id>");
                }
            })
        }
        AgentCommands::Inbox(args) if args.action.is_none() => {
            let agent = inbox::agent_name(args.agent.clone());
            let agent = agent.as_str();
            let results =
                overview::fetch_all(
                    circles,
                    |b| async move { inbox::fetch(client, &b, agent).await },
                )
                .await;
            overview::print(&results, json, |v| {
                inbox::render(v, agent);
            })
            .map(|()| {
                if !json {
                    println!("\nTake one with: enox --circle <name> inbox claim <id>");
                }
            })
        }
        AgentCommands::Proposal(args)
            if matches!(args.action, enoxian::cli::ProposalAction::List) =>
        {
            let results = overview::fetch_all(circles, |b| async move {
                proposals::fetch_list(client, &b).await
            })
            .await;
            overview::print(&results, json, proposals::render_list)
        }
        _ => return None,
    })
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    // One TLS provider for the whole process: aws-lc-rs, whose default key
    // exchange leads with the post-quantum X25519MLKEM768. A relay build also
    // compiles ring in (`iroh-relay`'s server needs it), and with two
    // providers present rustls picks neither on its own.
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("enoxian=info".parse()?),
        )
        .init();

    let cli = AgentCli::parse();
    if let AgentCommands::AcpAuthWorker { directory } = &cli.command {
        return enoxian::agent::auth_terminal::worker(directory).await;
    }
    let actor_token = cli.token.clone();
    // Present the local API token on every request (the daemon requires it).
    // Read from ~/.enoxian/api.token, written by the daemon on first start.
    let client = {
        let mut builder = reqwest::Client::builder();
        if let Some(token) = enoxian::api::auth::load() {
            let mut headers = reqwest::header::HeaderMap::new();
            if let Ok(val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {token}")) {
                headers.insert(reqwest::header::AUTHORIZATION, val);
            }
            builder = builder.default_headers(headers);
        }
        builder.build().unwrap_or_else(|_| reqwest::Client::new())
    };
    let root = daemon_root();

    match cli.command {
        AgentCommands::AcpAuthWorker { .. } => unreachable!(),
        AgentCommands::Init(args) => enoxian::commands::init::run(args).await,
        AgentCommands::Enter(args) => enoxian::commands::enter::run(args, &client).await,
        AgentCommands::Link(args) => enoxian::commands::link::run(args, &client).await,
        AgentCommands::Invite(args) => {
            let configs = enoxian::config::load_all()?;
            let cfg = enoxian::resolve::resolve(&args.circle, &configs).map_err(|_| {
                anyhow::anyhow!(
                    "circle '{}' not found — run `enox circles` to list known circles",
                    args.circle
                )
            })?;
            let api_base = format!("{}/circles/{}/api", root, cfg.circle_id);
            enoxian::commands::invite::run(args, &client, &api_base).await
        }
        AgentCommands::Circles => enoxian::commands::circles::run(&client, &root, cli.json).await,
        AgentCommands::Open => enoxian::commands::open::run(&root).await,
        AgentCommands::Start { port } => enoxian::commands::start::run(port).await,
        AgentCommands::Stop => {
            if enoxian::commands::service::is_installed() {
                let _ = enoxian::commands::stop::run(&client, &root).await;
                enoxian::commands::service::stop_managed()
            } else {
                enoxian::commands::stop::run(&client, &root).await
            }
        }
        AgentCommands::Daemon(args) => match args.action {
            DaemonAction::Run(args) => match enoxian::commands::serve::run(args).await {
                Ok(()) => {
                    // Graceful cleanup has completed. Exit directly instead of
                    // waiting indefinitely for third-party blocking runtime
                    // work (for example DNS/filesystem workers) to unwind.
                    std::process::exit(0)
                }
                Err(error) => Err(error),
            },
        },
        AgentCommands::Bootstrap(args) => match args.action {
            BootstrapAction::Serve(args) => {
                enoxian::bootstrap::run(
                    args.port,
                    args.advertise_host.as_deref(),
                    enoxian::bootstrap::IrohRelayFlags {
                        enabled: args.iroh_relay,
                        dev_port: args.iroh_relay_dev_port,
                        acme_contact: args.acme_contact.clone(),
                        acme_staging: args.acme_staging,
                    },
                )
                .await
            }
        },
        AgentCommands::Service(args) => {
            enoxian::commands::service::run(args.action, &client, &root).await
        }
        AgentCommands::Update {
            dev,
            src,
            no_pull,
            features,
            status,
            check,
            release,
            record_stable,
        } => {
            enoxian::commands::update::run(
                dev,
                enoxian::commands::update::DevOptions {
                    src,
                    no_pull,
                    features,
                },
                status,
                check,
                release,
                record_stable,
            )
            .await
        }
        AgentCommands::Skills(args) => enoxian::commands::skills::run(args.action),
        AgentCommands::UpdateApply(args) => enoxian::commands::update::apply(args),
        AgentCommands::Identity(enoxian::cli::IdentityArgs {
            action: enoxian::cli::IdentityAction::LinkSuzent { replace },
        }) => enoxian::commands::identity::link_suzent(&client, &root, replace).await,
        AgentCommands::Identity(args) => enoxian::commands::identity::run(args),

        // Local workspace commands — operate on the circle's files/config
        // directly, no daemon API round-trip. Handled before the API-base
        // resolution below since they need neither the daemon nor a base URL.
        AgentCommands::Agent(args) => {
            use enoxian::cli::AgentAction;
            match args.action {
                AgentAction::Run { agent, task } => {
                    let base = resolve_api_base(&client, &root, cli.circle.as_deref()).await?;
                    let registered =
                        enoxian::commands::register::issue(&client, &base, &agent, true).await?;
                    enoxian::commands::agent::run(
                        cli.circle.as_deref(),
                        agent,
                        task,
                        &registered.token,
                    )
                    .await
                }
                AgentAction::List => enoxian::commands::agent::list(),
                AgentAction::Plugins { registry, search } => {
                    enoxian::commands::agent::plugins(registry, search).await
                }
                AgentAction::Install {
                    plugin,
                    handle,
                    upgrade,
                    allow_unverified,
                } => {
                    let options = enoxian::agent::plugin::InstallOptions {
                        handle,
                        upgrade,
                        allow_unverified,
                    };
                    enoxian::commands::agent::install(plugin, options).await?;
                    enoxian::commands::agent::readvertise(&client, &root).await;
                    Ok(())
                }
                AgentAction::Uninstall { plugin } => {
                    enoxian::commands::agent::uninstall(plugin)?;
                    enoxian::commands::agent::readvertise(&client, &root).await;
                    Ok(())
                }
                AgentAction::Registry { action } => match action {
                    enoxian::cli::RegistryAction::Refresh => {
                        enoxian::commands::agent::registry_refresh().await
                    }
                },
                AgentAction::Add {
                    name,
                    driver,
                    working_dir,
                    command,
                } => {
                    enoxian::commands::agent::add(name, driver, working_dir, command)?;
                    enoxian::commands::agent::readvertise(&client, &root).await;
                    Ok(())
                }
                AgentAction::Remove { name } => {
                    enoxian::commands::agent::remove(name)?;
                    enoxian::commands::agent::readvertise(&client, &root).await;
                    Ok(())
                }
                AgentAction::Reaction { mode } => enoxian::commands::agent::reaction(mode),
            }
        }
        AgentCommands::Session(args) => {
            use enoxian::cli::SessionAction;
            match args.action {
                SessionAction::Start { actor } => {
                    enoxian::commands::session::start(cli.circle.as_deref(), actor).await
                }
                SessionAction::Finish => {
                    enoxian::commands::session::finish(cli.circle.as_deref()).await
                }
            }
        }

        // All other commands need a resolved circle
        cmd => {
            // Lifecycle commands hit daemon_root directly (not per-circle /api)
            match &cmd {
                AgentCommands::Disable => {
                    return enoxian::commands::disable::run(&client, &root, cli.circle.as_deref())
                        .await;
                }
                AgentCommands::Enable => {
                    return enoxian::commands::enable::run(&client, &root, cli.circle.as_deref())
                        .await;
                }
                AgentCommands::Leave {
                    yes,
                    admin_to,
                    force,
                    delete_files,
                } => {
                    return enoxian::commands::leave::run(
                        &client,
                        &root,
                        cli.circle.as_deref(),
                        *yes,
                        admin_to.as_deref(),
                        *force,
                        *delete_files,
                    )
                    .await;
                }
                _ => {}
            }

            let base = match resolve_target(&client, &root, cli.circle.as_deref()).await? {
                Target::One(base) => base,
                Target::Several(circles) => {
                    if let Some(result) = overview(&client, &circles, &cmd, cli.json).await {
                        return result;
                    }
                    Target::Several(circles).single()?
                }
            };
            match cmd {
                AgentCommands::AcpAuthWorker { .. } => unreachable!(),
                AgentCommands::Status => {
                    enoxian::commands::status::run(&client, &base, cli.json).await
                }
                AgentCommands::Who => enoxian::commands::who::run(&client, &base, cli.json).await,
                AgentCommands::Register { agent_id } => {
                    enoxian::commands::register::run(&client, &base, agent_id, cli.json).await
                }
                AgentCommands::Tasks { status } => {
                    enoxian::commands::tasks::run(&client, &base, status, cli.json).await
                }
                AgentCommands::TaskCreate {
                    title,
                    description,
                    parent,
                } => {
                    enoxian::commands::tasks::create(
                        &client,
                        &base,
                        title,
                        description,
                        parent,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Claim { task_id, takeover } => {
                    enoxian::commands::claim::run(
                        &client,
                        &base,
                        task_id,
                        takeover,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Unclaim { task_id, force } => {
                    enoxian::commands::unclaim::run(
                        &client,
                        &base,
                        task_id,
                        force,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Done { task_id } => {
                    enoxian::commands::done_cmd::run(
                        &client,
                        &base,
                        task_id,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Bind {
                    path,
                    ttl,
                    takeover,
                } => {
                    enoxian::commands::bind::run(
                        &client,
                        &base,
                        path,
                        ttl,
                        takeover,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Release { path } => {
                    enoxian::commands::release::run(
                        &client,
                        &base,
                        path,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Watch(args) => {
                    enoxian::commands::watch::run(&client, &base, args, cli.json).await
                }
                AgentCommands::Member(args) => {
                    enoxian::commands::member::run(
                        &client,
                        &root,
                        cli.circle.as_deref(),
                        args.action,
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Warden(args) => {
                    enoxian::commands::warden::run(&client, &root, &base, args.action, cli.json)
                        .await
                }
                AgentCommands::Runs(args) => match args.action {
                    None => enoxian::commands::runs::list(&client, &base, cli.json).await,
                    Some(enoxian::cli::RunsAction::Stop { run_id }) => {
                        enoxian::commands::runs::stop(&client, &base, run_id, cli.json).await
                    }
                },
                AgentCommands::Inbox(args) => {
                    use enoxian::cli::InboxAction;
                    match args.action {
                        None => {
                            enoxian::commands::inbox::list(&client, &base, args.agent, cli.json)
                                .await
                        }
                        Some(InboxAction::Claim { message_id, ttl }) => {
                            enoxian::commands::inbox::claim(
                                &client,
                                &base,
                                args.agent,
                                message_id,
                                ttl,
                                actor_token.as_deref(),
                                cli.json,
                            )
                            .await
                        }
                        Some(InboxAction::Inject { text, from, wait }) => {
                            enoxian::commands::inbox::inject(
                                &client, &base, args.agent, text, from, wait, cli.json,
                            )
                            .await
                        }
                        Some(InboxAction::Release { message_id }) => {
                            enoxian::commands::inbox::release(
                                &client,
                                &base,
                                args.agent,
                                message_id,
                                actor_token.as_deref(),
                                cli.json,
                            )
                            .await
                        }
                    }
                }
                AgentCommands::Channels(args) => {
                    enoxian::commands::channels::run(
                        &client,
                        &base,
                        args.action,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Dm(args) => {
                    enoxian::commands::dm::run(
                        &client,
                        &base,
                        args.action,
                        actor_token.as_deref(),
                        cli.json,
                    )
                    .await
                }
                AgentCommands::Chat {
                    channel,
                    follow,
                    since,
                } => enoxian::commands::chat::run(&client, &base, channel, follow, since).await,
                AgentCommands::Say {
                    text,
                    attachments,
                    reply_to,
                    channel,
                } => {
                    enoxian::commands::say::run(
                        &client,
                        &base,
                        text,
                        attachments,
                        reply_to,
                        channel,
                        actor_token.as_deref(),
                    )
                    .await
                }
                AgentCommands::Proposal(args) => {
                    use enoxian::cli::ProposalAction;
                    match args.action {
                        ProposalAction::List => {
                            enoxian::commands::proposals::list(&client, &base, cli.json).await
                        }
                        ProposalAction::Show { id } => {
                            enoxian::commands::proposals::show(&client, &base, id, cli.json).await
                        }
                        ProposalAction::Accept { id } => {
                            enoxian::commands::proposals::decide(
                                &client, &base, id, "accept", cli.json,
                            )
                            .await
                        }
                        ProposalAction::Reject { id } => {
                            enoxian::commands::proposals::decide(
                                &client, &base, id, "reject", cli.json,
                            )
                            .await
                        }
                        ProposalAction::Revert { id } => {
                            enoxian::commands::proposals::decide(
                                &client, &base, id, "revert", cli.json,
                            )
                            .await
                        }
                    }
                }
                // Already handled above
                AgentCommands::Init(_)
                | AgentCommands::Enter(_)
                | AgentCommands::Link(_)
                | AgentCommands::Invite(_)
                | AgentCommands::Circles
                | AgentCommands::Open
                | AgentCommands::Disable
                | AgentCommands::Enable
                | AgentCommands::Leave { .. }
                | AgentCommands::Start { .. }
                | AgentCommands::Stop
                | AgentCommands::Daemon(_)
                | AgentCommands::Bootstrap(_)
                | AgentCommands::Service(_)
                | AgentCommands::Update { .. }
                | AgentCommands::UpdateApply(_)
                | AgentCommands::Skills(_)
                | AgentCommands::Identity(_)
                | AgentCommands::Agent(_)
                | AgentCommands::Session(_) => unreachable!(),
            }
        }
    }
}
