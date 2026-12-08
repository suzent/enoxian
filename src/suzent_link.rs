//! Joining the user's Suzent identity from the same computer.
//!
//! When Suzent runs on this computer and belongs to an identity, the daemon
//! asks it to vouch for this device: Suzent extends its own attestation chain
//! by one link for this device's key, once the user has allowed it in Suzent.
//! The chain is checked here and adopted like one from `enox link`, and the
//! owner claim in every open circle is re-published, so circles prove this
//! device belongs to the same user key as Suzent.
//!
//! Suzent is only asked; everything else is decided here. When Suzent stops
//! vouching — it left or was removed from its identity, or the user withdrew
//! the approval — a chain this device holds from Suzent is dropped.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;
use tracing::{info, warn};

use crate::daemon::DaemonState;
use crate::identity::{ChainLink, DeviceIdentity};

/// Suzent's default local API.
pub const DEFAULT_SUZENT_URL: &str = "http://127.0.0.1:25314";
/// How often to ask again once settled.
const RECHECK: Duration = Duration::from_secs(600);
/// How often to ask while the user has not answered in Suzent yet.
const PENDING_RECHECK: Duration = Duration::from_secs(15);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// Domain tag on the proof that this device holds the key it asks about. Same
/// framing as every other signed message: tag, big-endian u32 length, payload.
const REQUEST_DOMAIN: &[u8] = b"suzent-local-attest-request-v1";

/// Where things stand with Suzent, as last seen.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct LinkStatus {
    /// `off`, `unreachable`, `no_identity`, `pending`, `denied`, `revoked`,
    /// `not_allowed`, `other_user`, `linked`, or `error`.
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Suzent's device key, which signs the link.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suzent_device_key: Option<String>,
}

impl LinkStatus {
    fn new(state: &str) -> Self {
        LinkStatus {
            state: state.to_string(),
            message: None,
            suzent_device_key: None,
        }
    }

    fn with_message(mut self, message: impl Into<String>) -> Self {
        self.message = Some(message.into());
        self
    }
}

fn status_cell() -> &'static RwLock<Option<LinkStatus>> {
    static CELL: OnceLock<RwLock<Option<LinkStatus>>> = OnceLock::new();
    CELL.get_or_init(|| RwLock::new(None))
}

/// The last status, for `GET /api/identity`.
pub fn last_status() -> Option<LinkStatus> {
    status_cell().read().ok().and_then(|s| s.clone())
}

fn suzent_url() -> Option<String> {
    match std::env::var("ENOXIAN_SUZENT_URL") {
        Ok(v) if matches!(v.trim(), "" | "0" | "off") => None,
        Ok(v) => Some(v.trim().trim_end_matches('/').to_string()),
        Err(_) => Some(DEFAULT_SUZENT_URL.to_string()),
    }
}

/// The bytes this device signs to show it holds the key it asks a link for.
pub(crate) fn request_message(device_pubkey_hex: &str) -> Result<Vec<u8>> {
    let key = hex::decode(device_pubkey_hex.trim()).context("decode device pubkey")?;
    let len = u32::try_from(key.len()).context("device pubkey is implausibly long")?;
    let mut msg = Vec::with_capacity(REQUEST_DOMAIN.len() + 4 + key.len());
    msg.extend_from_slice(REQUEST_DOMAIN);
    msg.extend_from_slice(&len.to_be_bytes());
    msg.extend_from_slice(&key);
    Ok(msg)
}

#[derive(Serialize)]
struct AttestRequest<'a> {
    device_pubkey_hex: &'a str,
    label: &'a str,
    proof: String,
}

/// What Suzent answers.
#[derive(Debug, Deserialize)]
pub(crate) struct AttestAnswer {
    pub status: String,
    #[serde(default)]
    pub signer_pubkey_hex: Option<String>,
    #[serde(default)]
    pub handle: Option<String>,
    #[serde(default)]
    pub user_pubkey_hex: Option<String>,
    #[serde(default)]
    pub attestation_chain: Vec<ChainLink>,
    /// The user's public roster listing this device (spec §4.3).
    #[serde(default)]
    pub roster: Option<serde_json::Value>,
    #[serde(default)]
    pub error: Option<String>,
}

/// What to do with the device after Suzent's answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Nothing changed on disk.
    Unchanged(LinkStatus),
    /// The device's identity changed; save it and re-publish claims.
    Changed(LinkStatus),
}

/// Apply Suzent's answer to the device, without touching disk.
///
/// Mirrors `enox link`'s guard against stranding a device: a device that can
/// prove it belongs to another user is moved only with `replace`. A claim that
/// cannot prove itself — a pre-chain attestation from an older version, or a
/// broken chain — protects nothing and is replaced without asking.
pub(crate) fn apply_answer(
    device: &mut DeviceIdentity,
    answer: AttestAnswer,
    replace: bool,
) -> Outcome {
    let signer = answer.signer_pubkey_hex.as_deref().map(str::trim);
    let mut status = LinkStatus::new(&answer.status);
    status.suzent_device_key = signer.map(str::to_string);
    let from_suzent = |d: &DeviceIdentity| {
        signer.is_some()
            && d.attestation_chain
                .last()
                .is_some_and(|link| Some(link.signer_pubkey_hex.trim()) == signer)
    };

    match answer.status.as_str() {
        "attested" => {
            let (Some(handle), Some(user)) = (answer.handle, answer.user_pubkey_hex) else {
                return Outcome::Unchanged(
                    LinkStatus::new("error").with_message("Suzent sent an incomplete link"),
                );
            };
            let user = user.trim().to_string();
            let proves_other = device
                .claimed_user_pubkey()
                .is_some_and(|existing| existing.trim() != user)
                && device.attestation_is_valid();
            if proves_other && !replace {
                status.state = "other_user".into();
                return Outcome::Unchanged(status.with_message(format!(
                    "this device already belongs to user '{}'; run \
                     `enox identity link-suzent --replace` to move it",
                    device.user_handle.as_deref().unwrap_or("(unknown)")
                )));
            }
            status.state = "linked".into();
            let mut next = device.clone();
            let same_chain = device.user_pubkey_hex.as_deref() == Some(user.as_str())
                && device.attestation_chain == answer.attestation_chain
                && device.attestation_is_valid();
            if !same_chain {
                if let Err(e) = next.adopt_chain(handle, user, answer.attestation_chain) {
                    return Outcome::Unchanged(
                        LinkStatus::new("error").with_message(e.to_string()),
                    );
                }
            }
            if let Some(roster) = &answer.roster {
                if let Err(e) = next.adopt_roster(roster) {
                    // An older roster than the one kept is only late news.
                    if same_chain && next.roster_json.is_some() {
                        return Outcome::Unchanged(status);
                    }
                    return Outcome::Unchanged(
                        LinkStatus::new("error").with_message(e.to_string()),
                    );
                }
            }
            if same_chain && next.roster_json == device.roster_json {
                return Outcome::Unchanged(status);
            }
            *device = next;
            Outcome::Changed(status)
        }
        // Suzent no longer vouches for this device. A chain it signed goes;
        // anything else (say, from `enox link`) is not Suzent's to withdraw.
        "no_identity" | "denied" | "revoked" | "not_allowed" if from_suzent(device) => {
            device.unlink();
            Outcome::Changed(status)
        }
        "pending" | "no_identity" | "denied" | "revoked" | "not_allowed" => {
            Outcome::Unchanged(status)
        }
        _ => Outcome::Unchanged(
            LinkStatus::new("error")
                .with_message(answer.error.unwrap_or_else(|| "unexpected answer".into())),
        ),
    }
}

async fn ask_suzent(base: &str, device: &DeviceIdentity) -> Result<Option<AttestAnswer>> {
    let device_key = device.device_pubkey_hex()?;
    let proof = device
        .device_keypair()?
        .sign(&request_message(&device_key)?)
        .map_err(|e| anyhow::anyhow!("signing the request failed: {e}"))?;
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .no_proxy()
        .build()?;
    let response = match client
        .post(format!("{base}/identity/local-attest"))
        .json(&AttestRequest {
            device_pubkey_hex: &device_key,
            label: &device.device_label,
            proof: hex::encode(proof),
        })
        .send()
        .await
    {
        Ok(r) => r,
        // Suzent is not running here; nothing to do.
        Err(_) => return Ok(None),
    };
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        anyhow::bail!("this version of Suzent cannot vouch for enoxian; update it");
    }
    Ok(Some(response.json().await.context("read Suzent's answer")?))
}

/// Ask Suzent once and apply the answer.
pub async fn sync_once(daemon: &DaemonState, replace: bool) -> LinkStatus {
    let status = match sync_inner(daemon, replace).await {
        Ok(s) => s,
        Err(e) => LinkStatus::new("error").with_message(e.to_string()),
    };
    let previous = last_status();
    if previous.as_ref().map(|p| &p.state) != Some(&status.state) {
        info!("[identity] Suzent link: {}", status.state);
    }
    if let Ok(mut cell) = status_cell().write() {
        *cell = Some(status.clone());
    }
    status
}

async fn sync_inner(daemon: &DaemonState, replace: bool) -> Result<LinkStatus> {
    let Some(base) = suzent_url() else {
        return Ok(LinkStatus::new("off"));
    };
    let mut device = DeviceIdentity::load()?;
    let Some(answer) = ask_suzent(&base, &device).await? else {
        return Ok(LinkStatus::new("unreachable"));
    };
    let chain_before = device.attestation_chain.clone();
    match apply_answer(&mut device, answer, replace) {
        Outcome::Unchanged(status) => Ok(status),
        Outcome::Changed(status) => {
            device.save()?;
            if status.state == "linked" && device.attestation_chain == chain_before {
                info!("[identity] took a newer roster from Suzent");
            } else if status.state == "linked" {
                info!(
                    "[identity] adopted Suzent's link ({} hops)",
                    device.attestation_chain.len()
                );
            } else {
                info!("[identity] Suzent withdrew its link; dropped it");
            }
            crate::lifecycle::republish_owner_claims(daemon);
            Ok(status)
        }
    }
}

/// Keep asking Suzent, quickly while the user has yet to answer there.
pub fn spawn(daemon: DaemonState) {
    if suzent_url().is_none() {
        return;
    }
    tokio::spawn(async move {
        loop {
            let status = sync_once(&daemon, false).await;
            if status.state == "error" {
                warn!(
                    "[identity] Suzent link failed: {}",
                    status.message.as_deref().unwrap_or("")
                );
            }
            let wait = if status.state == "pending" {
                PENDING_RECHECK
            } else {
                RECHECK
            };
            tokio::select! {
                _ = daemon.shutdown_token.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{AttestationStatus, UserIdentity};

    fn linked(handle: &str) -> DeviceIdentity {
        let (user, _) = UserIdentity::generate(handle.into()).unwrap();
        let mut d = DeviceIdentity::generate(format!("{handle}-laptop"));
        let pk = d.device_pubkey_hex().unwrap();
        d.user_handle = Some(handle.into());
        d.user_pubkey_hex = Some(user.pubkey_hex().unwrap());
        d.attestation_chain = vec![ChainLink {
            signer_pubkey_hex: user.pubkey_hex().unwrap(),
            subject_pubkey_hex: pk.clone(),
            sig: user.attest_device(&pk).unwrap(),
        }];
        d
    }

    fn attested(suzent: &DeviceIdentity, subject: &DeviceIdentity) -> AttestAnswer {
        AttestAnswer {
            status: "attested".into(),
            signer_pubkey_hex: Some(suzent.device_pubkey_hex().unwrap()),
            handle: suzent.user_handle.clone(),
            user_pubkey_hex: suzent.user_pubkey_hex.clone(),
            attestation_chain: suzent
                .attest(&subject.device_pubkey_hex().unwrap())
                .unwrap(),
            roster: None,
            error: None,
        }
    }

    fn said(suzent: &DeviceIdentity, status: &str) -> AttestAnswer {
        AttestAnswer {
            status: status.into(),
            signer_pubkey_hex: Some(suzent.device_pubkey_hex().unwrap()),
            handle: None,
            user_pubkey_hex: None,
            attestation_chain: Vec::new(),
            roster: None,
            error: None,
        }
    }

    fn state(outcome: &Outcome) -> (&str, bool) {
        match outcome {
            Outcome::Unchanged(s) => (s.state.as_str(), false),
            Outcome::Changed(s) => (s.state.as_str(), true),
        }
    }

    #[test]
    fn an_unlinked_device_adopts_suzents_link() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", true)
        );
        assert_eq!(
            enox.attestation_status(),
            AttestationStatus::Valid { hops: 2 }
        );
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);

        // Asking again changes nothing, so claims are not re-published.
        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", false)
        );
    }

    #[test]
    fn a_link_for_another_device_is_refused() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let other = DeviceIdentity::generate("other".into());
        let answer = attested(&suzent, &other);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("error", false)
        );
        assert!(enox.user_pubkey_hex.is_none());
    }

    #[test]
    fn a_device_proving_another_user_moves_only_with_replace() {
        let suzent = linked("suzy");
        let mut enox = linked("old");
        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("other_user", false)
        );
        assert_eq!(enox.user_handle.as_deref(), Some("old"));

        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, true)),
            ("linked", true)
        );
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);
    }

    /// The case on real machines: a pre-chain attestation proves nothing, so
    /// it does not stand in the way.
    #[test]
    fn an_unprovable_claim_is_replaced_without_asking() {
        let suzent = linked("suzy");
        let mut enox = linked("old");
        enox.attestation_chain[0].sig = "00".repeat(64);
        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", true)
        );
    }

    #[test]
    fn a_withdrawn_link_is_dropped_but_only_if_suzent_made_it() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = attested(&suzent, &enox);
        apply_answer(&mut enox, answer, false);

        assert_eq!(
            state(&apply_answer(&mut enox, said(&suzent, "pending"), false)),
            ("pending", false)
        );
        for status in ["no_identity", "denied", "not_allowed"] {
            let mut copy = enox.clone();
            assert_eq!(
                state(&apply_answer(&mut copy, said(&suzent, status), false)),
                (status, true)
            );
            assert_eq!(copy.attestation_status(), AttestationStatus::Unlinked);
        }

        // A chain from `enox link` is not Suzent's to withdraw.
        let mut by_link = linked("suzy");
        assert_eq!(
            state(&apply_answer(&mut by_link, said(&suzent, "denied"), false)),
            ("denied", false)
        );
        assert!(by_link.attestation_is_valid());
    }

    /// Suzent's answer, with the public roster listing it and `enox`.
    fn with_roster(suzent: &DeviceIdentity, enox: &DeviceIdentity, version: u64) -> AttestAnswer {
        let mut answer = attested(suzent, enox);
        let mut listed = enox.clone();
        listed.attestation_chain = answer.attestation_chain.clone();
        answer.roster = Some(crate::identity::test_roster(
            suzent,
            version,
            &[(suzent, None), (&listed, Some("enoxian"))],
            &[],
        ));
        answer
    }

    #[test]
    fn the_roster_is_kept_and_carried_in_claims() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = with_roster(&suzent, &enox, 3);
        let roster = answer.roster.clone();

        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", true)
        );
        assert_eq!(enox.roster(), roster);

        let circle = "11111111-1111-1111-1111-111111111111";
        let kp = enox.derive_circle_keypair(circle).unwrap();
        let claim = crate::lifecycle::owner_claim("suzy", circle, &kp, Some(&enox));
        assert_eq!(claim.roster, roster);
        let peer = kp.public().to_peer_id().to_string();
        assert_eq!(claim.verified_user(&peer, circle), suzent.user_pubkey_hex);
    }

    #[test]
    fn a_newer_roster_replaces_the_kept_one_and_an_older_one_does_not() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let first = with_roster(&suzent, &enox, 3);
        let mut newer = with_roster(&suzent, &enox, 4);
        newer.attestation_chain = first.attestation_chain.clone();
        apply_answer(&mut enox, first, false);

        let newer_roster = newer.roster.clone();
        assert_eq!(
            state(&apply_answer(&mut enox, newer, false)),
            ("linked", true)
        );
        assert_eq!(enox.roster(), newer_roster);

        let mut older = with_roster(&suzent, &enox, 2);
        older.attestation_chain = enox.attestation_chain.clone();
        assert_eq!(
            state(&apply_answer(&mut enox, older, false)),
            ("linked", false)
        );
        assert_eq!(enox.roster(), newer_roster);
    }

    #[test]
    fn a_roster_of_another_user_is_refused() {
        let suzent = linked("suzy");
        let stranger = linked("mallory");
        let mut enox = DeviceIdentity::generate("enox".into());
        let mut answer = with_roster(&suzent, &enox, 3);
        answer.roster = with_roster(&stranger, &enox, 3).roster;

        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("error", false)
        );
        assert_eq!(enox.attestation_status(), AttestationStatus::Unlinked);
        assert_eq!(enox.roster(), None);
    }

    #[test]
    fn a_revoked_device_drops_its_link_and_roster() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = with_roster(&suzent, &enox, 3);
        apply_answer(&mut enox, answer, false);

        assert_eq!(
            state(&apply_answer(&mut enox, said(&suzent, "revoked"), false)),
            ("revoked", true)
        );
        assert_eq!(enox.attestation_status(), AttestationStatus::Unlinked);
        assert_eq!(enox.roster(), None);
    }

    /// Must match `suzent_identity.fingerprint`, which Suzent shows the user.
    #[test]
    fn the_fingerprint_matches_suzents() {
        use sha2::Digest;
        let d = DeviceIdentity::generate("mac".into());
        let key = hex::decode(d.device_pubkey_hex().unwrap()).unwrap();
        let expected = hex::encode(sha2::Sha256::digest(&key));
        assert_eq!(d.device_fingerprint().unwrap(), expected[..16]);
    }

    #[test]
    fn the_request_proof_uses_the_shared_framing() {
        let msg = request_message("08011220".to_string().as_str()).unwrap();
        assert_eq!(&msg[..REQUEST_DOMAIN.len()], REQUEST_DOMAIN);
        assert_eq!(
            &msg[REQUEST_DOMAIN.len()..REQUEST_DOMAIN.len() + 4],
            &4u32.to_be_bytes()
        );
        assert_eq!(&msg[REQUEST_DOMAIN.len() + 4..], &[0x08, 0x01, 0x12, 0x20]);
    }
}
