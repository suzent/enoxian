//! Invites one device seals for another of the same user.
//!
//! The format and its cryptography only: finding the devices, leaving offers
//! in a shared Circle and entering the Circle one admits to are the daemon's.

use anyhow::{bail, Context, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use chrono::{DateTime, Utc};
use hkdf::Hkdf;
use rand::TryRng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use suzent_identity::keys::framed;
use uuid::Uuid;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::identity::{same_key, DeviceIdentity};

const OFFER_KEY_DOMAIN: &[u8] = b"enoxian-device-offer-key-v1";
/// Signs the hybrid offer key: X25519 and ML-KEM-768 together.
const OFFER_KEY_V2_DOMAIN: &[u8] = b"enoxian-device-offer-key-v2";
/// Label of the hybrid KEM key an offer is sealed under.
const HYBRID_SEAL_LABEL: &[u8] = b"enoxian-device-offer/seal-v2";
const OFFER_DOMAIN: &[u8] = b"enoxian-device-offer-v1";
const SEAL_INFO: &[u8] = b"enoxian-device-offer/seal";
const CIRCLE_TAG_DOMAIN: &[u8] = b"enoxian-device-offer/circle";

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

/// Whether roster device `key` is this one: this daemon's own key, or the
/// device it stands for.
pub fn is_me(me: &str, standing: Option<&str>, key: &str) -> bool {
    same_key(key, me) || standing.is_some_and(|s| same_key(key, s))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::control::DEVICE_OFFERS_KEY;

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
}
