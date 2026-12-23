//! Who in a Circle can receive a private message, and as whom.
//!
//! Built from owner claims, and only from what they prove: a device counts
//! when its claim binds its peer id to a device key, carries that key to a
//! user identity nobody revoked, and the member was not removed. Its private
//! message key counts only when that device key signed it.

use yrs::{Any, Map, Out, ReadTxn, Transact};

use super::crypto::PublicDmKey;
use super::model::Endpoint;
use crate::control::{OwnerClaim, MLS_OWNER_CLAIMS_KEY};
use crate::state::AppState;

/// A member device that proves its user.
#[derive(Debug, Clone)]
pub struct Device {
    pub peer: String,
    pub device_key: String,
    /// The person it belongs to, as [`Endpoint::Person`]'s id.
    pub person: String,
    /// The name its owner goes by.
    pub owner: String,
    /// Its ML-DSA-65 key, when its identity is post-quantum: then everything
    /// it signs must carry that signature too.
    pub pq: Option<String>,
    /// Its key for private messages; `None` for a device on a version that
    /// cannot receive them.
    pub dm: Option<PublicDmKey>,
}

/// A device's ML-DSA key, as its user's version 2 roster lists it. That
/// roster is signed by both of the user's keys and checks each device's
/// hybrid chain, so the key is the user's word; a roster for another user,
/// or one that does not list the device, proves nothing.
pub(crate) fn pq_key(
    roster_v2: Option<&serde_json::Value>,
    user_key: &str,
    device_key: &str,
) -> Option<String> {
    let body = suzent_identity::verify_any_roster(roster_v2?, None, None).ok()?;
    let canonical = |k: &str| suzent_identity::keys::canonical(k).ok();
    if body.get("user_pq_key").is_none()
        || canonical(body["user_key"].as_str()?)? != canonical(user_key)?
    {
        return None;
    }
    let entry = body["devices"]
        .as_array()?
        .iter()
        .find(|e| e["device_key"].as_str().and_then(canonical) == canonical(device_key))?;
    let chain: Vec<suzent_identity::ChainLink> =
        serde_json::from_value(entry["chain"].clone()).ok()?;
    suzent_identity::device_pq_key(&chain).map(str::to_string)
}

/// A person's id from their user key.
pub fn person_id(user_key: &str) -> String {
    let fp = suzent_identity::fingerprint(user_key).unwrap_or_else(|_| user_key.to_string());
    format!("user:{}", &fp[..fp.len().min(32)])
}

/// Every device in the Circle that proves its user.
pub fn devices(state: &AppState) -> Vec<Device> {
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(MLS_OWNER_CLAIMS_KEY) else {
        return Vec::new();
    };
    let claims: Vec<(String, OwnerClaim)> = map
        .iter(&txn)
        .filter_map(|(peer, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<OwnerClaim>(&s)
                .ok()
                .map(|c| (peer.to_string(), c)),
            _ => None,
        })
        .collect();
    let revocations = crate::control::Revocations::from_claims(claims.iter().map(|(_, c)| c));
    claims
        .iter()
        .filter(|(peer, _)| {
            !crate::membership::is_removed(&txn, &state.circle_id, &state.admin_pubkey_hex, peer)
        })
        .filter_map(|(peer, claim)| {
            let user = claim.verified_user_given(peer, &state.circle_id, &revocations)?;
            let device_key = claim.device_pubkey_hex.clone()?;
            let pq = pq_key(claim.roster_v2.as_ref(), &user, &device_key);
            Some(Device {
                peer: peer.clone(),
                dm: claim
                    .dm_key
                    .as_ref()
                    .and_then(|k| k.verified(&device_key, pq.as_deref())),
                pq,
                device_key,
                person: person_id(&user),
                owner: claim.owner.clone(),
            })
        })
        .collect()
}

/// The person at this device.
pub fn me(state: &AppState) -> Endpoint {
    let id = crate::identity::DeviceIdentity::load()
        .ok()
        .and_then(|d| d.user_pubkey_hex)
        .map(|u| person_id(&u))
        .unwrap_or_else(|| format!("peer:{}", state.peer_id));
    // The name this person goes by in the Circle, as `@owner` addresses them.
    let name = crate::agent::label::Roster::load(state)
        .owner(&state.peer_id)
        .map(str::to_string)
        .unwrap_or_else(|| state.agent_id.clone());
    Endpoint::Person { id, name }
}

/// The person a device belongs to: its proven user, or for a device the
/// Circle cannot place, the device alone.
pub fn person_of(devices: &[Device], peer: &str) -> String {
    devices
        .iter()
        .find(|d| d.peer == peer)
        .map(|d| d.person.clone())
        .unwrap_or_else(|| format!("peer:{peer}"))
}

/// The person who owns an endpoint: the person, or the owner of the device
/// an agent runs on.
pub fn owner_of(state: &AppState, devices: &[Device], endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Person { id, .. } => id.clone(),
        Endpoint::Agent { peer, .. } if *peer == state.peer_id => match me(state) {
            Endpoint::Person { id, .. } => id,
            Endpoint::Agent { .. } => unreachable!(),
        },
        Endpoint::Agent { peer, .. } => person_of(devices, peer),
    }
}

/// The devices that should hold a message between `a` and `b`: every device
/// of both their owners, which is what lets each owner read what their agent
/// said. `peer:` persons stand for their one device.
pub fn audience<'a>(
    state: &AppState,
    devices: &'a [Device],
    a: &Endpoint,
    b: &Endpoint,
) -> Vec<&'a Device> {
    let owners = [owner_of(state, devices, a), owner_of(state, devices, b)];
    devices
        .iter()
        .filter(|d| {
            owners
                .iter()
                .any(|o| *o == d.person || *o == format!("peer:{}", d.peer))
        })
        .collect()
}
