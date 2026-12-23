pub mod group;
pub mod identity;

pub use group::MlsGroupManager;
pub use identity::MlsIdentity;

pub use openmls::prelude::Ciphersuite;

/// The ciphersuite every new group is made with: X25519 and ML-KEM-768 together
/// for key exchange (draft-ietf-mls-pq-ciphersuites), AES-128-GCM, SHA-256 and
/// Ed25519. Every Circle's content keys come from its MLS group, so this is
/// what keeps recorded Circle traffic unreadable to a future quantum computer.
///
/// The draft may still renumber its suites before it becomes an RFC. Groups
/// record their suite, and [`MlsState::upgrade_to_post_quantum`] is how a group
/// moves to a new one, so a renumbering means one more upgrade, not a break.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::MLS_128_MLKEM768X25519_AES128GCM_SHA256_Ed25519;

/// The suite groups were made with before; still opened, never chosen for a
/// new group, and never moved back to.
pub const LEGACY_CIPHERSUITE: Ciphersuite =
    Ciphersuite::MLS_128_DHKEMX25519_AES128GCM_SHA256_Ed25519;

/// Whether `suite` resists a quantum attacker recording traffic today.
pub fn is_post_quantum(suite: Ciphersuite) -> bool {
    suite == CIPHERSUITE
}

/// The control-doc map a KeyPackage for `suite` is published in.
pub fn key_packages_key(suite: Ciphersuite) -> &'static str {
    if is_post_quantum(suite) {
        crate::control::MLS_PQ_KEY_PACKAGES_KEY
    } else {
        crate::control::MLS_KEY_PACKAGES_KEY
    }
}

use openmls::prelude::OpenMlsProvider as _;
use std::sync::Arc;
use std::{collections::BTreeMap, io};
use tokio::sync::Mutex;

pub struct MlsState {
    pub identity: MlsIdentity,
    pub group: Option<MlsGroupManager>,
    /// Recently used exporter secrets, retained only in memory so a frame sent
    /// just before an epoch transition can still be opened after the commit is
    /// applied. Offline catch-up uses MLS commits, not persisted old secrets.
    epoch_secrets: BTreeMap<u64, [u8; 32]>,
    /// The last Welcome this device tried, so one already handled is not
    /// joined again every time a peer resends it. In memory only.
    pub(crate) last_welcome: Option<String>,
    /// The Welcome this device last replaced its MLS identity over, because
    /// none of its KeyPackages could open it. Peers keep resending that
    /// Welcome; it must not cost another identity each time. In memory only.
    pub(crate) rotated_for: Option<String>,
}

pub type SharedMlsState = Arc<Mutex<MlsState>>;

/// Whether a replacement KeyPackage postdates the leaf it would replace.
///
/// A device that rejoined more than once has published several KeyPackages,
/// each with a valid binding. Without this, a member could replay an earlier
/// one and swap the device back onto keys it deleted when it left, locking it
/// out. Every KeyPackage the device made before its current leaf became valid
/// earlier than that leaf, so the replacement must be strictly later. Both
/// times come from the device's own clock, and each is covered by the
/// KeyPackage's signature or the group's tree, so neither can be adjusted.
///
/// A leaf with no lifetime belongs to a member that has since committed, which
/// replaced its leaf. There is nothing to compare against then, and refusing
/// would strand that device in pending for good, so the replacement is allowed.
fn newer_than_leaf(replacement_not_before: u64, leaf_not_before: Option<u64>) -> bool {
    leaf_not_before.is_none_or(|leaf| replacement_not_before > leaf)
}

/// A peer's place in the MLS group; see [`MlsState::standing`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// No leaf for this peer.
    Absent,
    /// A leaf carrying the keys the peer publishes: already admitted.
    Current,
    /// A leaf left over from before the peer rejoined with new keys.
    Stale,
    /// A leaf, and a published KeyPackage with other keys that cannot replace
    /// it: the peer did not sign it, or it is not newer than the leaf. Either
    /// someone published it in the peer's name, or the peer rejoined and its
    /// KeyPackage's time does not show it (a clock that went back). Neither
    /// is admission, so the join request stays until a KeyPackage that can
    /// replace the leaf arrives — the device publishes one on every start.
    Unproven,
}

pub fn new_mls_state(identity: MlsIdentity, group: Option<MlsGroupManager>) -> SharedMlsState {
    let mut state = MlsState {
        identity,
        group,
        epoch_secrets: BTreeMap::new(),
        last_welcome: None,
        rotated_for: None,
    };
    let _ = state.refresh_content_secret();
    Arc::new(Mutex::new(state))
}

impl MlsState {
    /// Swap in a group joined from a new Welcome, dropping the secrets of the
    /// one it replaces.
    pub fn replace_group(&mut self, group: MlsGroupManager) {
        self.group = Some(group);
        self.epoch_secrets.clear();
        let _ = self.refresh_content_secret();
    }

    /// Drop the group, from memory and from the provider's storage, so a
    /// later Welcome to the same group id can be joined. Returns whether there
    /// was one.
    pub fn forget_group(&mut self) -> bool {
        let Some(mut group) = self.group.take() else {
            return false;
        };
        if let Err(e) = group.group.delete(self.identity.provider.storage()) {
            tracing::warn!("[mls] could not clear the dropped group from storage: {e:?}");
        }
        self.epoch_secrets.clear();
        true
    }

    pub fn current_epoch(&self) -> Option<u64> {
        self.group.as_ref().map(MlsGroupManager::epoch)
    }

    /// The suite of the group this device holds, if any.
    pub fn ciphersuite(&self) -> Option<Ciphersuite> {
        self.group.as_ref().map(MlsGroupManager::ciphersuite)
    }

    /// hex of the id of the group this device holds, if any.
    pub fn group_id_hex(&self) -> Option<String> {
        self.group.as_ref().map(MlsGroupManager::group_id_hex)
    }

    /// Move the group to the post-quantum [`CIPHERSUITE`].
    ///
    /// MLS fixes a group's suite when the group is made, so this makes a new
    /// group with every other member of the current one, from the
    /// post-quantum KeyPackages they published, and returns the one Welcome
    /// that brings all of them in, or `None` when this device is the only
    /// member and there is nobody to welcome. The old group is deleted, and its content
    /// secrets with it. `key_packages` must cover every member but this
    /// device; the caller checks that, since a member left out would lose the
    /// Circle.
    ///
    /// Nothing changes unless the new group is complete: a KeyPackage that
    /// does not validate leaves the old group in place.
    pub fn upgrade_to_post_quantum(
        &mut self,
        key_packages: &[Vec<u8>],
    ) -> anyhow::Result<Option<Vec<u8>>> {
        let Some(old) = self.group.as_ref() else {
            anyhow::bail!("there is no MLS group to upgrade");
        };
        anyhow::ensure!(
            !is_post_quantum(old.ciphersuite()),
            "the MLS group already uses the post-quantum ciphersuite"
        );
        let mut new = MlsGroupManager::create(&self.identity)?;
        let welcome = if key_packages.is_empty() {
            None
        } else {
            match new.add_members(&self.identity, key_packages) {
                Ok(welcome) => Some(welcome),
                Err(e) => {
                    let _ = new.group.delete(self.identity.provider.storage());
                    return Err(e);
                }
            }
        };
        if let Some(mut old) = self.group.take() {
            if let Err(e) = old.group.delete(self.identity.provider.storage()) {
                tracing::warn!("[mls] could not clear the pre-upgrade group from storage: {e:?}");
            }
        }
        self.replace_group(new);
        Ok(welcome)
    }

    /// Where `peer_id` stands in the group, judged against the KeyPackage it
    /// has published.
    ///
    /// A leaf alone does not prove admission. A device that left the circle and
    /// entered it again keeps its peer id but not its MLS keys, so its old leaf
    /// is still in the tree while the device cannot decrypt a thing. A leaf
    /// whose signature key differs from the published KeyPackage is that case.
    ///
    /// But only if the peer itself vouches for the new key and it is newer than
    /// the leaf: `bound_to_peer` must confirm that `peer_id` signed the
    /// KeyPackage's signature key. Any member can write a KeyPackage under
    /// someone else's peer id, or replay one the peer used before. Either reads
    /// as `Unproven`, and the leaf stays put.
    pub fn standing(
        &self,
        peer_id: &str,
        key_package_bytes: Option<&[u8]>,
        bound_to_peer: impl FnOnce(&[u8]) -> bool,
    ) -> Standing {
        let Some(group) = self.group.as_ref() else {
            return Standing::Absent;
        };
        let Some((leaf_index, leaf_key)) = group.leaf_signature_key_for_peer(peer_id) else {
            return Standing::Absent;
        };
        // No KeyPackage, or one that does not parse: nothing shows the leaf is
        // stale, and approval would fail on it anyway.
        let published = key_package_bytes
            .and_then(|bytes| group::validate_key_package(&self.identity, bytes).ok());
        let Some(kp) = published else {
            return Standing::Current;
        };
        let key = kp.leaf_node().signature_key().as_slice();
        if key == leaf_key.as_slice() {
            Standing::Current
        } else if bound_to_peer(key)
            && newer_than_leaf(
                kp.life_time().not_before(),
                group.leaf_not_before(leaf_index),
            )
        {
            Standing::Stale
        } else {
            Standing::Unproven
        }
    }

    /// Admit `peer_id` with its published KeyPackage, returning
    /// `(commit, welcome, ratchet_tree)`: a plain add for a newcomer, or one
    /// commit that swaps out the leaf of a device that rejoined.
    ///
    /// Lives here so the split borrow of `identity` against `group` stays
    /// inside the module; callers previously reached for a raw pointer and
    /// `unsafe` to express the same thing.
    ///
    /// **This advances the group epoch and cannot be undone.** The commit it
    /// returns is the only way other devices can follow, so a caller that fails
    /// to publish it strands every peer on the old epoch. Publish it in the same
    /// unit of work that calls this.
    pub fn admit_member(
        &mut self,
        peer_id: &str,
        key_package_bytes: &[u8],
    ) -> anyhow::Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let Self {
            identity, group, ..
        } = self;
        let group = group
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("MLS group not initialized"))?;
        match group.leaf_signature_key_for_peer(peer_id) {
            Some((leaf_index, _)) => group.readmit_member(identity, leaf_index, key_package_bytes),
            None => group.add_member(identity, key_package_bytes),
        }
    }

    /// Remove a member by peer id, returning `(commit, epoch)`.
    ///
    /// `Ok(None)` means there was nothing to do at the MLS layer — no group, or
    /// a peer that never joined it — which is a CRDT-only eviction, not a
    /// failure. Like [`Self::admit_member`] this advances the epoch irreversibly
    /// when it does act, so publish the commit in the same unit of work.
    pub fn remove_member_by_peer(
        &mut self,
        peer_id: &str,
    ) -> anyhow::Result<Option<(Vec<u8>, u64)>> {
        let Self {
            identity, group, ..
        } = self;
        let Some(group) = group.as_mut() else {
            return Ok(None);
        };
        let Some(leaf_index) = group.leaf_index_for_peer(peer_id) else {
            return Ok(None);
        };
        let commit = group.remove_member(identity, leaf_index)?;
        Ok(Some((commit, group.epoch())))
    }

    /// Persist the group to disk. A no-op when no group is initialized.
    pub fn save(&self, circle_dir: &std::path::Path) -> anyhow::Result<()> {
        match &self.group {
            Some(group) => group.save(&self.identity, circle_dir),
            None => Ok(()),
        }
    }

    pub fn refresh_content_secret(&mut self) -> anyhow::Result<Option<(u64, [u8; 32])>> {
        let Some(group) = self.group.as_ref() else {
            return Ok(None);
        };
        let epoch = group.epoch();
        let secret = group.content_secret(&self.identity)?;
        self.epoch_secrets.insert(epoch, secret);
        while self.epoch_secrets.len() > 8 {
            let Some(oldest) = self.epoch_secrets.keys().next().copied() else {
                break;
            };
            self.epoch_secrets.remove(&oldest);
        }
        Ok(Some((epoch, secret)))
    }

    pub fn content_secret_for_epoch(&mut self, epoch: u64) -> anyhow::Result<[u8; 32]> {
        if let Some(secret) = self.epoch_secrets.get(&epoch) {
            return Ok(*secret);
        }
        if self.current_epoch() == Some(epoch) {
            return self
                .refresh_content_secret()?
                .map(|(_, secret)| secret)
                .ok_or_else(|| anyhow::anyhow!("MLS group unavailable"));
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("MLS content secret for epoch {epoch} unavailable"),
        )
        .into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_without_group() -> MlsState {
        MlsState {
            identity: MlsIdentity::generate("peer-local").unwrap(),
            group: None,
            epoch_secrets: BTreeMap::new(),
            last_welcome: None,
            rotated_for: None,
        }
    }

    /// The approval and eviction handlers branch on these three contracts to
    /// decide whether an operation touched the MLS layer at all. A circle with
    /// no group must be an ordinary CRDT-only path, not an error path.
    #[test]
    fn removing_a_peer_without_a_group_is_a_no_op_not_a_failure() {
        let mut state = state_without_group();
        assert!(
            matches!(state.remove_member_by_peer("12D3KooWabsent"), Ok(None)),
            "no MLS group means a CRDT-only eviction, which is not a failure"
        );
    }

    #[test]
    fn saving_without_a_group_succeeds() {
        let state = state_without_group();
        assert!(
            state.save(std::path::Path::new("/nonexistent")).is_ok(),
            "there is nothing to persist, so there is nothing to fail"
        );
    }

    #[test]
    fn adding_a_member_without_a_group_is_an_error() {
        let mut state = state_without_group();
        assert!(
            state
                .admit_member("12D3KooWabsent", b"not-a-key-package")
                .is_err(),
            "approval must not silently succeed when there is no group to add to"
        );
    }

    fn state_with_group(peer_id: &str) -> MlsState {
        let identity = MlsIdentity::generate(peer_id).unwrap();
        let group = MlsGroupManager::create(&identity).unwrap();
        MlsState {
            identity,
            group: Some(group),
            epoch_secrets: BTreeMap::new(),
            last_welcome: None,
            rotated_for: None,
        }
    }

    /// A device that leaves a circle deletes its MLS state, then enters again
    /// under the same peer id with fresh keys. Treating its old leaf as proof of
    /// admission left it pending forever: connected, but never given a key.
    #[test]
    fn a_device_that_rejoins_with_new_keys_is_readmitted() {
        let peer = "12D3KooWrejoiner";
        let mut admin = state_with_group("12D3KooWadmin");
        let bystander = MlsIdentity::generate("12D3KooWbystander").unwrap();

        let first = MlsIdentity::generate(peer).unwrap();
        // Made well before the rejoin, as it would be in practice.
        let first_package = first.generate_key_package_from(6 * 3600).unwrap();
        assert_eq!(
            admin.standing(peer, Some(&first_package), |_| true),
            Standing::Absent
        );
        admin.admit_member(peer, &first_package).unwrap();
        let (_, bystander_welcome, _) = admin
            .admit_member(
                "12D3KooWbystander",
                &bystander.generate_key_package().unwrap(),
            )
            .unwrap();
        let mut bystander_group =
            MlsGroupManager::join_from_welcome(&bystander, &bystander_welcome, None).unwrap();

        // A restart republishes a KeyPackage from the same identity: still a member.
        let restarted_package = first.generate_key_package().unwrap();
        assert_eq!(
            admin.standing(peer, Some(&restarted_package), |_| true),
            Standing::Current
        );
        assert_eq!(admin.standing(peer, None, |_| true), Standing::Current);

        // Leave and enter again: same peer id, new identity.
        let second = MlsIdentity::generate(peer).unwrap();
        let second_package = second.generate_key_package().unwrap();
        // Only if the peer vouches for the new key: anyone can write a
        // KeyPackage under someone else's peer id.
        assert_eq!(
            admin.standing(peer, Some(&second_package), |_| false),
            Standing::Unproven,
            "an unproven replacement leaves the leaf in place"
        );
        assert_eq!(
            admin.standing(peer, Some(&second_package), |_| true),
            Standing::Stale
        );

        let (commit, welcome, _) = admin.admit_member(peer, &second_package).unwrap();
        let rejoined = MlsGroupManager::join_from_welcome(&second, &welcome, None).unwrap();
        bystander_group.apply_commit(&bystander, &commit).unwrap();

        assert_eq!(
            admin.standing(peer, Some(&second_package), |_| true),
            Standing::Current
        );
        let group = admin.group.as_ref().unwrap();
        assert_eq!(
            group
                .group
                .members()
                .filter(
                    |m| openmls::prelude::BasicCredential::try_from(m.credential.clone())
                        .is_ok_and(|c| c.identity() == peer.as_bytes())
                )
                .count(),
            1,
            "the old leaf is replaced, not kept alongside the new one"
        );
        let secret = group.content_secret(&admin.identity).unwrap();
        assert_eq!(secret, rejoined.content_secret(&second).unwrap());
        assert_eq!(secret, bystander_group.content_secret(&bystander).unwrap());
    }

    /// A device that rejoined twice has published two KeyPackages, both with
    /// valid bindings. Replaying the earlier one must not swap the device back
    /// onto keys it deleted when it left again.
    #[test]
    fn an_older_key_package_cannot_be_replayed_over_a_newer_leaf() {
        let peer = "12D3KooWrejoiner";
        let mut admin = state_with_group("12D3KooWadmin");
        let first = MlsIdentity::generate(peer).unwrap();
        admin
            .admit_member(peer, &first.generate_key_package_from(5 * 3600).unwrap())
            .unwrap();

        let second = MlsIdentity::generate(peer).unwrap();
        let second_package = second.generate_key_package_from(4 * 3600).unwrap();
        assert_eq!(
            admin.standing(peer, Some(&second_package), |_| true),
            Standing::Stale
        );
        admin.admit_member(peer, &second_package).unwrap();

        let third = MlsIdentity::generate(peer).unwrap();
        let third_package = third.generate_key_package_from(3 * 3600).unwrap();
        assert_eq!(
            admin.standing(peer, Some(&third_package), |_| true),
            Standing::Stale
        );
        admin.admit_member(peer, &third_package).unwrap();

        assert_eq!(
            admin.standing(peer, Some(&second_package), |_| true),
            Standing::Unproven,
            "a replayed older KeyPackage leaves the newer leaf in place"
        );
    }

    /// A genuine rejoin whose KeyPackage time does not show it is newer — the
    /// same second as its admission, or a clock that went back — is not
    /// mistaken for a device already admitted. It stays `Unproven`, which keeps
    /// the join request, and the next KeyPackage it publishes readmits it.
    #[test]
    fn a_rejoin_with_a_tied_time_waits_for_a_later_key_package() {
        let peer = "12D3KooWrejoiner";
        let mut admin = state_with_group("12D3KooWadmin");
        // One fixed time for both, so the tie holds across a second boundary.
        let tie = identity::unix_now().unwrap() - 3600;
        let first = MlsIdentity::generate(peer).unwrap();
        admin
            .admit_member(peer, &first.generate_key_package_valid_from(tie).unwrap())
            .unwrap();

        let rejoined = MlsIdentity::generate(peer).unwrap();
        let tied = rejoined.generate_key_package_valid_from(tie).unwrap();
        assert_eq!(
            admin.standing(peer, Some(&tied), |_| true),
            Standing::Unproven
        );

        let restarted = rejoined.generate_key_package_from(60).unwrap();
        assert_eq!(
            admin.standing(peer, Some(&restarted), |_| true),
            Standing::Stale
        );
    }

    #[test]
    fn a_replacement_must_be_strictly_newer_unless_the_leaf_has_no_lifetime() {
        assert!(newer_than_leaf(101, Some(100)));
        assert!(!newer_than_leaf(100, Some(100)));
        assert!(!newer_than_leaf(99, Some(100)));
        assert!(newer_than_leaf(99, None));
    }
}
