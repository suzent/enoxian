//! `enox link` — put this identity on a second device.
//!
//! Run bare on the machine that already has the identity, and with the code it
//! prints on the new one:
//!
//! ```text
//!   $ enox link                      $ enox link atom cargo salsa civic
//!   Code: atom cargo salsa civic        Confirm on your other device: 731-508
//!   Confirm on the other device:     Does it show the same number? [y/N]
//!     731-508
//!   Does it match? [y/N]
//! ```
//!
//! Both sides ask, and neither acts until its own user has answered. See
//! [`crate::pairing`] for why that comparison is the security of the whole
//! thing, and what does and does not cross the wire.
//!
//! # What the new device ends up with
//!
//! Its own device key, which it generated locally and never sent; an
//! attestation over that key signed by the user root key, which never moves;
//! and one ordinary invite per circle. The invites are redeemed through exactly
//! the path a pasted invite takes, so admission stays the flow that already
//! exists — the joining device writes a pending entry with the grant in it, and
//! the circle admits it under its own join policy.

use anyhow::{bail, Context, Result};
use std::io::{BufRead, Write};

use crate::{
    cli::LinkArgs,
    commands::rendezvous as rdvz,
    config,
    identity::DeviceIdentity,
    invite::{self, InvitePayload},
    link::{mailbox_base, poll_any, put, Joining},
    pairing::{Code, LinkPayload, Offer, Session, VERSION},
};

/// How long an invite minted for a linked device stays good.
///
/// Short: the device it is for is expected to redeem it within seconds, and a
/// link payload is the one place a pile of invites for every circle exists at
/// once. A day is enough slack for a machine that is paired now and started
/// later.
const INVITE_TTL: &str = "24h";

pub async fn run(args: LinkArgs, _daemon_client: &reqwest::Client) -> Result<()> {
    // Deliberately not the caller's client. That one carries the local daemon's
    // bearer token as a default header, and every request below goes to a
    // bootstrap host over plain HTTP — handing a privileged local credential to
    // whoever runs it, before the user has confirmed anything.
    let client = &crate::outbound::client();

    let mut bases: Vec<String> = Vec::new();
    if let Some(server) = crate::defaults::DEFAULT_RENDEZVOUS.filter(|_| !args.no_default_server) {
        bases.push(mailbox_base(client, server).await);
    }
    for server in &args.servers {
        let base = mailbox_base(client, server).await;
        if !bases.contains(&base) {
            bases.push(base);
        }
    }
    if bases.is_empty() {
        bail!(
            "this build has no default pairing server — pass --server <host> pointing at an \
             `enox bootstrap serve` or a Suzent computer"
        );
    }

    // Words arrive as separate arguments or as one quoted string; `Code::parse`
    // treats a space the same either way, so joining is all that is needed.
    if args.code.is_empty() {
        offer(&bases, &args.preset, client).await
    } else {
        join(&args.code.join(" "), &bases, client).await
    }
}

// ── The device that already has the identity ─────────────────────────────────

async fn offer(bases: &[String], preset: &str, client: &reqwest::Client) -> Result<()> {
    let mut device = DeviceIdentity::load()
        .context("no identity on this device yet — run `enox start` once, then link from here")?;
    if device.attestation_is_valid() {
        // Refuse before showing a code, rather than after the user confirmed.
        device.start_roster(crate::roster::now())?;
        if let Some(why) = device.roster_refusal() {
            bail!("{why}");
        }
    }

    let code = Code::generate()?;
    let session = Session::new(code.clone())?;
    let mailbox = code.mailbox_id();

    // Publish this side's ephemeral key before showing the code, so that by the
    // time anyone is asked to confirm, both machines can already display the
    // number. Confirming on one screen while the other is still blank would
    // make the comparison meaningless. Every meeting place gets it; one that
    // cannot be reached is skipped.
    let mut open = Vec::new();
    for base in bases {
        match put(
            client,
            &format!("{base}/{mailbox}/hello"),
            session.ephemeral_pubkey_bytes(),
        )
        .await
        {
            Ok(()) => open.push(base.clone()),
            Err(e) => println!("  (could not open a mailbox at {base}: {e})"),
        }
    }
    if open.is_empty() {
        bail!("could not reach any pairing server");
    }

    println!("✦ Linking a new device");
    println!();
    println!("  On the other machine, run:");
    println!();
    println!("      enox link {}", code.display());
    println!();
    println!("  Or add this computer in Suzent with those four words.");
    println!("  Waiting for it to connect (the code is good for 2 minutes)…");

    let (base, sealed_offer) = poll_any(client, &open, &format!("{mailbox}/offer")).await?;
    let offer = code.open_offer(&sealed_offer)?;
    let mut agreed = session.agree(&offer.ephemeral_pubkey, true)?;
    agreed.check_device_proof(&offer)?;
    agreed.accept_kem(&offer)?;
    if device.roster_body().is_some_and(|body| {
        body["revoked"].as_array().into_iter().flatten().any(|k| {
            crate::identity::same_key(k.as_str().unwrap_or_default(), &offer.device_pubkey_hex)
        })
    }) {
        bail!(
            "that device was removed from your identity before — it needs a new device key: \
             run `enox identity unlink` on it and start again"
        );
    }

    println!();
    println!("  The other device says it is '{}'.", offer.device_label);
    println!();
    println!(
        "      Confirmation number: {}",
        agreed.confirmation_number()
    );
    println!();
    if !confirm("  Does the other device show the same number?")? {
        bail!("pairing cancelled — nothing was sent");
    }

    // Only past the confirmation is anything built, let alone sent.
    let payload = build_payload(&mut device, &offer, preset, &agreed.transcript_hash())?;
    let circles = payload.invites.len();
    let sealed = agreed.seal_payload(&payload)?;
    if payload.roster.is_some() {
        // The new device is in the roster from here on, whether or not the
        // reply reaches it.
        device.save()?;
    }

    put(client, &format!("{base}/{mailbox}/reply"), sealed).await?;

    println!();
    println!("✦ Sent to '{}'.", offer.device_label);
    if payload.roster.is_some() {
        println!("  Added to your identity's devices as {preset}.");
    }
    println!(
        "  {circles} circle{} passed over. Confirm on the other device to finish.",
        if circles == 1 { "" } else { "s" }
    );
    if payload.attestation_chain.is_empty() && payload.user_handle.is_some() {
        println!();
        println!("  Note: this device cannot vouch for your user identity — it holds");
        println!("  neither the root key nor a valid attestation of its own. The new");
        println!("  device joins the circles but is not linked to your user. Link it");
        println!("  from a device that `enox identity show` calls attested.");
    }
    Ok(())
}

/// Assemble what the new device needs: an attestation over the key it made for
/// itself, the roster with it signed in, and an invite per circle.
fn build_payload(
    device: &mut DeviceIdentity,
    offer: &Offer,
    preset: &str,
    transcript_hash: &str,
) -> Result<LinkPayload> {
    // One way to vouch for the new device: extend the chain this one holds,
    // signing with its own device key. There used to be a second path, reading
    // the root key back off disk to sign directly, and dropping it is what lets
    // the recovery phrase stop living there — the chain reaches just as far.
    //
    // `attest` refuses a device key that is not a decodable libp2p key, so a
    // target cannot use this step to have the device key sign bytes of its own
    // choosing.
    let (user_pubkey_hex, attestation_chain, roster, roster_v2) = if device.attestation_is_valid() {
        // A post-quantum identity links the new device with a hybrid chain
        // when it announced its ML-DSA key; otherwise it joins as a device
        // that may not link others (spec §11.7).
        let v2 = device
            .roster_body()
            .is_some_and(|body| crate::roster::is_v2(&body));
        let pq_key = offer
            .pq
            .as_ref()
            .and_then(|a| announced_pq_key(&offer.device_pubkey_hex, a));
        let chain = device.attest_with(
            &offer.device_pubkey_hex,
            if v2 { pq_key.as_deref() } else { None },
        )?;
        // The roster is the list of the identity's devices: the new one is
        // signed into it here, as Suzent does, and the reply carries it.
        let roster = device.roster_add(
            &offer.device_pubkey_hex,
            &offer.device_label,
            preset,
            &chain,
            crate::roster::now(),
        )?;
        // Devices that read only version 1 get its version 1 copy, as Suzent
        // sends it (spec §4.5).
        let (roster, roster_v2) = if v2 {
            (device.roster_v1_copy(), Some(roster))
        } else {
            (Some(roster), None)
        };
        (device.user_pubkey_hex.clone(), chain, roster, roster_v2)
    } else {
        // No chain to extend: the circles can still be handed over, the user
        // identity cannot.
        (None, Vec::new(), None, None)
    };

    let mut invites = Vec::new();
    for circle in config::load_all()? {
        if circle.disabled {
            continue;
        }
        match mint_invite(&circle, INVITE_TTL) {
            Ok(uri) => invites.push(uri),
            // One unreadable circle config should not cost the user every other
            // circle on the machine — say which, and carry on.
            Err(e) => {
                println!("  (skipping '{}': {e})", circle.circle_name);
            }
        }
    }

    Ok(LinkPayload {
        version: VERSION,
        transcript_hash: transcript_hash.to_string(),
        user_handle: device.user_handle.clone(),
        user_pubkey_hex,
        attestation_chain,
        invites,
        roster,
        roster_v2,
    })
}

/// The ML-DSA key in `announcement`, if `device_pubkey_hex` signed it with
/// both of its keys.
fn announced_pq_key(device_pubkey_hex: &str, announcement: &serde_json::Value) -> Option<String> {
    let field = |k: &str| announcement[k].as_str().unwrap_or_default();
    suzent_identity::verify_pq_key_announcement(
        device_pubkey_hex,
        field("pq_key"),
        field("sig"),
        field("pq_sig"),
    )
    .then(|| field("pq_key").to_string())
}

pub(crate) fn mint_invite(circle: &config::CircleConfig, ttl: &str) -> Result<String> {
    let psk: [u8; 32] = hex::decode(&circle.psk_hex)
        .context("config.toml has invalid psk_hex")?
        .try_into()
        .map_err(|_| anyhow::anyhow!("psk_hex must be 32 bytes"))?;

    let expires_at = chrono::Utc::now() + invite::parse_ttl(ttl)?;
    let grant = invite::sign_grant(&circle.circle_id, &circle.keypair_proto_hex, expires_at).ok();

    let rendezvous_addr = circle.rendezvous_addrs.first().cloned();
    let rendezvous_is_default = rendezvous_addr
        .as_deref()
        .is_some_and(rdvz::is_default_rendezvous);

    invite::encode(&InvitePayload {
        circle_id: circle.circle_id.clone(),
        psk_bytes: psk,
        circle_name: Some(circle.circle_name.clone()),
        expires_at,
        // No peer address on libp2p: this side may not have a daemon up, and
        // the new device reaches the circle the same way this one does —
        // through the relay and rendezvous server the config already names.
        // Iroh has no rendezvous, so the new device dials this one by key.
        peer_addr: invite::iroh_self_addr(&circle.keypair_proto_hex),
        admin_pubkey_bytes: hex::decode(&circle.admin_pubkey_hex)
            .ok()
            .filter(|b| !b.is_empty()),
        relay_addr: None,
        rendezvous_addr: rendezvous_addr.filter(|_| !rendezvous_is_default),
        relay_is_default: false,
        rendezvous_is_default,
        grant,
        iroh_relays: circle.iroh_relays.clone(),
    })
}

// ── The new device ────────────────────────────────────────────────────────────

async fn join(code_input: &str, bases: &[String], client: &reqwest::Client) -> Result<()> {
    let code = Code::parse(code_input)?;
    let device = DeviceIdentity::load_or_generate(None)?;
    println!("✦ Linking this device");
    println!("  Device: {}", device.device_label);
    println!();

    let joining = Joining::start(code, bases, client).await?;
    println!("  Confirmation number: {}", joining.confirmation_number());
    println!();
    if !confirm("  Does your other device show the same number?")? {
        bail!("pairing cancelled — nothing was applied");
    }

    println!("  Waiting for the other device to confirm…");
    let payload = joining.confirmed().await?;
    if let Some(handle) = &payload.user_handle {
        match payload.attestation_chain.len() {
            0 => println!("  Handle set to '{handle}' (not attested — see the other device)."),
            1 => println!("  Linked to user '{handle}' (signed by your user key)."),
            hops => println!("  Linked to user '{handle}' ({hops} hops from your user key)."),
        }
    }

    let mut joined = 0usize;
    for uri in &payload.invites {
        match enter_circle(uri, client).await {
            Ok(name) => {
                joined += 1;
                println!("  Joined '{name}'.");
            }
            Err(e) => println!("  Could not join one circle: {e}"),
        }
    }

    println!();
    println!(
        "✦ This device is linked. {joined} circle{} ready.",
        if joined == 1 { "" } else { "s" }
    );
    println!("  Run `enox start` to connect.");
    Ok(())
}

async fn enter_circle(uri: &str, client: &reqwest::Client) -> Result<String> {
    let payload = invite::decode(uri)?;
    let name = payload
        .circle_name
        .clone()
        .unwrap_or_else(|| payload.circle_id.clone());

    crate::commands::enter::run(
        crate::cli::EnterArgs {
            target: uri.to_string(),
            secret: None,
            dir: crate::device_offers::personal_workspace(&name, &payload.circle_id),
            peer: None,
            rendezvous: None,
            owner: None,
        },
        client,
    )
    .await?;
    Ok(name)
}

// ── Shared plumbing ───────────────────────────────────────────────────────────

/// Ask, and treat anything but an explicit yes as no.
///
/// The prompt is the last thing standing between a man in the middle and the
/// payload, so a stray newline must not be able to answer it.
fn confirm(question: &str) -> Result<bool> {
    print!("{question} [y/N] ");
    std::io::stdout().flush().ok();
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .context("reading your answer")?;
    Ok(matches!(
        line.trim().to_ascii_lowercase().as_str(),
        "y" | "yes"
    ))
}
