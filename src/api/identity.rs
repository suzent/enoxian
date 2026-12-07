use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::identity::{AttestationStatus, ChainLink, DeviceIdentity, UserIdentity};

pub async fn get_identity() -> impl IntoResponse {
    match DeviceIdentity::load() {
        Ok(d) => Json(json!({
            "device_label": d.device_label,
            "user_handle":  d.user_handle,
            "has_user_key": d.user_pubkey_hex.is_some(),
            // What another device needs to vouch for this one.
            "device_pubkey_hex": d.device_pubkey_hex().ok(),
            "user_pubkey_hex": d.user_pubkey_hex,
            "attestation": attestation_json(&d),
            // Which build stream `enox update` follows. Read-only here:
            // switching channels is an update, not a preference.
            "update_channel": crate::config::load_global()
                .update_channel
                .unwrap_or_else(|| "stable".to_string()),
        }))
        .into_response(),
        Err(_) => Json(json!({
            "device_label": "",
            "user_handle":  null,
            "has_user_key": false,
        }))
        .into_response(),
    }
}

#[derive(Deserialize)]
pub struct SetIdentityRequest {
    pub device_label: Option<String>,
    pub user_handle: Option<String>,
}

pub async fn set_identity(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<SetIdentityRequest>,
) -> impl IntoResponse {
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    if let Some(label) = req.device_label {
        let label = label.trim().to_string();
        if !label.is_empty() {
            device.device_label = label;
        }
    }
    if let Some(handle) = req.user_handle {
        let handle = handle.trim().to_string();
        if handle.is_empty() {
            device.user_handle = None;
        } else {
            device.set_user_handle(handle);
        }
    }
    if let Err(e) = device.save() {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response();
    }
    // Re-advertise immediately. The device label is not decoration: it is how
    // other members address this machine's agents (`@owner/device/agent`), and
    // how this device recognises a mention as its own. Leaving the roster on
    // the old label until a restart means a rename silently breaks addressing
    // in both directions — the renamed device stops answering, and nothing
    // says why.
    crate::lifecycle::readvertise_local_agents(&daemon);
    Json(json!({
        "status": "ok",
        "note": "agent_id keeps its previous value until Enoxian restarts"
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct LinkDeviceRequest {
    pub handle: String,
    pub mnemonic: String,
}

/// Link this device to an existing user identity via BIP-39 mnemonic.
pub async fn link_device(Json(req): Json<LinkDeviceRequest>) -> impl IntoResponse {
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let user = match UserIdentity::from_mnemonic(&req.mnemonic, req.handle.clone()) {
        Ok(u) => u,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": format!("invalid mnemonic: {e}")})),
            )
                .into_response()
        }
    };
    if let Err(e) = user.link_device(&mut device) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response();
    }
    Json(json!({"status": "linked", "user_handle": req.handle})).into_response()
}

/// Create a brand-new user identity bound to this device.
/// Returns the BIP-39 mnemonic the user MUST back up to link other devices later.
pub async fn create_user_identity(Json(req): Json<SetIdentityRequest>) -> impl IntoResponse {
    let handle = match req.user_handle {
        Some(h) if !h.trim().is_empty() => h.trim().to_string(),
        _ => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({"error": "user_handle required"})),
            )
                .into_response()
        }
    };
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    let (user, mnemonic) = match UserIdentity::generate(handle.clone()) {
        Ok(r) => r,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(json!({"error": e.to_string()})),
            )
                .into_response()
        }
    };
    if let Err(e) = user.link_device(&mut device) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response();
    }
    Json(json!({
        "status":   "created",
        "handle":   handle,
        "mnemonic": mnemonic,
        "note":     "back up your mnemonic — you need it to link other devices"
    }))
    .into_response()
}

fn attestation_json(device: &DeviceIdentity) -> serde_json::Value {
    let status = device.attestation_status();
    let hops = match status {
        AttestationStatus::Valid { hops } => Some(hops),
        _ => None,
    };
    let note = match status {
        AttestationStatus::Legacy => Some(
            "This device's link to its user was made by an older version of enoxian and can \
             no longer be checked. Link it again.",
        ),
        AttestationStatus::Invalid => {
            Some("This device's link to its user does not verify. Link it again.")
        }
        _ => None,
    };
    // Which key signed the last link: lets the device that vouched recognise
    // its own vouch, and withdraw it when it is removed from the identity.
    let signer = device
        .attestation_chain
        .last()
        .map(|link| link.signer_pubkey_hex.clone());
    json!({
        "status": status.as_str(),
        "hops": hops,
        "signer_pubkey_hex": signer,
        "note": note,
    })
}

fn error(status: StatusCode, code: &str, message: impl Into<String>) -> axum::response::Response {
    (
        status,
        Json(json!({ "error": message.into(), "code": code })),
    )
        .into_response()
}

#[derive(Deserialize)]
pub struct VouchRequest {
    pub handle: String,
    pub user_pubkey_hex: String,
    pub attestation_chain: Vec<ChainLink>,
    /// Move this device from a user it can still prove it belongs to.
    #[serde(default)]
    pub replace: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum VouchRefusal {
    /// The device can prove it belongs to another user; `replace` was not set.
    ClaimedByOtherUser { handle: Option<String> },
    /// The chain does not reach this device's key from the user root.
    BadChain(String),
}

/// Apply a chain another device made for this one, without touching disk.
///
/// The only guard beyond the chain check is the one `enox link` has: a device
/// that can prove it belongs to one user is not quietly moved to another. A
/// claim that cannot prove itself — a pre-chain attestation from an older
/// version, or a broken chain — protects nothing, so it is replaced without
/// being asked.
pub(crate) fn apply_vouch(
    device: &mut DeviceIdentity,
    req: VouchRequest,
) -> Result<usize, VouchRefusal> {
    let incoming = req.user_pubkey_hex.trim().to_string();
    if let Some(existing) = device.claimed_user_pubkey() {
        if existing.trim() != incoming && device.attestation_is_valid() && !req.replace {
            return Err(VouchRefusal::ClaimedByOtherUser {
                handle: device.user_handle.clone(),
            });
        }
    }
    let handle = req.handle.trim().to_string();
    let hops = req.attestation_chain.len();
    device
        .adopt_chain(handle, incoming, req.attestation_chain)
        .map_err(|e| VouchRefusal::BadChain(e.to_string()))?;
    Ok(hops)
}

/// Adopt an attestation chain another device of the same user made for this
/// one — Suzent on the same computer, typically — and re-publish this device's
/// owner claim in every open circle so the proof shows up without a restart.
pub async fn vouch(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<VouchRequest>,
) -> impl IntoResponse {
    if req.handle.trim().is_empty() {
        return error(StatusCode::BAD_REQUEST, "bad_request", "handle required");
    }
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "load_failed",
                e.to_string(),
            )
        }
    };
    let replaced = device
        .claimed_user_pubkey()
        .is_some_and(|existing| existing.trim() != req.user_pubkey_hex.trim());
    let hops = match apply_vouch(&mut device, req) {
        Ok(hops) => hops,
        Err(VouchRefusal::ClaimedByOtherUser { handle }) => {
            return (
                StatusCode::CONFLICT,
                Json(json!({
                    "error": format!(
                        "this device already belongs to user '{}' and can prove it; \
                         send replace: true to move it",
                        handle.as_deref().unwrap_or("(unknown)")
                    ),
                    "code": "claimed_by_other_user",
                    "user_handle": handle,
                })),
            )
                .into_response()
        }
        Err(VouchRefusal::BadChain(msg)) => {
            return error(StatusCode::BAD_REQUEST, "bad_chain", msg)
        }
    };
    if let Err(e) = device.save() {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "save_failed",
            e.to_string(),
        );
    }
    tracing::info!("[identity] adopted a vouched chain ({hops} hops)");
    let circles = crate::lifecycle::republish_owner_claims(&daemon);
    Json(json!({
        "status": "linked",
        "hops": hops,
        "replaced": replaced,
        "circles_updated": circles,
    }))
    .into_response()
}

#[derive(Deserialize)]
pub struct UnvouchRequest {
    pub user_pubkey_hex: String,
    /// The device whose link is being withdrawn. Only a chain whose last link
    /// that device signed is dropped, so withdrawing one vouch cannot undo a
    /// link made some other way.
    pub signer_pubkey_hex: String,
}

/// Whether `req` names the chain this device holds.
pub(crate) fn unvouch_matches(device: &DeviceIdentity, req: &UnvouchRequest) -> bool {
    device
        .claimed_user_pubkey()
        .is_some_and(|u| u.trim() == req.user_pubkey_hex.trim())
        && device
            .attestation_chain
            .last()
            .is_some_and(|link| link.signer_pubkey_hex.trim() == req.signer_pubkey_hex.trim())
}

/// Drop a chain a given device vouched for, when that device has been removed
/// from its user's identity.
pub async fn unvouch(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<UnvouchRequest>,
) -> impl IntoResponse {
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => {
            return error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "load_failed",
                e.to_string(),
            )
        }
    };
    if !unvouch_matches(&device, &req) {
        return Json(json!({ "status": "unchanged" })).into_response();
    }
    device.unlink();
    if let Err(e) = device.save() {
        return error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "save_failed",
            e.to_string(),
        );
    }
    tracing::info!("[identity] dropped a withdrawn vouch");
    let circles = crate::lifecycle::republish_owner_claims(&daemon);
    Json(json!({ "status": "unlinked", "circles_updated": circles })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vouched_by(
        voucher: &DeviceIdentity,
        subject: &DeviceIdentity,
        replace: bool,
    ) -> VouchRequest {
        VouchRequest {
            handle: voucher.user_handle.clone().unwrap(),
            user_pubkey_hex: voucher.user_pubkey_hex.clone().unwrap(),
            attestation_chain: voucher
                .attest(&subject.device_pubkey_hex().unwrap())
                .unwrap(),
            replace,
        }
    }

    fn linked(handle: &str) -> (UserIdentity, DeviceIdentity) {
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
        (user, d)
    }

    #[test]
    fn an_unlinked_device_adopts_a_vouch() {
        let (_, suzent) = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let req = vouched_by(&suzent, &enox, false);
        let hops = apply_vouch(&mut enox, req).unwrap();
        assert_eq!(hops, 2);
        assert!(enox.attestation_is_valid());
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);
    }

    #[test]
    fn a_chain_for_another_device_is_refused_and_nothing_changes() {
        let (_, suzent) = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let other = DeviceIdentity::generate("other".into());
        let req = vouched_by(&suzent, &other, false);
        assert!(matches!(
            apply_vouch(&mut enox, req),
            Err(VouchRefusal::BadChain(_))
        ));
        assert!(enox.user_pubkey_hex.is_none());
    }

    #[test]
    fn a_device_that_proves_another_user_is_not_moved_without_replace() {
        let (_, suzent) = linked("suzy");
        let (_, mut enox) = linked("old");
        let req = vouched_by(&suzent, &enox, false);
        assert_eq!(
            apply_vouch(&mut enox, req),
            Err(VouchRefusal::ClaimedByOtherUser {
                handle: Some("old".into())
            })
        );
        assert_eq!(enox.user_handle.as_deref(), Some("old"));

        let req = vouched_by(&suzent, &enox, true);

        apply_vouch(&mut enox, req).unwrap();
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);
        assert!(enox.attestation_is_valid());
    }

    /// The case on real machines: a pre-chain attestation folded into a link
    /// that cannot verify proves nothing, so it does not block the vouch.
    #[test]
    fn an_unprovable_claim_is_replaced_without_asking() {
        let (_, suzent) = linked("suzy");
        let (_, mut enox) = linked("old");
        enox.attestation_chain[0].sig = "00".repeat(64);
        assert!(!enox.attestation_is_valid());
        let req = vouched_by(&suzent, &enox, false);
        apply_vouch(&mut enox, req).unwrap();
        assert_eq!(enox.user_pubkey_hex, suzent.user_pubkey_hex);
    }

    #[test]
    fn re_vouching_for_the_same_user_needs_no_replace() {
        let (_, suzent) = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let req = vouched_by(&suzent, &enox, false);
        apply_vouch(&mut enox, req).unwrap();
        let req = vouched_by(&suzent, &enox, false);
        apply_vouch(&mut enox, req).unwrap();
        assert!(enox.attestation_is_valid());
    }

    #[test]
    fn unvouch_only_matches_the_device_that_vouched() {
        let (_, suzent) = linked("suzy");
        let mut enox = DeviceIdentity::generate("enox".into());
        let req = vouched_by(&suzent, &enox, false);
        apply_vouch(&mut enox, req).unwrap();

        let right = UnvouchRequest {
            user_pubkey_hex: suzent.user_pubkey_hex.clone().unwrap(),
            signer_pubkey_hex: suzent.device_pubkey_hex().unwrap(),
        };
        let wrong_signer = UnvouchRequest {
            user_pubkey_hex: suzent.user_pubkey_hex.clone().unwrap(),
            signer_pubkey_hex: enox.device_pubkey_hex().unwrap(),
        };
        let wrong_user = UnvouchRequest {
            user_pubkey_hex: "08011220".to_string() + &"ab".repeat(32),
            signer_pubkey_hex: suzent.device_pubkey_hex().unwrap(),
        };
        assert!(unvouch_matches(&enox, &right));
        assert!(!unvouch_matches(&enox, &wrong_signer));
        assert!(!unvouch_matches(&enox, &wrong_user));

        enox.unlink();
        assert!(!unvouch_matches(&enox, &right));
        assert_eq!(enox.attestation_status(), AttestationStatus::Unlinked);
    }
}
