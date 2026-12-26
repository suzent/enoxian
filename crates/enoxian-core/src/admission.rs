//! How a device gets into a Circle's MLS group and stays there: join requests
//! and automatic approval, Welcomes and Commits, readmission, the move to the
//! post-quantum ciphersuite, and the owner claim it publishes.

use anyhow::Result;
use libp2p_identity::PeerId;
use std::collections::HashMap;
use tracing::{info, warn};

/// Retry budget for clearing a peer's pending entry. See [`remove_pending_entry`].
const PENDING_REMOVE_RETRIES: u32 = 10;
const PENDING_REMOVE_BACKOFF: std::time::Duration = std::time::Duration::from_millis(50);

/// How often the swarm loop sweeps for connections it needs to rebuild.
/// Bounds how long a circle stays split after a relayed circuit hits the
/// relay's duration or byte cap.
pub const RECONNECT_INTERVAL: std::time::Duration = std::time::Duration::from_secs(30);
/// Cap on the backoff exponent, so a peer that stays offline is still retried
/// every `RECONNECT_INTERVAL * 2^RECONNECT_MAX_BACKOFF_EXP` (30s * 16 = 8 min).
const RECONNECT_MAX_BACKOFF_EXP: u32 = 4;

use yrs::Array;

use crate::{
    config,
    control::{
        MemberEntry, MemberRole, MlsCommitEntry, OwnerClaim, PendingEntry, INVITE_NONCES_KEY,
        MEMBER_LIST_KEY, MLS_COMMITS_KEY, MLS_KEY_PACKAGES_KEY, MLS_KEY_PACKAGE_BINDINGS_KEY,
        MLS_OWNER_CLAIMS_KEY, MLS_PENDING_KEY, MLS_PQ_RETRY_KEY, MLS_WELCOMES_KEY,
    },
    mls::{MlsGroupManager, MlsIdentity, SharedMlsState},
    presence,
    state::CircleState,
};

/// Whether a P2P change to our own member-list entry means we have been approved.
///
/// Must accept `Updated` as well as `Inserted`. A joining device writes a
/// provisional self-signed member entry for itself at startup (see the
/// auto-register block in `circle::join`), so when the admin's approval arrives
/// it lands on a key that already exists — an `Updated` change, never an
/// `Inserted` one. Matching only `Inserted` meant the approval was never
/// noticed, the device's pending entry was never cleared, and because that
/// entry lives in the shared CRDT it synced back and resurrected "awaiting
/// approval" on the admin too. Deterministic, not a race.
pub(crate) fn approval_clears_pending(change: &yrs::types::EntryChange) -> bool {
    matches!(
        change,
        yrs::types::EntryChange::Inserted(_) | yrs::types::EntryChange::Updated(_, _)
    )
}

/// Clear a peer's pending entry, retrying while the control doc is busy.
///
/// These removals are spawned from inside a Yjs observer, and an observer runs
/// while the transaction that triggered it still holds the control doc. A
/// single `try_transact_mut` therefore races that transaction's drop and loses
/// essentially every time — it had never once succeeded in practice, which
/// leaves a peer showing as "awaiting approval" in the UI forever despite
/// already being a full member.
pub(crate) async fn remove_pending_entry(state: &CircleState, peer_str: &str, reason: &str) {
    for attempt in 0..PENDING_REMOVE_RETRIES {
        let removed = {
            match yrs::Transact::try_transact_mut(&*state.control) {
                Ok(mut txn) => {
                    use yrs::{Map, WriteTxn};
                    let pending = txn.get_or_insert_map(MLS_PENDING_KEY);
                    pending.remove(&mut txn, peer_str);
                    true
                }
                Err(_) => false,
            }
        };
        if removed {
            info!("[member] removed pending entry for {peer_str} ({reason})");
            return;
        }
        tokio::time::sleep(PENDING_REMOVE_BACKOFF * (attempt + 1)).await;
    }
    warn!("[member] control doc busy after retries; {peer_str} still shows as pending ({reason})");
}

/// Whether an invite grant entitles its bearer to be admitted right now.
///
/// Authorship alone is not enough. A grant proves which member issued the
/// invite; this decides whether that member is *still* entitled to admit
/// anyone, which is re-evaluated at the moment the invite is redeemed rather
/// than when it was written. Removing a member therefore invalidates every
/// invite they ever issued, without rotating any shared secret and without
/// narrowing who may invite.
///
/// Reads from the caller's transaction so the whole admission decision sees one
/// consistent view of membership.
/// The distrusted user identity this peer proves, if it proves one.
///
/// Only a peer that *proves* an identity can be caught here: a device that
/// publishes no owner claim has no identity to match against. That is the
/// current posture rather than a hole — nothing yet requires a joiner to prove
/// who it is, so distrust disowns an identity rather than screening every
/// stranger. Requiring proof is the step after this one.
pub fn distrusted_identity<T: yrs::ReadTxn>(
    txn: &T,
    circle_id: &str,
    admin_pubkey_hex: &str,
    peer_id: &str,
) -> Option<String> {
    use yrs::{Any, Map, Out};

    let distrusted = txn.get_map(crate::control::DISTRUSTED_USERS_KEY)?;
    let claim = txn
        .get_map(MLS_OWNER_CLAIMS_KEY)
        .and_then(|m| m.get(txn, peer_id))
        .and_then(|v| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<OwnerClaim>(&s).ok(),
            _ => None,
        })?;

    let user = claim.verified_user(peer_id, circle_id)?;
    let entry = distrusted.get(txn, user.as_str()).and_then(|v| match v {
        Out::Any(Any::String(s)) => serde_json::from_str::<crate::control::DistrustEntry>(&s).ok(),
        _ => None,
    })?;

    // The record has to carry the admin's signature, not merely exist. The
    // control document is replicated and every member can write to it, so
    // treating presence as authority would let any member lock anybody out of
    // the circle by adding an entry of their own.
    if !entry.is_authentic(admin_pubkey_hex) {
        warn!(
            "[member] ignoring an unsigned distrust record for {}",
            &user[..user.len().min(16)]
        );
        return None;
    }
    Some(user)
}

/// What is stored against a redeemed invite's nonce. Entries written before
/// this existed hold a bare timestamp and name no device, so they admit no one.
#[derive(serde::Serialize, serde::Deserialize)]
struct InviteRedemption {
    peer: String,
    at: chrono::DateTime<chrono::Utc>,
}

fn grant_admits<T: yrs::ReadTxn>(
    txn: &T,
    circle_id: &str,
    admin_pubkey_hex: &str,
    peer_id: &str,
    grant: Option<&crate::control::JoinGrant>,
) -> Result<(), String> {
    use yrs::{Any, Map, Out};

    let Some(grant) = grant else {
        return Err("no invite grant presented".into());
    };

    if chrono::Utc::now() > grant.expires_at {
        return Err(format!("invite expired at {}", grant.expires_at));
    }

    let invite_grant = crate::invite::InviteGrant {
        inviter_pubkey_hex: grant.inviter_pubkey_hex.clone(),
        nonce: grant.nonce.clone(),
        sig: grant.sig.clone(),
    };
    if let Err(e) = crate::invite::verify_grant(circle_id, &invite_grant, grant.expires_at) {
        return Err(format!("invalid invite grant: {e}"));
    }

    let inviter = invite_grant
        .inviter_peer_id()
        .map_err(|e| format!("invite grant names no usable issuer: {e}"))?;

    // An invite admits one device. Without this, an invite that legitimately
    // admitted someone once would keep working. The device it admitted may
    // present it again — after leaving and entering again, or when its first
    // Welcome could not be opened — which admits no one new.
    let redeemed_by = txn
        .get_map(INVITE_NONCES_KEY)
        .and_then(|used| used.get(txn, grant.nonce.as_str()))
        .map(|value| match value {
            Out::Any(Any::String(s)) => serde_json::from_str::<InviteRedemption>(&s)
                .ok()
                .map(|r| r.peer),
            _ => None,
        });
    match redeemed_by {
        None => {}
        Some(Some(peer)) if peer == peer_id => {}
        Some(_) => return Err("invite already redeemed".into()),
    }

    // The issuer must still be a member in good standing. This is the check the
    // whole scheme rests on.
    if crate::membership::is_removed(txn, circle_id, admin_pubkey_hex, inviter.as_str()) {
        return Err(format!("invite was issued by removed member {inviter}"));
    }
    let inviter_is_member = matches!(
        txn.get_map(MEMBER_LIST_KEY)
            .and_then(|members| members.get(txn, inviter.as_str())),
        Some(Out::Any(Any::String(_)))
    );
    if !inviter_is_member {
        return Err(format!("invite was issued by non-member {inviter}"));
    }

    let _ = peer_id;
    Ok(())
}

/// Retry budget for taking the control document while auto-approving.
/// Nothing irreversible happens until both locks are held.
const APPROVAL_RETRIES: u32 = 10;
const APPROVAL_BACKOFF: std::time::Duration = std::time::Duration::from_millis(50);

/// Why a join request from a member with a leaf is left waiting.
pub const UNPROVEN_REJOIN: &str = "This device already has a place in the circle, and its \
     new key is not signed by it or not newer than that place. If it rejoined, restart it \
     so it publishes a fresh key.";

// ── Moving a Circle to the post-quantum MLS suite ───────────────────────────

/// Where moving this Circle's group to the post-quantum suite stands.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum PqStatus {
    /// The group uses [`crate::mls::CIPHERSUITE`].
    PostQuantum,
    /// This device holds no group yet.
    NoGroup,
    /// The group is classical. `waiting_for` lists the members that have not
    /// published a post-quantum KeyPackage yet (they run an older enoxian),
    /// which the admin needs from every member before it can move the group.
    Classical { waiting_for: Vec<String> },
}

/// The members of `mls`'s group, other than this device, whose post-quantum
/// KeyPackage is missing or not theirs, and the KeyPackages of the rest.
fn pq_readiness<T: yrs::ReadTxn>(
    txn: &T,
    mls: &crate::mls::MlsState,
    own_peer: &str,
) -> (Vec<String>, Vec<Vec<u8>>) {
    let Some(group) = mls.group.as_ref() else {
        return (Vec::new(), Vec::new());
    };
    let mut waiting = Vec::new();
    let mut packages = Vec::new();
    for peer in group.member_peer_ids_except(own_peer) {
        // Only a KeyPackage signed by the key the peer's leaf already holds:
        // anyone can write under another's peer id, but only the holder of
        // that leaf's signing key can make this.
        let package = published_key_package(txn, &peer, Some(crate::mls::CIPHERSUITE))
            .and_then(|h| hex::decode(h).ok())
            .filter(|bytes| {
                let leaf = group.leaf_signature_key_for_peer(&peer).map(|(_, key)| key);
                crate::mls::group::validate_key_package(&mls.identity, bytes).is_ok_and(|kp| {
                    kp.ciphersuite() == crate::mls::CIPHERSUITE
                        && leaf.as_deref() == Some(kp.leaf_node().signature_key().as_slice())
                })
            });
        match package {
            Some(bytes) => packages.push(bytes),
            None => waiting.push(peer),
        }
    }
    (waiting, packages)
}

/// Where this Circle stands; see [`PqStatus`].
pub async fn pq_status(state: &CircleState) -> PqStatus {
    use yrs::Transact;
    let mls = state.mls.lock().await;
    match mls.ciphersuite() {
        None => PqStatus::NoGroup,
        Some(suite) if crate::mls::is_post_quantum(suite) => PqStatus::PostQuantum,
        Some(_) => {
            let txn = state.control.transact();
            PqStatus::Classical {
                waiting_for: pq_readiness(&txn, &mls, &state.peer_id).0,
            }
        }
    }
}

/// The admin's periodic step: move a classical group to the post-quantum
/// suite once every member can follow, and swap the leaf of any member that
/// could not open the Welcome that moved it.
pub async fn pq_upgrade_tick(state: &CircleState) {
    if !state.circle_dir.join("admin.key").exists() {
        return;
    }
    match upgrade_if_ready(state).await {
        Ok(true) => info!("[mls] moved this Circle to the post-quantum ciphersuite"),
        Ok(false) => {}
        Err(e) => warn!("[mls] moving to the post-quantum ciphersuite failed: {e:#}"),
    }
    serve_pq_retries(state).await;
}

/// Make the post-quantum group and leave its Welcome for every member, if the
/// group is classical and every member has a post-quantum KeyPackage.
async fn upgrade_if_ready(state: &CircleState) -> Result<bool> {
    use yrs::{Map, Transact, WriteTxn};
    for attempt in 0..APPROVAL_RETRIES {
        {
            let mut mls = state.mls.lock().await;
            if mls.ciphersuite().is_none_or(crate::mls::is_post_quantum) {
                return Ok(false);
            }
            if let Ok(mut txn) = state.control.try_transact_mut() {
                let (waiting, packages) = pq_readiness(&txn, &mls, &state.peer_id);
                if !waiting.is_empty() {
                    return Ok(false);
                }
                let peers = mls
                    .group
                    .as_ref()
                    .map(|g| g.member_peer_ids_except(&state.peer_id))
                    .unwrap_or_default();
                // A Circle with no other member needs no Welcome.
                if let Some(welcome) = mls.upgrade_to_post_quantum(&packages)? {
                    let welcome = hex::encode(welcome);
                    let welcomes = txn.get_or_insert_map(MLS_WELCOMES_KEY);
                    for peer in &peers {
                        welcomes.insert(&mut txn, peer.as_str(), welcome.as_str());
                    }
                }
                drop(txn);
                mls.save(&state.circle_dir)?;
                return Ok(true);
            }
        }
        tokio::time::sleep(APPROVAL_BACKOFF * (attempt + 1)).await;
    }
    Ok(false)
}

/// Readmit each member that asked to be (see [`MLS_PQ_RETRY_KEY`]) with the
/// fresh KeyPackage it published, in one commit each.
async fn serve_pq_retries(state: &CircleState) {
    use sha2::Digest;
    use yrs::{Map, ReadTxn, Transact, WriteTxn};
    let mut mls = state.mls.lock().await;
    if !mls.ciphersuite().is_some_and(crate::mls::is_post_quantum) {
        return;
    }
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return;
    };
    let requests: Vec<(String, String)> = txn
        .get_map(MLS_PQ_RETRY_KEY)
        .map(|map| {
            map.iter(&txn)
                .filter_map(|(peer, v)| match v {
                    yrs::Out::Any(yrs::Any::String(s)) => Some((peer.to_string(), s.to_string())),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let mut changed = false;
    for (peer, wanted) in requests {
        let Some(group) = mls.group.as_ref() else {
            break;
        };
        let Some((_, leaf_key)) = group.leaf_signature_key_for_peer(&peer) else {
            txn.get_or_insert_map(MLS_PQ_RETRY_KEY)
                .remove(&mut txn, peer.as_str());
            continue;
        };
        // The KeyPackage it asked with may not have arrived yet.
        let Some(package) = published_key_package(&txn, &peer, Some(crate::mls::CIPHERSUITE))
            .and_then(|h| hex::decode(h).ok())
            .filter(|bytes| hex::encode(sha2::Sha256::digest(bytes)) == wanted)
        else {
            continue;
        };
        let ours = crate::mls::group::validate_key_package(&mls.identity, &package)
            .is_ok_and(|kp| kp.leaf_node().signature_key().as_slice() == leaf_key.as_slice());
        if !ours {
            continue;
        }
        let (commit, welcome, tree) = match mls.admit_member(&peer, &package) {
            Ok(t) => t,
            Err(e) => {
                warn!("[mls] could not readmit {peer} to the post-quantum group: {e:#}");
                continue;
            }
        };
        let entry = MlsCommitEntry {
            epoch: mls.current_epoch().unwrap_or(0),
            data_hex: hex::encode(&commit),
            sender_peer_id: state.peer_id.clone(),
            ratchet_tree_hex: hex::encode(&tree),
            group: mls.group_id_hex(),
        };
        let Ok(entry) = serde_json::to_string(&entry) else {
            continue;
        };
        txn.get_or_insert_array(MLS_COMMITS_KEY)
            .push_back(&mut txn, entry.as_str());
        txn.get_or_insert_map(MLS_WELCOMES_KEY).insert(
            &mut txn,
            peer.as_str(),
            hex::encode(&welcome).as_str(),
        );
        txn.get_or_insert_map(MLS_PQ_RETRY_KEY)
            .remove(&mut txn, peer.as_str());
        info!("[mls] readmitted {peer} to the post-quantum group with a fresh KeyPackage");
        changed = true;
    }
    drop(txn);
    if changed {
        if let Err(e) = mls.save(&state.circle_dir) {
            tracing::error!("[mls] readmitted members but could not persist the group: {e}");
        }
    }
}

/// Publish a fresh post-quantum KeyPackage and ask the admin to swap this
/// device's leaf for it; see [`MLS_PQ_RETRY_KEY`].
async fn request_pq_readmission(
    mls: &crate::mls::SharedMlsState,
    state: &CircleState,
) -> Result<()> {
    use sha2::Digest;
    use yrs::{Map, Transact, WriteTxn};
    let package = {
        let mls = mls.lock().await;
        let package = mls
            .identity
            .generate_key_package_for(crate::mls::CIPHERSUITE)?;
        // Its private keys must outlive a restart, or this repeats.
        mls.save(&state.circle_dir)?;
        package
    };
    let wanted = hex::encode(sha2::Sha256::digest(&package));
    for attempt in 0..APPROVAL_RETRIES {
        if let Ok(mut txn) = state.control.try_transact_mut() {
            txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY)
                .insert(
                    &mut txn,
                    state.peer_id.as_str(),
                    hex::encode(&package).as_str(),
                );
            txn.get_or_insert_map(MLS_PQ_RETRY_KEY).insert(
                &mut txn,
                state.peer_id.as_str(),
                wanted.as_str(),
            );
            info!("[mls] asked to be readmitted to the post-quantum group");
            return Ok(());
        }
        tokio::time::sleep(APPROVAL_BACKOFF * (attempt + 1)).await;
    }
    anyhow::bail!("circle state busy")
}

/// Drop this device's readmission request once it is in the new group.
fn clear_pq_retry(state: &CircleState) {
    use yrs::{Map, Transact, WriteTxn};
    if let Ok(mut txn) = state.control.try_transact_mut() {
        txn.get_or_insert_map(MLS_PQ_RETRY_KEY)
            .remove(&mut txn, state.peer_id.as_str());
    }
}

/// The KeyPackage `peer_id` published for a group of `suite` (the legacy map
/// when there is no group yet), as hex.
pub fn published_key_package<T: yrs::ReadTxn>(
    txn: &T,
    peer_id: &str,
    suite: Option<crate::mls::Ciphersuite>,
) -> Option<String> {
    use yrs::{Any, Map, Out};
    let key = suite.map_or(MLS_KEY_PACKAGES_KEY, crate::mls::key_packages_key);
    txn.get_map(key)
        .and_then(|packages| packages.get(txn, peer_id))
        .and_then(|v| match v {
            Out::Any(Any::String(s)) => Some(s.to_string()),
            _ => None,
        })
}

/// Whether `peer_id` runs an enoxian too old to enter a group on `suite`: it
/// published a classical KeyPackage but none for the post-quantum suite this
/// group uses, so it cannot be added until it updates.
pub fn needs_update_to_join<T: yrs::ReadTxn>(
    txn: &T,
    peer_id: &str,
    suite: Option<crate::mls::Ciphersuite>,
) -> bool {
    suite.is_some_and(crate::mls::is_post_quantum)
        && published_key_package(txn, peer_id, suite).is_none()
        && published_key_package(txn, peer_id, Some(crate::mls::LEGACY_CIPHERSUITE)).is_some()
}

/// What an admin is told about a device that [`needs_update_to_join`].
pub const NEEDS_UPDATE: &str =
    "this device runs an older Enoxian that cannot join a quantum-resistant Circle; \
     it can be approved once it updates";

/// This device's KeyPackages, one per ciphersuite, as `(map key, hex)`.
pub fn own_key_packages(identity: &MlsIdentity) -> anyhow::Result<[(&'static str, String); 2]> {
    Ok([
        (
            MLS_KEY_PACKAGES_KEY,
            hex::encode(identity.generate_key_package_for(crate::mls::LEGACY_CIPHERSUITE)?),
        ),
        (
            crate::control::MLS_PQ_KEY_PACKAGES_KEY,
            hex::encode(identity.generate_key_package_for(crate::mls::CIPHERSUITE)?),
        ),
    ])
}

/// The binding `peer_id` published for its KeyPackage, if any.
pub fn key_package_binding<T: yrs::ReadTxn>(txn: &T, peer_id: &str) -> Option<String> {
    use yrs::{Any, Map, Out};
    txn.get_map(MLS_KEY_PACKAGE_BINDINGS_KEY)
        .and_then(|bindings| bindings.get(txn, peer_id))
        .and_then(|v| match v {
            Out::Any(Any::String(s)) => Some(s.to_string()),
            _ => None,
        })
}

/// Whether `binding` shows `peer_id` itself vouching for MLS `signature_key`.
pub fn binding_proves(
    circle_id: &str,
    peer_id: &str,
    signature_key: &[u8],
    binding: Option<&str>,
) -> bool {
    binding.is_some_and(|binding| {
        crate::identity::verify_key_package_binding(peer_id, circle_id, signature_key, binding)
    })
}

pub(crate) async fn retry_pending_approvals(state: &CircleState) {
    use yrs::{Map, ReadTxn, Transact};
    let peers: Vec<String> = {
        let Ok(txn) = state.control.try_transact() else {
            return;
        };
        txn.get_map(MLS_PENDING_KEY)
            .map(|pending| {
                pending
                    .iter(&txn)
                    .map(|(peer, _)| peer.to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    state.approval_errors.retain(|peer, _| peers.contains(peer));
    for peer in peers {
        auto_approve(peer, state.clone(), state.mls.clone()).await;
    }
}

fn record_approval_error(state: &CircleState, peer: &str, reason: String) {
    if state.approval_errors.get(peer).as_deref() != Some(&reason) {
        warn!("[member] automatic approval of {peer} failed: {reason}");
        state.approval_errors.insert(peer.to_owned(), reason);
    }
}

async fn auto_approve(peer_id_str: String, state: CircleState, mls: crate::mls::SharedMlsState) {
    use yrs::{Any, Map, Out, ReadTxn, Transact, WriteTxn};

    // One unit of work, for the reason spelled out in `api::members::approve_member`:
    // `add_member` advances the MLS epoch irreversibly, and the commit it returns
    // is the only way other devices can follow. Publishing that commit in a
    // separate transaction meant a momentarily busy control document silently
    // stranded every peer on the old epoch — silently, because each step here
    // simply returned.
    //
    // Take the MLS lock and the control-document write transaction together and
    // only then touch the group. Busy document: release both, retry, nothing has
    // happened. Both held: no await until the writes commit.
    let mut attempt: u32 = 0;
    loop {
        {
            let mut mls_locked = mls.lock().await;
            if let Ok(mut txn) = state.control.try_transact_mut() {
                // Another attempt or a manual decision may already have finished.
                let pending = txn.get_or_insert_map(MLS_PENDING_KEY);
                if pending.get(&txn, peer_id_str.as_str()).is_none() {
                    state.approval_errors.remove(&peer_id_str);
                    return;
                }
                let kp_hex = published_key_package(&txn, &peer_id_str, mls_locked.ciphersuite());
                // The coordination member list includes provisional self-entries;
                // only a leaf holding the keys this device publishes proves
                // completed admission. A leaf holding other keys is left over
                // from before the device left and entered again — readmit it.
                let published = kp_hex.as_deref().and_then(|h| hex::decode(h).ok());
                let binding = key_package_binding(&txn, &peer_id_str);
                match mls_locked.standing(&peer_id_str, published.as_deref(), |key| {
                    binding_proves(&state.circle_id, &peer_id_str, key, binding.as_deref())
                }) {
                    crate::mls::Standing::Current => {
                        pending.remove(&mut txn, peer_id_str.as_str());
                        state.approval_errors.remove(&peer_id_str);
                        return;
                    }
                    // Not admission, so the request stays: the device's next
                    // start publishes a KeyPackage that can replace the leaf.
                    crate::mls::Standing::Unproven => {
                        record_approval_error(&state, &peer_id_str, UNPROVEN_REJOIN.into());
                        return;
                    }
                    crate::mls::Standing::Absent | crate::mls::Standing::Stale => {}
                }
                let Some(kp_hex) = kp_hex else {
                    let reason =
                        if needs_update_to_join(&txn, &peer_id_str, mls_locked.ciphersuite()) {
                            NEEDS_UPDATE
                        } else {
                            "Waiting for device key package"
                        };
                    record_approval_error(&state, &peer_id_str, reason.into());
                    return;
                };
                let Ok(kp_bytes) = hex::decode(&kp_hex) else {
                    record_approval_error(
                        &state,
                        &peer_id_str,
                        "Invalid device key package encoding".into(),
                    );
                    return;
                };

                // Decide admission before touching the group. `add_member`
                // advances the epoch irreversibly and issues a Welcome to it,
                // so anything that should refuse a joiner has to refuse here.
                let presented = txn
                    .get_map(MLS_PENDING_KEY)
                    .and_then(|pending| pending.get(&txn, peer_id_str.as_str()))
                    .and_then(|v| match v {
                        Out::Any(Any::String(s)) => serde_json::from_str::<PendingEntry>(&s).ok(),
                        _ => None,
                    })
                    .and_then(|entry| entry.join_grant);
                // A circle that has disowned an identity must not readmit it,
                // including on a device minted after the fact — which is the
                // whole point, since whoever holds a stolen root key can make
                // as many devices as they like.
                if let Some(user) = distrusted_identity(
                    &txn,
                    &state.circle_id,
                    &state.admin_pubkey_hex,
                    &peer_id_str,
                ) {
                    record_approval_error(
                        &state,
                        &peer_id_str,
                        format!(
                            "User identity {} is distrusted in this circle",
                            &user[..user.len().min(16)]
                        ),
                    );
                    return;
                }

                if let Err(reason) = grant_admits(
                    &txn,
                    &state.circle_id,
                    &state.admin_pubkey_hex,
                    &peer_id_str,
                    presented.as_ref(),
                ) {
                    record_approval_error(&state, &peer_id_str, reason);
                    // Leave the request pending rather than discarding it: an
                    // admin can still approve deliberately, which is the right
                    // escape hatch for a legitimate joiner whose invite lapsed.
                    return;
                }

                let (commit_bytes, welcome_bytes, ratchet_tree_bytes) =
                    match mls_locked.admit_member(&peer_id_str, &kp_bytes) {
                        Ok(t) => t,
                        Err(error) => {
                            record_approval_error(
                                &state,
                                &peer_id_str,
                                format!("MLS admission failed: {error}"),
                            );
                            return;
                        }
                    };
                let epoch = mls_locked.current_epoch().unwrap_or(0);

                let (owner, agent_id, device_label, agents) = txn
                    .get_map(MLS_PENDING_KEY)
                    .and_then(|pending_map| pending_map.get(&txn, peer_id_str.as_str()))
                    .and_then(|v| match v {
                        Out::Any(Any::String(s)) => serde_json::from_str::<PendingEntry>(&s)
                            .ok()
                            .map(|p| (p.owner, p.agent_id, p.device_label, p.agents)),
                        _ => None,
                    })
                    .unwrap_or_default();

                let commit_entry = MlsCommitEntry {
                    epoch,
                    data_hex: hex::encode(&commit_bytes),
                    sender_peer_id: state.peer_id.clone(),
                    ratchet_tree_hex: hex::encode(&ratchet_tree_bytes),
                    group: mls_locked.group_id_hex(),
                };
                let member_entry = MemberEntry {
                    peer_id: peer_id_str.clone(),
                    owner: owner.clone(),
                    agent_id,
                    device_label,
                    agents,
                    ambient_agents: Vec::new(),
                    role: MemberRole::Member,
                    added_at: chrono::Utc::now(),
                    signature: format!("add:{peer_id_str}:member:owner:{owner}"),
                };
                // Serialize before writing anything: skipping the commit while
                // still recording the member is the divergence this guards.
                let (Ok(commit_json), Ok(member_json)) = (
                    serde_json::to_string(&commit_entry),
                    serde_json::to_string(&member_entry),
                ) else {
                    warn!(
                        "[member] MLS group advanced for {peer_id_str} but its commit could not be serialized"
                    );
                    return;
                };

                let welcomes_map = txn.get_or_insert_map(MLS_WELCOMES_KEY);
                welcomes_map.insert(
                    &mut txn,
                    peer_id_str.as_str(),
                    hex::encode(&welcome_bytes).as_str(),
                );
                let commits_arr = txn.get_or_insert_array(MLS_COMMITS_KEY);
                commits_arr.push_back(&mut txn, commit_json.as_str());
                let member_map = txn.get_or_insert_map(MEMBER_LIST_KEY);
                member_map.insert(&mut txn, peer_id_str.as_str(), member_json.as_str());
                let pending_map = txn.get_or_insert_map(MLS_PENDING_KEY);
                pending_map.remove(&mut txn, peer_id_str.as_str());
                state.approval_errors.remove(&peer_id_str);
                // Burn the nonce in the same transaction that admits, so an
                // invite cannot admit twice even under a concurrent redemption.
                if let Some(grant) = presented.as_ref() {
                    let used = txn.get_or_insert_map(INVITE_NONCES_KEY);
                    let redemption = serde_json::to_string(&InviteRedemption {
                        peer: peer_id_str.clone(),
                        at: chrono::Utc::now(),
                    })
                    .unwrap_or_default();
                    used.insert(&mut txn, grant.nonce.as_str(), redemption.as_str());
                }
                drop(txn);

                if let Err(e) = mls_locked.save(&state.circle_dir) {
                    tracing::error!(
                        "[member] approved {peer_id_str} but failed to persist the MLS group: {e}"
                    );
                }
                break;
            }
        }
        attempt += 1;
        if attempt >= APPROVAL_RETRIES {
            warn!("[member] control doc busy after retries; {peer_id_str} not approved this pass");
            return;
        }
        tokio::time::sleep(APPROVAL_BACKOFF * attempt).await;
    }

    let _ = state.events.send(crate::control::CircleEvent::MemberAdded {
        peer_id: peer_id_str,
    });
}

// ── PSK rotation helpers ──────────────────────────────────────────────────────

/// Called by the joiner when mls_welcomes[our_peer_id] arrives via P2P sync.
pub async fn consume_welcome(welcome_hex: String, mls: SharedMlsState, state: CircleState) {
    let welcome_bytes = match hex::decode(&welcome_hex) {
        Ok(b) => b,
        Err(_) => return,
    };

    // Join the MLS group and persist it. We deliberately do NOT derive an epoch
    // PSK or rotate the transport key here: the transport PSK is a stable
    // per-circle network gate, and eviction is enforced by the mls_removed
    // sync-gate (see docs/concepts/security.md). MLS membership is still tracked for
    // the sync gate and content-layer encryption.
    let mut mls_locked = mls.lock().await;
    // A device that already has a group joins again only from a Welcome it has
    // not tried yet: a removed and readmitted device keeps the group it was
    // removed from, and the admin's new Welcome is what brings it back (#260).
    // Peers resend the Welcome they hold, so one already handled is skipped.
    let current = mls_locked
        .group
        .as_ref()
        .map(|g| (g.is_active(), g.epoch()));
    if current.is_some() && mls_locked.last_welcome.as_deref() == Some(welcome_hex.as_str()) {
        return;
    }
    if current.is_none() && mls_locked.rotated_for.as_deref() == Some(welcome_hex.as_str()) {
        return;
    }
    // A group never moves back to the classical suite: a Welcome into one,
    // for a device whose group is post-quantum, is either stale or a
    // downgrade, and is never joined. A post-quantum Welcome for a device on a
    // classical group is the admin moving the Circle over, and is joined
    // whatever its epoch, since the new group starts its epochs again.
    let welcome_suite = MlsGroupManager::welcome_ciphersuite(&welcome_bytes).ok();
    let held_suite = mls_locked.ciphersuite();
    if held_suite.is_some_and(crate::mls::is_post_quantum)
        && !welcome_suite.is_some_and(crate::mls::is_post_quantum)
    {
        tracing::debug!(
            "[mls] ignoring a Welcome to a classical group: this Circle is post-quantum"
        );
        return;
    }
    let upgrade = held_suite.is_some_and(|suite| !crate::mls::is_post_quantum(suite))
        && welcome_suite.is_some_and(crate::mls::is_post_quantum);
    mls_locked.last_welcome = Some(welcome_hex.clone());
    let identity_ptr = &mls_locked.identity as *const MlsIdentity;
    let identity = unsafe { &*identity_ptr };
    // ratchet_tree_bytes is None because use_ratchet_tree_extension is enabled —
    // the ratchet tree is embedded inside the Welcome bytes.
    let joined = match mls_locked.group.as_mut() {
        None => MlsGroupManager::join_from_welcome(identity, &welcome_bytes, None),
        // Never trade a live group for an older one. A group this device was
        // removed from may look live, if it was offline for the removal and
        // never saw the commit; a Welcome to a later epoch is the admin adding
        // it back.
        Some(old) => {
            let newer_than = (old.is_active() && !upgrade).then(|| old.epoch());
            MlsGroupManager::rejoin_from_welcome(old, identity, &welcome_bytes, newer_than)
        }
    };
    let group = match joined {
        Ok(g) => g,
        Err(e) => {
            // An active member is resent the Welcome it joined with, whose
            // KeyPackage is spent; that failing is expected.
            if upgrade && format!("{e:#}").contains("NoMatchingKeyPackage") {
                // The admin moved the Circle to the post-quantum suite with a
                // KeyPackage whose private keys this device no longer holds.
                // Its leaf in the new group looks current to the admin, so ask
                // for the leaf to be swapped for a fresh KeyPackage.
                drop(mls_locked);
                if let Err(e) = request_pq_readmission(&mls, &state).await {
                    warn!("[mls] could not ask to be readmitted to the post-quantum group: {e:#}");
                }
                return;
            }
            if matches!(current, Some((true, _))) {
                tracing::debug!("[mls] ignoring a Welcome that does not apply: {e}");
            } else {
                warn!("[mls] join_from_welcome failed: {e}");
            }
            if current.is_none() && format!("{e:#}").contains("NoMatchingKeyPackage") {
                // The admin added a leaf with keys this device no longer holds:
                // the KeyPackage was spent by an earlier failed attempt, or lost
                // when the daemon restarted while the request was pending. To
                // the admin that leaf now looks current, so it never sends
                // another Welcome. New keys make the leaf stale, and the admin
                // readmits this device with them.
                if let Err(e) = replace_mls_identity(&mut mls_locked, &state).await {
                    warn!("[mls] could not replace the MLS identity: {e:#}");
                } else {
                    mls_locked.rotated_for = Some(welcome_hex);
                    info!("[mls] a Welcome for keys this device no longer holds; asked to join again with new keys");
                }
            }
            return;
        }
    };
    let _ = group.save(identity, &state.circle_dir);
    if upgrade {
        info!("[mls] this Circle moved to the post-quantum ciphersuite");
        clear_pq_retry(&state);
    }
    let rejoined = current.is_some();
    mls_locked.replace_group(group);
    record_admission(&state);
    if rejoined {
        info!("[mls] rejoined the group via a new Welcome");
    } else {
        info!("[mls] joined group via Welcome (membership tracked; transport PSK stays stable)");
    }
}

/// Give this device a new MLS identity and publish a KeyPackage and binding
/// for it, with its join request, so the admin can admit it again. Only for a
/// device without a group. The request goes back in too: once the broken
/// admission's member entry arrived, the approval observer removed it, and
/// the admin only acts on peers that are pending.
async fn replace_mls_identity(
    mls: &mut crate::mls::MlsState,
    state: &CircleState,
) -> anyhow::Result<()> {
    use yrs::Map;
    let config = config::load(&state.circle_id)?;
    let keypair = crate::crypto::keypair_from_hex(&config.keypair_proto_hex)?;
    let identity = MlsIdentity::generate(&state.peer_id)?;
    identity.save(&state.circle_dir)?;
    let packages = own_key_packages(&identity)?;
    let binding = crate::identity::sign_key_package_binding(
        &keypair,
        &state.circle_id,
        identity.signer.public(),
    )?;
    mls.identity = identity;
    let request = state.join_request.lock().unwrap().clone();
    for attempt in 0..PENDING_REMOVE_RETRIES {
        if let Ok(mut txn) = yrs::Transact::try_transact_mut(&*state.control) {
            use yrs::WriteTxn;
            for (key, kp_hex) in &packages {
                txn.get_or_insert_map(*key).insert(
                    &mut txn,
                    state.peer_id.as_str(),
                    kp_hex.as_str(),
                );
            }
            txn.get_or_insert_map(MLS_KEY_PACKAGE_BINDINGS_KEY).insert(
                &mut txn,
                state.peer_id.as_str(),
                binding.as_str(),
            );
            if let Some(request) = request.as_deref() {
                txn.get_or_insert_map(MLS_PENDING_KEY).insert(
                    &mut txn,
                    state.peer_id.as_str(),
                    request,
                );
            }
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(
            50 * (u64::from(attempt) + 1),
        ))
        .await;
    }
    anyhow::bail!("circle state busy; new KeyPackage not published")
}

/// Where this device notes the `gen` of the readmission it was last admitted
/// under: 0 for a device admitted without ever being removed.
fn admitted_gen_path(circle_dir: &std::path::Path) -> std::path::PathBuf {
    circle_dir.join("mls").join("admitted_gen")
}

fn admitted_gen(circle_dir: &std::path::Path) -> u64 {
    std::fs::read_to_string(admitted_gen_path(circle_dir))
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .unwrap_or(0)
}

/// The readmission `gen` this device holds for itself, if it is newer than the
/// one it was last admitted under: it was removed and readmitted since, whether
/// or not it ever learned of the removal.
fn readmitted_since_admission(state: &CircleState) -> Option<u64> {
    use yrs::Transact;
    let txn = state.control.try_transact().ok()?;
    let gen = crate::membership::readmission_gen(
        &txn,
        &state.circle_id,
        &state.admin_pubkey_hex,
        &state.peer_id,
    )?;
    (gen > admitted_gen(&state.circle_dir)).then_some(gen)
}

/// Note that this device was just admitted, under its current readmission.
fn record_admission(state: &CircleState) {
    use yrs::Transact;
    let gen = state
        .control
        .try_transact()
        .ok()
        .and_then(|txn| {
            crate::membership::readmission_gen(
                &txn,
                &state.circle_id,
                &state.admin_pubkey_hex,
                &state.peer_id,
            )
        })
        .unwrap_or(0);
    let path = admitted_gen_path(&state.circle_dir);
    if let Err(e) = std::fs::write(&path, gen.to_string()) {
        warn!(
            "[mls] could not record admission in {}: {e}",
            path.display()
        );
    }
}

/// Bring this device's MLS state in line with its standing.
///
/// A removed device drops the group it was removed from. It rarely sees the
/// commit that removed it: peers stop sending it commits once it is outside the
/// group, so that group keeps looking live, and a readmitted device would
/// restart as if it were still a member and never ask to join (#260).
///
/// A device readmitted since it was last admitted drops it too, for the same
/// reason, even if it was offline for the removal and only ever sees the
/// readmission; and it files its join request again, so the admin can approve
/// it. Without a group it is, as far as MLS goes, a newcomer, and joins from
/// the admin's Welcome like any other.
pub async fn settle_own_standing(state: &CircleState) {
    let readmitted = readmitted_since_admission(state);
    if !state.is_self_removed() && readmitted.is_none() {
        return;
    }
    if state.mls.lock().await.forget_group() {
        let path = state.circle_dir.join("mls").join("group.json");
        if let Err(e) = std::fs::remove_file(&path) {
            if e.kind() != std::io::ErrorKind::NotFound {
                warn!("[mls] could not delete {}: {e}", path.display());
            }
        }
        info!("[mls] dropped the group this device was removed from");
    }
    let Some(gen) = readmitted else { return };
    let Some(request) = state.join_request.lock().unwrap().clone() else {
        return;
    };
    use yrs::{Map, Transact, WriteTxn};
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return;
    };
    let pending = txn.get_or_insert_map(MLS_PENDING_KEY);
    if pending.get(&txn, state.peer_id.as_str()).is_none() {
        pending.insert(&mut txn, state.peer_id.as_str(), request.as_str());
        info!("[member] readmitted (gen {gen}); asking to join again");
    }
}

/// Called for every new MlsCommitEntry that arrives from a peer.
/// Skips commits already applied (post-commit epoch <= current), skips our own commits,
/// and does nothing if the group becomes inactive (we were removed — we'll
/// be locked out naturally when others rotate to the new PSK).
pub async fn apply_commit_entry(entry: MlsCommitEntry, mls: SharedMlsState, state: CircleState) {
    // Don't apply commits we ourselves produced.
    if entry.sender_peer_id == state.peer_id {
        return;
    }

    let commit_bytes = match hex::decode(&entry.data_hex) {
        Ok(b) => b,
        Err(_) => return,
    };

    // Apply the commit to keep our MLS group state in sync (epoch advances are
    // tracked for the sync gate and content encryption). We do NOT derive
    // an epoch PSK or rotate the transport key — the transport PSK is a stable
    // per-circle gate and eviction is the mls_removed sync-gate. See
    // docs/concepts/security.md.
    let mut mls_locked = mls.lock().await;
    // Take raw pointer to identity before the mutable group borrow.
    let identity_ptr = &mls_locked.identity as *const MlsIdentity;
    let identity = unsafe { &*identity_ptr };
    let group = match mls_locked.group.as_mut() {
        Some(g) => g,
        None => return, // not in group yet — will consume via Welcome path
    };
    // A commit of another group: one from before the Circle moved to the
    // post-quantum suite, or one this device will only reach by Welcome.
    if entry
        .group
        .as_deref()
        .is_some_and(|id| id != group.group_id_hex())
    {
        return;
    }
    let current_epoch = group.epoch();
    // Entries record the post-commit epoch. Skip if we already reached it.
    if entry.epoch <= current_epoch {
        return;
    }

    match group.apply_commit(identity, &commit_bytes) {
        Ok(()) => {
            let _ = group.save(identity, &state.circle_dir);
            info!(
                "[mls] applied Commit epoch {} → {} (membership tracked)",
                entry.epoch,
                group.epoch()
            );
            let _ = mls_locked.refresh_content_secret();
        }
        Err(e) => {
            warn!("[mls] apply_commit (epoch {}): {e}", entry.epoch);
        }
    }
}

/// The owner claim this peer publishes: the name, signed by the circle key,
/// plus — when the device can prove which user it belongs to — the device key,
/// a device-signed binding to this circle key, and the attestation chain.
///
/// A device that has not been linked to a user publishes the name alone, and
/// peers read it as unproven.
pub fn owner_claim(
    owner: &str,
    circle_id: &str,
    keypair: &libp2p_identity::Keypair,
    device: Option<&crate::identity::DeviceIdentity>,
) -> OwnerClaim {
    let sig = keypair
        .sign(format!("owner:{owner}").as_bytes())
        .map(hex::encode)
        .unwrap_or_default();
    let binding = |d: &crate::identity::DeviceIdentity| {
        // Signed with the *device* key over this circle key: the device
        // authorising the peer, not the peer claiming the device. See
        // `identity::binding_message` for why the other direction is a
        // spoof anyone in the circle can mount.
        d.device_keypair()
            .ok()
            .and_then(|dk| crate::identity::sign_binding(&dk, circle_id, keypair).ok())
    };
    let mut claim = OwnerClaim {
        owner: owner.to_string(),
        sig,
        user_pubkey_hex: None,
        device_pubkey_hex: None,
        device_binding_hex: None,
        device_binding_pq: None,
        attestation_chain: Vec::new(),
        agent_cert: None,
        roster: None,
        roster_v2: None,
        offer_key: None,
        dm_key: None,
    };
    let Some(d) = device else {
        return claim;
    };
    if d.attestation_is_valid() {
        claim.attestation_chain = d.attestation_chain.clone();
        // The public roster this device keeps, so the user's other devices
        // in the circle learn of devices added or removed (see
        // `crate::roster_sync`) and every member honours its revocations.
        claim.roster = d.public_roster();
        claim.roster_v2 = d.public_roster_v2();
    } else if d.suzent_cert_is_valid() {
        let kept = d.suzent_cert().unwrap_or_default();
        claim.agent_cert = Some(kept["cert"].clone());
        claim.roster = Some(kept["roster"].clone());
    } else {
        return claim;
    }
    claim.user_pubkey_hex = d.user_pubkey_hex.clone();
    claim.device_pubkey_hex = d.device_pubkey_hex().ok();
    claim.device_binding_hex = binding(d);
    claim.device_binding_pq = crate::identity::sign_binding_pq(d, circle_id, keypair).ok();
    claim.offer_key = crate::device_offers::OfferKey::of(d).ok();
    claim.dm_key = crate::dm::crypto::DmKey::of(d).ok();
    claim
}

/// Write `claim` under `peer_id`. `block` waits for the control doc; otherwise
/// a busy doc is skipped and `false` returned.
pub fn publish_owner_claim(
    state: &CircleState,
    peer_id: &str,
    claim: &OwnerClaim,
    block: bool,
) -> bool {
    use yrs::{Map, Transact, WriteTxn};
    let Ok(json_str) = serde_json::to_string(claim) else {
        return false;
    };
    let mut txn = if block {
        state.control.transact_mut()
    } else {
        match state.control.try_transact_mut() {
            Ok(txn) => txn,
            Err(_) => return false,
        }
    };
    let claims_map = txn.get_or_insert_map(MLS_OWNER_CLAIMS_KEY);
    claims_map.insert(&mut txn, peer_id, json_str.as_str());
    true
}

/// Re-sign and re-publish this device's owner claim in every open circle.
///
/// Needed whenever the device's user identity changes — a chain adopted from
/// another device, or dropped — since the claim is otherwise only written when
/// a circle starts. Returns the circles that were updated.
pub fn republish_owner_claims(states: &[CircleState]) -> Vec<String> {
    let device = crate::identity::DeviceIdentity::load().ok();
    let configs = crate::config::load_all().unwrap_or_default();
    let mut updated = Vec::new();
    for state in states {
        let Some(config) = configs.iter().find(|c| c.circle_id == state.circle_id) else {
            continue;
        };
        let Ok(keypair) = crate::crypto::keypair_from_hex(&config.keypair_proto_hex) else {
            continue;
        };
        if keypair.public().to_peer_id().to_string() != state.peer_id {
            continue;
        }
        let claim = owner_claim(&config.owner, &config.circle_id, &keypair, device.as_ref());
        if publish_owner_claim(state, &state.peer_id, &claim, false) {
            let _ = state.events.send(crate::control::CircleEvent::MemberAdded {
                peer_id: state.peer_id.clone(),
            });
            info!("[member] re-published owner claim in {}", state.circle_id);
            updated.push(state.circle_id.clone());
        } else {
            warn!(
                "[member] control doc busy; owner claim in {} not re-published",
                state.circle_id
            );
        }
    }
    updated
}

/// Peer ids in the circle roster, or an empty list if the control doc is busy
/// (the next sweep picks it up — never block the swarm loop on a lock).
pub fn member_peer_ids(state: &CircleState) -> Vec<PeerId> {
    use yrs::{Map, ReadTxn, Transact};

    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(member_map) = txn.get_map(MEMBER_LIST_KEY) else {
        return Vec::new();
    };
    member_map
        .iter(&txn)
        .filter_map(|(peer_id, _)| peer_id.parse::<PeerId>().ok())
        .collect()
}

/// Mark `peer`'s agent offline in presence as soon as its last connection
/// closes, so every device sees it without waiting for the heartbeat to lapse.
pub fn mark_peer_offline(state: &CircleState, peer: &str) {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let Ok(txn) = state.control.try_transact() else {
        return;
    };
    let agent_id = txn
        .get_map(MEMBER_LIST_KEY)
        .and_then(|members| members.get(&txn, peer))
        .and_then(|value| match value {
            Out::Any(Any::String(s)) => serde_json::from_str::<MemberEntry>(&s)
                .ok()
                .map(|m| m.agent_id),
            _ => None,
        });
    drop(txn);
    if let Some(agent_id) = agent_id {
        presence::write_offline(state, &agent_id);
    }
}

/// One retry budget per peer across explicit discovery and reconnect paths.
/// Use elapsed time rather than sweep numbers: repeated discovery events must
/// not create extra attempts between ticks or reset the retry schedule.
#[derive(Default)]
pub struct PeerRedials {
    attempts: HashMap<PeerId, (u32, std::time::Instant)>,
    connected_since: HashMap<PeerId, std::time::Instant>,
}

impl PeerRedials {
    pub fn allow(&mut self, peer: PeerId, now: std::time::Instant) -> bool {
        let (failures, deadline) = self.attempts.entry(peer).or_insert((0, now));
        if now < *deadline {
            return false;
        }
        *deadline = now + RECONNECT_INTERVAL * (1 << (*failures).min(RECONNECT_MAX_BACKOFF_EXP));
        *failures = failures.saturating_add(1);
        true
    }

    pub fn connected(&mut self, peer: PeerId, now: std::time::Instant) {
        self.connected_since.entry(peer).or_insert(now);
    }

    pub fn disconnected(&mut self, peer: PeerId, now: std::time::Instant) {
        // Brief successes include rejected circle handshakes and duplicate
        // relay circuits. Only a sustained connection earns a fresh budget.
        if let Some(since) = self.connected_since.remove(&peer) {
            if now.duration_since(since) >= RECONNECT_INTERVAL * 2 {
                self.attempts.remove(&peer);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::MLS_PENDING_KEY;
    use crate::state::CircleState;
    use yrs::{Map, ReadTxn, Transact, WriteTxn};

    /// A device holding a live-looking group, with its own admin-signed
    /// membership records written by `admin_key`.
    async fn device_with_group(
        dir: &std::path::Path,
        admin_key: &libp2p_identity::Keypair,
    ) -> (CircleState, crate::mls::SharedMlsState) {
        let device = MlsIdentity::generate("device").unwrap();
        let group = MlsGroupManager::create(&device).unwrap();
        group.save(&device, dir).unwrap();
        let mls = crate::mls::new_mls_state(device, Some(group));
        let state = CircleState::new(
            "circle".into(),
            "Circle".into(),
            dir.into(),
            hex::encode(admin_key.public().encode_protobuf()),
            "agent".into(),
            1,
            "device".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            mls.clone(),
        );
        *state.join_request.lock().unwrap() = Some("{\"request\":1}".into());
        (state, mls)
    }

    fn standing_record(
        state: &CircleState,
        admin_key: &libp2p_identity::Keypair,
        standing: crate::membership::Standing,
    ) {
        let mut txn = state.control.transact_mut();
        crate::membership::write(
            &mut txn,
            "circle",
            &state.admin_pubkey_hex,
            "device",
            standing,
            |msg: &[u8]| Ok(hex::encode(admin_key.sign(msg)?)),
        )
        .unwrap();
    }

    fn has_pending(state: &CircleState) -> bool {
        let txn = state.control.transact();
        txn.get_map(MLS_PENDING_KEY)
            .and_then(|m| m.get(&txn, "device"))
            .is_some()
    }

    /// A removed device drops the group it was removed from, on disk too, so
    /// that it restarts as a newcomer and asks to join again (#260).
    #[tokio::test]
    async fn a_removed_device_forgets_its_group() {
        use crate::membership::Standing;
        let dir = tempfile::tempdir().unwrap();
        let admin_key = libp2p_identity::Keypair::generate_ed25519();
        let (state, mls) = device_with_group(dir.path(), &admin_key).await;
        let group_file = dir.path().join("mls").join("group.json");

        settle_own_standing(&state).await;
        assert!(mls.lock().await.group.is_some(), "in good standing: kept");

        standing_record(&state, &admin_key, Standing::Out);
        settle_own_standing(&state).await;
        assert!(mls.lock().await.group.is_none(), "removed: dropped");
        assert!(!group_file.exists(), "and not restored on the next start");
        assert!(
            !has_pending(&state),
            "a removed device does not ask to join"
        );
    }

    /// A device offline for both its removal and its readmission sees only the
    /// readmission, and its group still looks live. Being readmitted since it
    /// was last admitted is what tells it that group is stale: it drops it and
    /// files its join request again. Once admitted, it settles (#260).
    #[tokio::test]
    async fn a_device_readmitted_while_offline_asks_to_join_again() {
        use crate::membership::Standing;
        let dir = tempfile::tempdir().unwrap();
        let admin_key = libp2p_identity::Keypair::generate_ed25519();
        let (state, mls) = device_with_group(dir.path(), &admin_key).await;
        record_admission(&state);
        standing_record(&state, &admin_key, Standing::Out);
        standing_record(&state, &admin_key, Standing::In);
        assert!(!state.is_self_removed());

        settle_own_standing(&state).await;
        assert!(
            mls.lock().await.group.is_none(),
            "the stale group is dropped"
        );
        assert!(has_pending(&state), "and the device asks to join again");

        // Admitted under this readmission: nothing more to do, even with the
        // join request still pending until the admin's approval clears it.
        let group = MlsGroupManager::create(&mls.lock().await.identity).unwrap();
        mls.lock().await.replace_group(group);
        record_admission(&state);
        settle_own_standing(&state).await;
        assert!(mls.lock().await.group.is_some(), "admitted: kept");

        // Removed and readmitted again: the same, a round later.
        standing_record(&state, &admin_key, Standing::Out);
        standing_record(&state, &admin_key, Standing::In);
        settle_own_standing(&state).await;
        assert!(mls.lock().await.group.is_none());
    }

    fn pq_test_state(
        dir: &std::path::Path,
        peer: &str,
        mls: crate::mls::SharedMlsState,
    ) -> CircleState {
        CircleState::new(
            "circle".into(),
            "Circle".into(),
            dir.into(),
            String::new(),
            "agent".into(),
            1,
            peer.into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            mls,
        )
    }

    fn put(state: &CircleState, key: &str, peer: &str, value: &str) {
        let mut txn = state.control.transact_mut();
        txn.get_or_insert_map(key).insert(&mut txn, peer, value);
    }

    fn get(state: &CircleState, key: &str, peer: &str) -> Option<String> {
        let txn = state.control.transact();
        txn.get_map(key)
            .and_then(|m| m.get(&txn, peer))
            .map(|v| v.to_string(&txn))
    }

    /// An admin and a member on a classical group, as every Circle made
    /// before the post-quantum suite is.
    async fn classical_circle(
        admin_dir: &std::path::Path,
        member_dir: &std::path::Path,
    ) -> (CircleState, CircleState) {
        use crate::mls::LEGACY_CIPHERSUITE;
        let admin = MlsIdentity::generate("admin").unwrap();
        let member = MlsIdentity::generate("member").unwrap();
        member.save(member_dir).unwrap();
        let mut group = MlsGroupManager::create_with(&admin, LEGACY_CIPHERSUITE).unwrap();
        let (_, welcome, _) = group
            .add_member(
                &admin,
                &member.generate_key_package_for(LEGACY_CIPHERSUITE).unwrap(),
            )
            .unwrap();
        let joined = MlsGroupManager::join_from_welcome(&member, &welcome, None).unwrap();
        std::fs::write(admin_dir.join("admin.key"), "test").unwrap();
        let admin_state = pq_test_state(
            admin_dir,
            "admin",
            crate::mls::new_mls_state(admin, Some(group)),
        );
        let member_state = pq_test_state(
            member_dir,
            "member",
            crate::mls::new_mls_state(member, Some(joined)),
        );
        (admin_state, member_state)
    }

    /// With nobody else to welcome, the admin moves on its own.
    #[tokio::test]
    async fn a_circle_with_only_its_admin_moves_too() {
        let dir = tempfile::tempdir().unwrap();
        let admin = MlsIdentity::generate("admin").unwrap();
        let group = MlsGroupManager::create_with(&admin, crate::mls::LEGACY_CIPHERSUITE).unwrap();
        std::fs::write(dir.path().join("admin.key"), "test").unwrap();
        let state = pq_test_state(
            dir.path(),
            "admin",
            crate::mls::new_mls_state(admin, Some(group)),
        );
        assert_eq!(
            pq_status(&state).await,
            PqStatus::Classical {
                waiting_for: vec![]
            }
        );
        pq_upgrade_tick(&state).await;
        assert_eq!(pq_status(&state).await, PqStatus::PostQuantum);
        assert!(get(&state, MLS_WELCOMES_KEY, "admin").is_none());
    }

    /// A classical Circle moves to the post-quantum suite once every member
    /// has published a post-quantum KeyPackage, and never moves back.
    #[tokio::test]
    async fn a_classical_circle_moves_to_the_post_quantum_suite() {
        use crate::control::MLS_PQ_KEY_PACKAGES_KEY;
        let (a, m) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (admin, member) = classical_circle(a.path(), m.path()).await;
        let old_welcome = {
            // A Welcome into a classical group, to try a downgrade with later.
            let other = MlsIdentity::generate("member").unwrap();
            let mut g =
                MlsGroupManager::create_with(&other, crate::mls::LEGACY_CIPHERSUITE).unwrap();
            let kp = member
                .mls
                .lock()
                .await
                .identity
                .generate_key_package_for(crate::mls::LEGACY_CIPHERSUITE)
                .unwrap();
            hex::encode(g.add_member(&other, &kp).unwrap().1)
        };

        assert_eq!(
            pq_status(&admin).await,
            PqStatus::Classical {
                waiting_for: vec!["member".into()]
            },
            "waits for a member that runs an older enoxian"
        );
        pq_upgrade_tick(&admin).await;
        assert_eq!(
            pq_status(&admin).await,
            PqStatus::Classical {
                waiting_for: vec!["member".into()]
            }
        );

        // A KeyPackage under the member's id that someone else made is not
        // enough: it must carry the key the member's leaf holds.
        let impostor = MlsIdentity::generate("member").unwrap();
        put(
            &admin,
            MLS_PQ_KEY_PACKAGES_KEY,
            "member",
            &hex::encode(impostor.generate_key_package().unwrap()),
        );
        pq_upgrade_tick(&admin).await;
        assert!(matches!(
            pq_status(&admin).await,
            PqStatus::Classical { .. }
        ));

        let kp = member
            .mls
            .lock()
            .await
            .identity
            .generate_key_package()
            .unwrap();
        put(&admin, MLS_PQ_KEY_PACKAGES_KEY, "member", &hex::encode(kp));
        pq_upgrade_tick(&admin).await;
        assert_eq!(pq_status(&admin).await, PqStatus::PostQuantum);

        let welcome = get(&admin, MLS_WELCOMES_KEY, "member").unwrap();
        consume_welcome(welcome, member.mls.clone(), member.clone()).await;
        assert_eq!(pq_status(&member).await, PqStatus::PostQuantum);
        let secret = |s: &CircleState| {
            let s = s.clone();
            async move {
                s.mls
                    .lock()
                    .await
                    .refresh_content_secret()
                    .unwrap()
                    .unwrap()
            }
        };
        assert_eq!(
            secret(&admin).await,
            secret(&member).await,
            "the same content keys"
        );

        // Never back to a classical group.
        consume_welcome(old_welcome, member.mls.clone(), member.clone()).await;
        assert_eq!(pq_status(&member).await, PqStatus::PostQuantum);
        assert_eq!(secret(&admin).await, secret(&member).await);
    }

    /// A member that lost the private keys of the KeyPackage the admin moved
    /// it with asks again with a fresh one, and the admin swaps its leaf.
    #[tokio::test]
    async fn a_member_that_cannot_open_the_upgrade_welcome_is_readmitted() {
        use crate::control::{MLS_PQ_KEY_PACKAGES_KEY, MLS_PQ_RETRY_KEY};
        let (a, m) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let (admin, member) = classical_circle(a.path(), m.path()).await;
        // Made by a copy of the member's identity, so the member's own
        // storage never held its private keys.
        let copy = MlsIdentity::load_or_generate(m.path(), "member").unwrap();
        put(
            &admin,
            MLS_PQ_KEY_PACKAGES_KEY,
            "member",
            &hex::encode(copy.generate_key_package().unwrap()),
        );
        pq_upgrade_tick(&admin).await;
        assert_eq!(pq_status(&admin).await, PqStatus::PostQuantum);

        let welcome = get(&admin, MLS_WELCOMES_KEY, "member").unwrap();
        consume_welcome(welcome.clone(), member.mls.clone(), member.clone()).await;
        assert!(
            matches!(pq_status(&member).await, PqStatus::Classical { .. }),
            "could not open it"
        );
        let retry = get(&member, MLS_PQ_RETRY_KEY, "member").expect("asks to be readmitted");
        // Resent, the same Welcome asks nothing more.
        consume_welcome(welcome, member.mls.clone(), member.clone()).await;

        // What the bootstrap stream carries to the admin.
        let fresh = get(&member, MLS_PQ_KEY_PACKAGES_KEY, "member").unwrap();
        put(&admin, MLS_PQ_KEY_PACKAGES_KEY, "member", &fresh);
        put(&admin, MLS_PQ_RETRY_KEY, "member", &retry);
        pq_upgrade_tick(&admin).await;
        assert_eq!(get(&admin, MLS_PQ_RETRY_KEY, "member"), None, "served");

        let welcome = get(&admin, MLS_WELCOMES_KEY, "member").unwrap();
        consume_welcome(welcome, member.mls.clone(), member.clone()).await;
        assert_eq!(pq_status(&member).await, PqStatus::PostQuantum);
        assert_eq!(
            admin.mls.lock().await.refresh_content_secret().unwrap(),
            member.mls.lock().await.refresh_content_secret().unwrap()
        );
    }

    /// A device may still hold the group it was removed from, if it never
    /// learned of the removal before the admin added it back. The new Welcome
    /// has to replace that group, whether the device processed the removing
    /// commit (the group is inactive) or not (it still looks live, at an older
    /// epoch). Resending the Welcome
    /// it first joined with must change nothing (#260).
    #[tokio::test]
    async fn a_new_welcome_brings_a_removed_device_back_into_the_group() {
        for saw_removal in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let admin = MlsIdentity::generate("admin").unwrap();
            let mut group = MlsGroupManager::create(&admin).unwrap();
            let device = MlsIdentity::generate("device").unwrap();
            let (_, first, _) = group
                .add_member(&admin, &device.generate_key_package().unwrap())
                .unwrap();
            let mls = crate::mls::new_mls_state(device, None);
            let state = CircleState::new(
                "circle".into(),
                "Circle".into(),
                dir.path().into(),
                String::new(),
                "agent".into(),
                1,
                "device".into(),
                crate::config::JoinPolicy::Manual,
                "owner".into(),
                mls.clone(),
            );
            consume_welcome(hex::encode(&first), mls.clone(), state.clone()).await;
            assert!(mls.lock().await.group.is_some(), "joined");

            // After a restart nothing records which Welcome was handled, and
            // peers resend the one this device joined with. Its KeyPackage is
            // spent, so the attempt fails and must leave the group as it was.
            mls.lock().await.last_welcome = None;
            let joined_epoch = mls.lock().await.current_epoch();
            consume_welcome(hex::encode(&first), mls.clone(), state.clone()).await;
            {
                let locked = mls.lock().await;
                let group = locked.group.as_ref().unwrap();
                assert!(group.is_active());
                assert_eq!(Some(group.epoch()), joined_epoch);
                group
                    .content_secret(&locked.identity)
                    .expect("the group still works after a failed rejoin");
            }

            let leaf = group.leaf_index_for_peer("device").unwrap();
            let removal = group.remove_member(&admin, leaf).unwrap();
            if saw_removal {
                let mut locked = mls.lock().await;
                let locked = &mut *locked;
                let _ = locked
                    .group
                    .as_mut()
                    .unwrap()
                    .apply_commit(&locked.identity, &removal);
                assert!(!locked.group.as_ref().unwrap().is_active());
            }
            let stale_epoch = mls.lock().await.current_epoch();

            consume_welcome(hex::encode(&first), mls.clone(), state.clone()).await;
            assert_eq!(mls.lock().await.current_epoch(), stale_epoch);

            let key_package = mls.lock().await.identity.generate_key_package().unwrap();
            let (_, second, _) = group.add_member(&admin, &key_package).unwrap();
            consume_welcome(hex::encode(&second), mls.clone(), state.clone()).await;

            let locked = mls.lock().await;
            let rejoined = locked.group.as_ref().unwrap();
            assert!(rejoined.is_active(), "saw_removal={saw_removal}");
            assert_eq!(rejoined.epoch(), group.epoch(), "saw_removal={saw_removal}");
        }
    }

    #[test]
    fn discovery_and_sweeps_share_backoff_despite_brief_transport_success() {
        let peer = PeerId::random();
        let start = std::time::Instant::now();
        let mut retries = PeerRedials::default();
        let mut attempts = Vec::new();
        // A discovery arrives every second, with a periodic sweep too. Each
        // transport opens successfully then fails its handshake immediately.
        for second in 0..=1200 {
            let now = start + std::time::Duration::from_secs(second);
            if retries.allow(peer, now) {
                attempts.push(second);
                retries.connected(peer, now);
                retries.disconnected(peer, now + std::time::Duration::from_millis(100));
            }
            if second % 30 == 0 {
                assert!(
                    !retries.allow(peer, now),
                    "sweep must not bypass discovery's deadline"
                );
            }
        }
        assert_eq!(attempts, vec![0, 30, 90, 210, 450, 930]);
    }

    #[test]
    fn retry_deadlines_are_per_peer_and_relative_to_the_last_attempt() {
        let mut retries = PeerRedials::default();
        let start = std::time::Instant::now();
        let a = PeerId::random();
        let b = PeerId::random();
        assert!(retries.allow(a, start));
        assert!(!retries.allow(a, start + std::time::Duration::from_secs(29)));
        assert!(retries.allow(b, start + std::time::Duration::from_secs(29)));
        assert!(retries.allow(a, start + std::time::Duration::from_secs(30)));
        assert!(!retries.allow(a, start + std::time::Duration::from_secs(60)));
    }

    #[test]
    fn sustained_connection_resets_backoff_only_after_last_connection_closes() {
        let mut retries = PeerRedials::default();
        let peer = PeerId::random();
        let start = std::time::Instant::now();
        assert!(retries.allow(peer, start));
        assert!(retries.allow(peer, start + std::time::Duration::from_secs(30)));
        retries.connected(peer, start + std::time::Duration::from_secs(31));
        // An additional connection must not reset the original uptime.
        retries.connected(peer, start + std::time::Duration::from_secs(80));
        retries.disconnected(peer, start + std::time::Duration::from_secs(91));
        assert!(retries.allow(peer, start + std::time::Duration::from_secs(91)));
        assert!(retries.allow(peer, start + std::time::Duration::from_secs(121)));
    }

    fn test_state() -> CircleState {
        CircleState::new(
            "circle".into(),
            "Circle".into(),
            std::path::PathBuf::new(),
            String::new(),
            "agent".into(),
            1,
            "peer-local".into(),
            crate::config::JoinPolicy::Manual,
            "owner".into(),
            crate::mls::new_mls_state(
                crate::mls::MlsIdentity::generate("peer-local").unwrap(),
                None,
            ),
        )
    }

    fn seed_pending(state: &CircleState, peer: &str) {
        let mut txn = state.control.try_transact_mut().unwrap();
        let pending = txn.get_or_insert_map(MLS_PENDING_KEY);
        pending.insert(&mut txn, peer, "{}");
    }

    fn is_pending(state: &CircleState, peer: &str) -> bool {
        let txn = state.control.try_transact().unwrap();
        txn.get_map(MLS_PENDING_KEY)
            .and_then(|pending| pending.get(&txn, peer))
            .is_some()
    }

    async fn automatic_state() -> (CircleState, tempfile::TempDir) {
        let mut state = test_state();
        let dir = tempfile::tempdir().unwrap();
        state.circle_dir = dir.path().to_path_buf();
        state.join_policy = crate::config::JoinPolicy::Auto;
        let identity = crate::mls::MlsIdentity::generate("peer-local").unwrap();
        let group = crate::mls::MlsGroupManager::create(&identity).unwrap();
        state.mls = crate::mls::new_mls_state(identity, Some(group));
        (state, dir)
    }

    fn seed_valid_request(state: &CircleState, peer: &str) -> crate::control::JoinGrant {
        let issuer = libp2p_identity::Keypair::generate_ed25519();
        let expires_at = chrono::Utc::now() + chrono::Duration::hours(1);
        let grant = crate::invite::sign_grant(
            &state.circle_id,
            &hex::encode(issuer.to_protobuf_encoding().unwrap()),
            expires_at,
        )
        .unwrap();
        let grant = crate::control::JoinGrant {
            inviter_pubkey_hex: grant.inviter_pubkey_hex,
            nonce: grant.nonce,
            sig: grant.sig,
            expires_at,
        };
        {
            let mut txn = state.control.transact_mut();
            let members = txn.get_or_insert_map(MEMBER_LIST_KEY);
            members.insert(&mut txn, issuer.public().to_peer_id().to_string(), "{}");
        }
        seed_request_with(state, peer, &grant);
        grant
    }

    fn seed_request_with(state: &CircleState, peer: &str, grant: &crate::control::JoinGrant) {
        let entry = PendingEntry {
            peer_id: peer.into(),
            owner: "owner".into(),
            agent_id: peer.into(),
            device_label: String::new(),
            agents: vec![],
            owner_sig: String::new(),
            requested_at: chrono::Utc::now(),
            join_grant: Some(grant.clone()),
        };
        let mut txn = state.control.transact_mut();
        let pending = txn.get_or_insert_map(MLS_PENDING_KEY);
        pending.insert(&mut txn, peer, serde_json::to_string(&entry).unwrap());
    }

    #[tokio::test]
    async fn automatic_sweep_retries_restored_request_when_key_package_arrives() {
        let (state, _dir) = automatic_state().await;
        let peer = "peer-joiner";
        seed_valid_request(&state, peer);
        retry_pending_approvals(&state).await;
        assert!(is_pending(&state, peer));
        assert!(state.approval_errors.contains_key(peer));
        let identity = crate::mls::MlsIdentity::generate(peer).unwrap();
        {
            let mut txn = state.control.transact_mut();
            let packages = txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY);
            packages.insert(
                &mut txn,
                peer,
                hex::encode(identity.generate_key_package().unwrap()),
            );
        }
        retry_pending_approvals(&state).await;
        assert!(!is_pending(&state, peer));
        assert!(!state.approval_errors.contains_key(peer));
        assert_eq!(state.mls.lock().await.current_epoch(), Some(1));
        // A stale request after admission must not consume its grant again or
        // issue another add commit, even if the member list is incomplete.
        seed_pending(&state, peer);
        retry_pending_approvals(&state).await;
        assert!(!is_pending(&state, peer));
        assert_eq!(state.mls.lock().await.current_epoch(), Some(1));
    }

    /// The review case: a genuine rejoin whose KeyPackage time ties with its
    /// admission. The sweep must not take that for admission and drop the
    /// request, or the device waits forever for a Welcome.
    #[tokio::test]
    async fn automatic_sweep_keeps_a_rejoin_it_cannot_prove_and_admits_the_next_key() {
        let (state, _dir) = automatic_state().await;
        let peer_key = libp2p_identity::Keypair::generate_ed25519();
        let peer = peer_key.public().to_peer_id().to_string();
        // One fixed time for the tie, so it holds across a second boundary.
        let tie = crate::mls::identity::unix_now().unwrap() - 3600;
        let publish = |identity: &crate::mls::MlsIdentity, not_before: u64| {
            let kp = identity
                .generate_key_package_valid_from(not_before)
                .unwrap();
            let binding = crate::identity::sign_key_package_binding(
                &peer_key,
                &state.circle_id,
                identity.signer.public(),
            )
            .unwrap();
            let mut txn = state.control.transact_mut();
            let packages = txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY);
            packages.insert(&mut txn, peer.as_str(), hex::encode(kp));
            let bindings = txn.get_or_insert_map(MLS_KEY_PACKAGE_BINDINGS_KEY);
            bindings.insert(&mut txn, peer.as_str(), binding);
        };

        publish(&crate::mls::MlsIdentity::generate(&peer).unwrap(), tie);
        seed_valid_request(&state, &peer);
        retry_pending_approvals(&state).await;
        assert!(!is_pending(&state, &peer));
        let admitted = state.mls.lock().await.current_epoch();

        let rejoined = crate::mls::MlsIdentity::generate(&peer).unwrap();
        publish(&rejoined, tie);
        seed_valid_request(&state, &peer);
        retry_pending_approvals(&state).await;
        assert!(is_pending(&state, &peer), "the request is kept");
        assert!(state
            .approval_errors
            .get(&peer)
            .unwrap()
            .contains("restart it"));
        assert_eq!(state.mls.lock().await.current_epoch(), admitted);

        // The device restarts and publishes a later KeyPackage.
        publish(&rejoined, tie + 3600);
        retry_pending_approvals(&state).await;
        assert!(!is_pending(&state, &peer));
        assert!(state.mls.lock().await.current_epoch() > admitted);
    }

    /// The device an invite admitted can present it again with new keys —
    /// after leaving and entering again, or when its Welcome could not be
    /// opened — and is admitted; any other device presenting it is refused.
    #[tokio::test]
    async fn a_redeemed_invite_readmits_its_own_device_only() {
        let (state, _dir) = automatic_state().await;
        let peer_key = libp2p_identity::Keypair::generate_ed25519();
        let peer = peer_key.public().to_peer_id().to_string();
        let publish = |who: &str,
                       key: &libp2p_identity::Keypair,
                       identity: &crate::mls::MlsIdentity,
                       kp: Vec<u8>| {
            let binding = crate::identity::sign_key_package_binding(
                key,
                &state.circle_id,
                identity.signer.public(),
            )
            .unwrap();
            let mut txn = state.control.transact_mut();
            let packages = txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY);
            packages.insert(&mut txn, who, hex::encode(kp));
            let bindings = txn.get_or_insert_map(MLS_KEY_PACKAGE_BINDINGS_KEY);
            bindings.insert(&mut txn, who, binding);
        };

        let first = crate::mls::MlsIdentity::generate(&peer).unwrap();
        publish(
            &peer,
            &peer_key,
            &first,
            first.generate_key_package_from(7200).unwrap(),
        );
        let grant = seed_valid_request(&state, &peer);
        retry_pending_approvals(&state).await;
        assert!(!is_pending(&state, &peer));
        let admitted = state.mls.lock().await.current_epoch();

        // Back with new keys and the same invite.
        let again = crate::mls::MlsIdentity::generate(&peer).unwrap();
        publish(
            &peer,
            &peer_key,
            &again,
            again.generate_key_package().unwrap(),
        );
        seed_request_with(&state, &peer, &grant);
        retry_pending_approvals(&state).await;
        assert!(
            !is_pending(&state, &peer),
            "its own invite readmits it: {:?}",
            state.approval_errors.get(&peer).map(|e| e.clone())
        );
        assert!(state.mls.lock().await.current_epoch() > admitted);

        // Someone else with that invite.
        let other_key = libp2p_identity::Keypair::generate_ed25519();
        let other = other_key.public().to_peer_id().to_string();
        let theirs = crate::mls::MlsIdentity::generate(&other).unwrap();
        publish(
            &other,
            &other_key,
            &theirs,
            theirs.generate_key_package().unwrap(),
        );
        seed_request_with(&state, &other, &grant);
        retry_pending_approvals(&state).await;
        assert!(is_pending(&state, &other));
        assert!(state
            .approval_errors
            .get(&other)
            .unwrap()
            .contains("already redeemed"));
    }

    #[tokio::test]
    async fn automatic_sweep_keeps_mls_failure_pending_despite_provisional_member() {
        let (state, _dir) = automatic_state().await;
        let peer = "peer-joiner";
        seed_valid_request(&state, peer);
        {
            let mut txn = state.control.transact_mut();
            let members = txn.get_or_insert_map(MEMBER_LIST_KEY);
            members.insert(&mut txn, peer, "{}");
            let packages = txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY);
            packages.insert(&mut txn, peer, hex::encode(b"invalid MLS key package"));
        }
        retry_pending_approvals(&state).await;
        assert!(is_pending(&state, peer));
        assert!(state
            .approval_errors
            .get(peer)
            .unwrap()
            .contains("MLS admission failed"));
        assert_eq!(state.mls.lock().await.current_epoch(), Some(0));
    }

    #[tokio::test]
    async fn automatic_sweep_does_not_admit_without_valid_invite() {
        let (state, _dir) = automatic_state().await;
        let peer = "peer-joiner";
        seed_pending(&state, peer);
        {
            let identity = crate::mls::MlsIdentity::generate(peer).unwrap();
            let mut txn = state.control.transact_mut();
            let packages = txn.get_or_insert_map(crate::control::MLS_PQ_KEY_PACKAGES_KEY);
            packages.insert(
                &mut txn,
                peer,
                hex::encode(identity.generate_key_package().unwrap()),
            );
        }
        retry_pending_approvals(&state).await;
        assert!(is_pending(&state, peer));
        assert_eq!(
            state.approval_errors.get(peer).unwrap().value(),
            "no invite grant presented"
        );
        assert_eq!(state.mls.lock().await.current_epoch(), Some(0));
    }

    /// Regression: a joining device writes a provisional self-signed member
    /// entry for itself, so the admin's approval arrives as an update to an
    /// existing key rather than an insert. Matching only `Inserted` meant the
    /// approval was never noticed and every fresh join left a permanent
    /// "awaiting approval" that synced back to the admin.
    #[test]
    fn approval_is_recognised_whether_inserted_or_updated() {
        use yrs::types::EntryChange;
        use yrs::{Any, Out};

        let value = || Out::Any(Any::String("{}".into()));

        assert!(
            approval_clears_pending(&EntryChange::Inserted(value())),
            "a first-time write of our member entry is an approval"
        );
        assert!(
            approval_clears_pending(&EntryChange::Updated(value(), value())),
            "an approval landing on our provisional self-written entry still counts"
        );
        assert!(
            !approval_clears_pending(&EntryChange::Removed(value())),
            "removal from the member list is not an approval"
        );
    }

    /// Regression: clearing a pending entry is spawned from inside a Yjs
    /// observer, which runs while the triggering transaction still holds the
    /// control doc. A single `try_transact_mut` loses that race essentially
    /// every time, which left an approved peer showing as "awaiting approval"
    /// in the UI forever. The removal must outlive the contention.
    #[tokio::test]
    async fn pending_entry_removal_outlives_contention() {
        let state = test_state();
        let peer = "12D3KooWtest";
        seed_pending(&state, peer);

        let task = {
            let s = state.clone();
            let peer = peer.to_string();
            tokio::spawn(async move { remove_pending_entry(&s, &peer, "test").await })
        };

        // Hold the control doc while the removal is already running, the way
        // the observer's own transaction does.
        {
            let _held = state.control.try_transact_mut().unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(150)).await;
        }

        task.await.unwrap();
        assert!(
            !is_pending(&state, peer),
            "pending entry must be cleared once the control doc frees up"
        );
    }
}

#[cfg(test)]
mod owner_claim_tests {
    use super::owner_claim;
    use crate::identity::{DeviceIdentity, UserIdentity};

    /// What makes vouching useful: once a device adopts a chain, the claim it
    /// publishes proves the voucher's user key — no restart, no recovery phrase.
    #[test]
    fn a_vouched_device_publishes_a_claim_that_proves_the_user() {
        let (user, _) = UserIdentity::generate("suzy".into()).unwrap();
        let mut suzent = DeviceIdentity::generate("suzent".into());
        let pk = suzent.device_pubkey_hex().unwrap();
        suzent.user_handle = Some("suzy".into());
        suzent.user_pubkey_hex = Some(user.pubkey_hex().unwrap());
        suzent.attestation_chain = vec![crate::identity::ChainLink {
            signer_pubkey_hex: user.pubkey_hex().unwrap(),
            subject_pubkey_hex: pk.clone(),
            sig: user.attest_device(&pk).unwrap(),
            subject_pq_key: None,
            pq_sig: None,
        }];

        let mut enox = DeviceIdentity::generate("enox".into());
        let circle = "circle-1";
        let circle_key = enox.derive_circle_keypair(circle).unwrap();
        let peer = circle_key.public().to_peer_id().to_string();

        let before = owner_claim("suzy", circle, &circle_key, Some(&enox));
        assert_eq!(before.verified_user(&peer, circle), None);

        let chain = suzent.attest(&enox.device_pubkey_hex().unwrap()).unwrap();
        enox.adopt_chain("suzy".into(), user.pubkey_hex().unwrap(), chain)
            .unwrap();
        let after = owner_claim("suzy", circle, &circle_key, Some(&enox));
        assert_eq!(
            after.verified_user(&peer, circle),
            Some(user.pubkey_hex().unwrap())
        );
    }
}
