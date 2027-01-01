use anyhow::{Context, Result};
use tracing::info;

use crate::{
    cli::EnterArgs,
    commands::rendezvous as rdvz,
    config::{self, circle_dir, resolve_workspace_dir, CircleConfig},
    crypto::keypair_to_hex,
    enter::{join_grant, resolve_target},
    identity::DeviceIdentity,
    invite,
    mls::MlsIdentity,
};

pub async fn run(args: EnterArgs, client: &reqwest::Client) -> Result<()> {
    // ── Step 1: Resolve credentials from invite URI or legacy flags ───────────
    let (
        circle_id,
        circle_name,
        psk_hex,
        peer_from_invite,
        relay_from_invite,
        rendezvous_from_invite,
        admin_pubkey_hex,
        join_grant,
        iroh_relays,
    ) = if args.target.starts_with("enoxian://") {
        // A short invite carries only a key; its contents are sealed on a
        // relay. Fetch and open before anything else, so everything downstream
        // sees an ordinary invite.
        let target = resolve_target(&args.target).await?;
        let mut payload = invite::decode(&target)?;
        invite::check_expiry(&payload)?;
        // An invite that named the default relay or rendezvous server carried a
        // flag instead of an address, to keep the link short. Turning that back
        // into a multiaddr means asking the bootstrap server for its peer ID,
        // which is why it happens here and not inside `decode`.
        invite::resolve_defaults(&mut payload).await;

        let name = payload
            .circle_name
            .clone()
            .unwrap_or_else(|| payload.circle_id.clone());
        println!("✦ Joining circle: {name} ({})", payload.circle_id);

        let psk_hex = hex::encode(payload.psk_bytes);
        let admin_pubkey_hex = payload
            .admin_pubkey_bytes
            .as_deref()
            .map(hex::encode)
            .unwrap_or_default();
        // Keep the grant from the invite we redeemed. The daemon presents it
        // when it writes this device's pending entry, where it is checked
        // against the issuing member's standing at that moment.
        let join_grant = join_grant(&payload);
        (
            payload.circle_id,
            name,
            psk_hex,
            payload.peer_addr,
            payload.relay_addr,
            payload.rendezvous_addr,
            admin_pubkey_hex,
            join_grant,
            payload.iroh_relays,
        )
    } else {
        let secret = args.secret.as_deref().context(
            "--secret is required when target is a Circle ID (or pass an enoxian:// invite)",
        )?;
        let circle_id = args.target.clone();
        (
            circle_id.clone(),
            circle_id.clone(),
            secret.to_string(),
            None,
            None,
            None,
            String::new(),
            None,
            Vec::new(),
        )
    };
    let peer = args.peer.or(peer_from_invite);

    // ── Build bootstrap peer list ─────────────────────────────────────────────
    // Start with the direct peer address from the invite (public IP or confirmed
    // external addr). Relay circuit addresses must come from the inviter's
    // libp2p peer id; the admin key in the invite is not that identity.
    let bootstrap_peers: Vec<String> = peer
        .as_deref()
        .map(|p| vec![p.to_string()])
        .unwrap_or_default();

    // --rendezvous on CLI takes precedence over the invite-embedded address.
    // Short forms like "enox.suzent.com" are auto-resolved to full multiaddrs.
    // Computed before the membership check so the "already a member" refresh can
    // persist it too.
    let cli_rendezvous = match args.rendezvous {
        Some(ref s) => Some(
            rdvz::resolve(s, client)
                .await
                .with_context(|| format!("could not resolve rendezvous server '{s}'"))?,
        ),
        None => None,
    };
    let rendezvous_addrs = cli_rendezvous
        .or(rendezvous_from_invite)
        .into_iter()
        .collect::<Vec<_>>();

    // ── Step 2: Conflict detection ────────────────────────────────────────────
    let existing = config::load_all()?;

    let workspace_resolution =
        resolve_workspace_dir(&circle_name, &circle_id, &existing, args.dir)?;

    let (workspace_dir, warn_msg) = match workspace_resolution {
        None => {
            // Same UUID — already a member. Don't silently no-op: refresh the
            // credentials/bootstrap from this invite so a re-invite can repair a
            // rotated PSK or a stale peer address (the common "already joined but
            // can't connect" case). Keep our existing identity and workspace.
            if let Ok(mut existing_cfg) = config::load(&circle_id) {
                let psk_changed = existing_cfg.psk_hex != psk_hex;
                existing_cfg.psk_hex = psk_hex.clone();
                existing_cfg.peers = bootstrap_peers.clone();
                existing_cfg.relay_addrs = relay_from_invite.clone().into_iter().collect();
                existing_cfg.rendezvous_addrs = rendezvous_addrs.clone();
                if !iroh_relays.is_empty() {
                    existing_cfg.iroh_relays = iroh_relays.clone();
                }
                config::save(&existing_cfg).context("failed to refresh circle config")?;
                println!(
                    "✦ Already a member of '{circle_name}' — refreshed credentials from invite."
                );
                if psk_changed {
                    println!("  PSK updated (the circle key had changed).");
                }
            } else {
                println!("✦ Already a member of '{circle_name}' — nothing to do.");
            }
            println!();
            println!(
                "  Restart the daemon to apply: enox update --dev --no-pull (or `enox service restart`)"
            );
            println!("  Then: enox --circle \"{circle_name}\" status");
            return Ok(());
        }
        Some(r) => r,
    };

    if let Some(ref msg) = warn_msg {
        println!("{msg}");
    }

    // ── Step 3: Derive per-circle keypair from stable device identity ─────────
    // Using the device identity gives a stable peer ID for this circle across
    // restarts and re-joins, so the admin never needs to re-add this device.
    let device = DeviceIdentity::load_or_generate(None)?;
    let keypair = device.derive_circle_keypair(&circle_id)?;
    let peer_id = keypair.public().to_peer_id();
    info!(
        "Entering circle {circle_id} as {peer_id} (device: {})",
        device.device_label
    );

    tokio::fs::create_dir_all(&workspace_dir)
        .await
        .with_context(|| format!("failed to create workspace {}", workspace_dir.display()))?;
    let workspace_dir = config::normalize_workspace_dir(&workspace_dir)?;
    if let Some(conflict) = config::workspace_conflict(&workspace_dir, &circle_id, &existing)? {
        anyhow::bail!(
            "workspace {} resolves to a directory already owned by circle '{}' ({})",
            config::display_path(&workspace_dir),
            conflict.circle_name,
            conflict.circle_id
        );
    }

    let circle_config = CircleConfig {
        circle_id: circle_id.clone(),
        circle_name: circle_name.clone(),
        psk_hex: psk_hex.clone(),
        keypair_proto_hex: keypair_to_hex(&keypair)?,
        join_grant,
        workspace_dir: workspace_dir.to_string_lossy().into_owned(),
        admin_pubkey_hex,
        disabled: false,
        force_relay: false,
        peers: bootstrap_peers,
        relay_addrs: relay_from_invite.clone().into_iter().collect(),
        rendezvous_addrs,
        join_policy: crate::config::JoinPolicy::default(),
        owner: args.owner.unwrap_or_else(|| {
            crate::identity::read_identity_display()
                .map(|(label, handle)| handle.unwrap_or(label))
                .unwrap_or_default()
        }),
        transport: crate::config::Transport::Iroh,
        iroh_relays,
    };
    config::save(&circle_config).context("failed to save circle config")?;

    // ── Generate MLS identity (M11) ───────────────────────────────────────────
    // Joiner creates their identity now; admin will send a Welcome via the
    // control doc (mls_welcomes) after running `enox member add`.
    let cdir = circle_dir(&circle_id)?;
    let mls_identity = MlsIdentity::generate(&peer_id.to_string())?;
    mls_identity.save(&cdir)?;

    println!("  Workspace : {}", config::display_path(&workspace_dir));
    println!("  Config    → ~/.enoxian/circles/{circle_id}/config.toml");

    // The daemon connects once it has this Circle; there is nothing to check
    // from here that it will not report better (`enox status`, `enox who`).
    println!("  Config saved. The daemon connects when it starts.");
    println!("  Then: enox --circle \"{circle_name}\" who");
    Ok(())
}
