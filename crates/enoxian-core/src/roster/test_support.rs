//! Builders for tests that need devices with rosters, here and in the app.

use super::*;
use crate::identity::UserIdentity;

pub const T: f64 = 1_800_000_000.5;

/// A device the user key vouched for directly.
pub fn first(user: &UserIdentity, label: &str) -> DeviceIdentity {
    let mut d = DeviceIdentity::generate(label.into());
    let pk = d.device_pubkey_hex().unwrap();
    d.user_handle = Some(user.handle.clone());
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

/// A device `parent` vouched for, as `enox link` leaves it.
pub fn linked_by(parent: &DeviceIdentity, label: &str) -> DeviceIdentity {
    let mut d = DeviceIdentity::generate(label.into());
    let pk = d.device_pubkey_hex().unwrap();
    d.user_handle = parent.user_handle.clone();
    d.user_pubkey_hex = parent.user_pubkey_hex.clone();
    d.attestation_chain = parent.attest(&pk).unwrap();
    d
}

pub fn user() -> UserIdentity {
    UserIdentity::generate("suzy".into()).unwrap().0
}

/// `parent` adds `child` to its roster, and `child` takes that roster as
/// `enox link` hands it over.
pub fn pair(parent: &mut DeviceIdentity, child: &mut DeviceIdentity, preset: &str, t: f64) {
    let key = child.device_pubkey_hex().unwrap();
    let signed = parent
        .roster_add(
            &key,
            &child.device_label.clone(),
            preset,
            &child.attestation_chain.clone(),
            t,
        )
        .unwrap();
    assert_eq!(child.take_roster(&signed, t).unwrap(), Taken::Adopted);
}

/// The user's 24 words upgrade the roster to version 2: every device in
/// `pq_keys` is relinked from the user key with its ML-DSA key, and `signer`
/// signs the result with both of its keys.
pub fn upgrade(
    u: &UserIdentity,
    signer: &DeviceIdentity,
    pq_keys: &[(String, String)],
    t: f64,
) -> Value {
    let body = signer.roster_body().unwrap();
    let devices: Vec<Value> = body["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            let mut entry = entry.clone();
            let key = entry["device_key"].as_str().unwrap().to_string();
            let pq = &pq_keys.iter().find(|(k, _)| same_key(k, &key)).unwrap().1;
            entry["chain"] =
                serde_json::to_value(vec![u.attest_device_hybrid(&key, pq).unwrap()]).unwrap();
            entry
        })
        .collect();
    let mut changes = serde_json::Map::new();
    changes.insert("user_pq_key".into(), Value::from(u.pq_public()));
    changes.insert("devices".into(), Value::Array(devices));
    signer
        .sign_roster(roster_edit::next(&body, t, changes).unwrap())
        .unwrap()
}

pub fn own_pq(d: &DeviceIdentity) -> (String, String) {
    (
        d.device_pubkey_hex().unwrap(),
        d.device_pq_public().unwrap(),
    )
}
