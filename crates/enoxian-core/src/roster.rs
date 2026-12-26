//! The user's device roster (suzent-identity spec §4), kept on this device.
//!
//! The roster is the one list of the identity's devices, whichever program
//! added or removed them: Suzent and enoxian sign it the same way, with the
//! edits in `suzent_identity::roster_edit`. A chain only shows who vouched
//! for a key; the roster says which keys are in, what each may do, and which
//! are revoked.
//!
//! Rosters reach this device in a pairing reply, from Suzent on the same
//! computer, and in the owner claims of every circle. Each one is taken in
//! by [`DeviceIdentity::take_roster`]:
//!
//! - a newer roster from a signer this device trusts replaces the kept one;
//! - two rosters that forked are merged and signed here, when this device may
//!   link;
//! - a device with a valid chain that no roster lists yet (one linked before
//!   rosters, by an older `enox link`) is added to it, since the chain already
//!   shows the user vouched for it;
//! - a roster that drops this device means it was removed: it leaves the
//!   identity and keeps that roster in `identity.removed.json` to say so.
//!
//! A signer is trusted when the kept roster lets it sign, or when it is not
//! in the kept roster at all but its chain holds and passes through no
//! restricted or revoked device there. Without the second rule a device added
//! on another computer could never be heard from here; the restriction stops
//! a `chat` or `read` device from minting itself a full key.

use anyhow::{bail, Context, Result};
use serde_json::Value;
use suzent_identity::roster_edit;

use crate::identity::{same_key, ChainLink, DeviceIdentity};

/// What taking in a roster did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Taken {
    /// It said nothing new, or came from a signer this device does not trust.
    Kept,
    /// It replaced the kept roster.
    Adopted,
    /// This device signed a new roster that keeps both.
    Merged,
    /// It removed this device, which left the identity.
    Removed,
}

impl Taken {
    pub fn changed(self) -> bool {
        self != Taken::Kept
    }
}

/// Unix seconds now, with a fraction, as roster timestamps are written.
pub fn now() -> f64 {
    chrono::Utc::now().timestamp_micros() as f64 / 1e6
}

fn removed_path() -> Result<std::path::PathBuf> {
    Ok(crate::config::enoxian_dir()?.join("identity.removed.json"))
}

/// The roster that removed this device, until it joins an identity again.
pub fn removed() -> Option<Value> {
    serde_json::from_str(&std::fs::read_to_string(removed_path().ok()?).ok()?).ok()
}

fn dismiss_removed() {
    if let Ok(path) = removed_path() {
        let _ = std::fs::remove_file(path);
    }
}

fn key(value: &Value) -> String {
    suzent_identity::keys::canonical(value.as_str().unwrap_or_default()).unwrap_or_default()
}

fn chain_of(entry: &Value) -> Vec<suzent_identity::ChainLink> {
    serde_json::from_value(entry["chain"].clone()).unwrap_or_default()
}

/// Whether `body` is a version 2 roster (suzent-identity spec §11.7).
pub fn is_v2(body: &Value) -> bool {
    body.get("user_pq_key").is_some_and(Value::is_string)
}

fn verify_any(signed: &Value) -> Result<Value, suzent_identity::RosterError> {
    suzent_identity::verify_any_roster(signed, None, None)
}

fn revoked(body: &Value) -> Vec<String> {
    body["revoked"]
        .as_array()
        .into_iter()
        .flatten()
        .map(key)
        .collect()
}

fn listed(body: &Value, device_key: &str) -> Option<Value> {
    suzent_identity::device(body, device_key).cloned()
}

/// Whether `body` lists `device_key` and has not revoked it.
/// The ML-DSA key a post-quantum roster lists for `device_key`, if any.
pub fn listed_pq_key(body: &Value, device_key: &str) -> Option<String> {
    if !is_v2(body) {
        return None;
    }
    suzent_identity::device_pq_key(&chain_of(&listed(body, device_key)?)).map(str::to_string)
}

pub fn lists_device(body: &Value, device_key: &str) -> bool {
    listed(body, device_key).is_some() && !revoked(body).contains(&key(&device_key.into()))
}

fn may_sign(body: &Value, signer: &str) -> bool {
    same_key(body["user_key"].as_str().unwrap_or_default(), signer)
        || listed(body, signer).is_some_and(|d| d["can_link"] == Value::Bool(true))
}

/// Whether `chain` holds under `body` and passes through no device that
/// `body` lists as unable to link.
fn chain_respects(body: &Value, device_key: &str, chain: &[suzent_identity::ChainLink]) -> bool {
    let user = body["user_key"].as_str().unwrap_or_default();
    suzent_identity::verify_chain(user, device_key, chain, &revoked(body))
        && chain[1..].iter().all(|link| {
            listed(body, &link.signer_pubkey_hex).is_none_or(|d| d["can_link"] == Value::Bool(true))
        })
}

/// Whether `body`, the roster this device keeps, lets `signer` change it,
/// given the roster `theirs` it signed.
///
/// A signer `body` does not list is heard only when the user key itself
/// vouched for it (a device set up with the 24 words): the preset in its own
/// roster is its own word, so a `chat` device another device linked could
/// otherwise list itself as `full` here. It is heard once a device `body`
/// trusts lists it (spec §4.4).
fn trusted(body: &Value, theirs: &Value, signer: &str) -> bool {
    if may_sign(body, signer) {
        return true;
    }
    if listed(body, signer).is_some() || revoked(body).contains(&key(&Value::from(signer))) {
        return false;
    }
    listed(theirs, signer).is_some_and(|entry| {
        let chain = chain_of(&entry);
        entry["can_link"] == Value::Bool(true)
            && chain.len() == 1
            && chain_respects(body, signer, &chain)
    })
}

impl DeviceIdentity {
    /// The signed roster this device keeps, if it still verifies.
    pub fn roster(&self) -> Option<Value> {
        let signed: Value = serde_json::from_str(self.roster_json.as_deref()?).ok()?;
        verify_any(&signed).ok()?;
        Some(signed)
    }

    /// The body of [`DeviceIdentity::roster`].
    pub fn roster_body(&self) -> Option<Value> {
        self.roster().map(|signed| signed["body"].clone())
    }

    /// This device's own entry in the roster.
    pub fn roster_entry(&self) -> Option<Value> {
        listed(&self.roster_body()?, &self.device_pubkey_hex().ok()?)
    }

    /// The roster entry of the device this one stands for: its own, or,
    /// for a daemon Suzent on this computer certifies, that Suzent device's.
    /// Such a daemon is a program on a listed device, not a device itself,
    /// so it never enters the roster; for which device it is, what it may
    /// do and which offers are its own, it goes by its issuer. Signing the
    /// roster still takes an entry of its own ([`Self::roster_refusal`]).
    pub fn standing_entry(&self) -> Option<Value> {
        if let Some(own) = self.roster_entry() {
            return Some(own);
        }
        if !self.suzent_cert_is_valid() {
            return None;
        }
        let issuer = self.suzent_cert()?["cert"]["body"]["issuer"]
            .as_str()?
            .to_string();
        let body = self.roster_body()?;
        if !lists_device(&body, &issuer) {
            return None;
        }
        listed(&body, &issuer)
    }

    /// The device key of [`Self::standing_entry`].
    pub fn standing_key(&self) -> Option<String> {
        self.standing_entry()?["device_key"]
            .as_str()
            .map(str::to_string)
    }

    pub(crate) fn forget_roster(&mut self) {
        self.roster_json = None;
        self.roster_sync_key = None;
    }

    fn keep_roster(&mut self, signed: &Value) {
        if let Some(sync_key) = signed["body"]["sync_key"].as_str() {
            self.roster_sync_key = Some(sync_key.to_string());
        }
        self.roster_json = Some(signed.to_string());
    }

    /// Why this device may not sign a roster, if it may not.
    pub fn roster_refusal(&self) -> Option<String> {
        match self.roster_entry() {
            None => Some("this device is not in the identity's roster".into()),
            Some(entry) if entry["can_link"] != Value::Bool(true) => {
                Some("this device may not change the identity's devices".into())
            }
            Some(entry)
                if self.roster_body().is_some_and(|b| is_v2(&b))
                    && suzent_identity::device_pq_key(&chain_of(&entry))
                        != self.device_pq_public().ok().as_deref() =>
            {
                Some(
                    "the identity's roster is post-quantum and does not list this \
                     device's post-quantum key yet — Suzent signs it in once it hears it"
                        .into(),
                )
            }
            Some(_) => None,
        }
    }

    /// `body` signed by this device, with the kept `sync_key` put back.
    fn sign_roster(&self, mut body: Value) -> Result<Value> {
        if body.get("sync_key").is_none_or(Value::is_null) {
            if let Some(sync_key) = &self.roster_sync_key {
                body["sync_key"] = Value::from(sync_key.clone());
            }
        }
        let keypair = self.device_keypair()?;
        let me = self.device_pubkey_hex()?;
        let signed = if is_v2(&body) {
            let pq = self.device_pq_key()?;
            roster_edit::sign_v2(
                body,
                &me,
                |m| keypair.sign(m),
                |m| Ok(suzent_identity::pq::pq_sign(&pq, m)),
            )
        } else {
            roster_edit::sign(body, &me, |m| keypair.sign(m))
        }
        .map_err(|e| anyhow::anyhow!("signing the roster failed: {e}"))?;
        verify_any(&signed)
            .map_err(|e| anyhow::anyhow!("the roster signed here does not verify: {e}"))?;
        Ok(signed)
    }

    fn own_entry(&self, now: f64) -> Result<Value> {
        let chain: Vec<suzent_identity::ChainLink> =
            serde_json::from_value(serde_json::to_value(&self.attestation_chain)?)?;
        roster_edit::device_entry(
            &self.device_pubkey_hex()?,
            &self.device_label,
            "full",
            true,
            &chain,
            now,
            None,
        )
        .map_err(|e| anyhow::anyhow!("{e}"))
    }

    /// Start a roster listing this device alone, signed by it, when it has a
    /// valid chain and no roster yet. Rosters that started apart on two
    /// devices merge when they meet.
    pub fn start_roster(&mut self, now: f64) -> Result<bool> {
        if self.roster().is_some() || !self.attestation_is_valid() {
            return Ok(false);
        }
        let user = self.user_pubkey_hex.clone().context("no user")?;
        let name: String = self
            .user_handle
            .as_deref()
            .unwrap_or(&self.device_label)
            .chars()
            .take(64)
            .collect();
        let body = serde_json::json!({
            "user_key": suzent_identity::keys::canonical(&user).map_err(|e| anyhow::anyhow!("{e}"))?,
            "version": 1,
            "issued_at": now,
            "profile": {"name": if name.trim().is_empty() { "me".into() } else { name },
                "avatar": {"kind": "generated", "style": "celestial", "version": 1,
                    "sha256": null, "media_type": null}},
            "devices": [self.own_entry(now)?],
            "revoked": [],
        });
        let signed = self.sign_roster(body)?;
        self.keep_roster(&signed);
        Ok(true)
    }

    /// Add `device_key` to the roster, vouched for by `chain`, and return
    /// the new roster.
    pub fn roster_add(
        &mut self,
        device_key: &str,
        name: &str,
        preset: &str,
        chain: &[ChainLink],
        now: f64,
    ) -> Result<Value> {
        self.start_roster(now)?;
        if let Some(why) = self.roster_refusal() {
            bail!("{why}");
        }
        let body = self.roster_body().context("no roster")?;
        let chain: Vec<suzent_identity::ChainLink> =
            serde_json::from_value(serde_json::to_value(chain)?)?;
        // In a post-quantum roster a device that came without an ML-DSA key
        // is listed, but may not link others (spec §11.7).
        let can_link =
            preset == "full" && (!is_v2(&body) || suzent_identity::device_pq_key(&chain).is_some());
        let entry =
            roster_edit::device_entry(device_key, name, preset, can_link, &chain, now, None)
                .map_err(|e| anyhow::anyhow!("{e}"))?;
        let changed =
            roster_edit::with_device(&body, entry, now).map_err(|e| anyhow::anyhow!("{e}"))?;
        let signed = self.sign_roster(changed)?;
        self.keep_roster(&signed);
        Ok(signed)
    }

    /// Revoke `device_key`, with every device only it vouched for, and
    /// return the new roster.
    pub fn roster_remove(&mut self, device_key: &str, now: f64) -> Result<Value> {
        self.start_roster(now)?;
        if let Some(why) = self.roster_refusal() {
            bail!("{why}");
        }
        if same_key(device_key, &self.device_pubkey_hex()?) {
            bail!("a device cannot remove itself — remove it from another device");
        }
        let body = self.roster_body().context("no roster")?;
        if listed(&body, device_key).is_none() && !revoked(&body).contains(&key(&device_key.into()))
        {
            // A key that was never listed is revoked all the same: it may be a
            // device linked before rosters that is still out there.
            suzent_identity::keys::canonical(device_key)
                .map_err(|_| anyhow::anyhow!("that is not a device key"))?;
        }
        let changed =
            roster_edit::revoke(&body, device_key, now).map_err(|e| anyhow::anyhow!("{e}"))?;
        if listed(&changed, &self.device_pubkey_hex()?).is_none() {
            // This device's chain passes through it: the roster would drop
            // the device signing it.
            bail!("that device vouched for this one — remove it from another device");
        }
        let signed = self.sign_roster(changed)?;
        self.keep_roster(&signed);
        Ok(signed)
    }

    /// The roster for others to check (spec §4.3): never with `sync_key`.
    /// For a post-quantum roster this is its version 1 copy, the form every
    /// enoxian and the owner claims read; [`Self::public_roster_v2`] is the
    /// roster itself.
    pub fn public_roster(&self) -> Option<Value> {
        let signed = self.roster()?;
        let v2 = is_v2(&signed["body"]);
        if !v2 && signed["body"].get("sync_key").is_none_or(Value::is_null) {
            return Some(signed);
        }
        if self.roster_refusal().is_some() {
            return None;
        }
        let body = roster_edit::public(&roster_edit::classical_copy(&signed["body"]));
        let keypair = self.device_keypair().ok()?;
        let public =
            roster_edit::sign(body, &self.device_pubkey_hex().ok()?, |m| keypair.sign(m)).ok()?;
        suzent_identity::verify_roster(&public, None).ok()?;
        Some(public)
    }

    /// The post-quantum roster for others to check, without `sync_key`.
    pub fn public_roster_v2(&self) -> Option<Value> {
        let signed = self.roster()?;
        if !is_v2(&signed["body"]) {
            return None;
        }
        if signed["body"].get("sync_key").is_none_or(Value::is_null) {
            return Some(signed);
        }
        if self.roster_refusal().is_some() {
            return None;
        }
        self.sign_bare(roster_edit::public(&signed["body"])).ok()
    }

    /// `body` signed here as it is, without putting `sync_key` back.
    fn sign_bare(&self, body: Value) -> Result<Value> {
        let keypair = self.device_keypair()?;
        let pq = self.device_pq_key()?;
        let signed = roster_edit::sign_v2(
            body,
            &self.device_pubkey_hex()?,
            |m| keypair.sign(m),
            |m| Ok(suzent_identity::pq::pq_sign(&pq, m)),
        )
        .map_err(|e| anyhow::anyhow!("signing the roster failed: {e}"))?;
        verify_any(&signed).map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(signed)
    }

    /// The version 1 copy of a post-quantum roster, with `sync_key`, for a
    /// device that reads only version 1 (the pairing reply's `roster`).
    pub fn roster_v1_copy(&self) -> Option<Value> {
        let signed = self.roster()?;
        if !is_v2(&signed["body"]) {
            return Some(signed);
        }
        if self.roster_refusal().is_some() {
            return None;
        }
        let keypair = self.device_keypair().ok()?;
        let copy = roster_edit::sign(
            roster_edit::classical_copy(&signed["body"]),
            &self.device_pubkey_hex().ok()?,
            |m| keypair.sign(m),
        )
        .ok()?;
        suzent_identity::verify_roster(&copy, None).ok()?;
        Some(copy)
    }

    /// Take in a roster from another of the user's devices. See the module
    /// documentation for what is adopted, merged or refused.
    pub fn take_roster(&mut self, signed: &Value, now: f64) -> Result<Taken> {
        let theirs =
            verify_any(signed).map_err(|e| anyhow::anyhow!("the roster does not verify: {e}"))?;
        let user = self
            .user_pubkey_hex
            .clone()
            .context("this device has no identity")?;
        if !same_key(theirs["user_key"].as_str().unwrap_or_default(), &user) {
            bail!("the roster belongs to a different user");
        }
        let me = self.device_pubkey_hex()?;
        let signer = key(&signed["signer_pubkey_hex"]);
        if let Some(sync_key) = theirs["sync_key"].as_str() {
            self.roster_sync_key
                .get_or_insert_with(|| sync_key.to_string());
        }
        let has_chain = self.attestation_is_valid();
        let Some(ours) = self.roster_body() else {
            let chain: Vec<suzent_identity::ChainLink> =
                serde_json::from_value(serde_json::to_value(&self.attestation_chain)?)?;
            if has_chain && !suzent_identity::verify_chain(&user, &me, &chain, &revoked(&theirs)) {
                return self.leave();
            }
            self.keep_roster(signed);
            self.join_listed(now)?;
            return Ok(Taken::Adopted);
        };
        if !trusted(&ours, &theirs, &signer) {
            return Ok(Taken::Kept);
        }
        match (is_v2(&ours), is_v2(&theirs)) {
            // Once post-quantum, a version 1 copy says nothing new (§11.7).
            (true, false) => return Ok(Taken::Kept),
            // The identity moved to version 2: the new roster replaces this
            // one whole, as its chains were all signed again.
            (false, true) => {
                if suzent_identity::verify_roster_v2(signed, Some(&ours), None).is_err() {
                    return Ok(Taken::Kept);
                }
                if listed(&ours, &me).is_some() && listed(&theirs, &me).is_none() {
                    return self.leave();
                }
                self.keep_roster(signed);
                self.follow_roster_chain()?;
                return Ok(Taken::Adopted);
            }
            _ => {}
        }
        let was_listed = listed(&ours, &me).is_some();
        let merged = roster_edit::merge(&ours, &theirs, now).map_err(|e| anyhow::anyhow!("{e}"))?;
        if was_listed && listed(&merged, &me).is_none() {
            return self.leave();
        }
        let newer = theirs["version"].as_u64() > ours["version"].as_u64();
        let taken = if roster_edit::same_content(&theirs, &ours) {
            Taken::Kept
        } else if roster_edit::same_content(&merged, &theirs) && newer {
            self.keep_roster(signed);
            Taken::Adopted
        } else if roster_edit::same_content(&merged, &ours) {
            Taken::Kept
        } else if self.roster_refusal().is_none() {
            let resigned = self.sign_roster(merged)?;
            self.keep_roster(&resigned);
            Taken::Merged
        } else if newer {
            self.keep_roster(signed);
            Taken::Adopted
        } else {
            Taken::Kept
        };
        if taken.changed() {
            self.follow_roster_chain()?;
        }
        if !was_listed && self.join_listed(now)? {
            return Ok(Taken::Merged);
        }
        Ok(taken)
    }

    /// Add this device to the kept roster when its own chain shows it
    /// belongs and the roster does not list it yet.
    fn join_listed(&mut self, now: f64) -> Result<bool> {
        let chain = self.attestation_chain.clone();
        let label = self.device_label.clone();
        let me = self.device_pubkey_hex()?;
        self.migrate(&me, &label, &chain, now)
    }

    /// Add a device with a valid chain that the roster does not list, as an
    /// older `enox link` left it, when this device may sign (spec §4.4).
    pub fn migrate(
        &mut self,
        device_key: &str,
        name: &str,
        chain: &[ChainLink],
        now: f64,
    ) -> Result<bool> {
        let Some(body) = self.roster_body() else {
            return Ok(false);
        };
        let links: Vec<suzent_identity::ChainLink> =
            serde_json::from_value(serde_json::to_value(chain)?)?;
        if listed(&body, device_key).is_some() || !chain_respects(&body, device_key, &links) {
            return Ok(false);
        }
        // A post-quantum roster lists a device that links others only with
        // a hybrid chain; one linked before rosters is signed in by Suzent.
        if is_v2(&body) && suzent_identity::device_pq_key(&links).is_none() {
            return Ok(false);
        }
        let me = self.device_pubkey_hex()?;
        let self_add = same_key(device_key, &me);
        if !self_add && self.roster_refusal().is_some() {
            return Ok(false);
        }
        let entry = roster_edit::device_entry(device_key, name, "full", true, &links, now, None)
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let changed =
            roster_edit::with_device(&body, entry, now).map_err(|e| anyhow::anyhow!("{e}"))?;
        let signed = self.sign_roster(changed)?;
        self.keep_roster(&signed);
        Ok(true)
    }

    /// Take this device's chain from the kept roster when it differs: an
    /// upgrade to version 2, or Suzent signing in its post-quantum key,
    /// relinks it, and its owner claims must carry the chain the roster has.
    fn follow_roster_chain(&mut self) -> Result<()> {
        let Some(entry) = self.roster_entry() else {
            return Ok(());
        };
        let chain: Vec<ChainLink> = serde_json::from_value(entry["chain"].clone())?;
        if chain != self.attestation_chain
            && crate::identity::verify_chain(
                &chain,
                self.user_pubkey_hex.as_deref().unwrap_or_default(),
                &self.device_pubkey_hex()?,
            )?
        {
            self.attestation_chain = chain;
        }
        Ok(())
    }

    /// This device was removed: stop speaking for the identity. The caller
    /// keeps the roster that said so with [`record_removal`].
    fn leave(&mut self) -> Result<Taken> {
        self.unlink();
        Ok(Taken::Removed)
    }
}

/// Keep the roster that removed this device, for `enox identity show` and
/// the API, until it joins an identity again.
pub fn record_removal(signed: &Value) -> Result<()> {
    crate::config::write_secret(&removed_path()?, serde_json::to_string_pretty(signed)?)
}

/// A device's ML-DSA key, as its user's version 2 roster lists it. That
/// roster is signed by both of the user's keys and checks each device's
/// hybrid chain, so the key is the user's word; a roster for another user,
/// or one that does not list the device, proves nothing.
pub fn pq_key(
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

/// Clear the record of a removal once this device joins an identity again.
pub fn joined_again() {
    dismiss_removed();
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support;
#[cfg(test)]
mod tests;
