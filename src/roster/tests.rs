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
    assert_eq!(
        laptop.take_roster(&old.roster().unwrap(), T + 2.0).unwrap(),
        Taken::Adopted
    );
    assert_eq!(names(&laptop), ["laptop", "old-mac"]);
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

#[test]
fn a_follow_only_device_signs_nothing() {
    let u = user();
    let mut laptop = first(&u, "laptop");
    laptop.start_roster(T).unwrap();
    laptop.roster_follow_only = true;
    let desktop = linked_by(&laptop, "desktop");
    assert!(laptop
        .roster_add(
            &desktop.device_pubkey_hex().unwrap(),
            "desktop",
            "full",
            &desktop.attestation_chain,
            T
        )
        .is_err());
    assert!(laptop
        .roster_remove(&desktop.device_pubkey_hex().unwrap(), T)
        .is_err());
}
