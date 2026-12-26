use ::tls_codec::{Deserialize as _, Serialize as _};
use anyhow::{Context, Result};
use base64::prelude::*;
use openmls::prelude::GroupId;
use openmls::prelude::*;
use std::collections::HashMap;
use std::path::Path;

use super::{identity::MlsIdentity, CIPHERSUITE};

const CONTENT_LABEL: &str = "enoxian-content-v1";
const CONTENT_SECRET_LEN: usize = 32;

/// Parse and validate a KeyPackage a joining device published.
pub fn validate_key_package(
    identity: &MlsIdentity,
    key_package_bytes: &[u8],
) -> Result<KeyPackage> {
    let mut b = key_package_bytes;
    let key_package_in = KeyPackageIn::tls_deserialize(&mut b).context("deserialize KeyPackage")?;
    key_package_in
        .validate(identity.provider.crypto(), ProtocolVersion::Mls10)
        .map_err(|e| anyhow::anyhow!("invalid KeyPackage: {e:?}"))
}

pub struct MlsGroupManager {
    pub group: MlsGroup,
}

/// How every device keeps its group after joining.
///
/// The ratchet tree has to travel inside each Welcome, because nothing sends
/// it separately. `create` turns that on, but joining used the default
/// configuration, which turns it off — so a device that joined by Welcome made
/// Welcomes without the tree. Once admin passed to such a device, every
/// newcomer and every readmitted device failed with `MissingRatchetTree`, and
/// the failed attempt spent its KeyPackage, so it could not recover.
fn join_config() -> MlsGroupJoinConfig {
    MlsGroupJoinConfig::builder()
        .use_ratchet_tree_extension(true)
        .build()
}

impl MlsGroupManager {
    // ── Creator: called once at `enox init` ──────────────────────────────────

    pub fn create(identity: &MlsIdentity) -> Result<Self> {
        Self::create_with(identity, CIPHERSUITE)
    }

    /// A group of `suite`. Only [`CIPHERSUITE`] is made outside tests; the
    /// others are for exercising groups made before it.
    pub fn create_with(identity: &MlsIdentity, suite: Ciphersuite) -> Result<Self> {
        let config = MlsGroupCreateConfig::builder()
            .ciphersuite(suite)
            .use_ratchet_tree_extension(true)
            .build();

        let group = MlsGroup::new(
            &identity.provider,
            &identity.signer,
            &config,
            identity.credential_with_key.clone(),
        )
        .map_err(|e| anyhow::anyhow!("create MLS group: {e:?}"))?;

        Ok(Self { group })
    }

    // ── Joiner: called when daemon finds mls_welcomes[our_peer_id] ────────────
    // welcome_bytes: TLS-serialized MlsMessageOut wrapping a Welcome
    // ratchet_tree_bytes: TLS-serialized RatchetTree (sent alongside Welcome)

    pub fn join_from_welcome(
        identity: &MlsIdentity,
        welcome_bytes: &[u8],
        ratchet_tree_bytes: Option<&[u8]>,
    ) -> Result<Self> {
        let mut b = welcome_bytes;
        let msg = MlsMessageIn::tls_deserialize(&mut b).context("deserialize Welcome message")?;

        let welcome = match msg.extract() {
            MlsMessageBodyIn::Welcome(w) => w,
            _ => return Err(anyhow::anyhow!("expected Welcome message")),
        };

        let ratchet_tree = ratchet_tree_bytes
            .map(|bytes| {
                let mut b = bytes;
                RatchetTreeIn::tls_deserialize(&mut b).context("deserialize ratchet tree")
            })
            .transpose()?;

        let group = StagedWelcome::new_from_welcome(
            &identity.provider,
            &join_config(),
            welcome,
            ratchet_tree,
        )
        .map_err(|e| anyhow::anyhow!("stage Welcome: {e:?}"))?
        .into_group(&identity.provider)
        .map_err(|e| anyhow::anyhow!("join from Welcome: {e:?}"))?;

        Ok(Self { group })
    }

    /// Join from `welcome_bytes` in place of `old`, the group this device was
    /// removed from, which shares the new group's id and would otherwise block
    /// the join (#260).
    ///
    /// Reversible: storage is put back as it was unless the join succeeds and,
    /// when `newer_than` is given, lands on a later epoch. So a Welcome that
    /// does not apply, or one older than the group held, leaves `old` intact.
    pub fn rejoin_from_welcome(
        old: &mut MlsGroupManager,
        identity: &MlsIdentity,
        welcome_bytes: &[u8],
        newer_than: Option<u64>,
    ) -> Result<Self> {
        let storage = identity.provider.storage();
        let backup = storage
            .values
            .read()
            .map_err(|_| anyhow::anyhow!("storage lock poisoned"))?
            .clone();
        let restore = || -> Result<()> {
            *storage
                .values
                .write()
                .map_err(|_| anyhow::anyhow!("storage lock poisoned"))? = backup.clone();
            Ok(())
        };
        old.group
            .delete(storage)
            .map_err(|e| anyhow::anyhow!("delete the old group: {e:?}"))?;
        match Self::join_from_welcome(identity, welcome_bytes, None) {
            Ok(group) if newer_than.is_none_or(|epoch| group.epoch() > epoch) => Ok(group),
            Ok(group) => {
                restore()?;
                anyhow::bail!(
                    "the Welcome joins epoch {}, not after the group held",
                    group.epoch()
                )
            }
            Err(e) => {
                restore()?;
                Err(e)
            }
        }
    }

    /// Add several members in one commit, for a group nobody else holds yet
    /// (see [`super::MlsState::upgrade_to_post_quantum`]): returns only the
    /// Welcome, since there is no one to send the commit to.
    pub fn add_members(
        &mut self,
        identity: &MlsIdentity,
        key_packages: &[Vec<u8>],
    ) -> Result<Vec<u8>> {
        let packages = key_packages
            .iter()
            .map(|bytes| validate_key_package(identity, bytes))
            .collect::<Result<Vec<_>>>()?;
        if let Some(kp) = packages
            .iter()
            .find(|kp| kp.ciphersuite() != self.ciphersuite())
        {
            anyhow::bail!(
                "a KeyPackage is for ciphersuite {:?}, not the group's",
                kp.ciphersuite()
            );
        }
        let (_commit, welcome, _group_info) = self
            .group
            .add_members(&identity.provider, &identity.signer, &packages)
            .map_err(|e| anyhow::anyhow!("MLS add_members: {e:?}"))?;
        self.group
            .merge_pending_commit(&identity.provider)
            .map_err(|e| anyhow::anyhow!("merge add commit: {e:?}"))?;
        welcome
            .tls_serialize_detached()
            .context("serialize Welcome")
    }

    /// The group's ciphersuite, fixed when it was made.
    pub fn ciphersuite(&self) -> Ciphersuite {
        self.group.ciphersuite()
    }

    pub fn group_id_hex(&self) -> String {
        hex::encode(self.group.group_id().as_slice())
    }

    /// The ciphersuite of the group a serialized Welcome joins.
    pub fn welcome_ciphersuite(welcome_bytes: &[u8]) -> Result<Ciphersuite> {
        let mut b = welcome_bytes;
        let msg = MlsMessageIn::tls_deserialize(&mut b).context("deserialize Welcome message")?;
        match msg.extract() {
            MlsMessageBodyIn::Welcome(w) => Ok(w.ciphersuite()),
            _ => Err(anyhow::anyhow!("expected Welcome message")),
        }
    }

    /// Peer ids of every member but `except`.
    pub fn member_peer_ids_except(&self, except: &str) -> Vec<String> {
        self.group
            .members()
            .filter_map(|m| {
                let bc = BasicCredential::try_from(m.credential).ok()?;
                let peer = String::from_utf8(bc.identity().to_vec()).ok()?;
                (peer != except).then_some(peer)
            })
            .collect()
    }

    // ── Admin: add a member ───────────────────────────────────────────────────
    // key_package_bytes: TLS-serialized KeyPackage published by the new member
    // Returns (commit_bytes, welcome_bytes, ratchet_tree_bytes)

    pub fn add_member(
        &mut self,
        identity: &MlsIdentity,
        key_package_bytes: &[u8],
    ) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let key_package = validate_key_package(identity, key_package_bytes)?;

        let (commit, welcome_msg, _group_info) = self
            .group
            .add_members(&identity.provider, &identity.signer, &[key_package])
            .map_err(|e| anyhow::anyhow!("MLS add_members: {e:?}"))?;

        self.group
            .merge_pending_commit(&identity.provider)
            .map_err(|e| anyhow::anyhow!("merge add commit: {e:?}"))?;

        self.admission_messages(commit, welcome_msg)
    }

    // ── Admin: re-admit a member that came back with a new MLS identity ──────
    // A device that leaves a circle deletes its MLS state, but its peer id is
    // derived from the device key and comes back unchanged when it rejoins. Its
    // old leaf is still in the tree and nobody holds that leaf's keys any more.
    // Replace the leaf with the new KeyPackage in one commit, so the member is
    // never counted twice and never missing.

    pub fn readmit_member(
        &mut self,
        identity: &MlsIdentity,
        leaf_index: u32,
        key_package_bytes: &[u8],
    ) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let key_package = validate_key_package(identity, key_package_bytes)?;

        let messages = self
            .group
            .swap_members(
                &identity.provider,
                &identity.signer,
                &[LeafNodeIndex::new(leaf_index)],
                &[key_package],
            )
            .map_err(|e| anyhow::anyhow!("MLS swap_members: {e:?}"))?;

        self.group
            .merge_pending_commit(&identity.provider)
            .map_err(|e| anyhow::anyhow!("merge swap commit: {e:?}"))?;

        self.admission_messages(messages.commit, messages.welcome)
    }

    fn admission_messages(
        &self,
        commit: MlsMessageOut,
        welcome_msg: MlsMessageOut,
    ) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
        let commit_bytes = commit
            .tls_serialize_detached()
            .context("serialize Commit")?;

        // Serialize the full MlsMessageOut (Welcome wire format); join side
        // deserializes as MlsMessageIn and extracts via extract().
        let welcome_bytes = welcome_msg
            .tls_serialize_detached()
            .context("serialize Welcome")?;

        let ratchet_tree_bytes = self
            .group
            .export_ratchet_tree()
            .tls_serialize_detached()
            .context("serialize ratchet tree")?;

        Ok((commit_bytes, welcome_bytes, ratchet_tree_bytes))
    }

    // ── Admin: remove a member ────────────────────────────────────────────────

    pub fn remove_member(&mut self, identity: &MlsIdentity, leaf_index: u32) -> Result<Vec<u8>> {
        let (commit, _, _) = self
            .group
            .remove_members(
                &identity.provider,
                &identity.signer,
                &[LeafNodeIndex::new(leaf_index)],
            )
            .map_err(|e| anyhow::anyhow!("MLS remove_members: {e:?}"))?;

        self.group
            .merge_pending_commit(&identity.provider)
            .map_err(|e| anyhow::anyhow!("merge remove commit: {e:?}"))?;

        commit.tls_serialize_detached().context("serialize Commit")
    }

    // ── Non-admin: apply an incoming Commit ───────────────────────────────────

    pub fn apply_commit(&mut self, identity: &MlsIdentity, commit_bytes: &[u8]) -> Result<()> {
        let mut b = commit_bytes;
        let message =
            MlsMessageIn::tls_deserialize(&mut b).context("deserialize Commit message")?;

        let protocol_message = message
            .try_into_protocol_message()
            .map_err(|_| anyhow::anyhow!("MLS message is not a protocol message"))?;

        let processed = self
            .group
            .process_message(&identity.provider, protocol_message)
            .map_err(|e| anyhow::anyhow!("process Commit: {e:?}"))?;

        if let ProcessedMessageContent::StagedCommitMessage(staged) = processed.into_content() {
            self.group
                .merge_staged_commit(&identity.provider, *staged)
                .map_err(|e| anyhow::anyhow!("merge staged commit: {e:?}"))?;
        }

        Ok(())
    }

    // ── Derive the message-layer root secret from the current MLS epoch ──────

    pub fn content_secret(&self, identity: &MlsIdentity) -> Result<[u8; 32]> {
        let raw = self
            .group
            .export_secret(
                identity.provider.crypto(),
                CONTENT_LABEL,
                &[],
                CONTENT_SECRET_LEN,
            )
            .map_err(|e| anyhow::anyhow!("MLS export_secret: {e:?}"))?;

        raw.try_into()
            .map_err(|_| anyhow::anyhow!("exporter returned wrong length"))
    }

    /// False once this device has processed a commit removing it.
    pub fn is_active(&self) -> bool {
        self.group.is_active()
    }

    pub fn epoch(&self) -> u64 {
        self.group.epoch().as_u64()
    }

    // ── Leaf index of a member by peer_id ─────────────────────────────────────

    pub fn leaf_index_for_peer(&self, peer_id: &str) -> Option<u32> {
        let target = peer_id.as_bytes();
        self.group.members().find_map(|m| {
            let bc = BasicCredential::try_from(m.credential).ok()?;
            if bc.identity() == target {
                Some(m.index.u32())
            } else {
                None
            }
        })
    }

    /// When the KeyPackage behind leaf `leaf_index` became valid.
    ///
    /// `None` once that member has committed or updated, which replaces its
    /// leaf with one that carries no lifetime.
    pub fn leaf_not_before(&self, leaf_index: u32) -> Option<u64> {
        let leaf = self
            .group
            .public_group()
            .leaf(LeafNodeIndex::new(leaf_index))?;
        match leaf.leaf_node_source() {
            openmls::treesync::LeafNodeSource::KeyPackage(lifetime) => Some(lifetime.not_before()),
            _ => None,
        }
    }

    /// Signature key of the leaf `peer_id` occupies, with its index.
    pub fn leaf_signature_key_for_peer(&self, peer_id: &str) -> Option<(u32, Vec<u8>)> {
        let target = peer_id.as_bytes();
        self.group.members().find_map(|m| {
            let bc = BasicCredential::try_from(m.credential).ok()?;
            (bc.identity() == target).then_some((m.index.u32(), m.signature_key))
        })
    }

    pub fn save(&self, identity: &MlsIdentity, circle_dir: &Path) -> Result<()> {
        let group_id_bytes = self.group.group_id().as_slice().to_vec();
        let group_id_b64 = BASE64_STANDARD.encode(&group_id_bytes);

        let storage_map: HashMap<String, String> = {
            let values = identity
                .provider
                .storage()
                .values
                .read()
                .map_err(|_| anyhow::anyhow!("storage lock poisoned"))?;
            values
                .iter()
                .map(|(k, v)| (BASE64_STANDARD.encode(k), BASE64_STANDARD.encode(v)))
                .collect()
        };

        let json = serde_json::json!({
            "group_id": group_id_b64,
            "storage": storage_map,
        });

        let mls_dir = circle_dir.join("mls");
        std::fs::create_dir_all(&mls_dir)
            .with_context(|| format!("create {}", mls_dir.display()))?;
        std::fs::write(
            mls_dir.join("group.json"),
            serde_json::to_string_pretty(&json)?,
        )
        .context("write group.json")?;
        Ok(())
    }

    pub fn load(identity: &MlsIdentity, circle_dir: &Path) -> Result<Option<Self>> {
        let path = circle_dir.join("mls").join("group.json");
        if !path.exists() {
            return Ok(None);
        }

        let json: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).context("read group.json")?)
                .context("parse group.json")?;

        let group_id_b64 = json["group_id"]
            .as_str()
            .context("missing group_id in group.json")?;
        let group_id_bytes = BASE64_STANDARD
            .decode(group_id_b64)
            .context("decode group_id")?;
        let group_id = GroupId::from_slice(&group_id_bytes);

        {
            let storage_obj = json["storage"]
                .as_object()
                .context("missing storage in group.json")?;
            let mut values = identity
                .provider
                .storage()
                .values
                .write()
                .map_err(|_| anyhow::anyhow!("storage lock poisoned"))?;
            for (k_b64, v_b64) in storage_obj {
                let k = BASE64_STANDARD
                    .decode(k_b64)
                    .context("decode storage key")?;
                let v = BASE64_STANDARD
                    .decode(v_b64.as_str().context("storage value not string")?)
                    .context("decode storage value")?;
                values.insert(k, v);
            }
        }

        let group = MlsGroup::load(identity.provider.storage(), &group_id)
            .map_err(|e| anyhow::anyhow!("load MLS group: {e:?}"))?;
        let Some(mut group) = group else {
            return Ok(None);
        };
        // Groups joined before `join_config` existed make Welcomes without
        // the ratchet tree; give every loaded group the setting it should have
        // (openmls offers no way to read it back, and setting it is idempotent).
        group
            .set_configuration(identity.provider.storage(), &join_config())
            .map_err(|e| anyhow::anyhow!("update MLS group configuration: {e:?}"))?;
        Ok(Some(Self { group }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exporter_tracks_epochs_and_offline_member_catches_up() {
        let alice = MlsIdentity::generate("alice").unwrap();
        let bob = MlsIdentity::generate("bob").unwrap();
        let carol = MlsIdentity::generate("carol").unwrap();
        let mut alice_group = MlsGroupManager::create(&alice).unwrap();

        let bob_package = bob.generate_key_package().unwrap();
        let (_bob_commit, bob_welcome, _) = alice_group.add_member(&alice, &bob_package).unwrap();
        let mut bob_group = MlsGroupManager::join_from_welcome(&bob, &bob_welcome, None).unwrap();
        let epoch_one = alice_group.content_secret(&alice).unwrap();
        assert_eq!(epoch_one, bob_group.content_secret(&bob).unwrap());

        // Bob is offline while Alice adds Carol. Applying the durable commit on
        // reconnect advances Bob to the same exporter secret.
        let carol_package = carol.generate_key_package().unwrap();
        let (carol_commit, _carol_welcome, _) =
            alice_group.add_member(&alice, &carol_package).unwrap();
        let epoch_two = alice_group.content_secret(&alice).unwrap();
        assert_ne!(epoch_one, epoch_two);
        bob_group.apply_commit(&bob, &carol_commit).unwrap();
        assert_eq!(epoch_two, bob_group.content_secret(&bob).unwrap());
    }

    /// A device that joined by Welcome admits the next one: its Welcome
    /// carries the ratchet tree. This is what an admin handover to a member
    /// relies on.
    #[test]
    fn a_member_that_joined_by_welcome_can_admit_the_next() {
        let alice = MlsIdentity::generate("alice").unwrap();
        let bob = MlsIdentity::generate("bob").unwrap();
        let carol = MlsIdentity::generate("carol").unwrap();
        let mut alice_group = MlsGroupManager::create(&alice).unwrap();
        let (_, bob_welcome, _) = alice_group
            .add_member(&alice, &bob.generate_key_package().unwrap())
            .unwrap();
        let mut bob_group = MlsGroupManager::join_from_welcome(&bob, &bob_welcome, None).unwrap();

        let (_, carol_welcome, _) = bob_group
            .add_member(&bob, &carol.generate_key_package().unwrap())
            .unwrap();
        let carol_group = MlsGroupManager::join_from_welcome(&carol, &carol_welcome, None)
            .expect("the Welcome must carry the ratchet tree");
        assert_eq!(carol_group.epoch(), bob_group.epoch());
    }

    /// A group stored before joins kept the ratchet tree setting gets it on
    /// load, so existing members can admit others after an upgrade.
    #[test]
    fn a_stored_group_without_the_ratchet_tree_setting_gets_it_on_load() {
        let alice = MlsIdentity::generate("alice").unwrap();
        let bob = MlsIdentity::generate("bob").unwrap();
        let mut alice_group = MlsGroupManager::create(&alice).unwrap();
        let (_, bob_welcome, _) = alice_group
            .add_member(&alice, &bob.generate_key_package().unwrap())
            .unwrap();
        let mut bob_group = MlsGroupManager::join_from_welcome(&bob, &bob_welcome, None).unwrap();
        // As a group joined by an older build was stored.
        bob_group
            .group
            .set_configuration(bob.provider.storage(), &MlsGroupJoinConfig::default())
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        bob_group.save(&bob, dir.path()).unwrap();

        let mut loaded = MlsGroupManager::load(&bob, dir.path()).unwrap().unwrap();
        let carol = MlsIdentity::generate("carol").unwrap();
        let (_, carol_welcome, _) = loaded
            .add_member(&bob, &carol.generate_key_package().unwrap())
            .unwrap();
        MlsGroupManager::join_from_welcome(&carol, &carol_welcome, None)
            .expect("the reloaded group's Welcome must carry the ratchet tree");
    }

    #[test]
    fn removed_member_cannot_export_the_new_epoch_secret() {
        let alice = MlsIdentity::generate("alice").unwrap();
        let bob = MlsIdentity::generate("bob").unwrap();
        let mut alice_group = MlsGroupManager::create(&alice).unwrap();
        let (_commit, welcome, _) = alice_group
            .add_member(&alice, &bob.generate_key_package().unwrap())
            .unwrap();
        let mut bob_group = MlsGroupManager::join_from_welcome(&bob, &welcome, None).unwrap();
        let bob_leaf = alice_group.leaf_index_for_peer("bob").unwrap();
        let remove = alice_group.remove_member(&alice, bob_leaf).unwrap();
        bob_group.apply_commit(&bob, &remove).unwrap();
        assert!(bob_group.content_secret(&bob).is_err());
    }
}
