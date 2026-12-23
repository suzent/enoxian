use axum::{extract::State, http::StatusCode, response::IntoResponse, Json};
use serde::Deserialize;
use serde_json::json;

use crate::identity::{AttestationStatus, DeviceIdentity, UserIdentity};

pub async fn get_identity() -> impl IntoResponse {
    match DeviceIdentity::load() {
        Ok(d) => Json(json!({
            "device_label": d.device_label,
            "user_handle":  d.user_handle,
            "has_user_key": d.user_pubkey_hex.is_some(),
            // What another device needs to vouch for this one.
            "device_pubkey_hex": d.device_pubkey_hex().ok(),
            "device_fingerprint": d.device_fingerprint().ok(),
            "user_pubkey_hex": d.user_pubkey_hex,
            "attestation": attestation_json(&d),
            // Joining the user's Suzent identity on this computer, if any.
            "suzent": crate::suzent_link::last_status(),
            "roster": roster_json(&d),
            // This device was removed from its identity by another device.
            "removed": crate::roster::removed().is_some(),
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
pub async fn link_device(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<LinkDeviceRequest>,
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
    let circle_id = crate::device_offers::ensure_personal(&daemon).await;
    Json(json!({
        "status": "linked",
        "user_handle": req.handle,
        "circle_id": circle_id,
    }))
    .into_response()
}

/// Create a brand-new user identity bound to this device.
/// Returns the BIP-39 mnemonic the user MUST back up to link other devices later.
pub async fn create_user_identity(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<SetIdentityRequest>,
) -> impl IntoResponse {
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
    let circle_id = crate::device_offers::ensure_personal(&daemon).await;
    Json(json!({
        "status":    "created",
        "handle":    handle,
        "mnemonic":  mnemonic,
        "circle_id": circle_id,
        "note":      "back up your mnemonic — you need it to link other devices"
    }))
    .into_response()
}

/// Ensure this device's personal `My constellation` Circle exists and is running.
pub async fn ensure_constellation(
    State(daemon): State<crate::daemon::DaemonState>,
) -> impl IntoResponse {
    let circle_id = crate::device_offers::ensure_personal(&daemon).await;
    Json(json!({ "circle_id": circle_id })).into_response()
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
    // Which key vouched: the last link's signer, or the certificate's issuer.
    let signer = match status {
        AttestationStatus::Certified => device
            .suzent_cert()
            .and_then(|kept| kept["cert"]["body"]["issuer"].as_str().map(str::to_string)),
        _ => device
            .attestation_chain
            .last()
            .map(|link| link.signer_pubkey_hex.clone()),
    };
    let expires_at = match status {
        AttestationStatus::Certified => device
            .suzent_cert()
            .and_then(|kept| kept["cert"]["body"]["expires_at"].as_i64()),
        _ => None,
    };
    json!({
        "status": status.as_str(),
        "hops": hops,
        "signer_pubkey_hex": signer,
        "expires_at": expires_at,
        "note": note,
    })
}

/// The roster this device keeps, as Suzent shows it before joining.
fn roster_json(device: &DeviceIdentity) -> serde_json::Value {
    let Some(body) = device.roster_body() else {
        return serde_json::Value::Null;
    };
    json!({
        "version": body["version"],
        "devices": body["devices"].as_array().map_or(0, Vec::len),
        "profile_name": body["profile"]["name"],
        // A version 2 roster: the identity signs with ML-DSA as well as
        // Ed25519 (suzent-identity spec §11). Upgrading happens in Suzent.
        "post_quantum": crate::roster::is_v2(&body),
        // Why this device may not add another, if it may not.
        "refusal": device.roster_refusal(),
    })
}

#[derive(Deserialize)]
pub struct LocalJoinRequest {
    pub device_pubkey_hex: String,
    pub label: String,
    /// hex(sign(device key, framed("suzent-local-join-request-v1", key))).
    pub proof: String,
}

/// Domain tag on the proof that the program asking holds the key it names.
pub const LOCAL_JOIN_DOMAIN: &[u8] = b"suzent-local-join-request-v1";

/// Suzent on this computer joins this device's identity.
///
/// The user approves in Suzent, which then asks here with its own device
/// key; the API token is what shows the request comes from this computer's
/// user, the same token that already lets a program here act as this
/// daemon. The key is signed into the roster as a full device, as `enox
/// link` would, and the answer carries the chain and the whole roster,
/// `sync_key` included, since Suzent becomes one of the user's devices.
pub async fn local_join(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<LocalJoinRequest>,
) -> impl IntoResponse {
    let refuse = |status: StatusCode, message: String| {
        (
            status,
            Json(json!({"status": "not_allowed", "error": message})),
        )
            .into_response()
    };
    let Ok(subject) = suzent_identity::keys::canonical(&req.device_pubkey_hex) else {
        return refuse(StatusCode::BAD_REQUEST, "not a device key".into());
    };
    let message = suzent_identity::framed(
        LOCAL_JOIN_DOMAIN,
        &hex::decode(&subject).unwrap_or_default(),
    );
    if !suzent_identity::verify(&subject, &message, req.proof.trim()) {
        return refuse(
            StatusCode::BAD_REQUEST,
            "the request is not signed by that key".into(),
        );
    }
    let mut device = match DeviceIdentity::load() {
        Ok(d) => d,
        Err(e) => return refuse(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
    };
    if !device.attestation_is_valid() {
        return refuse(
            StatusCode::CONFLICT,
            "enoxian on this computer has no identity of its own to share".into(),
        );
    }
    let label: String = req.label.trim().chars().take(64).collect();
    let label = if label.is_empty() {
        "Suzent".to_string()
    } else {
        label
    };
    let chain = match device.attest(&subject) {
        Ok(chain) => chain,
        Err(e) => return refuse(StatusCode::CONFLICT, e.to_string()),
    };
    let roster = match device.roster_add(&subject, &label, "full", &chain, crate::roster::now()) {
        Ok(roster) => roster,
        Err(e) => return refuse(StatusCode::CONFLICT, e.to_string()),
    };
    if let Err(e) = device.save() {
        return refuse(StatusCode::INTERNAL_SERVER_ERROR, e.to_string());
    }
    tracing::info!(
        "[identity] Suzent on this computer joined the identity as {}",
        suzent_identity::fingerprint(&subject).unwrap_or_default()
    );
    crate::lifecycle::republish_owner_claims(&daemon);
    Json(json!({
        "status": "joined",
        "handle": device.user_handle,
        "user_pubkey_hex": device.user_pubkey_hex,
        "attestation_chain": chain,
        "roster": roster,
    }))
    .into_response()
}

#[derive(Deserialize, Default)]
pub struct SuzentLinkRequest {
    /// Move this device from a user it can still prove it belongs to.
    #[serde(default)]
    pub replace: bool,
}

/// Ask Suzent on this computer for a link now, instead of at the next check.
pub async fn link_suzent(
    State(daemon): State<crate::daemon::DaemonState>,
    body: Option<Json<SuzentLinkRequest>>,
) -> impl IntoResponse {
    let replace = body.map(|Json(b)| b.replace).unwrap_or(false);
    Json(crate::suzent_link::sync_once(&daemon, replace).await).into_response()
}

/// The user's devices, with what the Circles here say about each.
pub async fn list_devices(State(daemon): State<crate::daemon::DaemonState>) -> impl IntoResponse {
    match crate::device_offers::devices(&daemon) {
        Ok(v) => Json(v).into_response(),
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
pub struct OfferRequest {
    pub device_key: String,
    pub circle_id: String,
}

/// Bring another of the user's devices into a Circle.
pub async fn offer_circle(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<OfferRequest>,
) -> impl IntoResponse {
    match crate::device_offers::send(&daemon, &req.device_key, &req.circle_id) {
        Ok(n) => Json(json!({"status": "sent", "circles": n})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}

/// Take back an offer not yet taken.
pub async fn cancel_offer(
    State(daemon): State<crate::daemon::DaemonState>,
    Json(req): Json<OfferRequest>,
) -> impl IntoResponse {
    match crate::device_offers::cancel(&daemon, &req.device_key, &req.circle_id) {
        Ok(n) => Json(json!({"status": "cancelled", "removed": n})).into_response(),
        Err(e) => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": e.to_string()})),
        )
            .into_response(),
    }
}
