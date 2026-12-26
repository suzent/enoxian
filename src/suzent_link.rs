//! Joining the user's Suzent identity from the same computer.
//!
//! When Suzent runs on this computer and belongs to an identity, the daemon
//! asks it for an agent certificate (suzent-identity spec §6): once the user
//! has allowed this key in Suzent, Suzent signs a short-lived certificate for
//! it and sends the public roster it holds under. enoxian is a program on
//! that computer, not one of the user's devices, so it never enters the
//! roster. Both are checked here, and the owner claim in every open circle
//! is re-published, so circles see this daemon acts for Suzent's user key.
//! Every request renews the certificate.
//!
//! Suzent is only asked; everything else is decided here. When Suzent stops
//! vouching — it left or was removed from its identity, or the user
//! disconnected enoxian — the certificate from Suzent is dropped.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;
use tracing::{debug, info, warn};

use crate::daemon::DaemonState;
use crate::identity::DeviceIdentity;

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
    /// `off`, `unreachable`, `no_identity`, `pending`, `denied`,
    /// `not_allowed`, `other_user`, `linked`, `removed` or `error`.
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
    /// The public roster this device keeps, for Suzent to take in: how a
    /// device added or removed from enoxian reaches Suzent. Never the
    /// `sync_key`, since anything listening on Suzent's port gets this.
    #[serde(skip_serializing_if = "Option::is_none")]
    roster: Option<serde_json::Value>,
    /// The same roster in its post-quantum form, when it is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    roster_v2: Option<serde_json::Value>,
    /// This device's ML-DSA key, signed by both of its keys, so Suzent can
    /// sign it into a post-quantum roster (spec §11.5).
    #[serde(skip_serializing_if = "Option::is_none")]
    pq: Option<serde_json::Value>,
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
    /// An agent certificate for this device's key (spec §6).
    #[serde(default)]
    pub cert: Option<serde_json::Value>,
    /// The public roster the certificate holds under (spec §4.3).
    #[serde(default)]
    pub roster: Option<serde_json::Value>,
    /// The public roster in its post-quantum form, when the identity uses
    /// version 2 rosters (spec §11.7). The certificate holds under `roster`,
    /// its version 1 copy.
    #[serde(default)]
    pub roster_v2: Option<serde_json::Value>,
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
/// prove it belongs to another user is moved only with `replace`.
pub(crate) fn apply_answer(
    device: &mut DeviceIdentity,
    answer: AttestAnswer,
    replace: bool,
) -> Outcome {
    let signer = answer.signer_pubkey_hex.as_deref().map(str::trim);
    let mut status = LinkStatus::new(&answer.status);
    status.suzent_device_key = signer.map(str::to_string);
    let from_suzent = |d: &DeviceIdentity| {
        let issuer = d
            .suzent_cert()
            .and_then(|kept| kept["cert"]["body"]["issuer"].as_str().map(str::to_string));
        signer.is_some_and(|signer| {
            issuer.is_some_and(|issuer| crate::identity::same_key(&issuer, signer))
        })
    };

    match answer.status.as_str() {
        "attested" => {
            let (Some(handle), Some(user), Some(cert), Some(roster)) = (
                answer.handle,
                answer.user_pubkey_hex,
                answer.cert,
                answer.roster,
            ) else {
                return Outcome::Unchanged(
                    LinkStatus::new("error").with_message("Suzent sent an incomplete answer"),
                );
            };
            let user = user.trim().to_string();
            let proves_other = device
                .claimed_user_pubkey()
                .is_some_and(|existing| !crate::identity::same_key(existing, &user))
                && (device.attestation_is_valid() || device.suzent_cert_is_valid());
            if proves_other && !replace {
                status.state = "other_user".into();
                return Outcome::Unchanged(status.with_message(format!(
                    "this device already belongs to user '{}'; run \
                     `enox identity link-suzent --replace` to move it",
                    device.user_handle.as_deref().unwrap_or("(unknown)")
                )));
            }
            status.state = "linked".into();
            if let Err(e) = device.adopt_suzent_cert(handle, user, &cert, &roster) {
                return Outcome::Unchanged(LinkStatus::new("error").with_message(e.to_string()));
            }
            // The same roster keeps this device's own copy current, and
            // removes it if Suzent's roster says it was removed.
            let roster = answer.roster_v2.unwrap_or(roster);
            match device.take_roster(&roster, crate::roster::now()) {
                Ok(crate::roster::Taken::Removed) => {
                    if let Err(e) = crate::roster::record_removal(&roster) {
                        warn!("[identity] could not record the removal: {e}");
                    }
                    Outcome::Changed(LinkStatus::new("removed"))
                }
                Ok(_) => Outcome::Changed(status),
                Err(e) => {
                    debug!("[identity] kept the roster from before: {e}");
                    Outcome::Changed(status)
                }
            }
        }
        // Suzent's roster removed this device, which was one of the user's
        // devices: it leaves the identity.
        // The version 2 roster first: once this device keeps one, a version
        // 1 copy says nothing to it.
        _ if answer
            .roster_v2
            .as_ref()
            .or(answer.roster.as_ref())
            .is_some_and(|roster| {
                matches!(
                    device.clone().take_roster(roster, crate::roster::now()),
                    Ok(crate::roster::Taken::Removed)
                )
            }) =>
        {
            let roster = answer.roster_v2.or(answer.roster).expect("checked above");
            let _ = device.take_roster(&roster, crate::roster::now());
            if let Err(e) = crate::roster::record_removal(&roster) {
                warn!("[identity] could not record the removal: {e}");
            }
            Outcome::Changed(LinkStatus::new("removed"))
        }
        // Suzent no longer vouches for this device. A certificate it issued
        // goes; a chain from `enox link` is not Suzent's to withdraw.
        "no_identity" | "denied" | "not_allowed" if from_suzent(device) => {
            device.drop_suzent_cert();
            Outcome::Changed(status)
        }
        "pending" | "no_identity" | "denied" | "not_allowed" => Outcome::Unchanged(status),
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
            roster: device.public_roster(),
            roster_v2: device.public_roster_v2(),
            pq: device.pq_announcement().ok(),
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
    let was_linked = device.suzent_cert_json.is_some();
    match apply_answer(&mut device, answer, replace) {
        Outcome::Unchanged(status) => Ok(status),
        Outcome::Changed(status) => {
            device.save()?;
            if status.state == "removed" {
                warn!("[identity] Suzent's roster removed this device; it left the identity");
            } else if status.state != "linked" {
                info!("[identity] Suzent stopped vouching; dropped its certificate");
            } else if !was_linked {
                info!("[identity] took a certificate from Suzent");
            } else {
                debug!("[identity] renewed the certificate from Suzent");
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
    use crate::identity::{AttestationStatus, ChainLink, UserIdentity};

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
            subject_pq_key: None,
            pq_sig: None,
        }];
        d
    }

    fn now() -> i64 {
        chrono::Utc::now().timestamp()
    }

    /// Suzent's answer: a certificate for `subject` and a public roster at
    /// `version` listing Suzent.
    fn attested_at(
        suzent: &DeviceIdentity,
        subject: &DeviceIdentity,
        version: u64,
    ) -> AttestAnswer {
        AttestAnswer {
            status: "attested".into(),
            signer_pubkey_hex: Some(suzent.device_pubkey_hex().unwrap()),
            handle: suzent.user_handle.clone(),
            user_pubkey_hex: suzent.user_pubkey_hex.clone(),
            cert: Some(crate::identity::test_cert(suzent, subject, now() - 60)),
            roster: Some(crate::identity::test_roster(
                suzent,
                version,
                &[suzent],
                &[],
            )),
            roster_v2: None,
            error: None,
        }
    }

    fn attested(suzent: &DeviceIdentity, subject: &DeviceIdentity) -> AttestAnswer {
        attested_at(suzent, subject, 3)
    }

    fn said(suzent: &DeviceIdentity, status: &str) -> AttestAnswer {
        AttestAnswer {
            status: status.into(),
            signer_pubkey_hex: Some(suzent.device_pubkey_hex().unwrap()),
            handle: None,
            user_pubkey_hex: None,
            cert: None,
            roster: None,
            roster_v2: None,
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
    fn an_unlinked_daemon_takes_suzents_certificate() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = attested(&suzent, &enox);
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", true)
        );
        assert_eq!(enox.attestation_status(), AttestationStatus::Certified);
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);
        assert!(enox.attestation_chain.is_empty());
    }

    #[test]
    fn the_certificate_is_carried_in_claims_and_proves_the_user() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let answer = attested(&suzent, &enox);
        let cert = answer.cert.clone();
        apply_answer(&mut enox, answer, false);

        let circle = "11111111-1111-1111-1111-111111111111";
        let kp = enox.derive_circle_keypair(circle).unwrap();
        let claim = crate::lifecycle::owner_claim("suzy", circle, &kp, Some(&enox));
        assert_eq!(claim.agent_cert, cert);
        assert!(claim.attestation_chain.is_empty());
        let peer = kp.public().to_peer_id().to_string();
        assert_eq!(claim.verified_user(&peer, circle), suzent.user_pubkey_hex);
    }

    /// Suzent stamps devices with `time.time()`, whose seventeen digits
    /// serde_json's default parser can read one bit off; the signature covers
    /// the digits as written, so the roster then fails to verify. The answer
    /// is read from JSON text, as from Suzent, with such a timestamp.
    #[test]
    fn a_roster_with_python_timestamps_verifies_after_parsing() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let mut answer = attested(&suzent, &enox);
        let mut roster = answer.roster.take().unwrap();
        let added: f64 = "1796829871.4300997".parse().unwrap();
        roster["body"]["devices"][0]["added_at"] = serde_json::json!(added);
        roster["body"]["issued_at"] = serde_json::json!(added);
        let sig = suzent
            .device_keypair()
            .unwrap()
            .sign(&suzent_identity::signing_message(&roster["body"]))
            .unwrap();
        roster["sig"] = serde_json::json!(hex::encode(sig));
        let text = serde_json::to_string(&roster).unwrap();
        assert!(text.contains("1796829871.4300997"));
        answer.roster = Some(serde_json::from_str(&text).unwrap());
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("linked", true)
        );
    }

    #[test]
    fn a_certificate_for_another_key_is_refused() {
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
    fn a_roster_of_another_user_is_refused() {
        let suzent = linked("suzy");
        let stranger = linked("mallory");
        let mut enox = DeviceIdentity::generate("enox".into());
        let mut answer = attested(&suzent, &enox);
        answer.roster = attested(&stranger, &enox).roster;
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("error", false)
        );
        assert_eq!(enox.attestation_status(), AttestationStatus::Unlinked);
    }

    #[test]
    fn an_expired_certificate_is_refused() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let mut answer = attested(&suzent, &enox);
        answer.cert = Some(crate::identity::test_cert(
            &suzent,
            &enox,
            now() - 2 * 86400,
        ));
        assert_eq!(
            state(&apply_answer(&mut enox, answer, false)),
            ("error", false)
        );
    }

    #[test]
    fn renewals_keep_the_newest_roster() {
        let suzent = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let [v3, v4, v2] = [3, 4, 2].map(|v| attested_at(&suzent, &enox, v));
        apply_answer(&mut enox, v3, false);
        assert_eq!(state(&apply_answer(&mut enox, v4, false)), ("linked", true));
        assert_eq!(state(&apply_answer(&mut enox, v2, false)), ("error", false));
        assert_eq!(enox.suzent_cert().unwrap()["roster"]["body"]["version"], 4);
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
        assert_eq!(enox.attestation_status(), AttestationStatus::Certified);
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
    fn a_withdrawn_certificate_is_dropped_but_only_if_suzent_issued_it() {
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
            assert!(copy.suzent_cert_json.is_none());
        }

        // A chain from `enox link` is not Suzent's to withdraw.
        let mut by_link = linked("suzy");
        assert_eq!(
            state(&apply_answer(&mut by_link, said(&suzent, "denied"), false)),
            ("denied", false)
        );
        assert!(by_link.attestation_is_valid());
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

    #[test]
    fn suzent_saying_removed_reaches_a_device_on_version_2() {
        use crate::roster::test_support::*;
        let u = user();
        let mut laptop = first(&u, "laptop");
        laptop.start_roster(T).unwrap();
        let mut desktop = linked_by(&laptop, "desktop");
        pair(&mut laptop, &mut desktop, "full", T + 1.0);
        let v2 = upgrade(&u, &laptop, &[own_pq(&laptop), own_pq(&desktop)], T + 2.0);
        laptop.take_roster(&v2, T + 2.0).unwrap();
        desktop.take_roster(&v2, T + 2.0).unwrap();
        laptop
            .roster_remove(&desktop.device_pubkey_hex().unwrap(), T + 3.0)
            .unwrap();

        let answer = AttestAnswer {
            status: "removed".into(),
            signer_pubkey_hex: laptop.device_pubkey_hex().ok(),
            handle: None,
            user_pubkey_hex: None,
            cert: None,
            roster: laptop.roster_v1_copy(),
            roster_v2: laptop.public_roster_v2(),
            error: None,
        };
        let outcome = apply_answer(&mut desktop, answer, false);
        assert!(matches!(
            outcome,
            Outcome::Changed(ref s) if s.state == "removed"
        ));
        assert!(desktop.user_pubkey_hex.is_none());
    }
}
