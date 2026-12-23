use clap::{Parser, Subcommand};

// ── CLI ────────────────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "enox",
    about = "enoxian agent CLI — collaborate inside a Circle",
    version = crate::version::LONG_VERSION
)]
pub struct AgentCli {
    /// Output raw JSON (machine-readable)
    #[arg(long, global = true)]
    pub json: bool,

    /// Circle name or ID prefix to target (overrides ENOXIAN_CIRCLE)
    #[arg(long, global = true, env = "ENOXIAN_CIRCLE")]
    pub circle: Option<String>,

    /// Short-lived actor token from `enox register`; may appear after the command
    #[arg(long, global = true, env = "ENOXIAN_ACTOR_TOKEN")]
    pub token: Option<String>,

    #[command(subcommand)]
    pub command: AgentCommands,
}

#[derive(Subcommand)]
pub enum AgentCommands {
    #[command(hide = true)]
    AcpAuthWorker { directory: std::path::PathBuf },
    /// Create a new Circle (generates keypair + PSK)
    Init(InitArgs),
    /// Join a Circle using an invite URI or Circle ID + secret
    Enter(EnterArgs),
    /// Generate a new invite link for an existing Circle
    Invite(InviteArgs),
    /// Put this identity on another device, or take it onto this one
    Link(LinkArgs),
    /// List all known Circles (local) or active ones (daemon)
    Circles,
    /// Show Circle overview
    Status,
    /// Show agent presence
    Who,
    /// Register an external agent label on this device and issue a 1-hour token
    Register {
        /// Agent label used for task, chat, and lock attribution
        agent_id: String,
    },
    /// List tasks
    Tasks {
        /// Filter by status (open | claimed | done)
        #[arg(long)]
        status: Option<String>,
    },
    /// Create a new task
    TaskCreate {
        /// Task title
        title: String,
        /// Optional task description
        #[arg(long)]
        description: Option<String>,
        /// Optional parent task ID to create a 1-level subtask
        #[arg(long)]
        parent: Option<String>,
    },
    /// Claim a task
    Claim {
        task_id: String,
        /// Take the task over from whoever holds it now
        #[arg(long)]
        takeover: bool,
    },
    /// Return a claimed task to the open pool
    Unclaim {
        task_id: String,
        /// Release the task even when held by another agent or device
        #[arg(long)]
        force: bool,
    },
    /// Mark a task as done
    Done { task_id: String },
    /// Acquire an advisory file lock, or renew one you hold
    Bind {
        path: String,
        /// Seconds to hold it (default 600, at most 3600); bind again to renew
        #[arg(long)]
        ttl: Option<i64>,
        /// Take the lock over from whoever holds it now
        #[arg(long)]
        takeover: bool,
    },
    /// Release a file lock
    Release { path: String },
    /// Stream live Circle events
    ///
    /// With `--json`, prints one JSON object per line, each stamped with the
    /// time, this device and its peer id. `--log` appends the same lines to a
    /// file. The log is this device's own; nothing here is sent to the Circle.
    Watch(WatchArgs),
    /// Disable a Circle (stops it and prevents auto-start)
    Disable,
    /// Enable a disabled Circle (allows auto-start)
    Enable,
    /// Leave a Circle permanently (removes local config; --delete-files also
    /// trashes the workspace folder)
    ///
    /// An admin hands its admin key to another member first: another device
    /// proven to belong to the same user if one is online, otherwise the member
    /// holding the lowest MLS leaf.
    Leave {
        /// Skip confirmation prompt
        #[arg(long, short = 'y')]
        yes: bool,
        /// Hand the admin key to this peer id instead of the automatic choice
        #[arg(long, value_name = "PEER_ID")]
        admin_to: Option<String>,
        /// Leave even if no member takes the admin key over, giving admin up
        #[arg(long)]
        force: bool,
        /// Also move this device's copy of the workspace folder to the trash.
        /// Other members keep theirs. Refused for a home folder, a git
        /// repository or a folder holding another Circle's workspace; a folder
        /// outside ~/enoxian/ must be confirmed at the prompt, without --yes.
        /// Needs the daemon running: it deletes the files once it has stopped
        /// the circle.
        #[arg(long)]
        delete_files: bool,
    },
    /// Manage Circle members
    Member(MemberArgs),
    /// What is waiting for an agent, and taking a message so ambient agents
    /// leave it alone
    Inbox(InboxArgs),
    /// Agent turns running or waiting on this device, and what each is doing
    Runs(RunsArgs),
    /// The warden: who answers messages nobody addressed, and its records
    Warden(WardenArgs),
    /// List, create and archive topic channels
    Channels(ChannelsArgs),
    /// Private messages: write to one agent (or, as an agent, to a person)
    /// without the room hearing it
    Dm(DmArgs),
    /// Show recent chat messages
    Chat {
        /// Channel to read (name or id). Defaults to the channel an agent run
        /// is in, else #general. Reading never marks anything as seen.
        #[arg(long, env = "ENOXIAN_CHANNEL")]
        channel: Option<String>,
        /// Stream new messages as they arrive
        #[arg(long, short = 'f')]
        follow: bool,
        /// Only show messages after this Unix timestamp
        #[arg(long)]
        since: Option<i64>,
    },
    /// Post a chat message
    Say {
        /// Message text (use @agent_id to mention an agent); optional when `--attach` is given
        #[arg(default_value = "")]
        text: String,
        /// Attach one or more files to the message (up to 10, max 10 MB each)
        #[arg(long = "attach", short = 'a', value_name = "PATH")]
        attachments: Vec<std::path::PathBuf>,
        /// Reply to a specific message ID
        #[arg(long = "reply-to", value_name = "MESSAGE_ID")]
        reply_to: Option<String>,
        /// Channel to post in (name or id). Defaults to the channel an agent
        /// run is in, else #general. A reply always posts in its parent's channel.
        #[arg(long, env = "ENOXIAN_CHANNEL")]
        channel: Option<String>,
    },
    /// Open the Circle UI in the default browser
    Open,
    /// Start the Enoxian background service
    Start {
        /// Port to listen on
        #[arg(long)]
        port: Option<u16>,
    },
    /// Stop the running Enoxian background service
    Stop,
    /// Run the local daemon in the foreground (advanced)
    Daemon(DaemonArgs),
    /// Run a public bootstrap server and Iroh relay
    Bootstrap(BootstrapArgs),
    /// Install and manage login-time background startup
    Service(ServiceArgs),
    /// Install or refresh the enoxian-circle skill for Claude Code and Codex
    Skills(SkillsArgs),
    /// Update Enoxian or inspect the active update channel
    Update {
        /// Build from source instead of downloading a release binary.
        /// Use this during development.
        #[arg(long, conflicts_with_all = ["status", "check", "release"])]
        dev: bool,
        /// Path to the enoxian source directory (saved after first use)
        #[arg(long, requires = "dev")]
        src: Option<std::path::PathBuf>,
        /// Skip git pull (just rebuild)
        #[arg(long, requires = "dev")]
        no_pull: bool,
        /// Cargo features to build with, comma-separated (e.g.
        /// iroh-transport). Saved for later `--dev` updates; `none` clears them
        #[arg(long, requires = "dev", value_name = "LIST")]
        features: Option<String>,
        /// Show channel, source, managed binary, version, and service state
        #[arg(long, conflicts_with_all = ["dev", "src", "no_pull", "features"])]
        status: bool,
        /// Report the newest stable release without installing it
        #[arg(long, conflicts_with_all = ["dev", "src", "no_pull", "status"])]
        check: bool,
        /// Install a specific stable release such as v0.8.0 (default: latest)
        #[arg(long, value_name = "TAG", conflicts_with_all = ["dev", "src", "no_pull", "status"])]
        release: Option<String>,
        /// Installer-only marker for a verified stable release
        #[arg(long, hide = true, conflicts_with_all = ["dev", "src", "no_pull", "status", "check", "release"])]
        record_stable: bool,
    },
    /// Complete a deferred self-update after the old executable exits
    #[command(name = "update-apply", hide = true)]
    UpdateApply(UpdateApplyArgs),
    /// Manage this device's identity (label, user linking)
    Identity(IdentityArgs),
    /// Review workspace change proposals (list, show, accept, reject, revert)
    Proposal(ProposalArgs),
    /// Run a configured agent in the workspace under a change session
    Agent(AgentRunArgs),
    /// Declare a local change session (claimed session mode)
    Session(SessionArgs),
}

#[derive(clap::Args)]
pub struct UpdateApplyArgs {
    #[arg(long)]
    pub source: std::path::PathBuf,
    #[arg(long)]
    pub target: std::path::PathBuf,
    #[arg(long)]
    pub service: bool,
    /// Set only on the development channel: the source checkout that was built
    #[arg(long)]
    pub dev_source: Option<std::path::PathBuf>,
}

#[derive(clap::Args)]
pub struct AgentRunArgs {
    #[command(subcommand)]
    pub action: AgentAction,
}

#[derive(Subcommand)]
pub enum AgentAction {
    /// Launch an agent from `~/.enoxian/agents.toml` and run a task.
    /// enoxian owns the process, so its file changes become an attributed
    /// (managed-process) proposal.
    Run {
        /// Agent name as configured in agents.toml (e.g. "claude").
        agent: String,
        /// The task/prompt text passed to the agent.
        task: String,
    },
    /// List this device's configured agents and reaction policy.
    List,
    /// List managed adapter plugins and their install/health state.
    Plugins {
        /// Also list the ACP Registry agents not installed on this device.
        #[arg(long)]
        registry: bool,
        /// Only show plugins whose id, handle, name or description contains this.
        #[arg(long)]
        search: Option<String>,
    },
    /// Install or repair a plugin and configure its @handle: a built-in
    /// adapter, a local manifest, or an agent from the ACP Registry.
    Install {
        /// Plugin id, e.g. `codex-acp`, `claude` or a registry id like `gemini`.
        plugin: String,
        /// Mention a registry agent under this handle instead of its default.
        #[arg(long = "as", value_name = "HANDLE")]
        handle: Option<String>,
        /// Install the registry's current version of an installed registry agent.
        #[arg(long)]
        upgrade: bool,
        /// Install a prebuilt release even though its publisher gave no checksum.
        #[arg(long)]
        allow_unverified: bool,
    },
    /// Remove a plugin's @handle and the files downloaded for it.
    Uninstall {
        /// Plugin id, as shown by `enox agent plugins`.
        plugin: String,
    },
    /// The ACP Registry of installable agents.
    Registry {
        #[command(subcommand)]
        action: RegistryAction,
    },
    /// Add or replace an agent in agents.toml.
    ///
    /// Example:
    ///   enox agent add my-acp --driver acp -- /path/to/my-acp-adapter
    Add {
        /// Name to mention (e.g. "claude").
        name: String,
        /// Launch driver: "acp" (Agent Client Protocol) or "argv" (plain spawn).
        #[arg(long, default_value = "acp")]
        driver: String,
        /// Working directory relative to the workspace root.
        #[arg(long)]
        working_dir: Option<String>,
        /// The command and arguments to launch. Everything after `--`.
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
    /// Remove an agent from agents.toml.
    Remove { name: String },
    /// Set how this device reacts to @mentions: "push" (auto-run) or "pull"
    /// (do nothing). push lets a circle member's mention run a local process.
    Reaction {
        #[arg(value_parser = ["push", "pull"])]
        mode: String,
    },
}

#[derive(Subcommand)]
pub enum RegistryAction {
    /// Fetch the current ACP Registry index now.
    Refresh,
}

#[derive(clap::Args)]
pub struct SessionArgs {
    #[command(subcommand)]
    pub action: SessionAction,
}

#[derive(Subcommand)]
pub enum SessionAction {
    /// Open a claimed session: changes to the workspace until `session finish`
    /// are attributed to `--actor` (user-declared confidence).
    Start {
        /// Who to attribute changes to (e.g. an agent or tool name).
        #[arg(long)]
        actor: String,
    },
    /// Close the open claimed session on this workspace.
    Finish,
}

#[derive(clap::Args)]
pub struct ProposalArgs {
    #[command(subcommand)]
    pub action: ProposalAction,
}

#[derive(Subcommand)]
pub enum ProposalAction {
    /// List proposals (newest first)
    List,
    /// Show a proposal's metadata and per-file diff
    Show {
        /// Proposal id (full or unambiguous prefix accepted by the daemon)
        id: String,
    },
    /// Accept a pending proposal (keep the changes)
    Accept { id: String },
    /// Reject a pending proposal (restore files to their pre-change state)
    Reject { id: String },
    /// Revert a previously accepted proposal
    Revert { id: String },
}

#[derive(clap::Args)]
pub struct IdentityArgs {
    #[command(subcommand)]
    pub action: IdentityAction,
}

#[derive(Subcommand)]
pub enum IdentityAction {
    /// Show this device's identity
    Show,
    /// Set the device label (shown in presence)
    SetLabel { label: String },
    /// Set a user handle (shown in presence, links all your devices visually)
    SetUser { handle: String },
    /// Create a new user identity and link this device to it.
    /// Prints a 24-word mnemonic — back it up to link other devices.
    CreateUser {
        /// Your chosen handle (e.g. "suzy")
        handle: String,
    },
    /// Remove a recovery phrase left on disk by an older install.
    ///
    /// Shows the words one last time and asks before removing them. Linking
    /// devices does not need them — `enox link` uses this device's attestation.
    ForgetPhrase,
    /// Join the user's Suzent identity, from Suzent on this computer.
    ///
    /// The daemon asks on its own at start and every few minutes; this asks
    /// now. The first time, allow it in Suzent → Settings → Devices.
    LinkSuzent {
        /// Move this device even though it can prove it belongs to another user
        #[arg(long)]
        replace: bool,
    },
    /// List the devices in your identity's roster.
    Devices,
    /// Remove a device from your identity, for good.
    ///
    /// Signs a new roster with the device revoked, along with every device
    /// only it vouched for. Your other devices, Suzent included, learn of it
    /// as the roster spreads: through the circles you share and through
    /// Suzent on the same computer. The removed device leaves the identity
    /// when it sees the new roster.
    RemoveDevice {
        /// The device's fingerprint, name or key, as `enox identity devices`
        /// lists them
        device: String,
    },
    /// Link this device to an existing user via a BIP-39 mnemonic.
    LinkUser {
        /// Your user handle
        handle: String,
        /// The 24-word mnemonic (quote the whole phrase)
        mnemonic: String,
    },
}

#[derive(Parser)]
pub struct DmArgs {
    #[command(subcommand)]
    pub action: Option<DmAction>,
}

#[derive(Subcommand)]
pub enum DmAction {
    /// Your private conversations on this device (the default)
    List,
    /// Send a private message. Only the two ends and the owners of their
    /// devices can read it
    Send {
        /// Who to write to: @owner/device/agent, an agent's name, or @person
        to: String,
        /// What to say
        text: String,
        /// Wait this many seconds for the answer, and print it
        #[arg(long, value_name = "SECS", num_args = 0..=1, default_missing_value = "300")]
        wait: Option<u64>,
        /// Answer a specific message
        #[arg(long = "reply-to", value_name = "MESSAGE_ID")]
        reply_to: Option<String>,
    },
    /// Show one conversation: by its id, or by who it is with
    Show {
        /// Conversation id (a prefix is enough), or who it is with
        conversation: String,
    },
}

#[derive(Parser)]
pub struct ChannelsArgs {
    #[command(subcommand)]
    pub action: Option<ChannelsAction>,
}

#[derive(Subcommand)]
pub enum ChannelsAction {
    /// Create a channel
    Create {
        /// Name: a-z, 0-9, '-' and '_', at most 32 characters
        name: String,
        /// What the channel is for, shown to agents in it
        #[arg(long, default_value = "")]
        purpose: String,
    },
    /// Rename a channel; its history and agent conversations stay with it
    Rename {
        /// Channel name or id
        channel: String,
        /// New name: a-z, 0-9, '-' and '_', at most 32 characters
        name: String,
    },
    /// Archive a channel: its history stays readable, it leaves the list
    Archive {
        /// Channel name or id
        channel: String,
    },
    /// Bring an archived channel back
    Unarchive {
        /// Channel name or id
        channel: String,
    },
}

#[derive(Parser)]
pub struct RunsArgs {
    #[command(subcommand)]
    pub action: Option<RunsAction>,
}

#[derive(Subcommand)]
pub enum RunsAction {
    /// Stop a running turn: the agent is asked to wind down and gets 30
    /// seconds before it is ended. A waiting turn is cancelled.
    Stop {
        /// Run id, or an unambiguous prefix of one (the list shows eight)
        run_id: String,
    },
}

#[derive(Parser)]
pub struct WardenArgs {
    #[command(subcommand)]
    pub action: Option<WardenAction>,
}

#[derive(Subcommand)]
pub enum WardenAction {
    /// Set the warden's mode in this Circle (or, with --all, everywhere)
    Mode {
        /// off, shadow or act
        mode: String,
        /// Set the default for every Circle instead of this one
        #[arg(long)]
        all: bool,
    },
    /// Recent decisions in this Circle, newest first
    Decisions {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Every decision joined with what became of it, one JSON object per line
    Episodes {
        /// Only messages first decided at or after this Unix time
        #[arg(long)]
        since: Option<i64>,
    },
    /// Show, replace or reset the spec the warden decides by
    Spec {
        #[command(subcommand)]
        action: Option<WardenSpecAction>,
    },
    /// Ask the configured decider about a sample message; runs nothing
    Test {
        /// The message to decide about
        text: String,
    },
}

#[derive(Subcommand)]
pub enum WardenSpecAction {
    /// Print the spec in force, as TOML
    Show,
    /// Replace the spec with this TOML file, after validating it
    Apply { file: std::path::PathBuf },
    /// Go back to the built-in spec
    Reset,
}

#[derive(Parser)]
pub struct WatchArgs {
    /// Append each event as a JSON line to this file (created if missing)
    #[arg(long, value_name = "PATH")]
    pub log: Option<std::path::PathBuf>,
    /// Name to stamp as `device` instead of this device's label
    #[arg(long, value_name = "NAME")]
    pub device: Option<String>,
    /// Stamp every line with this `run_id`, for a harness that collects logs
    /// from several devices
    #[arg(long, value_name = "ID")]
    pub run_id: Option<String>,
}

#[derive(Parser)]
pub struct InboxArgs {
    /// Whose inbox. Defaults to `ENOXIAN_AGENT_ID`, the name claims are made as.
    #[arg(long)]
    pub agent: Option<String>,
    #[command(subcommand)]
    pub action: Option<InboxAction>,
}

#[derive(Subcommand)]
pub enum InboxAction {
    /// Take a message: ambient agents on every device leave it to you until
    /// the claim expires or you release it
    Claim {
        /// Message id, or an unambiguous prefix of one (the list shows eight)
        message_id: String,
        /// Seconds to hold it (default 600, at most 3600)
        #[arg(long)]
        ttl: Option<i64>,
    },
    /// Give a message back so the room can answer it
    Release {
        /// Message id, or an unambiguous prefix of one
        message_id: String,
    },
    /// Tell one agent on this device something privately: it is not posted to
    /// the Circle, other devices never see it, and the agent's reply comes back
    /// here instead of going to the room. Needs `--agent` and a push device.
    Inject {
        /// What to tell the agent
        text: String,
        /// Who the agent is told said it (default: this device's member)
        #[arg(long)]
        from: Option<String>,
        /// Wait for the turn to finish and print the agent's reply
        #[arg(long)]
        wait: bool,
    },
}

#[derive(Parser)]
pub struct MemberArgs {
    #[command(subcommand)]
    pub action: MemberAction,
}

#[derive(Subcommand)]
pub enum MemberAction {
    /// Disown a user identity in this Circle.
    ///
    /// Every device proving that identity is refused, including ones made
    /// afterwards — which is what `remove` cannot do, since whoever holds a
    /// stolen root key can mint more. Takes a peer ID or a user public key.
    Distrust {
        /// Peer ID of one of their devices, or the user public key itself
        target: String,
        /// Why, kept with the record
        #[arg(long)]
        reason: Option<String>,
    },
    /// Take back a distrust, letting that identity rejoin.
    Trust {
        /// Peer ID of one of their devices, or the user public key itself
        target: String,
    },
    /// List members
    List,
    /// Add a member (auto-signs with admin.key if present)
    Add {
        peer_id: String,
        /// Role: member (default) or admin
        #[arg(long, default_value = "member")]
        role: String,
        /// Human owner of this peer, e.g. "alice". Defaults to agent_id reported by the peer.
        #[arg(long)]
        owner: Option<String>,
        /// Agent identifier for this peer, e.g. "alice-suzent". Defaults to owner.
        #[arg(long)]
        agent_id: Option<String>,
    },
    /// Remove a member (auto-signs with admin.key if present)
    Remove { peer_id: String },
    /// Let a removed device back in (needs this device's admin.key).
    ///
    /// Restart enox on that device so it asks to join again, then approve it
    /// with `enox member approve` once its request arrives.
    Readmit {
        /// The removed device's full peer ID
        peer_id: String,
    },
    /// Promote a member to admin (auto-signs with admin.key if present)
    Promote { peer_id: String },
    /// List pending join requests
    Pending,
    /// Approve a pending member (auto-signs with admin.key)
    Approve {
        peer_id: String,
        #[arg(long, default_value = "member")]
        role: String,
        /// Override the claimed owner name
        #[arg(long)]
        owner: Option<String>,
    },
    /// Reject a pending member
    Reject { peer_id: String },
    /// Remove all peers owned by a given owner
    RemoveByOwner { owner: String },
}

// ── Shared arg structs ─────────────────────────────────────────────────────

#[derive(Parser)]
pub struct InitArgs {
    /// Human-readable name for the Circle
    #[arg(long)]
    pub name: String,

    /// How long the initial invite link is valid (e.g. 7d, 24h)
    #[arg(long, default_value = "7d")]
    pub ttl: String,

    /// Workspace directory (default: ~/enoxian/<name>)
    #[arg(long)]
    pub dir: Option<std::path::PathBuf>,

    #[arg(long)]
    pub owner: Option<String>,

    #[arg(long, default_value = "auto")]
    pub join_policy: String,
}

#[derive(Parser)]
pub struct LinkArgs {
    /// The four-word code shown by `enox link` on your other device.
    ///
    /// Taken as separate words (`enox link atom cargo salsa civic`) or as one
    /// quoted string — both are the same thing to type. Omit it to start a link
    /// from this device and print a code instead.
    #[arg(num_args = 0.., value_name = "WORD")]
    pub code: Vec<String>,

    /// Another place to meet, as `host`, `host:port` or a URL: a pairing
    /// server, a Suzent computer's address (`192.168.1.20:25314`) or the
    /// relay address Suzent shows. Repeat it for several.
    ///
    /// The build's rendezvous server is always tried as well. The device
    /// showing the code opens the mailbox on every one it can reach and the
    /// device typing it searches them all; they only relay sealed bytes.
    #[arg(long = "server", value_name = "ADDRESS")]
    pub servers: Vec<String>,

    /// Meet only on the `--server` places, not on the build's default one.
    #[arg(long, requires = "servers")]
    pub no_default_server: bool,

    /// What the new device may do: `full`, `chat` or `read`. Only a full
    /// device may link others or remove devices.
    #[arg(long, default_value = "full", value_parser = ["full", "chat", "read"])]
    pub preset: String,
}

#[derive(Parser)]
pub struct EnterArgs {
    /// enoxian:// invite URI  — OR —  a Circle ID (requires --secret)
    pub target: String,

    /// Pre-shared key (hex) — required when target is a raw Circle ID
    #[arg(long)]
    pub secret: Option<String>,

    /// Dial this peer address instead of the one in the invite
    /// (e.g. /ip4/1.2.3.4/udp/36521/quic-v1/p2p/<peer_id>)
    #[arg(long)]
    pub peer: Option<String>,

    /// Bootstrap server (host[:port]) for short invites and upgrade checks,
    /// instead of the one in the invite
    #[arg(long)]
    pub rendezvous: Option<String>,

    /// Workspace directory (default: ~/enoxian/<circle-name>)
    #[arg(long)]
    pub dir: Option<std::path::PathBuf>,

    #[arg(long)]
    pub owner: Option<String>,
}

#[derive(Parser)]
pub struct InviteArgs {
    /// Circle name, name prefix, or UUID prefix to generate an invite for
    pub circle: String,

    /// How long the invite is valid (e.g. 7d, 24h)
    #[arg(long, default_value = "7d")]
    pub ttl: String,

    /// Embed this peer address instead of the best direct one the daemon
    /// reports (e.g. /ip4/1.2.3.4/udp/36521/quic-v1/p2p/<peer_id>)
    #[arg(long)]
    pub peer: Option<String>,

    /// Put this Iroh relay URL in the invite (e.g. https://relay.example.com)
    /// instead of the Circle's own relays
    #[arg(long)]
    pub relay: Option<String>,

    /// Bootstrap server (host[:port]) that holds the short invite and that
    /// joiners use for upgrade checks
    #[arg(long)]
    pub rendezvous: Option<String>,

    /// Print the self-contained link instead of the short one.
    ///
    /// A short invite keeps its contents sealed on the relay and carries only
    /// the key, which is ~35 characters against ~300. Use this when the
    /// recipient may not be able to reach the relay, or when the link has to
    /// work with no third party involved at all.
    #[arg(long)]
    pub long: bool,
}

#[derive(clap::Args, Clone)]
pub struct ServeArgs {
    /// Port to listen on
    #[arg(long, default_value = "36521")]
    pub port: u16,

    /// Bind the HTTP/WS API to all interfaces (0.0.0.0) instead of loopback.
    /// The API is a privileged control plane; only expose it on a LAN you trust,
    /// and prefer tunnelling loopback over exposing it directly. Requires the
    /// API token for every request regardless.
    #[arg(long)]
    pub bind_lan: bool,

    /// Explicit bind address (overrides --bind-lan). E.g. 127.0.0.1 or 0.0.0.0.
    #[arg(long)]
    pub bind: Option<std::net::IpAddr>,

    /// Also answer to this host name (repeatable). The daemon always answers to
    /// IP addresses, `localhost` and `*.localhost`; requests naming any other
    /// host are refused, which stops DNS rebinding. Use this for a name such as
    /// `mymac.local` when reaching the API beyond loopback.
    #[arg(long = "allow-host", value_name = "NAME")]
    pub allow_hosts: Vec<String>,
}

#[derive(clap::Args)]
pub struct DaemonArgs {
    #[command(subcommand)]
    pub action: DaemonAction,
}

#[derive(Subcommand)]
pub enum DaemonAction {
    /// Run all enabled Circles and the local API in the foreground
    Run(ServeArgs),
}

#[derive(clap::Args)]
pub struct BootstrapArgs {
    #[command(subcommand)]
    pub action: BootstrapAction,
}

#[derive(Subcommand)]
pub enum BootstrapAction {
    /// Serve the HTTP bootstrap endpoints and, optionally, an Iroh relay
    Serve(BootstrapServeArgs),
}

#[derive(clap::Args)]
pub struct BootstrapServeArgs {
    /// HTTP port for /version, /peer-id, /pair and /invite
    #[arg(long, default_value = "36521")]
    pub port: u16,

    /// Ignored. The libp2p circuit relay it set is gone; the flag is still
    /// accepted so service files written for older servers keep starting.
    #[arg(long, hide = true)]
    pub relay_port: Option<u16>,

    /// Public DNS hostname advertised by the bootstrap server
    #[arg(long, env = "ENOXIAN_ADVERTISE_HOST")]
    pub advertise_host: Option<String>,

    /// Also run an Iroh relay (needs a build with `iroh-relay-server`): HTTPS
    /// with a Let's Encrypt certificate for --advertise-host on 443, HTTP on
    /// 80, QUIC address discovery on 7842
    #[arg(long)]
    pub iroh_relay: bool,

    /// Run the Iroh relay as plain HTTP on this port instead, for local testing
    #[arg(long, requires = "iroh_relay")]
    pub iroh_relay_dev_port: Option<u16>,

    /// Contact email for the Let's Encrypt account
    #[arg(long, env = "ENOXIAN_ACME_CONTACT", requires = "iroh_relay")]
    pub acme_contact: Option<String>,

    /// Use Let's Encrypt's staging directory (untrusted certificates, no
    /// production rate limits) while trying out a deployment
    #[arg(long, requires = "iroh_relay")]
    pub acme_staging: bool,
}

#[derive(clap::Args)]
pub struct SkillsArgs {
    #[command(subcommand)]
    pub action: SkillsAction,
}

#[derive(Subcommand)]
pub enum SkillsAction {
    /// Write the skill into each detected agent's user skills folder
    /// (~/.claude/skills, ~/.agents/skills). Daemon starts keep it current.
    Install {
        /// Only report folders that were written
        #[arg(long)]
        quiet: bool,
    },
    /// Remove the skill from every agent's skills folder
    Uninstall,
    /// Show where the skill is installed and whether it is current
    Status,
}

#[derive(clap::Args)]
pub struct ServiceArgs {
    #[command(subcommand)]
    pub action: ServiceAction,
}

#[derive(Subcommand)]
pub enum ServiceAction {
    /// Install, enable, and start the per-user login service
    Install {
        /// Local API port saved in the service definition
        #[arg(long, default_value = "36521")]
        port: u16,
        /// Bind the privileged API beyond loopback
        #[arg(long)]
        bind_lan: bool,
        /// Explicit bind address (overrides --bind-lan)
        #[arg(long)]
        bind: Option<std::net::IpAddr>,
        /// Also answer to this host name (repeatable), as `daemon run --allow-host`
        #[arg(long = "allow-host", value_name = "NAME")]
        allow_hosts: Vec<String>,
        /// Replace an existing service definition
        #[arg(long)]
        force: bool,
    },
    /// Show service installation, process, and API health
    Status,
    /// Start the installed service
    Start,
    /// Stop the service without uninstalling it
    Stop,
    /// Restart the installed service
    Restart,
    /// Follow service logs
    Logs,
    /// Stop and remove the managed service
    Uninstall,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inbox_lists_by_default_and_takes_claim_and_release() {
        let cli = AgentCli::try_parse_from(["enox", "inbox"]).unwrap();
        let AgentCommands::Inbox(args) = cli.command else {
            panic!("expected inbox");
        };
        assert!(args.action.is_none(), "bare `enox inbox` lists");

        let cli = AgentCli::try_parse_from([
            "enox", "inbox", "--agent", "reviewer", "claim", "4f2a9c1e", "--ttl", "120",
        ])
        .unwrap();
        let AgentCommands::Inbox(args) = cli.command else {
            panic!("expected inbox");
        };
        assert_eq!(args.agent.as_deref(), Some("reviewer"));
        assert!(matches!(
            args.action,
            Some(InboxAction::Claim { ref message_id, ttl: Some(120) }) if message_id == "4f2a9c1e"
        ));

        let cli = AgentCli::try_parse_from(["enox", "inbox", "release", "4f2a9c1e"]).unwrap();
        assert!(matches!(
            cli.command,
            AgentCommands::Inbox(InboxArgs {
                action: Some(InboxAction::Release { .. }),
                ..
            })
        ));

        let cli = AgentCli::try_parse_from([
            "enox",
            "inbox",
            "--agent",
            "claude",
            "inject",
            "cap is 25%",
            "--from",
            "pm",
            "--wait",
        ])
        .unwrap();
        let AgentCommands::Inbox(args) = cli.command else {
            panic!("expected inbox");
        };
        assert_eq!(args.agent.as_deref(), Some("claude"));
        assert!(matches!(
            args.action,
            Some(InboxAction::Inject { ref text, from: Some(ref from), wait: true })
                if text == "cap is 25%" && from == "pm"
        ));
    }

    /// The production service still passes `--relay-port`; the server must
    /// keep starting with it, or the relay updater rolls the update back.
    #[test]
    fn bootstrap_serve_still_accepts_the_relay_port() {
        let cli = AgentCli::try_parse_from([
            "enox",
            "bootstrap",
            "serve",
            "--port",
            "36521",
            "--relay-port",
            "36522",
            "--advertise-host",
            "relay.example",
            "--iroh-relay",
        ])
        .expect("old service lines must still parse");
        let AgentCommands::Bootstrap(BootstrapArgs {
            action: BootstrapAction::Serve(args),
        }) = cli.command
        else {
            panic!("expected bootstrap serve");
        };
        assert_eq!(args.port, 36521);
        assert!(args.iroh_relay);
    }

    #[test]
    fn actor_token_is_accepted_after_subcommand() {
        let cli = AgentCli::try_parse_from(["enox", "claim", "task-1", "--token", "secret"])
            .expect("global token should parse after the subcommand");
        assert_eq!(cli.token.as_deref(), Some("secret"));
        assert!(matches!(cli.command, AgentCommands::Claim { .. }));
    }

    #[test]
    fn register_accepts_agent_label() {
        let cli = AgentCli::try_parse_from(["enox", "register", "hermes"])
            .expect("register command should parse");
        assert!(matches!(
            cli.command,
            AgentCommands::Register { agent_id } if agent_id == "hermes"
        ));
    }

    #[test]
    fn unclaim_accepts_task_id_and_trailing_token() {
        let cli = AgentCli::try_parse_from(["enox", "unclaim", "task-1", "--token", "secret"])
            .expect("unclaim command should parse");
        assert_eq!(cli.token.as_deref(), Some("secret"));
        assert!(matches!(
            cli.command,
            AgentCommands::Unclaim { task_id, force: false } if task_id == "task-1"
        ));
    }

    #[test]
    fn unclaim_accepts_force_flag() {
        let cli = AgentCli::try_parse_from(["enox", "unclaim", "task-1", "--force"])
            .expect("unclaim --force should parse");
        assert!(matches!(
            cli.command,
            AgentCommands::Unclaim { task_id, force: true } if task_id == "task-1"
        ));
    }

    #[test]
    fn claim_accepts_takeover_flag() {
        let cli = AgentCli::try_parse_from(["enox", "claim", "task-1", "--takeover"])
            .expect("claim --takeover should parse");
        assert!(matches!(
            cli.command,
            AgentCommands::Claim { task_id, takeover: true } if task_id == "task-1"
        ));
    }

    #[test]
    fn bind_accepts_ttl_and_takeover() {
        let cli =
            AgentCli::try_parse_from(["enox", "bind", "src/a.rs", "--ttl", "1200", "--takeover"])
                .expect("bind --ttl --takeover should parse");
        assert!(matches!(
            cli.command,
            AgentCommands::Bind { path, ttl: Some(1200), takeover: true } if path == "src/a.rs"
        ));
    }
}
