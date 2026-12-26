//! Keeping the roster current from what the circles carry.
//!
//! Every owner claim of the user's devices carries the public roster its
//! device keeps, and a device linked before rosters carries its chain. The
//! client looks at the claims in every open circle now and then: each roster
//! of this user is taken in ([`DeviceIdentity::take_roster`]), and each
//! device with a valid chain that the roster does not list is added to it
//! when this device may sign. When the kept roster changes, the claims here
//! are published again so the change travels on.
//!
//! Two of the user's computers that share no circle and no Suzent only catch
//! up when they next meet.

use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use std::time::Duration;

use crate::control::OwnerClaim;
use crate::identity::DeviceIdentity;
use crate::roster::Taken;
use crate::state::CircleState;

const FIRST_LOOK: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(60);

/// The owner claims in every open circle, with the peer and circle each is
/// for.
pub fn claims(states: &[CircleState]) -> Vec<(String, String, OwnerClaim)> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let mut out = Vec::new();
    for state in states {
        let Ok(txn) = state.control.try_transact() else {
            continue;
        };
        let Some(map) = txn.get_map(crate::control::MLS_OWNER_CLAIMS_KEY) else {
            continue;
        };
        for (peer, value) in map.iter(&txn) {
            if let Out::Any(Any::String(s)) = value {
                if let Ok(claim) = serde_json::from_str::<OwnerClaim>(&s) {
                    out.push((peer.to_string(), state.circle_id.clone(), claim));
                }
            }
        }
    }
    out
}

/// What the claims changed.
#[derive(Debug, Default)]
pub struct Applied {
    pub changed: bool,
    /// The roster that removed this device, when one did.
    pub removed_by: Option<serde_json::Value>,
}

/// Take in what the claims say.
pub fn apply(
    device: &mut DeviceIdentity,
    claims: &[(String, String, OwnerClaim)],
    now: f64,
) -> Applied {
    let Some(user) = device.user_pubkey_hex.clone() else {
        return Applied::default();
    };
    let mine = |claim: &OwnerClaim| {
        claim
            .user_pubkey_hex
            .as_deref()
            .is_some_and(|u| crate::identity::same_key(u, &user))
    };
    let mut changed = device.start_roster(now).unwrap_or(false);
    for (_, _, claim) in claims.iter().filter(|(_, _, c)| mine(c)) {
        let Some(roster) = claim.roster_v2.as_ref().or(claim.roster.as_ref()) else {
            continue;
        };
        match device.take_roster(roster, now) {
            Ok(Taken::Removed) => {
                return Applied {
                    changed: true,
                    removed_by: Some(roster.clone()),
                };
            }
            Ok(taken) => changed |= taken.changed(),
            Err(e) => tracing::debug!("[identity] skipped a roster in a claim: {e}"),
        }
    }
    let revocations = crate::control::Revocations::from_claims(claims.iter().map(|(_, _, c)| c));
    for (peer, circle, claim) in claims.iter().filter(|(_, _, c)| mine(c)) {
        if claim.attestation_chain.is_empty()
            || claim
                .verified_user_given(peer, circle, &revocations)
                .is_none()
        {
            continue;
        }
        let Some(key) = claim.device_pubkey_hex.as_deref() else {
            continue;
        };
        let fingerprint = suzent_identity::fingerprint(key).unwrap_or_default();
        let owner: String = claim.owner.chars().take(40).collect();
        let name = format!("{owner} ({})", &fingerprint[..8.min(fingerprint.len())]);
        if let Ok(true) = device.migrate(key, &name, &claim.attestation_chain, now) {
            info!("[identity] added {fingerprint}, linked before rosters, to the roster");
            changed = true;
        }
    }
    Applied {
        changed,
        removed_by: None,
    }
}

fn version(device: &DeviceIdentity) -> Option<u64> {
    device.roster_body().and_then(|b| b["version"].as_u64())
}

/// Look at the claims in every circle every minute. `circles` answers the ones
/// running now.
pub fn spawn(circles: impl Fn() -> Vec<CircleState> + Send + 'static, token: CancellationToken) {
    tokio::spawn(async move {
        let mut published: Option<Option<u64>> = None;
        let mut wait = FIRST_LOOK;
        loop {
            tokio::select! {
                _ = token.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = INTERVAL;
            let Ok(mut device) = DeviceIdentity::load() else {
                continue;
            };
            let before = version(&device);
            let applied = apply(&mut device, &claims(&circles()), crate::roster::now());
            if applied.changed {
                if let Err(e) = device.save() {
                    warn!("[identity] could not save the roster: {e}");
                    continue;
                }
            }
            if let Some(roster) = &applied.removed_by {
                if let Err(e) = crate::roster::record_removal(roster) {
                    warn!("[identity] could not record the removal: {e}");
                }
                warn!("[identity] this device was removed from the identity; it left");
            }
            let now = version(&device);
            if now != before && now.is_some() {
                info!(
                    "[identity] roster now at version {}",
                    now.unwrap_or_default()
                );
            }
            // A change made by `enox identity` while the daemon runs is
            // published here too.
            if published.is_some_and(|p| p != now) || (published.is_none() && now != before) {
                crate::admission::republish_owner_claims(&circles());
            }
            published = Some(now);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::{ChainLink, UserIdentity};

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

    fn claim_of(device: &DeviceIdentity, circle: &str) -> (String, String, OwnerClaim) {
        let kp = device.derive_circle_keypair(circle).unwrap();
        let claim = crate::admission::owner_claim("suzy", circle, &kp, Some(device));
        (
            kp.public().to_peer_id().to_string(),
            circle.to_string(),
            claim,
        )
    }

    #[test]
    fn claims_carry_rosters_that_converge() {
        let (u, _) = UserIdentity::generate("suzy".into()).unwrap();
        let mut laptop = first(&u, "laptop");
        let mut desktop = first(&u, "desktop");
        laptop.start_roster(1.0).unwrap();
        desktop.start_roster(2.0).unwrap();

        assert!(apply(&mut laptop, &[claim_of(&desktop, "c1")], 3.0).changed);
        assert!(apply(&mut desktop, &[claim_of(&laptop, "c1")], 4.0).changed);
        assert_eq!(
            laptop.roster_body().unwrap()["devices"],
            desktop.roster_body().unwrap()["devices"]
        );
        assert!(
            !apply(&mut laptop, &[claim_of(&desktop, "c1")], 5.0).changed,
            "settled"
        );
    }

    #[test]
    fn a_claim_with_only_a_chain_is_added_to_the_roster() {
        let (u, _) = UserIdentity::generate("suzy".into()).unwrap();
        let mut laptop = first(&u, "laptop");
        laptop.start_roster(1.0).unwrap();
        let mut old = DeviceIdentity::generate("old".into());
        let pk = old.device_pubkey_hex().unwrap();
        old.user_pubkey_hex = laptop.user_pubkey_hex.clone();
        old.attestation_chain = laptop.attest(&pk).unwrap();
        // An older build publishes its chain and no roster.
        let (peer, circle, mut claim) = claim_of(&old, "c1");
        claim.roster = None;

        assert!(apply(&mut laptop, &[(peer, circle, claim)], 2.0).changed);
        assert!(suzent_identity::device(&laptop.roster_body().unwrap(), &pk).is_some());
    }

    #[test]
    fn a_device_removed_elsewhere_leaves() {
        let (u, _) = UserIdentity::generate("suzy".into()).unwrap();
        let mut laptop = first(&u, "laptop");
        laptop.start_roster(1.0).unwrap();
        let mut desktop = DeviceIdentity::generate("desktop".into());
        let pk = desktop.device_pubkey_hex().unwrap();
        desktop.user_pubkey_hex = laptop.user_pubkey_hex.clone();
        desktop.attestation_chain = laptop.attest(&pk).unwrap();
        let signed = laptop
            .roster_add(
                &pk,
                "desktop",
                "full",
                &desktop.attestation_chain.clone(),
                2.0,
            )
            .unwrap();
        desktop.take_roster(&signed, 2.0).unwrap();
        laptop.roster_remove(&pk, 3.0).unwrap();

        let applied = apply(&mut desktop, &[claim_of(&laptop, "c1")], 4.0);
        assert!(applied.changed);
        assert!(applied.removed_by.is_some());
        assert!(desktop.user_pubkey_hex.is_none());
    }
}
