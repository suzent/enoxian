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
/// Signs the hybrid offer key: X25519 and ML-KEM-768 together.
const OFFER_KEY_V2_DOMAIN: &[u8] = b"enoxian-device-offer-key-v2";
/// Label of the hybrid KEM key an offer is sealed under.
const HYBRID_SEAL_LABEL: &[u8] = b"enoxian-device-offer/seal-v2";
const OFFER_DOMAIN: &[u8] = b"enoxian-device-offer-v1";
const SEAL_INFO: &[u8] = b"enoxian-device-offer/seal";
const CIRCLE_TAG_DOMAIN: &[u8] = b"enoxian-device-offer/circle";

const FIRST_LOOK: Duration = Duration::from_secs(5);
const INTERVAL: Duration = Duration::from_secs(15);

/// How long a daemon waits, after starting, for another device to offer it
/// the personal Circle before it makes one itself.
const PERSONAL_GRACE: Duration = Duration::from_secs(180);

/// How long before the same Circle is offered again to a device that has not
/// taken it, when the offer is gone (dropped by the other device, or
/// expired).
const REOFFER_AFTER: Duration = Duration::from_secs(6 * 3600);

/// Name prefix of a personal Circle: the one only the user's own devices are
/// in, which carries offers between them.
const PERSONAL_PREFIX: &str = "~devices-";

/// How recently a device must have written presence to count as online.
const ONLINE_WITHIN_SECS: i64 = 90;

// ── Keys ─────────────────────────────────────────────────────────────────────

/// A device's offer key, signed by its device key.
///
/// The X25519 key alone is what older devices publish and seal to. A device
/// that speaks ML-KEM adds an ML-KEM-768 key, signed together with the X25519
/// key by both its device key and its ML-DSA key, and offers to it are sealed
/// under both (`crate::hybrid_kem`): an offer holds an invite, and offers sit
/// in a shared Circle where every member keeps a copy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfferKey {
    pub key_hex: String,
    /// hex(sign(device key, framed(OFFER_KEY_DOMAIN, key)))
    pub sig: String,
    /// hex of the ML-KEM-768 encapsulation key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mlkem_hex: Option<String>,
    /// hex(sign(device key, framed(OFFER_KEY_V2_DOMAIN, key || mlkem)))
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_sig: Option<String>,
    /// The device's ML-DSA-65 signature over the same bytes, base64url.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hybrid_pq_sig: Option<String>,
}

/// A verified offer key: the X25519 key, and the hybrid key when the device
/// published one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferPublic {
    pub x25519: [u8; 32],
    pub hybrid: Option<crate::hybrid_kem::HybridPublic>,
}

impl OfferPublic {
    /// An offer key with no ML-KEM half, as older devices publish.
    pub fn classical(x25519: [u8; 32]) -> Self {
        Self {
            x25519,
            hybrid: None,
        }
    }
}

impl OfferKey {
    /// This device's offer key.
    pub fn of(device: &DeviceIdentity) -> Result<Self> {
        let public = PublicKey::from(&device.offer_secret()?);
        let sig = device
            .device_keypair()?
            .sign(&framed(OFFER_KEY_DOMAIN, public.as_bytes()))
            .map_err(|e| anyhow::anyhow!("signing the offer key failed: {e}"))?;
        let hybrid = device.offer_hybrid_secret()?.public();
        let (hybrid_sig, hybrid_pq_sig) =
            device.sign_hybrid(&framed(OFFER_KEY_V2_DOMAIN, &hybrid.to_bytes()))?;
        Ok(Self {
            key_hex: hex::encode(public.as_bytes()),
            sig: hex::encode(sig),
            mlkem_hex: Some(hex::encode(&hybrid.mlkem)),
            hybrid_sig: Some(hybrid_sig),
            hybrid_pq_sig: Some(hybrid_pq_sig),
        })
    }

    /// The X25519 key, if `device_key` signed it.
    pub fn verified(&self, device_key: &str) -> Option<[u8; 32]> {
        let raw: [u8; 32] = hex::decode(&self.key_hex).ok()?.try_into().ok()?;
        suzent_identity::keys::verify(device_key, &framed(OFFER_KEY_DOMAIN, &raw), &self.sig)
            .then_some(raw)
    }

    /// The whole key, if `device_key` signed it, with the hybrid half when
    /// that is signed too: by the device key, and by `pq_key`, the device's
    /// ML-DSA key, when one is known for it. A device on an older enoxian
    /// gets the X25519 key alone; one that has signed with ML-DSA before
    /// (see [`crate::pq_seen`]) gets nothing without its hybrid half.
    pub fn verified_full(&self, device_key: &str, pq_key: Option<&str>) -> Option<OfferPublic> {
        let x25519 = self.verified(device_key)?;
        let hybrid = self.mlkem_hex.as_deref().and_then(|mlkem| {
            let public = crate::hybrid_kem::public_from_hex(&self.key_hex, mlkem).ok()?;
            crate::identity::verify_hybrid_sig(
                device_key,
                pq_key,
                &framed(OFFER_KEY_V2_DOMAIN, &public.to_bytes()),
                self.hybrid_sig.as_deref()?,
                self.hybrid_pq_sig.as_deref(),
            )
            .then_some(public)
        });
        // A device that has shown its ML-DSA key before is post-quantum: an
        // offer key without the ML-KEM half has been stripped, so seal nothing
        // to it rather than fall back to X25519 alone.
        if hybrid.is_none() && pq_key.is_some() && crate::pq_seen::required(device_key) {
            return None;
        }
        Some(OfferPublic { x25519, hybrid })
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
    /// hex of the ML-KEM-768 ciphertext, when the offer is sealed to the
    /// receiver's hybrid key. Absent: sealed to its X25519 key alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kem: Option<String>,
    /// hex(nonce || ciphertext) of the invite link.
    pub ct: String,
    /// hex(sign(sender device key, [`Offer::signed_bytes`])).
    pub sig: String,
    /// The sender's ML-DSA-65 signature over the same bytes, base64url. A
    /// receiver whose roster lists the sender's ML-DSA key requires it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_sig: Option<String>,
}

impl Offer {
    fn signed_bytes(&self) -> Vec<u8> {
        let mut body = json!([
            self.id,
            self.to,
            self.from,
            self.circle_tag,
            self.expires_at,
            self.epk,
            self.ct
        ]);
        // Only when present, so offers made before it sign the same bytes.
        if let (Some(kem), Some(list)) = (&self.kem, body.as_array_mut()) {
            list.push(json!(kem));
        }
        framed(OFFER_DOMAIN, body.to_string().as_bytes())
    }

    /// Seal `invite_uri` for the device `to_device_key`, whose verified offer
    /// key is `to_offer_key`.
    pub fn seal(
        sender: &DeviceIdentity,
        to_device_key: &str,
        to_offer_key: &OfferPublic,
        circle_id: &str,
        invite_uri: &str,
        expires_at: DateTime<Utc>,
    ) -> Result<Self> {
        let id = Uuid::new_v4().to_string();
        let (key, epk, kem) = match &to_offer_key.hybrid {
            Some(hybrid) => {
                let (key, ct) = crate::hybrid_kem::encapsulate(hybrid, HYBRID_SEAL_LABEL)?;
                (key, ct.epk, Some(hex::encode(&ct.mlkem)))
            }
            None => {
                let ephemeral = StaticSecret::from(random::<32>()?);
                let epk = *PublicKey::from(&ephemeral).as_bytes();
                let shared = ephemeral.diffie_hellman(&PublicKey::from(to_offer_key.x25519));
                (
                    seal_key(shared.as_bytes(), &epk, &to_offer_key.x25519),
                    epk,
                    None,
                )
            }
        };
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
            epk: hex::encode(epk),
            kem,
            ct: hex::encode(ct),
            sig: String::new(),
            pq_sig: None,
        };
        let (sig, pq_sig) = sender.sign_hybrid(&offer.signed_bytes())?;
        offer.sig = sig;
        offer.pq_sig = Some(pq_sig);
        Ok(offer)
    }

    /// Whether the device it names as sender signed it, with its ML-DSA key
    /// too when `sender_pq_key` says it has one.
    pub fn is_signed(&self, sender_pq_key: Option<&str>) -> bool {
        crate::identity::verify_hybrid_sig(
            &self.from,
            sender_pq_key,
            &self.signed_bytes(),
            &self.sig,
            self.pq_sig.as_deref(),
        )
    }

    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at <= now.timestamp()
    }

    /// Open an offer made for `me`, or for the device `me` stands for
    /// ([`DeviceIdentity::standing_key`]), answering the invite link.
    ///
    /// Checks only the offer itself; whether its sender is one of the user's
    /// devices is the caller's to ask of the roster.
    pub fn open(
        &self,
        me: &DeviceIdentity,
        sender_pq_key: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<String> {
        if !is_me(
            &me.device_pubkey_hex()?,
            me.standing_key().as_deref(),
            &self.to,
        ) {
            bail!("the offer is for another device");
        }
        if !self.is_signed(sender_pq_key) {
            bail!("the offer's signature does not match its sender");
        }
        if self.is_expired(now) {
            bail!("the offer has expired");
        }
        let epk: [u8; 32] = hex::decode(&self.epk)
            .ok()
            .and_then(|b| b.try_into().ok())
            .context("the offer's ephemeral key is malformed")?;
        let key = match &self.kem {
            Some(kem) => {
                let ct = crate::hybrid_kem::HybridCiphertext {
                    epk,
                    mlkem: hex::decode(kem).context("the offer's ML-KEM ciphertext is not hex")?,
                };
                me.offer_hybrid_secret()?
                    .decapsulate(&ct, HYBRID_SEAL_LABEL)?
            }
            None => {
                let secret = me.offer_secret()?;
                let shared = secret.diffie_hellman(&PublicKey::from(epk));
                let own = PublicKey::from(&secret);
                seal_key(shared.as_bytes(), &epk, own.as_bytes())
            }
        };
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

// ── The personal Circle ──────────────────────────────────────────────────────
//
// Offers travel through a Circle the two devices share. So that there always
// is one, each identity keeps a Circle only its devices are in. `enox link`
// hands it to a new device with every other Circle. A device linked before it
// existed is offered it through any Circle they do share, and two that made
// one each keep the one with the smaller id.

/// The personal Circle's name for a user key.
pub fn personal_name(user_key: &str) -> String {
    let fp = suzent_identity::fingerprint(user_key).unwrap_or_default();
    format!("{PERSONAL_PREFIX}{}", &fp[..8.min(fp.len())])
}

/// Whether a Circle name is a personal Circle's.
pub fn is_personal(name: &str) -> bool {
    name.starts_with(PERSONAL_PREFIX)
}

/// Where a personal Circle keeps its (empty) workspace: out of the user's
/// folders. `None` for any other Circle, which takes the usual place.
pub fn personal_workspace(name: &str, circle_id: &str) -> Option<std::path::PathBuf> {
    if !is_personal(name) {
        return None;
    }
    crate::config::circles_dir()
        .ok()
        .and_then(|d| d.parent().map(|p| p.join("personal").join(circle_id)))
}

/// This user's personal Circles on this device, smallest id first.
fn personal_circles(user_key: &str) -> Vec<crate::config::CircleConfig> {
    let name = personal_name(user_key);
    let mut mine: Vec<_> = crate::config::load_all()
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.circle_name == name)
        .collect();
    mine.sort_by(|a, b| a.circle_id.cmp(&b.circle_id));
    mine
}

/// Whether to enter `circle_id`, offered as personal Circle `name`, given
/// the personal Circles this device already has. One with a smaller id wins.
pub(crate) fn takes_personal(have: &[String], name: &str, circle_id: &str) -> bool {
    if !is_personal(name) {
        return true;
    }
    have.iter().all(|id| circle_id < id.as_str())
}

/// Create and start this device's personal `My constellation` Circle right away
/// if it does not already have one and is allowed to link devices. Returns its
/// Circle id when present or newly created.
pub async fn ensure_personal(daemon: &DaemonState) -> Option<String> {
    let device = DeviceIdentity::load().ok()?;
    let user = device.user_pubkey_hex.clone()?;
    if let Some(existing) = personal_circles(&user).into_iter().next() {
        if daemon.get(&existing.circle_id).is_none() {
            if let Err(e) = crate::lifecycle::spawn_circle(existing.clone(), daemon.clone()).await {
                warn!("[offers] could not start the personal Circle: {e}");
            }
        }
        return Some(existing.circle_id);
    }
    let may_link = device
        .standing_entry()
        .is_some_and(|e| e["can_link"] == true);
    if !may_link {
        return None;
    }
    let name = personal_name(&user);
    let id = Uuid::new_v4().to_string();
    let args = crate::cli::InitArgs {
        name: name.clone(),
        ttl: "1h".into(),
        dir: personal_workspace(&name, &id),
        owner: None,
        join_policy: "auto".into(),
    };
    match crate::commands::init::run(args).await {
        Ok(()) => {
            if let Some(mut cfg) = personal_circles(&user).into_iter().next() {
                // Reach the devices the way the Circles they share do: a
                // user on their own relay wants this one on it too.
                if let Some(other) = crate::config::load_all()
                    .unwrap_or_default()
                    .into_iter()
                    .find(|c| !is_personal(&c.circle_name) && !c.iroh_relays.is_empty())
                {
                    cfg.iroh_relays = other.iroh_relays;
                    cfg.rendezvous_addrs = other.rendezvous_addrs;
                    if let Err(e) = crate::config::save(&cfg) {
                        warn!("[offers] could not set the personal Circle's relays: {e}");
                    }
                }
                let circle_id = cfg.circle_id.clone();
                info!("[offers] made the personal Circle for your devices");
                if let Err(e) = crate::lifecycle::spawn_circle(cfg, daemon.clone()).await {
                    warn!("[offers] could not start the personal Circle: {e}");
                }
                return Some(circle_id);
            }
            None
        }
        Err(e) => {
            warn!("[offers] could not make the personal Circle: {e}");
            None
        }
    }
}

/// Make the personal Circle if there is none, leave all but one, and offer it
/// to the user's devices that are not in it.
async fn tend_personal(
    daemon: &DaemonState,
    started: std::time::Instant,
    offered: &mut std::collections::HashMap<(String, String), std::time::Instant>,
) {
    let Ok(device) = DeviceIdentity::load() else {
        return;
    };
    let (Some(user), Some(body)) = (device.user_pubkey_hex.clone(), device.roster_body()) else {
        return;
    };
    let Ok(me) = device.device_pubkey_hex() else {
        return;
    };
    let mut mine = personal_circles(&user);
    for extra in mine.iter().skip(1) {
        info!(
            "[offers] leaving a second personal Circle ({})",
            extra.circle_id
        );
        match crate::api::management::leave_quietly(daemon, &extra.circle_id).await {
            // Its workspace was made here for it and holds nothing of the user's.
            Ok(()) => {
                let root = personal_workspace(&extra.circle_name, "x")
                    .and_then(|p| p.parent().map(|p| p.to_path_buf()));
                let dir = std::path::PathBuf::from(&extra.workspace_dir);
                if root.is_some_and(|root| dir.starts_with(&root) && dir != root) {
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
            Err(e) => warn!("[offers] could not leave a second personal Circle: {e}"),
        }
    }
    mine.truncate(1);

    let Some(personal) = mine.into_iter().next() else {
        // Wait for one of the other devices to offer theirs first.
        if started.elapsed() < PERSONAL_GRACE {
            return;
        }
        let _ = ensure_personal(daemon).await;
        return;
    };

    let Some(state) = daemon.get(&personal.circle_id) else {
        return;
    };
    let standing = device.standing_key();
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        if is_me(&me, standing.as_deref(), key) || !crate::roster::lists_device(&body, key) {
            continue;
        }
        if find_device(&state, &user, key, Some(&body)).is_some() {
            continue;
        }
        let slot = (key.to_string(), personal.circle_id.clone());
        if offered
            .get(&slot)
            .is_some_and(|at| at.elapsed() < REOFFER_AFTER)
        {
            continue;
        }
        let tag = circle_tag(&personal.circle_id);
        let pending = daemon.list().iter().any(|s| {
            read_offers(s)
                .iter()
                .any(|o| o.circle_tag == tag && same_key(&o.to, key) && !o.is_expired(Utc::now()))
        });
        if pending {
            continue;
        }
        match send(daemon, key, &personal.circle_id) {
            Ok(_) => {
                offered.insert(slot, std::time::Instant::now());
            }
            // Shares no Circle yet, or runs an older build: try again later.
            Err(e) => tracing::debug!("[offers] personal Circle not offered yet: {e}"),
        }
    }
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

/// A member of a Circle that proves this user there.
#[derive(Debug, Clone)]
struct Member {
    peer: String,
    /// The key it signs with.
    key: String,
    /// The roster device it stands for: its own key, or, for a daemon a
    /// Suzent device certifies, that device's.
    acts_as: String,
    /// Its offer key, if it published one that its key signed.
    offer_key: Option<OfferPublic>,
}

/// The members of `state` that prove `user_key`, from their owner claims.
fn members(state: &AppState, user_key: &str, roster: Option<&Value>) -> Vec<Member> {
    let all = claims(state);
    let revocations = crate::control::Revocations::from_claims(all.iter().map(|(_, c)| c));
    all.iter()
        .filter_map(|(peer, claim)| {
            claim
                .verified_user_given(peer, &state.circle_id, &revocations)
                .filter(|u| same_key(u, user_key))?;
            member_of(peer, claim, roster)
        })
        .collect()
}

/// What a claim that proves its user says about the member behind it.
fn member_of(
    peer: &str,
    claim: &crate::control::OwnerClaim,
    roster: Option<&Value>,
) -> Option<Member> {
    let key = claim.device_pubkey_hex.clone()?;
    // A claim proves its user by a chain when it has one, and by a
    // certificate only otherwise (`OwnerClaim::verified_user_given`).
    let issuer = claim
        .attestation_chain
        .is_empty()
        .then(|| claim.agent_cert.as_ref()?["body"]["issuer"].as_str())
        .flatten();
    Some(Member {
        peer: peer.to_string(),
        acts_as: issuer.map_or_else(|| key.clone(), str::to_string),
        // The ML-DSA key comes from this device's own roster, not from the
        // claim, which any member could strip it from.
        offer_key: claim.offer_key.as_ref().and_then(|k| {
            let pq_key = roster.and_then(|body| crate::roster::listed_pq_key(body, &key));
            k.verified_full(&key, pq_key.as_deref())
        }),
        key,
    })
}

/// Where a device of this user shows up in a Circle: the member that is the
/// device, or failing that one it certifies, with its verified offer key.
fn find_device(
    state: &AppState,
    user_key: &str,
    device_key: &str,
    roster: Option<&Value>,
) -> Option<(String, Option<OfferPublic>)> {
    pick(members(state, user_key, roster), device_key).map(|m| (m.peer, m.offer_key))
}

fn pick(members: Vec<Member>, device_key: &str) -> Option<Member> {
    let (own, certified): (Vec<_>, Vec<_>) = members
        .into_iter()
        .filter(|m| same_key(&m.acts_as, device_key))
        .partition(|m| same_key(&m.key, device_key));
    // Of the daemons one device certifies, one that can take an offer.
    let mut certified = certified;
    certified.sort_by_key(|m| m.offer_key.is_none());
    own.into_iter()
        .next()
        .or_else(|| certified.into_iter().next())
}

/// Whether roster device `key` is this one: this daemon's own key, or the
/// device it stands for.
fn is_me(me: &str, standing: Option<&str>, key: &str) -> bool {
    same_key(key, me) || standing.is_some_and(|s| same_key(key, s))
}

fn roster_lists(device: &DeviceIdentity, key: &str) -> bool {
    device
        .roster_body()
        .is_some_and(|body| crate::roster::lists_device(&body, key))
}

/// Whether the member signing with `key` in `state` is one of the user's
/// devices: listed itself, or certified by a listed device.
fn sender_is_mine(device: &DeviceIdentity, state: &AppState, key: &str) -> bool {
    if roster_lists(device, key) {
        return true;
    }
    let Some(user) = device.user_pubkey_hex.as_deref() else {
        return false;
    };
    members(state, user, device.roster_body().as_ref())
        .iter()
        .any(|m| same_key(&m.key, key) && roster_lists(device, &m.acts_as))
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
    let standing = device.standing_key();
    let states = daemon.list();
    let now = Utc::now();
    let mut out = Vec::new();
    for entry in body["devices"].as_array().into_iter().flatten() {
        let key = entry["device_key"].as_str().unwrap_or_default();
        if !crate::roster::lists_device(&body, key) {
            continue;
        }
        let this_device = is_me(&me, standing.as_deref(), key);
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
            let Some((peer, offer_key)) = find_device(state, &user, key, Some(&body)) else {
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
            .map(|s| json!({ "id": s.circle_id, "name": s.circle_name, "personal": is_personal(&s.circle_name) }))
            .collect(),
    )
}

/// Offer `circle_id` to the user's device `to`. Answers in how many shared
/// Circles the offer was left.
pub fn send(daemon: &DaemonState, to: &str, circle_id: &str) -> Result<usize> {
    let device = DeviceIdentity::load().context("no device identity")?;
    let me = device.device_pubkey_hex()?;
    if is_me(&me, device.standing_key().as_deref(), to) {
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
    let roster = device.roster_body();
    let shared: Vec<(&AppState, OfferPublic)> = states
        .iter()
        .filter_map(|s| {
            let (_, key) = find_device(s, &user, to, roster.as_ref())?;
            key.map(|k| (s, k))
        })
        .collect();
    if states
        .iter()
        .find(|s| s.circle_id == circle.circle_id)
        .is_some_and(|s| find_device(s, &user, to, roster.as_ref()).is_some())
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
        offer_key,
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

/// `sender_is_mine`: whether the member that signed it is one of the user's
/// devices, or a daemon one of them certifies ([`sender_is_mine`]).
pub(crate) fn judge(
    device: &DeviceIdentity,
    offer: &Offer,
    sender_is_mine: bool,
    now: DateTime<Utc>,
) -> Verdict {
    let Ok(me) = device.device_pubkey_hex() else {
        return Verdict::Ignore;
    };
    let standing = device.standing_key();
    if !is_me(&me, standing.as_deref(), &offer.to) {
        // An expired offer from this device is cleaned up by it.
        if same_key(&offer.from, &me) && offer.is_expired(now) {
            return Verdict::Drop;
        }
        return Verdict::Ignore;
    }
    if !sender_is_mine {
        warn!("[offers] dropped an offer from a device this identity does not list");
        return Verdict::Drop;
    }
    let sender_pq = device
        .roster_body()
        .and_then(|body| crate::roster::listed_pq_key(&body, &offer.from));
    match offer.open(device, sender_pq.as_deref(), now) {
        Ok(uri) => Verdict::Enter(uri),
        // Made for the device this daemon stands for, so perhaps sealed for
        // another daemon it certifies: that one opens it.
        Err(_) if !same_key(&offer.to, &me) => Verdict::Ignore,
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
            let from_mine = sender_is_mine(&device, state, &offer.from);
            match judge(&device, &offer, from_mine, now) {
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
                    let have: Vec<String> = device
                        .user_pubkey_hex
                        .as_deref()
                        .map(personal_circles)
                        .unwrap_or_default()
                        .into_iter()
                        .map(|c| c.circle_id)
                        .collect();
                    if !takes_personal(&have, &name, &payload.circle_id) {
                        // This device keeps the personal Circle it has.
                        drop.push(offer.id);
                        continue;
                    }
                    let args = crate::cli::EnterArgs {
                        target: uri,
                        secret: None,
                        dir: personal_workspace(&name, &payload.circle_id),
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
        let started = std::time::Instant::now();
        let mut offered = std::collections::HashMap::new();
        let mut wait = FIRST_LOOK;
        loop {
            tokio::select! {
                _ = daemon.shutdown_token.cancelled() => break,
                _ = tokio::time::sleep(wait) => {}
            }
            wait = INTERVAL;
            take_offers(&daemon).await;
            tend_personal(&daemon, started, &mut offered).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        Utc::now()
    }

    /// A device that publishes an ML-KEM key gets offers sealed under X25519
    /// and ML-KEM together; one that does not still gets X25519 offers.
    #[test]
    fn offers_are_sealed_to_the_hybrid_key_when_there_is_one() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        assert!(key.hybrid.is_some());
        let seal = |key: &OfferPublic| {
            Offer::seal(
                &laptop,
                &to,
                key,
                "c",
                "enoxian://v3/x",
                now() + chrono::Duration::hours(1),
            )
            .unwrap()
        };
        let hybrid = seal(&key);
        assert!(hybrid.kem.is_some());
        assert_eq!(
            hybrid.open(&desktop, None, now()).unwrap(),
            "enoxian://v3/x"
        );

        let classical = seal(&OfferPublic::classical(key.x25519));
        assert!(classical.kem.is_none());
        assert_eq!(
            classical.open(&desktop, None, now()).unwrap(),
            "enoxian://v3/x"
        );

        // Swapping the ML-KEM ciphertext for another breaks the signature.
        let mut swapped = hybrid.clone();
        swapped.kem = seal(&key).kem;
        assert!(swapped.open(&desktop, None, now()).is_err());
    }

    /// Once the sender's ML-DSA key is known, its Ed25519 signature alone no
    /// longer opens an offer.
    #[test]
    fn a_known_ml_dsa_key_makes_both_signatures_required() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            &key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        let pq = laptop.device_pq_public().unwrap();
        let mut stripped = offer.clone();
        stripped.pq_sig = None;
        assert!(
            stripped.is_signed(Some(&pq)),
            "a sender that has not signed with ML-DSA yet, as an older enoxian"
        );
        assert!(offer.is_signed(Some(&pq)));
        assert!(offer.open(&desktop, Some(&pq), now()).is_ok());

        assert!(
            stripped.is_signed(None),
            "Ed25519 alone, for a sender with no ML-DSA key"
        );
        assert!(
            !stripped.is_signed(Some(&pq)),
            "stripped, once the sender has signed with ML-DSA"
        );
        let other = desktop.device_pq_public().unwrap();
        assert!(
            !offer.is_signed(Some(&other)),
            "signed by another ML-DSA key"
        );
    }

    /// The hybrid half of an offer key counts only when signed by both of the
    /// device's keys once it has signed with ML-DSA; after that, nothing is
    /// sealed to a key whose hybrid half lacks that signature.
    #[test]
    fn the_hybrid_half_of_an_offer_key_needs_both_signatures() {
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let pq = desktop.device_pq_public().unwrap();
        let published = OfferKey::of(&desktop).unwrap();

        let mut no_pq_sig = published.clone();
        no_pq_sig.hybrid_pq_sig = None;
        let key = no_pq_sig.verified_full(&to, Some(&pq)).unwrap();
        assert!(
            key.hybrid.is_some(),
            "Ed25519 vouches for it until the device has signed with ML-DSA"
        );

        assert!(published
            .verified_full(&to, Some(&pq))
            .unwrap()
            .hybrid
            .is_some());

        assert!(
            no_pq_sig.verified_full(&to, Some(&pq)).is_none(),
            "stripped, once the device has signed with ML-DSA"
        );

        let mut other_kem = published.clone();
        other_kem.mlkem_hex = OfferKey::of(&DeviceIdentity::generate("x".into()))
            .unwrap()
            .mlkem_hex;
        assert!(other_kem.verified_full(&to, None).unwrap().hybrid.is_none());

        // An older device's key: X25519 only.
        let mut old = published;
        old.mlkem_hex = None;
        old.hybrid_sig = None;
        old.hybrid_pq_sig = None;
        assert_eq!(old.verified_full(&to, None).unwrap().hybrid, None);
    }

    #[test]
    fn an_offer_opens_only_for_its_device() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let stranger = DeviceIdentity::generate("stranger".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            &key,
            "circle-1",
            "enoxian://v3/abc",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        assert!(offer.is_signed(None));
        assert_eq!(
            offer.open(&desktop, None, now()).unwrap(),
            "enoxian://v3/abc"
        );
        assert!(offer.open(&stranger, None, now()).is_err());
        assert_eq!(offer.circle_tag, circle_tag("circle-1"));
        assert!(!offer.ct.contains("enoxian"));
    }

    #[test]
    fn a_tampered_offer_is_refused() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            &key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();

        let mut later = offer.clone();
        later.expires_at += 3600;
        assert!(later.open(&desktop, None, now()).is_err());

        let mut flipped = offer.clone();
        let mut ct = hex::decode(&flipped.ct).unwrap();
        *ct.last_mut().unwrap() ^= 1;
        flipped.ct = hex::encode(ct);
        assert!(flipped.open(&desktop, None, now()).is_err());

        let expired = Offer::seal(
            &laptop,
            &to,
            &key,
            "c",
            "enoxian://v3/x",
            now() - chrono::Duration::seconds(1),
        )
        .unwrap();
        assert!(expired.open(&desktop, None, now()).is_err());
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
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        let live = Offer::seal(
            &laptop,
            &to,
            &key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::days(7),
        )
        .unwrap();
        let old = Offer::seal(
            &laptop,
            &to,
            &key,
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
    fn the_personal_circle_with_the_smaller_id_wins() {
        let name = personal_name("08011220".to_string().as_str());
        let name = if is_personal(&name) {
            name
        } else {
            format!("{PERSONAL_PREFIX}x")
        };
        assert!(takes_personal(&[], &name, "b"));
        assert!(takes_personal(&["c".into()], &name, "b"));
        assert!(!takes_personal(&["a".into()], &name, "b"));
        assert!(!takes_personal(&["b".into()], &name, "b"));
        // Any other Circle is taken whatever personal Circles there are.
        assert!(takes_personal(&["a".into()], "research", "b"));
        assert!(personal_workspace("research", "b").is_none());
    }

    #[test]
    fn offers_from_devices_outside_the_roster_are_dropped() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let to = desktop.device_pubkey_hex().unwrap();
        let key = OfferKey::of(&desktop)
            .unwrap()
            .verified_full(&to, None)
            .unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            &key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        // No roster on the desktop: nobody vouches for the laptop.
        let from_mine = roster_lists(&desktop, &offer.from);
        assert_eq!(judge(&desktop, &offer, from_mine, now()), Verdict::Drop);
        // Someone else's offer is left alone.
        let third = DeviceIdentity::generate("third".into());
        assert_eq!(judge(&third, &offer, true, now()), Verdict::Ignore);
    }

    /// A Suzent device in its user's roster, and an enoxian daemon on the
    /// same computer that it certifies.
    fn suzent_and_daemon() -> (DeviceIdentity, DeviceIdentity) {
        use crate::identity::{ChainLink, UserIdentity};
        let (user, _) = UserIdentity::generate("suzy".into()).unwrap();
        let mut suzent = DeviceIdentity::generate("suzent".into());
        let pk = suzent.device_pubkey_hex().unwrap();
        suzent.user_handle = Some("suzy".into());
        suzent.user_pubkey_hex = Some(user.pubkey_hex().unwrap());
        suzent.attestation_chain = vec![ChainLink {
            signer_pubkey_hex: user.pubkey_hex().unwrap(),
            subject_pubkey_hex: pk.clone(),
            sig: user.attest_device(&pk).unwrap(),
            subject_pq_key: None,
            pq_sig: None,
        }];
        let roster = crate::identity::test_roster(&suzent, 3, &[&suzent], &[]);
        let mut enox = DeviceIdentity::generate("enox".into());
        let cert = crate::identity::test_cert(&suzent, &enox, now().timestamp() - 60);
        enox.adopt_suzent_cert(
            "suzy".into(),
            suzent.user_pubkey_hex.clone().unwrap(),
            &cert,
            &roster,
        )
        .unwrap();
        enox.take_roster(&roster, crate::roster::now()).unwrap();
        (suzent, enox)
    }

    #[test]
    fn a_certified_daemon_stands_for_its_suzent_device() {
        let (suzent, enox) = suzent_and_daemon();
        let suzent_key = suzent.device_pubkey_hex().unwrap();
        assert!(enox.roster_entry().is_none());
        assert!(same_key(&enox.standing_key().unwrap(), &suzent_key));
        assert!(enox.standing_entry().unwrap()["can_link"] == true);
        // It is still no device of its own: it may not sign the roster.
        assert!(enox.roster_refusal().is_some());
        // A device with no certificate stands for nothing.
        assert!(DeviceIdentity::generate("x".into())
            .standing_key()
            .is_none());
    }

    #[test]
    fn an_offer_for_a_suzent_device_opens_on_the_daemon_it_certifies() {
        let (suzent, enox) = suzent_and_daemon();
        let laptop = DeviceIdentity::generate("laptop".into());
        let to = suzent.device_pubkey_hex().unwrap();
        let enox_key = enox.device_pubkey_hex().unwrap();
        let offer_key = OfferKey::of(&enox)
            .unwrap()
            .verified_full(&enox_key, None)
            .unwrap();
        let offer = Offer::seal(
            &laptop,
            &to,
            &offer_key,
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        assert_eq!(
            judge(&enox, &offer, true, now()),
            Verdict::Enter("enoxian://v3/x".into())
        );
        assert_eq!(judge(&enox, &offer, false, now()), Verdict::Drop);

        // Sealed for another daemon the same device certifies: left for it.
        let other = DeviceIdentity::generate("other".into());
        let other_key = other.device_pubkey_hex().unwrap();
        let theirs = Offer::seal(
            &laptop,
            &to,
            &OfferKey::of(&other)
                .unwrap()
                .verified_full(&other_key, None)
                .unwrap(),
            "c",
            "enoxian://v3/x",
            now() + chrono::Duration::hours(1),
        )
        .unwrap();
        assert_eq!(judge(&enox, &theirs, true, now()), Verdict::Ignore);
    }

    #[test]
    fn a_device_is_found_as_itself_before_a_daemon_it_certifies() {
        let member = |key: &str, acts_as: &str, offer: bool| Member {
            peer: format!("peer-{key}"),
            key: key.into(),
            acts_as: acts_as.into(),
            offer_key: offer.then_some(OfferPublic::classical([0; 32])),
        };
        let a = DeviceIdentity::generate("a".into())
            .device_pubkey_hex()
            .unwrap();
        let b = DeviceIdentity::generate("b".into())
            .device_pubkey_hex()
            .unwrap();
        let c = DeviceIdentity::generate("c".into())
            .device_pubkey_hex()
            .unwrap();
        // b and c are daemons that device a certifies; only c can take offers.
        let found = pick(vec![member(&b, &a, false), member(&c, &a, true)], &a).unwrap();
        assert_eq!(found.key, c);
        // a itself, when there, comes first.
        let found = pick(vec![member(&c, &a, true), member(&a, &a, false)], &a).unwrap();
        assert_eq!(found.key, a);
        assert!(pick(vec![member(&c, &a, true)], &b).is_none());
    }
}
