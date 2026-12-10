use crate::{
    cli::{IdentityAction, IdentityArgs},
    identity::{DeviceIdentity, UserIdentity},
};
use anyhow::{bail, Context, Result};

pub fn run(args: IdentityArgs) -> Result<()> {
    match args.action {
        IdentityAction::Show => show(),
        IdentityAction::SetLabel { label } => set_label(label),
        IdentityAction::SetUser { handle } => set_user_handle(handle),
        IdentityAction::CreateUser { handle } => create_user(handle),
        IdentityAction::LinkUser { handle, mnemonic } => link_user(handle, mnemonic),
        IdentityAction::ForgetPhrase => forget_phrase(),
        IdentityAction::Devices => devices(),
        IdentityAction::RemoveDevice { device } => remove_device(&device),
        IdentityAction::LinkSuzent { .. } => {
            bail!("`enox identity link-suzent` needs the daemon; it is run from the main command")
        }
    }
}

fn show() -> Result<()> {
    let device = DeviceIdentity::load()
        .context("no device identity found — run `enox start` once to create one")?;
    let kp = device.device_keypair()?;
    let peer_id = kp.public().to_peer_id();
    println!("Device identity");
    println!("  label      : {}", device.device_label);
    println!("  peer ID    : {peer_id}");
    if let Ok(fingerprint) = device.device_fingerprint() {
        println!("  fingerprint: {fingerprint}");
    }
    if let Some(ref handle) = device.user_handle {
        println!("  user       : {handle}");
    } else {
        println!("  user       : (none — run `enox identity create-user <handle>`)");
    }
    if let Some(ref pk) = device.user_pubkey_hex {
        println!("  user pubkey: {pk}");
    }
    // Installs made before the phrase stopped being written still have one on
    // disk, and it is the single worst thing there: with it, whoever finds the
    // machine is the user, on every device, permanently. Say so every time
    // rather than deleting it — the words may be the only copy.
    if device.stored_phrase().is_some() {
        println!();
        println!("  ⚠ Your recovery phrase is stored in this device's identity.toml.");
        println!("    Anyone who reads that file becomes you, on every device, for good.");
        println!("    Write the words down somewhere safe, then remove the stored copy:");
        println!("        enox identity forget-phrase");
        println!();
    }

    if !device.attestation_chain.is_empty() || device.suzent_cert_json.is_some() {
        // "Present" says nothing worth knowing. A linked device should be able
        // to show that the signatures it holds actually reach its own key.
        match device.attestation_status() {
            crate::identity::AttestationStatus::Valid { hops } => {
                let via = match hops {
                    1 => "signed by your user key".to_string(),
                    n => format!("{n} hops from your user key"),
                };
                println!("  attestation: valid ({via})");
            }
            crate::identity::AttestationStatus::Certified => {
                println!("  attestation: certified by Suzent on this computer, renewed while");
                println!("               it keeps allowing this daemon");
            }
            crate::identity::AttestationStatus::Legacy => {
                println!("  attestation: from an older version of enoxian and can no longer");
                println!("               be checked — link this device again (`enox link`,");
                println!("               or let Suzent vouch for it)");
            }
            _ => println!("  attestation: DOES NOT VERIFY — re-link this device"),
        }
    }
    if let Some(body) = device.roster_body() {
        println!(
            "  roster     : version {}, {} device{} (`enox identity devices`)",
            body["version"],
            body["devices"].as_array().map_or(0, Vec::len),
            if body["devices"].as_array().map_or(0, Vec::len) == 1 {
                ""
            } else {
                "s"
            }
        );
    }
    if crate::roster::removed().is_some() && device.user_pubkey_hex.is_none() {
        println!();
        println!("  This device was removed from its identity by another of your devices.");
        println!("  Link it again with `enox link` to rejoin.");
    }
    Ok(())
}

fn fingerprint(key: &str) -> String {
    suzent_identity::fingerprint(key).unwrap_or_else(|_| "?".into())
}

fn devices() -> Result<()> {
    let device = DeviceIdentity::load()
        .context("no device identity found — run `enox start` once to create one")?;
    let Some(body) = device.roster_body() else {
        if crate::roster::removed().is_some() {
            println!("This device was removed from its identity.");
        } else {
            println!("This device has no roster yet.");
        }
        return Ok(());
    };
    let me = device.device_pubkey_hex()?;
    println!(
        "Devices of '{}' (roster version {})",
        body["profile"]["name"].as_str().unwrap_or_default(),
        body["version"]
    );
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        let preset = entry["preset"].as_str().unwrap_or_default();
        println!(
            "  {}  {:<24} {:<5}{}{}",
            fingerprint(key),
            entry["name"].as_str().unwrap_or_default(),
            preset,
            if entry["can_link"] == true {
                "  can link"
            } else {
                ""
            },
            if crate::identity::same_key(key, &me) {
                "  (this device)"
            } else {
                ""
            },
        );
    }
    let revoked = body["revoked"].as_array().map_or(0, Vec::len);
    if revoked > 0 {
        println!("  {revoked} removed for good");
    }
    if let Some(why) = device.roster_refusal() {
        println!();
        println!("  This device cannot change the list: {why}.");
    }
    Ok(())
}

fn remove_device(which: &str) -> Result<()> {
    let mut device = DeviceIdentity::load()
        .context("no device identity found — run `enox start` once to create one")?;
    device.start_roster(crate::roster::now())?;
    let body = device
        .roster_body()
        .context("this device has no roster — link it to your identity first")?;
    let which = which.trim();
    let matches: Vec<&serde_json::Value> = body["devices"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|entry| {
            let key = entry["device_key"].as_str().unwrap_or_default();
            crate::identity::same_key(key, which)
                || fingerprint(key) == which
                || entry["name"].as_str() == Some(which)
        })
        .collect();
    let (key, name) = match matches.as_slice() {
        [entry] => (
            entry["device_key"].as_str().unwrap_or_default().to_string(),
            entry["name"].as_str().unwrap_or_default().to_string(),
        ),
        [] if suzent_identity::keys::canonical(which).is_ok() => {
            (which.to_string(), which.to_string())
        }
        [] => bail!("no device in your identity matches '{which}' — see `enox identity devices`"),
        _ => bail!("more than one device is called '{which}' — use its fingerprint"),
    };
    let signed = device.roster_remove(&key, crate::roster::now())?;
    device.save()?;
    println!("✦ Removed '{name}' from your identity.");
    println!(
        "  Roster version {} goes out to your other devices through the circles",
        signed["body"]["version"]
    );
    println!("  you share and through Suzent on this computer.");
    Ok(())
}

fn set_label(label: String) -> Result<()> {
    let mut device =
        DeviceIdentity::load().context("no device identity — run `enox start` first")?;
    device.device_label = label.clone();
    device.save()?;
    println!("Device label updated to '{label}'");
    println!("Run `enox service restart` for presence to reflect the change.");
    Ok(())
}

fn set_user_handle(handle: String) -> Result<()> {
    let mut device =
        DeviceIdentity::load().context("no device identity — run `enox start` first")?;
    device.set_user_handle(handle.clone());
    device.save()?;
    println!("User handle set to '{handle}'");
    println!("Run `enox service restart` for presence to reflect the change.");
    Ok(())
}

fn create_user(handle: String) -> Result<()> {
    let mut device =
        DeviceIdentity::load().context("no device identity — run `enox start` first")?;

    let (user, mnemonic) = UserIdentity::generate(handle.clone())?;
    user.link_device(&mut device)?;

    println!("✦ User identity created: {handle}");
    println!();
    println!("  ╔══════════════════════════════════════════════════════════════╗");
    println!("  ║  WRITE THESE WORDS DOWN NOW — they are shown once and are    ║");
    println!("  ║  not saved anywhere. They are the only way back if every     ║");
    println!("  ║  device you own is lost.                                     ║");
    println!("  ╚══════════════════════════════════════════════════════════════╝");
    println!();
    println!("  {mnemonic}");
    println!();
    println!("  Adding a device does NOT need them — run `enox link` from any");
    println!("  device already signed in. They are for the case where none is left:");
    println!("      enox identity link-user \"{handle}\" \"<the words>\"");
    println!();
    println!("  Run `enox service restart` for presence to reflect the change.");
    Ok(())
}

fn link_user(handle: String, mnemonic: String) -> Result<()> {
    let mut device =
        DeviceIdentity::load().context("no device identity — run `enox start` first")?;

    let user = UserIdentity::from_mnemonic(&mnemonic, handle.clone())?;
    user.link_device(&mut device)?;

    println!("✦ Device linked to user '{handle}'");
    println!("  Run `enox service restart` for presence to reflect the change.");
    Ok(())
}

/// Remove a recovery phrase left on disk by an older install.
///
/// Deliberately a separate step rather than something an upgrade does: the
/// stored words may be the only copy anyone has, and deleting them for someone
/// who never wrote them down would lose the identity outright the next time
/// every device is gone.
fn forget_phrase() -> Result<()> {
    let device = DeviceIdentity::load().context("no device identity — run `enox start` first")?;

    let Some(phrase) = device.stored_phrase() else {
        println!("✦ No recovery phrase is stored on this device — nothing to remove.");
        println!("  Newer installs never write one; it is shown once and only once.");
        return Ok(());
    };

    println!("  Last chance to copy these down — after this they are gone from here:");
    println!();
    println!("  {phrase}");
    println!();
    if !confirm("  Have you written them down somewhere safe?")? {
        println!("  Left as it was. Nothing was changed.");
        return Ok(());
    }

    device.forget_phrase()?;
    println!();
    println!("✦ Removed. This device no longer holds your recovery phrase.");
    println!("  It can still link new devices — `enox link` uses its attestation,");
    println!("  not the phrase.");
    Ok(())
}

/// Ask, and treat anything but an explicit yes as no.
fn confirm(question: &str) -> Result<bool> {
    use std::io::{BufRead, Write};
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

/// Ask the daemon to get a link from Suzent on this computer now.
pub async fn link_suzent(client: &reqwest::Client, root: &str, replace: bool) -> Result<()> {
    let response = client
        .post(format!("{root}/api/identity/suzent"))
        .json(&serde_json::json!({ "replace": replace }))
        .send()
        .await
        .context("could not reach the enoxian daemon — is it running? (`enox start`)")?;
    let status: serde_json::Value = response.json().await.context("read the daemon's answer")?;
    let state = status["state"].as_str().unwrap_or("error");
    let message = status["message"].as_str();
    match state {
        "linked" => println!("✦ This device proves your Suzent identity."),
        "pending" => {
            let fingerprint = DeviceIdentity::load()
                .and_then(|d| d.device_fingerprint())
                .unwrap_or_default();
            println!(
                "Allow it in Suzent → Settings → Devices; check the fingerprint there is \
                 {fingerprint}. The daemon picks up the answer on its own."
            )
        }
        "unreachable" => println!("Suzent is not running on this computer."),
        "no_identity" => println!("Suzent on this computer has no identity yet."),
        "denied" => println!("Suzent was told not to vouch for this device (Settings → Devices)."),
        "not_allowed" => println!("Suzent on this computer may not vouch for other devices."),
        "off" => println!("Linking to Suzent is turned off (ENOXIAN_SUZENT_URL)."),
        _ => println!("Could not link: {}", message.unwrap_or(state)),
    }
    if let (Some(m), true) = (message, matches!(state, "other_user")) {
        println!("{m}");
    }
    Ok(())
}
