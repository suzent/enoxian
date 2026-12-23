use super::*;
use crate::identity::UserIdentity;

const T: f64 = 1_800_000_000.5;

/// A device the user key vouched for directly.
fn first(user: &UserIdentity, label: &str) -> DeviceIdentity {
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
fn linked_by(parent: &DeviceIdentity, label: &str) -> DeviceIdentity {
    let mut d = DeviceIdentity::generate(label.into());
    let pk = d.device_pubkey_hex().unwrap();
    d.user_handle = parent.user_handle.clone();
    d.user_pubkey_hex = parent.user_pubkey_hex.clone();
    d.attestation_chain = parent.attest(&pk).unwrap();
    d
}

fn user() -> UserIdentity {
    UserIdentity::generate("suzy".into()).unwrap().0
}

fn names(d: &DeviceIdentity) -> Vec<String> {
    let mut out: Vec<String> = d.roster_body().unwrap()["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_string())
        .collect();
    out.sort();
    out
}

fn version(d: &DeviceIdentity) -> u64 {
    d.roster_body().unwrap()["version"].as_u64().unwrap()
}

/// `parent` adds `child` to its roster, and `child` takes that roster as
/// `enox link` hands it over.
fn pair(parent: &mut DeviceIdentity, child: &mut DeviceIdentity, preset: &str, t: f64) {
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

#[test]
fn a_device_starts_a_roster_with_itself_as_a_full_member() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    assert!(laptop.start_roster(T).unwrap());
    let entry = laptop.roster_entry().unwrap();
    assert_eq!(entry["preset"], "full");
    assert_eq!(entry["can_link"], true);
    assert!(laptop.roster_refusal().is_none());
    assert!(!laptop.start_roster(T).unwrap(), "only once");
}

#[test]
fn linking_signs_the_new_device_into_the_roster() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut phone = linked_by(&laptop, "phone");
    pair(&mut laptop, &mut phone, "chat", T);

    assert_eq!(names(&phone), ["laptop", "phone"]);
    let entry = phone.roster_entry().unwrap();
    assert_eq!(entry["preset"], "chat");
    assert_eq!(entry["can_link"], false);
    assert!(
        phone.roster_refusal().is_some(),
        "a chat device may not sign"
    );
}

#[test]
fn a_removed_device_leaves_the_identity() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);

    let signed = laptop
        .roster_remove(&desktop.device_pubkey_hex().unwrap(), T + 1.0)
        .unwrap();
    assert_eq!(names(&laptop), ["laptop"]);
    assert_eq!(
        desktop.take_roster(&signed, T + 1.0).unwrap(),
        Taken::Removed
    );
    assert!(desktop.user_pubkey_hex.is_none());
    assert!(desktop.roster().is_none());
    assert!(!desktop.attestation_is_valid());
}

#[test]
fn removing_a_device_drops_the_devices_it_vouched_for() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);
    let mut tablet = linked_by(&desktop, "tablet");
    pair(&mut desktop, &mut tablet, "read", T + 1.0);
    laptop
        .take_roster(&desktop.roster().unwrap(), T + 1.0)
        .unwrap();

    let signed = laptop
        .roster_remove(&desktop.device_pubkey_hex().unwrap(), T + 2.0)
        .unwrap();
    assert_eq!(names(&laptop), ["laptop"]);
    assert_eq!(
        tablet.take_roster(&signed, T + 2.0).unwrap(),
        Taken::Removed
    );
}

#[test]
fn a_device_cannot_remove_the_device_that_vouched_for_it() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);

    let err = desktop
        .roster_remove(&laptop.device_pubkey_hex().unwrap(), T + 1.0)
        .unwrap_err();
    assert!(err.to_string().contains("vouched for this one"));
    assert_eq!(version(&desktop), version(&laptop));
}

#[test]
fn a_newer_roster_from_a_trusted_signer_replaces_the_kept_one() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);
    let mut phone = linked_by(&desktop, "phone");
    pair(&mut desktop, &mut phone, "full", T + 1.0);

    assert_eq!(
        laptop
            .take_roster(&desktop.roster().unwrap(), T + 2.0)
            .unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&laptop), ["desktop", "laptop", "phone"]);
    assert_eq!(
        laptop
            .take_roster(&desktop.roster().unwrap(), T + 3.0)
            .unwrap(),
        Taken::Kept,
        "the same roster again changes nothing"
    );
}

#[test]
fn forked_rosters_merge_on_a_device_that_may_link() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);
    let mut phone = linked_by(&laptop, "phone");
    pair(&mut laptop, &mut phone, "full", T + 1.0);
    let mut tablet = linked_by(&desktop, "tablet");
    pair(&mut desktop, &mut tablet, "full", T + 1.5);

    assert_eq!(
        laptop
            .take_roster(&desktop.roster().unwrap(), T + 2.0)
            .unwrap(),
        Taken::Merged
    );
    assert_eq!(names(&laptop), ["desktop", "laptop", "phone", "tablet"]);
    assert_eq!(version(&laptop), 4);
    assert_eq!(
        desktop
            .take_roster(&laptop.roster().unwrap(), T + 3.0)
            .unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&desktop), names(&laptop));
}

#[test]
fn two_rosters_started_apart_converge() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut desktop = first(&u, "desktop");
    laptop.start_roster(T).unwrap();
    desktop.start_roster(T + 0.5).unwrap();

    assert_eq!(
        laptop
            .take_roster(&desktop.roster().unwrap(), T + 1.0)
            .unwrap(),
        Taken::Merged
    );
    assert_eq!(
        desktop
            .take_roster(&laptop.roster().unwrap(), T + 2.0)
            .unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&desktop), ["desktop", "laptop"]);
}

#[test]
fn an_old_enox_link_device_is_added_from_its_chain() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let old = linked_by(&laptop, "old-mac");

    assert!(laptop
        .migrate(
            &old.device_pubkey_hex().unwrap(),
            "old-mac",
            &old.attestation_chain,
            T + 1.0
        )
        .unwrap());
    assert_eq!(names(&laptop), ["laptop", "old-mac"]);
    assert!(
        !laptop
            .migrate(
                &old.device_pubkey_hex().unwrap(),
                "old-mac",
                &old.attestation_chain,
                T + 2.0
            )
            .unwrap(),
        "only once"
    );
}

#[test]
fn an_unlisted_device_with_a_chain_adds_itself() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let mut old = linked_by(&laptop, "old-mac");

    assert_eq!(
        old.take_roster(&laptop.roster().unwrap(), T + 1.0).unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&old), ["laptop", "old-mac"]);
    // Its own roster is only its word; the laptop adds it from the chain in
    // its owner claims instead, as roster sync does.
    assert_eq!(
        laptop.take_roster(&old.roster().unwrap(), T + 2.0).unwrap(),
        Taken::Kept
    );
    assert!(laptop
        .migrate(
            &old.device_pubkey_hex().unwrap(),
            "old-mac",
            &old.attestation_chain,
            T + 2.0
        )
        .unwrap());
    assert_eq!(names(&laptop), ["laptop", "old-mac"]);
}

#[test]
fn a_chat_device_cannot_raise_itself_where_it_is_unknown() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T);
    let mut phone = linked_by(&laptop, "phone");
    pair(&mut laptop, &mut phone, "chat", T + 1.0);

    // The desktop has not heard of the phone; the phone signs a roster in
    // which it may link.
    let mut body = phone.roster_body().unwrap();
    let me = phone.device_pubkey_hex().unwrap();
    for entry in body["devices"].as_array_mut().unwrap() {
        if same_key(entry["device_key"].as_str().unwrap(), &me) {
            entry["preset"] = Value::from("full");
            entry["can_link"] = Value::Bool(true);
        }
    }
    let changes = serde_json::Map::new();
    let keypair = phone.device_keypair().unwrap();
    let forged = roster_edit::sign(
        roster_edit::next(&body, T + 2.0, changes).unwrap(),
        &me,
        |m| keypair.sign(m),
    )
    .unwrap();
    assert_eq!(desktop.take_roster(&forged, T + 2.0).unwrap(), Taken::Kept);
    desktop
        .take_roster(&laptop.roster().unwrap(), T + 3.0)
        .unwrap();
    let entry = listed(&desktop.roster_body().unwrap(), &me).unwrap();
    assert_eq!(entry["preset"], "chat");
}

#[test]
fn a_restricted_device_cannot_mint_a_full_key() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    let mut phone = linked_by(&laptop, "phone");
    pair(&mut laptop, &mut phone, "chat", T);

    // The phone vouches for a key of its own and signs a roster in which
    // that key may link.
    let mut minted = linked_by(&phone, "minted");
    minted.roster_json = phone.roster_json.clone();
    assert!(!laptop
        .migrate(
            &minted.device_pubkey_hex().unwrap(),
            "minted",
            &minted.attestation_chain,
            T + 1.0
        )
        .unwrap());
    minted.roster_json = None;
    minted.start_roster(T + 1.0).unwrap();
    let forged = minted.roster().unwrap();
    assert_eq!(laptop.take_roster(&forged, T + 2.0).unwrap(), Taken::Kept);
    assert_eq!(names(&laptop), ["laptop", "phone"]);
}

#[test]
fn a_roster_from_another_user_is_refused() {
    let mut laptop = first(&user(), "laptop");
    laptop.start_roster(T).unwrap();
    let mut other = first(&user(), "other");
    other.start_roster(T).unwrap();
    assert!(laptop.take_roster(&other.roster().unwrap(), T).is_err());
}

#[test]
fn the_public_roster_never_carries_the_sync_key_and_signing_keeps_it() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    laptop.roster_sync_key = Some("ab".repeat(32));
    let desktop = linked_by(&laptop, "desktop");
    let signed = laptop
        .roster_add(
            &desktop.device_pubkey_hex().unwrap(),
            "desktop",
            "full",
            &desktop.attestation_chain,
            T + 1.0,
        )
        .unwrap();
    assert_eq!(signed["body"]["sync_key"], "ab".repeat(32));
    let public = laptop.public_roster().unwrap();
    assert!(public["body"].get("sync_key").is_none());
    assert_eq!(public["body"]["version"], signed["body"]["version"]);
    suzent_identity::verify_roster(&public, None).unwrap();

    // A public roster that replaces the kept one does not lose the key.
    let mut desktop = desktop;
    desktop.take_roster(&public, T + 2.0).unwrap();
    desktop.roster_sync_key = None;
    desktop.take_roster(&signed, T + 2.0).unwrap();
    assert_eq!(
        desktop.roster_sync_key.as_deref(),
        Some("ab".repeat(32).as_str())
    );
}

/// The user's 24 words upgrade the roster to version 2: every device in
/// `pq_keys` is relinked from the user key with its ML-DSA key, and `signer`
/// signs the result with both of its keys.
fn upgrade(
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

fn own_pq(d: &DeviceIdentity) -> (String, String) {
    (
        d.device_pubkey_hex().unwrap(),
        d.device_pq_public().unwrap(),
    )
}

#[test]
fn an_upgraded_roster_is_adopted_and_extended_in_version_2() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T + 1.0);

    let v2 = upgrade(&u, &laptop, &[own_pq(&laptop), own_pq(&desktop)], T + 2.0);
    assert_eq!(laptop.take_roster(&v2, T + 2.0).unwrap(), Taken::Adopted);
    assert_eq!(desktop.take_roster(&v2, T + 2.0).unwrap(), Taken::Adopted);
    assert_eq!(desktop.attestation_chain.len(), 1);
    assert!(desktop.attestation_chain[0].pq_sig.is_some());
    assert!(desktop.roster_refusal().is_none());

    // The desktop links a phone with a hybrid link and signs version 2.
    let mut phone = DeviceIdentity::generate("phone".into());
    phone.user_handle = desktop.user_handle.clone();
    phone.user_pubkey_hex = desktop.user_pubkey_hex.clone();
    let phone_pq = phone.device_pq_public().unwrap();
    phone.attestation_chain = desktop
        .attest_with(&phone.device_pubkey_hex().unwrap(), Some(&phone_pq))
        .unwrap();
    pair(&mut desktop, &mut phone, "full", T + 3.0);
    let signed = desktop.roster().unwrap();
    assert!(signed.get("pq_sig").is_some());
    assert!(phone.roster_entry().unwrap()["can_link"] == Value::Bool(true));
    assert_eq!(
        laptop.take_roster(&signed, T + 3.0).unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&laptop), vec!["desktop", "laptop", "phone"]);

    // Once version 2, a version 1 roster says nothing new, and the
    // version 1 copy for older readers still verifies.
    let copy = laptop.roster_v1_copy().unwrap();
    assert!(copy.get("pq_sig").is_none());
    assert_eq!(laptop.take_roster(&copy, T + 4.0).unwrap(), Taken::Kept);
    let public = laptop.public_roster_v2().unwrap();
    assert!(public["body"]["sync_key"].is_null());
    assert!(suzent_identity::verify_roster_v2(&public, None, None).is_ok());
}

#[test]
fn a_classical_chain_joins_a_version_2_roster_without_linking() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let v2 = upgrade(&u, &laptop, &[own_pq(&laptop)], T + 1.0);
    assert_eq!(laptop.take_roster(&v2, T + 1.0).unwrap(), Taken::Adopted);

    let old = linked_by(&laptop, "old");
    laptop
        .roster_add(
            &old.device_pubkey_hex().unwrap(),
            "old",
            "full",
            &old.attestation_chain,
            T + 2.0,
        )
        .unwrap();
    let body = laptop.roster_body().unwrap();
    let entry = listed(&body, &old.device_pubkey_hex().unwrap()).unwrap();
    assert_eq!(entry["can_link"], Value::Bool(false));
}

#[test]
fn a_device_whose_pq_key_is_not_listed_signs_nothing_in_version_2() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T + 1.0);
    // The roster lists some other ML-DSA key for the desktop.
    let stranger = DeviceIdentity::generate("x".into())
        .device_pq_public()
        .unwrap();
    let v2 = upgrade(
        &u,
        &laptop,
        &[
            own_pq(&laptop),
            (desktop.device_pubkey_hex().unwrap(), stranger),
        ],
        T + 2.0,
    );
    assert_eq!(desktop.take_roster(&v2, T + 2.0).unwrap(), Taken::Adopted);
    assert!(desktop.roster_refusal().is_some());
    let phone = linked_by(&laptop, "phone");
    assert!(desktop
        .roster_add(
            &phone.device_pubkey_hex().unwrap(),
            "phone",
            "chat",
            &phone.attestation_chain,
            T + 3.0
        )
        .is_err());
}

#[test]
fn suzent_saying_removed_reaches_a_device_on_version_2() {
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

    let answer = crate::suzent_link::AttestAnswer {
        status: "removed".into(),
        signer_pubkey_hex: laptop.device_pubkey_hex().ok(),
        handle: None,
        user_pubkey_hex: None,
        cert: None,
        roster: laptop.roster_v1_copy(),
        roster_v2: laptop.public_roster_v2(),
        error: None,
    };
    let outcome = crate::suzent_link::apply_answer(&mut desktop, answer, false);
    assert!(matches!(
        outcome,
        crate::suzent_link::Outcome::Changed(ref s) if s.state == "removed"
    ));
    assert!(desktop.user_pubkey_hex.is_none());
}

#[test]
fn a_version_2_roster_gives_private_messages_each_device_pq_key() {
    use crate::dm::directory::pq_key;
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    let mut desktop = linked_by(&laptop, "desktop");
    pair(&mut laptop, &mut desktop, "full", T + 1.0);
    let user_key = laptop.user_pubkey_hex.clone().unwrap();
    let desktop_key = desktop.device_pubkey_hex().unwrap();

    // Version 1 proves no ML-DSA key: classical signatures stay enough.
    assert_eq!(
        pq_key(laptop.public_roster_v2().as_ref(), &user_key, &desktop_key),
        None
    );

    let v2 = upgrade(&u, &laptop, &[own_pq(&laptop), own_pq(&desktop)], T + 2.0);
    laptop.take_roster(&v2, T + 2.0).unwrap();
    let public = laptop.public_roster_v2().unwrap();
    assert_eq!(
        pq_key(Some(&public), &user_key, &desktop_key),
        Some(desktop.device_pq_public().unwrap())
    );
    // Not for another user, nor for a device the roster does not list.
    let other = DeviceIdentity::generate("other".into());
    assert_eq!(
        pq_key(
            Some(&public),
            &other.device_pubkey_hex().unwrap(),
            &desktop_key
        ),
        None
    );
    assert_eq!(
        pq_key(
            Some(&public),
            &user_key,
            &other.device_pubkey_hex().unwrap()
        ),
        None
    );
    // A roster whose body was changed after signing proves nothing.
    let mut forged = public.clone();
    forged["body"]["devices"][0]["name"] = Value::from("x");
    assert_eq!(pq_key(Some(&forged), &user_key, &desktop_key), None);
}
