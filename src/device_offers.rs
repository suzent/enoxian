//! Bringing the user's own devices into a Circle without a link.
//!
//! `enox link` hands a new device an invite for every Circle at once, but a
//! Circle made or joined afterwards used to need a link pasted on each
//! device. Here one device seals an invite for another of the same user and
//! leaves it in a Circle the two share. The other device finds it there,
//! opens it, and enters the Circle through the path a pasted invite takes.
//!
//! What the other members of that shared Circle can see is an opaque blob,
//! the two device keys and a tag for the Circle, which only someone who
//! already knows the Circle's id can match. The invite itself is sealed to
//! the receiving device's offer key, an X25519 key it publishes in its owner
//! claim, signed by its device key so no member can swap in their own. The
//! offer is signed by the sending device, and the receiver only opens one
//! from a device its roster lists and has not revoked.

use std::time::Duration;

use anyhow::{bail, Context, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use chrono::{DateTime, Utc};
use hkdf::Hkdf;
use rand::TryRng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use suzent_identity::keys::framed;
use tracing::{info, warn};
use uuid::Uuid;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::control::{OwnerClaim, Presence, DEVICE_OFFERS_KEY, MLS_OWNER_CLAIMS_KEY, PRESENCE_KEY};
use crate::daemon::DaemonState;
use crate::identity::{same_key, DeviceIdentity};
use crate::state::AppState;

/// How long an offer stays good. Longer than `enox link`'s day: the device it
/// is for may be a laptop that stays shut for the weekend.
pub const OFFER_TTL: &str = "7d";

const OFFER_KEY_DOMAIN: &[u8] = b"enoxian-device-offer-key-v1";
const OFFER_DOMAIN: &[u8] = b"enoxian-device-offer-v1";
const SEAL_INFO: &[u8] = b"enoxian-device-offer/seal";
const CIRCLE_TAG_DOMAIN: &[u8] = b"enoxian-device-offer/circle";

const FIRST_LOOK: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(15);

/// How recently a device must have written presence to count as online.
const ONLINE_WITHIN_SECS: i64 = 90;

// ── Keys ─────────────────────────────────────────────────────────────────────

/// A device's X25519 offer key, signed by its device key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfferKey {
    pub key_hex: String,
    /// hex(sign(device key, framed(OFFER_KEY_DOMAIN, key)))
    pub sig: String,
}

impl OfferKey {
    /// This device's offer key.
    pub fn of(device: &DeviceIdentity) -> Result<Self> {
        let public = PublicKey::from(&device.offer_secret()?);
        let sig = device
            .device_keypair()?
            .sign(&framed(OFFER_KEY_DOMAIN, public.as_bytes()))
            .map_err(|e| anyhow::anyhow!("signing the offer key failed: {e}"))?;
        Ok(Self {
            key_hex: hex::encode(public.as_bytes()),
            sig: hex::encode(sig),
        })
    }

    /// The key, if `device_key` signed it.
    pub fn verified(&self, device_key: &str) -> Option<[u8; 32]> {
        let raw: [u8; 32] = hex::decode(&self.key_hex).ok()?.try_into().ok()?;
        suzent_identity::keys::verify(device_key, &framed(OFFER_KEY_DOMAIN, &raw), &self.sig)
            .then_some(raw)
    }
}

/// What stands for a Circle in an offer: enough for a device that knows the
/// Circle to recognise it, and nothing for one that does not.
pub fn circle_tag(circle_id: &str) -> String {
    hex::encode(Sha256::digest(framed(
        CIRCLE_TAG_DOMAIN,
        circle_id.as_bytes(),
    )))[..32]
        .to_string()
}

fn seal_key(shared: &[u8; 32], epk: &[u8; 32], to_offer_key: &[u8; 32]) -> [u8; 32] {
    let mut salt = Vec::with_capacity(64);
    salt.extend_from_slice(epk);
    salt.extend_from_slice(to_offer_key);
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&salt), shared)
        .expand(SEAL_INFO, &mut out)
        .expect("HKDF output length is within bounds");
    out
}

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut out)
        .map_err(|e| anyhow::anyhow!("reading OS entropy failed: {e}"))?;
    Ok(out)
}

// ── Offers ───────────────────────────────────────────────────────────────────

/// An invite one device sealed for another of the same user.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Offer {
    pub id: String,
    /// Device key of the device it is for.
    pub to: String,
    /// Device key of the device that made it.
    pub from: String,
    /// [`circle_tag`] of the Circle it admits to.
    pub circle_tag: String,
    /// Unix seconds.
    pub expires_at: i64,
    /// hex of the ephemeral X25519 key.
    pub epk: String,
    /// hex(nonce || ciphertext) of the invite link.
    pub ct: String,
    /// hex(sign(sender device key, [`Offer::signed_bytes`])).
    pub sig: String,
}

impl Offer {
    fn signed_bytes(&self) -> Vec<u8> {
        let body = json!([
            self.id,
            self.to,
            self.from,
            self.circle_tag,
            self.expires_at,
            self.epk,
            self.ct
        ]);
        framed(OFFER_DOMAIN, body.to_string().as_bytes())
    }

    /// Seal `invite_uri` for the device `to_device_key`, whose verified offer
    /// key is `to_offer_key`.
    pub fn seal(
        sender: &DeviceIdentity,
        to_device_key: &str,
        to_offer_key: [u8; 32],
        circle_id: &str,
        invite_uri: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<Self> {
        let id = Uuid::new_v4().to_string();
        let ephemeral = StaticSecret::from(random::<32>()?);
        let epk = PublicKey::from(&ephemeral);
        let shared = ephemeral.diffie_hellman(&PublicKey::from(to_offer_key));
        let key = seal_key(shared.as_bytes(), epk.as_bytes(), &to_offer_key);
        let nonce = random::<12>()?;
        let ciphertext = ChaCha20Poly1305::new(&Key::from(key))
            .encrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: invite_uri.as_bytes(),
                    aad: id.as_bytes(),
                },
            )
            .map_err(|_| anyhow::anyhow!("sealing the invite failed"))?;
        let mut ct = nonce.to_vec();
        ct.extend_from_slice(&ciphertext);

        let mut offer = Offer {
            id,
            to: to_device_key.to_string(),
            from: sender.device_pubkey_hex()?,
            circle_tag: circle_tag(circle_id),
            expires_at: expires_at.timestamp(),
            epk: hex::encode(epk.as_bytes()),
            ct: hex::encode(ct),
            sig: String::new(),
        };
        let sig = sender
            .device_keypair()?
            .sign(&offer.signed_bytes())
            .map_err(|e| anyhow::anyhow!("signing the offer failed: {e}"))?;
        offer.sig = hex::encode(sig);
        Ok(offer)
    }

    /// Whether the device it names as sender signed it.
    pub fn is_signed(&self) -> bool {
        suzent_identity::keys::verify(&self.from, &self.signed_bytes(), &self.sig)
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at <= now.timestamp()
    }

    /// Open an offer made for `me`, answering the invite link.
    ///
    /// Checks only the offer itself; whether its sender is one of the user's
    /// devices is the caller's to ask of the roster.
    pub fn open(&self, me: &DeviceIdentity, now: DateTime<Utc>) -> Result<String> {
        if !same_key(&self.to, &me.device_pubkey_hex()?) {
            bail!("the offer is for another device");
        }
        if !self.is_signed() {
            bail!("the offer's signature does not match its sender");
        }
        if self.is_expired(now) {
            bail!("the offer has expired");
        }
        let secret = me.offer_secret()?;
        let epk: [u8; 32] = hex::decode(&self.epk)
            .ok()
            .and_then(|b| b.try_into().ok())
            .context("the offer's ephemeral key is malformed")?;
        let shared = secret.diffie_hellman(&PublicKey::from(epk));
        let own = PublicKey::from(&secret);
        let key = seal_key(shared.as_bytes(), &epk, own.as_bytes());
        let ct = hex::decode(&self.ct).context("the offer's contents are not hex")?;
        if ct.len() < 12 + 16 {
            bail!("the offer is too short to hold an invite");
        }
        let (nonce, body) = ct.split_at(12);
        let nonce: [u8; 12] = nonce.try_into().expect("split at 12");
        let plain = ChaCha20Poly1305::new(&Key::from(key))
            .decrypt(
                &Nonce::from(nonce),
                Payload {
                    msg: body,
                    aad: self.id.as_bytes(),
                },
            )
            .map_err(|_| anyhow::anyhow!("the offer does not open with this device's key"))?;
        String::from_utf8(plain).context("the offer does not hold text")
    }
}

/// The entries of a saved `device_offers` map that are still good.
pub fn unexpired(
    offers: std::collections::BTreeMap<String, String>,
    now: DateTime<Utc>,
) -> std::collections::BTreeMap<String, String> {
    offers
        .into_iter()
        .filter(|(_, v)| serde_json::from_str::<Offer>(v).is_ok_and(|offer| !offer.is_expired(now)))
        .collect()
}

// ── In the Circles ───────────────────────────────────────────────────────────

fn read_offers(state: &AppState) -> Vec<Offer> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(DEVICE_OFFERS_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<Offer>(&s).ok(),
            _ => None,
        })
        .collect()
}

fn write_offer(state: &AppState, offer: &Offer) -> bool {
    use yrs::{Map, Transact, WriteTxn};
    let Ok(json) = serde_json::to_string(offer) else {
        return false;
    };
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return false;
    };
    txn.get_or_insert_map(DEVICE_OFFERS_KEY)
        .insert(&mut txn, offer.id.as_str(), json.as_str());
    true
}

fn remove_offers(state: &AppState, ids: &[String]) {
    use yrs::{Map, Transact, WriteTxn};
    if ids.is_empty() {
        return;
    }
    let Ok(mut txn) = state.control.try_transact_mut() else {
        return;
    };
    let map = txn.get_or_insert_map(DEVICE_OFFERS_KEY);
    for id in ids {
        map.remove(&mut txn, id.as_str());
    }
}

/// The owner claims in a Circle, by peer.
fn claims(state: &AppState) -> Vec<(String, OwnerClaim)> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(MLS_OWNER_CLAIMS_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(peer, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<OwnerClaim>(&s)
                .ok()
                .map(|c| (peer.to_string(), c)),
            _ => None,
        })
        .collect()
}

fn presences(state: &AppState) -> Vec<Presence> {
    use yrs::{Any, Map, Out, ReadTxn, Transact};
    let Ok(txn) = state.control.try_transact() else {
        return Vec::new();
    };
    let Some(map) = txn.get_map(PRESENCE_KEY) else {
        return Vec::new();
    };
    map.iter(&txn)
        .filter_map(|(_, v)| match v {
            Out::Any(Any::String(s)) => serde_json::from_str::<Presence>(&s).ok(),
            _ => None,
        })
        .collect()
}

/// Where a device of this user shows up in a Circle: its peer, if it proves
/// this user there, and its verified offer key, if it published one.
fn find_device(
    state: &AppState,
    user_key: &str,
    device_key: &str,
) -> Option<(String, Option<[u8; 32]>)> {
    let all = claims(state);
    let revocations = crate::control::Revocations::from_claims(all.iter().map(|(_, c)| c));
    all.into_iter().find_map(|(peer, claim)| {
        let theirs = claim
            .device_pubkey_hex
            .as_deref()
            .is_some_and(|k| same_key(k, device_key));
        let proves = claim
            .verified_user_given(&peer, &state.circle_id, &revocations)
            .is_some_and(|u| same_key(&u, user_key));
        (theirs && proves).then(|| {
            let offer_key = claim
                .offer_key
                .as_ref()
                .and_then(|k| k.verified(device_key));
            (peer, offer_key)
        })
    })
}

fn roster_lists(device: &DeviceIdentity, key: &str) -> bool {
    device
        .roster_body()
        .is_some_and(|body| crate::roster::lists_device(&body, key))
}

// ── For the API ──────────────────────────────────────────────────────────────

/// The user's devices as this one knows them: the roster, with what the
/// Circles this device is in say about each.
pub fn devices(daemon: &DaemonState) -> Result<Value> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    let Some(body) = device.roster_body() else {
        return Ok(json!({ "devices": [], "circles": circles_json(daemon) }));
    };
    let user = device.user_pubkey_hex.clone().unwrap_or_default();
    let states = daemon.list();
    let now = Utc::now();
    let mut out = Vec::new();
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        if !crate::roster::lists_device(&body, key) {
            continue;
        }
        let this_device = same_key(key, &me);
        let mut circles = Vec::new();
        let mut reachable = false;
        let mut last_seen: Option<DateTime<Utc>> = None;
        let mut online = false;
        let mut pending = Vec::new();
        for state in &states {
            if this_device {
                circles.push(state.circle_id.clone());
                continue;
            }
            let Some((peer, offer_key)) = find_device(state, &user, key) else {
                continue;
            };
            circles.push(state.circle_id.clone());
            reachable |= offer_key.is_some();
            for p in presences(state).into_iter().filter(|p| p.peer_id == peer) {
                if last_seen.is_none_or(|seen| p.last_seen > seen) {
                    last_seen = Some(p.last_seen);
                }
                if p.status != crate::control::AgentStatus::Offline
                    && (now - p.last_seen).num_seconds() < ONLINE_WITHIN_SECS
                {
                    online = true;
                }
            }
            for offer in read_offers(state) {
                if same_key(&offer.to, key) && same_key(&offer.from, &me) && !offer.is_expired(now)
                {
                    pending.push(offer.circle_tag);
                }
            }
        }
        // Tags back to the Circles this device knows.
        let mut pending_circles: Vec<String> = states
            .iter()
            .filter(|s| pending.contains(&circle_tag(&s.circle_id)))
            .map(|s| s.circle_id.clone())
            .filter(|id| !circles.contains(id))
            .collect();
        pending_circles.sort();
        pending_circles.dedup();
        out.push(json!({
            "device_key": key,
            "fingerprint": suzent_identity::fingerprint(key).unwrap_or_default(),
            "name": entry["name"],
            "preset": entry["preset"],
            "can_link": entry["can_link"] == true,
            "this_device": this_device,
            "online": this_device || online,
            "last_seen": if this_device { Some(now) } else { last_seen },
            "circles": circles,
            "pending_circles": pending_circles,
            // It shares a Circle with this device and can open an offer.
            "reachable": !this_device && reachable,
        }));
    }
    Ok(json!({ "devices": out, "circles": circles_json(daemon) }))
}

fn circles_json(daemon: &DaemonState) -> Value {
    Value::Array(
        daemon
            .list()
            .iter()
            .map(|s| json!({ "id": s.circle_id, "name": s.circle_name }))
            .collect(),
    )
}

/// Offer `circle_id` to the user's device `to`. Answers in how many shared
/// Circles the offer was left.
pub fn send(daemon: &DaemonState, to: &str, circle_id: &str) -> Result<usize> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    if same_key(to, &me) {
        bail!("this device is already here");
    }
    if !roster_lists(&device, to) {
        bail!("that device is not one of yours");
    }
    let user = device
        .user_pubkey_hex
        .clone()
        .context("this device has no user identity")?;
    let circle = crate::config::load(circle_id).context("this device is not in that Circle")?;
    let states = daemon.list();
    let shared: Vec<(&AppState, [u8; 32])> = states
        .iter()
        .filter_map(|s| {
            let (_, key) = find_device(s, &user, to)?;
            key.map(|k| (s, k))
        })
        .collect();
    if states
        .iter()
        .find(|s| s.circle_id == circle.circle_id)
        .is_some_and(|s| find_device(s, &user, to).is_some())
    {
        bail!("that device is already in this Circle");
    }
    let Some((_, offer_key)) = shared.first() else {
        bail!(
            "that device shares no Circle with this one, or runs an older enoxian — \
             send it an invite link instead"
        );
    };
    // One key per device, so the first verified one serves for every copy.
    let ttl = crate::invite::parse_ttl(OFFER_TTL)?;
    let uri = crate::commands::link::mint_invite(&circle, OFFER_TTL)?;
    let offer = Offer::seal(
        &device,
        to,
        *offer_key,
        &circle.circle_id,
        &uri,
        Utc::now() + ttl,
    )?;
    let mut left = 0;
    for (state, _) in &shared {
        if write_offer(state, &offer) {
            left += 1;
        }
    }
    if left == 0 {
        bail!("the shared Circles are busy — try again in a moment");
    }
    info!(
        "[offers] offered '{}' to {} through {left} Circle(s)",
        circle.circle_name,
        suzent_identity::fingerprint(to).unwrap_or_default()
    );
    Ok(left)
}

/// Take back what this device offered `to` for `circle_id`.
pub fn cancel(daemon: &DaemonState, to: &str, circle_id: &str) -> Result<usize> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    let tag = circle_tag(circle_id);
    let mut removed = 0;
    for state in daemon.list() {
        let ids: Vec<String> = read_offers(&state)
            .into_iter()
            .filter(|o| same_key(&o.to, to) && same_key(&o.from, &me) && o.circle_tag == tag)
            .map(|o| o.id)
            .collect();
        removed += ids.len();
        remove_offers(&state, &ids);
    }
    Ok(removed)
}

// ── Taking offers ────────────────────────────────────────────────────────────

/// What to do with one offer seen in a Circle.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// Not for this device.
    Ignore,
    /// Spent, expired or unacceptable: take it out.
    Drop,
    /// Enter the Circle this link is for.
    Enter(String),
}

pub(crate) fn judge(device: &DeviceIdentity, offer: &Offer, now: DateTime<Utc>) -> Verdict {
    let Ok(me) = device.device_pubkey_hex() else {
        return Verdict::Ignore;
    };
    if !same_key(&offer.to, &me) {
        // An expired offer from this device is cleaned up by it.
        if same_key(&offer.from, &me) && offer.is_expired(now) {
            return Verdict::Drop;
        }
        return Verdict::Ignore;
    }
    if !roster_lists(device, &offer.from) {
        warn!("[offers] dropped an offer from a device this identity does not list");
        return Verdict::Drop;
    }
    match offer.open(device, now) {
        Ok(uri) => Verdict::Enter(uri),
        Err(e) => {
            warn!("[offers] dropped an offer: {e}");
            Verdict::Drop
        }
    }
}

async fn take_offers(daemon: &DaemonState) {
    let Ok(device) = DeviceIdentity::load() else {
        return;
    };
    if device.roster_body().is_none() {
        return;
    }
    let now = Utc::now();
    let states = daemon.list();
    let mut done: Vec<String> = Vec::new();
    for state in &states {
        let mut drop = Vec::new();
        for offer in read_offers(state) {
            match judge(&device, &offer, now) {
                Verdict::Ignore => {}
                Verdict::Drop => drop.push(offer.id),
                Verdict::Enter(uri) => {
                    if done.contains(&offer.id) {
                        drop.push(offer.id);
                        continue;
                    }
                    let Ok(payload) = crate::invite::decode(&uri) else {
                        drop.push(offer.id);
                        continue;
                    };
                    if crate::config::load(&payload.circle_id).is_ok() {
                        // Already here, by this offer or another way.
                        drop.push(offer.id);
                        continue;
                    }
                    let name = payload.circle_name.clone().unwrap_or_default();
                    let args = crate::cli::EnterArgs {
                        target: uri,
                        secret: None,
                        dir: None,
                        peer: None,
                        rendezvous: None,
                        owner: None,
                    };
                    let client = reqwest::Client::new();
                    match crate::api::management::enter_and_start(
                        daemon,
                        args,
                        Some(payload.circle_id.clone()),
                        &client,
                    )
                    .await
                    {
                        Ok(_) => {
                            info!("[offers] entered '{name}' on an offer from another of your devices");
                            done.push(offer.id.clone());
                            drop.push(offer.id);
                        }
                        // Kept: the sender may be offline, and it is tried again.
                        Err(e) => warn!("[offers] could not enter '{name}' yet: {e}"),
                    }
                }
            }
        }
        remove_offers(state, &drop);
    }
    // The same offer sits in every Circle the two share.
    if !done.is_empty() {
        for state in &states {
            remove_offers(state, &done);
        }
    }
}

/// Look for offers in every Circle now and then.
pub fn spawn(daemon: DaemonState) {
    tokio::spawn(async move {
        let mut wait = FIRST_LOOK;
        loop {
            tokio::select! {
                _ = daemon.shutdown_token.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = INTERVAL;
            take_offers(&daemon).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc::now()
    }

    #[test]
    fn an_offer_opens_only_for_its_device() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let stranger = DeviceIdentity::generate("stranger".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop).unwrap().verified(&to).unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            key,
            "circle-1",
            "enoxian://v3/abc",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        assert!(offer.is_signed());
        assert_eq!(offer.open(&desktop, now()).unwrap(), "enoxian://v3/abc");
        assert!(offer.open(&stranger, now()).is_err());
        assert_eq!(offer.circle_tag, circle_tag("circle-1"));
        assert!(!offer.ct.contains("enoxian"));
    }

    #[test]
    fn a_tampered_offer_is_refused() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop).unwrap().verified(&to).unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();

        let mut later = offer.clone();
        later.expires_at += 3600;
        assert!(later.open(&desktop, now()).is_err());

        let mut flipped = offer.clone();
        let mut ct = hex::decode(&flipped.ct).unwrap();
        *ct.last_mut().unwrap() ^= 1;
        flipped.ct = hex::encode(ct);
        assert!(flipped.open(&desktop, now()).is_err());

        let expired = Offer::seal(
            &laptop,
            &to,
            key,
            "c",
            "enoxian://v3/x",
            now() - chrono::Duration::seconds(1),
        )
        .unwrap();
        assert!(expired.open(&desktop, now()).is_err());
    }

    #[test]
    fn an_offer_key_must_be_signed_by_its_device() {
        let desktop = DeviceIdentity::generate("desktop".into());
        let mallory = DeviceIdentity::generate("mallory".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let swapped = OfferKey {
            key_hex: OfferKey::of(&mallory).unwrap().key_hex,
            ..OfferKey::of(&desktop).unwrap()
        };
        assert!(swapped.verified(&to).is_none());
        assert!(OfferKey::of(&mallory).unwrap().verified(&to).is_none());
        assert!(OfferKey::of(&desktop).unwrap().verified(&to).is_some());
    }

    #[test]
    fn offers_survive_a_restart_until_they_expire() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop).unwrap().verified(&to).unwrap();
        let live = Offer::seal(
            &laptop,
            &to,
            key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::days(7),
        )
        .unwrap();
        let old = Offer::seal(
            &laptop,
            &to,
            key,
            "c",
            "enoxian://v3/x",
            now() - chrono::Duration::seconds(1),
        )
        .unwrap();

        let dir = tempfile::tempdir().unwrap();
        let doc = yrs::Doc::new();
        {
            use yrs::{Map, Transact, WriteTxn};
            let mut txn = doc.transact_mut();
            let map = txn.get_or_insert_map(DEVICE_OFFERS_KEY);
            for o in [&live, &old] {
                map.insert(
                    &mut txn,
                    o.id.as_str(),
                    serde_json::to_string(o).unwrap().as_str(),
                );
            }
        }
        crate::store::control::save(dir.path(), &doc).unwrap();

        let restored = yrs::Doc::new();
        crate::store::control::restore(dir.path(), &restored).unwrap();
        use yrs::{Map, ReadTxn, Transact};
        let txn = restored.transact();
        let map = txn.get_map(DEVICE_OFFERS_KEY).unwrap();
        assert!(map.get(&txn, live.id.as_str()).is_some());
        assert!(map.get(&txn, old.id.as_str()).is_none());
    }

    #[test]
    fn offers_from_devices_outside_the_roster_are_dropped() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop).unwrap().verified(&to).unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        // No roster on the desktop: nobody vouches for the laptop.
        assert_eq!(judge(&desktop, &offer, now()), Verdict::Drop);
        // Someone else's offer is left alone.
        let third = DeviceIdentity::generate("third".into());
        assert_eq!(judge(&third, &offer, now()), Verdict::Ignore);
    }
}
