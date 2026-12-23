//! Sealing a private message for a set of devices.
//!
//! Each device publishes a [`DmKey`] in its owner claim: an X25519 key and an
//! ML-KEM-768 encapsulation key, signed together by its device key so no other
//! member can swap in their own. A message is encrypted once under a fresh
//! content key, and that key is wrapped for every recipient device under a
//! secret both halves contribute to, so an attacker has to break X25519 *and*
//! ML-KEM to read it. Recording the Circle today and decrypting it on a
//! quantum computer later is the attack the second half is there for.
//!
//! The envelope is signed by the sending device's key, and names the sending
//! peer and each recipient peer in the clear: that much is what other members
//! of the Circle can see (who wrote to whom, when, and how much).

use anyhow::{bail, Context, Result};
use chacha20poly1305::aead::{Aead, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, KeyInit, Nonce};
use hkdf::Hkdf;
use ml_kem::{Decapsulate, KeyExport, MlKem768};
use rand::TryRng;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use suzent_identity::keys::framed;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::identity::DeviceIdentity;

const DM_KEY_DOMAIN: &[u8] = b"enoxian-dm-key-v1";
const ENVELOPE_DOMAIN: &[u8] = b"enoxian-dm-envelope-v1";
const WRAP_INFO: &[u8] = b"enoxian-dm/wrap-v1";

/// Envelope format version.
pub const VERSION: u8 = 1;

/// Size of an ML-KEM-768 encapsulation key.
const EK_LEN: usize = 1184;

type DecapsulationKey = ml_kem::DecapsulationKey<MlKem768>;
type EncapsulationKey = ml_kem::EncapsulationKey<MlKem768>;

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut out)
        .map_err(|e| anyhow::anyhow!("reading OS entropy failed: {e}"))?;
    Ok(out)
}

fn kem_secret(device: &DeviceIdentity) -> Result<DecapsulationKey> {
    let seed = device.dm_kem_seed()?;
    Ok(DecapsulationKey::from_seed(ml_kem::Seed::from(seed)))
}

// ── Keys ─────────────────────────────────────────────────────────────────────

/// A device's published keys for private messages, signed by its device key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmKey {
    /// hex of the X25519 public key.
    pub x25519: String,
    /// hex of the ML-KEM-768 encapsulation key.
    pub mlkem: String,
    /// hex(sign(device key, framed(DM_KEY_DOMAIN, x25519 || mlkem)))
    pub sig: String,
    /// The device's ML-DSA-65 signature over the same bytes. Required when the
    /// device's identity proves an ML-DSA key, so neither half can be forged
    /// alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_sig: Option<String>,
}

/// Whether both halves of a hybrid signature hold: the Ed25519 one always,
/// the ML-DSA one whenever the signer has a proven ML-DSA key.
fn hybrid_ok(
    device_key: &str,
    pq_key: Option<&str>,
    message: &[u8],
    sig: &str,
    pq_sig: Option<&str>,
) -> bool {
    suzent_identity::keys::verify(device_key, message, sig)
        && match pq_key {
            None => true,
            Some(pq_key) => {
                pq_sig.is_some_and(|pq_sig| suzent_identity::pq::verify_pq(pq_key, message, pq_sig))
            }
        }
}

/// A [`DmKey`] whose signature checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicDmKey {
    pub x25519: [u8; 32],
    pub mlkem: Vec<u8>,
}

fn key_bytes(x25519: &[u8], mlkem: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(x25519.len() + mlkem.len());
    bytes.extend_from_slice(x25519);
    bytes.extend_from_slice(mlkem);
    framed(DM_KEY_DOMAIN, &bytes)
}

impl DmKey {
    /// This device's keys.
    pub fn of(device: &DeviceIdentity) -> Result<Self> {
        let x = PublicKey::from(&device.dm_x25519_secret()?);
        let ek = kem_secret(device)?.encapsulation_key().to_bytes();
        let bytes = key_bytes(x.as_bytes(), ek.as_slice());
        let sig = device
            .device_keypair()?
            .sign(&bytes)
            .map_err(|e| anyhow::anyhow!("signing the message key failed: {e}"))?;
        Ok(Self {
            x25519: hex::encode(x.as_bytes()),
            mlkem: hex::encode(ek.as_slice()),
            sig: hex::encode(sig),
            pq_sig: Some(suzent_identity::pq::pq_sign(
                &device.device_pq_key()?,
                &bytes,
            )),
        })
    }

    /// The keys, if `device_key`, and `pq_key` when the device has one,
    /// signed them.
    pub fn verified(&self, device_key: &str, pq_key: Option<&str>) -> Option<PublicDmKey> {
        let x: [u8; 32] = hex::decode(&self.x25519).ok()?.try_into().ok()?;
        let mlkem = hex::decode(&self.mlkem).ok()?;
        if mlkem.len() != EK_LEN {
            return None;
        }
        hybrid_ok(
            device_key,
            pq_key,
            &key_bytes(&x, &mlkem),
            &self.sig,
            self.pq_sig.as_deref(),
        )
        .then_some(PublicDmKey { x25519: x, mlkem })
    }
}

// ── Envelopes ────────────────────────────────────────────────────────────────

/// The content key, wrapped for one recipient device.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Wrap {
    /// The recipient's peer id in this Circle.
    pub peer: String,
    /// hex of the ephemeral X25519 key.
    pub epk: String,
    /// hex of the ML-KEM ciphertext.
    pub kem: String,
    /// hex(nonce || wrapped content key).
    pub key: String,
}

/// One private message as it sits in the Circle's control doc.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Envelope {
    pub v: u8,
    pub id: String,
    /// Peer id of the device that sent it.
    pub from_peer: String,
    /// Device key of the device that sent it.
    pub from_key: String,
    /// Unix seconds.
    pub ts: i64,
    /// Unix seconds after which any device may remove it.
    pub expires_at: i64,
    pub to: Vec<Wrap>,
    /// hex(nonce || ciphertext) of the message.
    pub body: String,
    /// hex(sign(sender device key, [`Envelope::signed_bytes`])).
    pub sig: String,
    /// The sender device's ML-DSA-65 signature over the same bytes; see
    /// [`DmKey::pq_sig`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pq_sig: Option<String>,
}

/// A device to seal for.
#[derive(Debug, Clone)]
pub struct Recipient {
    pub peer: String,
    pub key: PublicDmKey,
}

fn wrap_key(
    x_shared: &[u8; 32],
    kem_shared: &[u8],
    epk: &[u8; 32],
    kem_ct: &[u8],
    recipient: &PublicDmKey,
    id: &str,
) -> [u8; 32] {
    let mut ikm = Vec::with_capacity(64);
    ikm.extend_from_slice(x_shared);
    ikm.extend_from_slice(kem_shared);
    // Binds the secret to everything that produced it, so neither half can be
    // lifted into another envelope or recipient.
    let mut salt = Sha256::new();
    salt.update(epk);
    salt.update(kem_ct);
    salt.update(recipient.x25519);
    salt.update(&recipient.mlkem);
    let salt = salt.finalize();
    let mut info = WRAP_INFO.to_vec();
    info.extend_from_slice(id.as_bytes());
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&salt), &ikm)
        .expand(&info, &mut out)
        .expect("HKDF output length is within bounds");
    out
}

fn encrypt(key: &[u8; 32], plain: &[u8], aad: &[u8]) -> Result<String> {
    let nonce = random::<12>()?;
    let ct = ChaCha20Poly1305::new(&Key::from(*key))
        .encrypt(&Nonce::from(nonce), Payload { msg: plain, aad })
        .map_err(|_| anyhow::anyhow!("encryption failed"))?;
    let mut out = nonce.to_vec();
    out.extend_from_slice(&ct);
    Ok(hex::encode(out))
}

fn decrypt(key: &[u8; 32], sealed: &str, aad: &[u8]) -> Result<Vec<u8>> {
    let raw = hex::decode(sealed).context("not hex")?;
    if raw.len() < 12 + 16 {
        bail!("too short");
    }
    let (nonce, body) = raw.split_at(12);
    let nonce: [u8; 12] = nonce.try_into().expect("split at 12");
    ChaCha20Poly1305::new(&Key::from(*key))
        .decrypt(&Nonce::from(nonce), Payload { msg: body, aad })
        .map_err(|_| anyhow::anyhow!("does not open with this key"))
}

impl Envelope {
    fn signed_bytes(&self) -> Vec<u8> {
        let body = json!([
            self.v,
            self.id,
            self.from_peer,
            self.from_key,
            self.ts,
            self.expires_at,
            self.to,
            self.body
        ]);
        framed(ENVELOPE_DOMAIN, body.to_string().as_bytes())
    }

    /// Seal `plain` for `recipients`.
    pub fn seal(
        sender: &DeviceIdentity,
        from_peer: &str,
        id: &str,
        ts: i64,
        expires_at: i64,
        recipients: &[Recipient],
        plain: &[u8],
    ) -> Result<Self> {
        let content_key = random::<32>()?;
        let body = encrypt(&content_key, plain, id.as_bytes())?;
        let mut to = Vec::with_capacity(recipients.len());
        for recipient in recipients {
            let ephemeral = StaticSecret::from(random::<32>()?);
            let epk = PublicKey::from(&ephemeral);
            let x_shared = ephemeral.diffie_hellman(&PublicKey::from(recipient.key.x25519));
            let ek_array = ml_kem::array::Array::try_from(recipient.key.mlkem.as_slice())
                .map_err(|_| anyhow::anyhow!("a recipient's ML-KEM key is malformed"))?;
            let ek = EncapsulationKey::new(&ek_array)
                .map_err(|_| anyhow::anyhow!("a recipient's ML-KEM key is invalid"))?;
            let m = ml_kem::B32::from(random::<32>()?);
            let (kem_ct, kem_shared) = ek.encapsulate_deterministic(&m);
            let key = wrap_key(
                x_shared.as_bytes(),
                kem_shared.as_slice(),
                epk.as_bytes(),
                kem_ct.as_slice(),
                &recipient.key,
                id,
            );
            let mut aad = id.as_bytes().to_vec();
            aad.extend_from_slice(recipient.peer.as_bytes());
            to.push(Wrap {
                peer: recipient.peer.clone(),
                epk: hex::encode(epk.as_bytes()),
                kem: hex::encode(kem_ct.as_slice()),
                key: encrypt(&key, &content_key, &aad)?,
            });
        }
        let mut envelope = Envelope {
            v: VERSION,
            id: id.to_string(),
            from_peer: from_peer.to_string(),
            from_key: sender.device_pubkey_hex()?,
            ts,
            expires_at,
            to,
            body,
            sig: String::new(),
            pq_sig: None,
        };
        let bytes = envelope.signed_bytes();
        let sig = sender
            .device_keypair()?
            .sign(&bytes)
            .map_err(|e| anyhow::anyhow!("signing the message failed: {e}"))?;
        envelope.sig = hex::encode(sig);
        envelope.pq_sig = Some(suzent_identity::pq::pq_sign(
            &sender.device_pq_key()?,
            &bytes,
        ));
        Ok(envelope)
    }

    /// Whether the device key it names as sender signed it, and so did the
    /// sender's ML-DSA key `pq_key` when the sender has one.
    pub fn is_signed(&self, pq_key: Option<&str>) -> bool {
        hybrid_ok(
            &self.from_key,
            pq_key,
            &self.signed_bytes(),
            &self.sig,
            self.pq_sig.as_deref(),
        )
    }

    /// Whether it was sealed for the peer `peer`.
    pub fn is_for(&self, peer: &str) -> bool {
        self.to.iter().any(|w| w.peer == peer)
    }

    /// Open it as `me`, the device behind peer `peer`, checking both halves of
    /// the signature against the sender's `pq_key`. Whether the sender is who
    /// it says is the caller's to ask.
    pub fn open(&self, me: &DeviceIdentity, peer: &str, pq_key: Option<&str>) -> Result<Vec<u8>> {
        if self.v != VERSION {
            bail!("unsupported message version {}", self.v);
        }
        if !self.is_signed(pq_key) {
            bail!("the message's signature does not match its sender");
        }
        let wrap = self
            .to
            .iter()
            .find(|w| w.peer == peer)
            .context("the message is not for this device")?;
        let own = PublicDmKey {
            x25519: *PublicKey::from(&me.dm_x25519_secret()?).as_bytes(),
            mlkem: kem_secret(me)?.encapsulation_key().to_bytes().to_vec(),
        };
        let epk: [u8; 32] = hex::decode(&wrap.epk)
            .ok()
            .and_then(|b| b.try_into().ok())
            .context("the ephemeral key is malformed")?;
        let kem_ct = hex::decode(&wrap.kem).context("the ML-KEM ciphertext is not hex")?;
        let ct = ml_kem::Ciphertext::<MlKem768>::try_from(kem_ct.as_slice())
            .map_err(|_| anyhow::anyhow!("the ML-KEM ciphertext is malformed"))?;
        let kem_shared = kem_secret(me)?.decapsulate(&ct);
        let x_shared = me.dm_x25519_secret()?.diffie_hellman(&PublicKey::from(epk));
        let key = wrap_key(
            x_shared.as_bytes(),
            kem_shared.as_slice(),
            &epk,
            &kem_ct,
            &own,
            &self.id,
        );
        let mut aad = self.id.as_bytes().to_vec();
        aad.extend_from_slice(peer.as_bytes());
        let content: [u8; 32] = decrypt(&key, &wrap.key, &aad)
            .context("the message key does not open with this device's key")?
            .try_into()
            .map_err(|_| anyhow::anyhow!("the message key is malformed"))?;
        decrypt(&content, &self.body, self.id.as_bytes()).context("the message does not open")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipient(device: &DeviceIdentity, peer: &str) -> Recipient {
        let key = DmKey::of(device)
            .unwrap()
            .verified(&device.device_pubkey_hex().unwrap(), None)
            .unwrap();
        Recipient {
            peer: peer.into(),
            key,
        }
    }

    #[test]
    fn a_message_opens_for_each_recipient_and_nobody_else() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let desktop = DeviceIdentity::generate("desktop".into());
        let bob = DeviceIdentity::generate("bob".into());
        let mallory = DeviceIdentity::generate("mallory".into());
        let env = Envelope::seal(
            &laptop,
            "peer-laptop",
            "m1",
            1,
            2,
            &[
                recipient(&desktop, "peer-desktop"),
                recipient(&bob, "peer-bob"),
            ],
            b"hello",
        )
        .unwrap();
        assert_eq!(env.open(&desktop, "peer-desktop", None).unwrap(), b"hello");
        assert_eq!(env.open(&bob, "peer-bob", None).unwrap(), b"hello");
        // Not listed, and listed under someone else's peer.
        assert!(env.open(&mallory, "peer-mallory", None).is_err());
        assert!(env.open(&mallory, "peer-bob", None).is_err());
        // The ciphertext says nothing of the text.
        let raw = serde_json::to_string(&env).unwrap();
        assert!(!raw.contains("hello") && !raw.contains(&hex::encode("hello")));
    }

    #[test]
    fn tampering_breaks_the_signature() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let bob = DeviceIdentity::generate("bob".into());
        let mut env =
            Envelope::seal(&laptop, "p1", "m1", 1, 2, &[recipient(&bob, "p2")], b"hi").unwrap();
        env.expires_at += 100;
        assert!(!env.is_signed(None));
        assert!(env.open(&bob, "p2", None).is_err());
    }

    #[test]
    fn a_key_signed_by_another_device_is_refused() {
        let desktop = DeviceIdentity::generate("desktop".into());
        let mallory = DeviceIdentity::generate("mallory".into());
        let forged = DmKey {
            x25519: DmKey::of(&mallory).unwrap().x25519,
            ..DmKey::of(&desktop).unwrap()
        };
        let key = desktop.device_pubkey_hex().unwrap();
        assert!(forged.verified(&key, None).is_none());
        assert!(DmKey::of(&desktop).unwrap().verified(&key, None).is_some());
        // Derived from the seed: the same every time.
        assert_eq!(
            DmKey::of(&desktop).unwrap().mlkem,
            DmKey::of(&desktop).unwrap().mlkem
        );
    }

    #[test]
    fn a_post_quantum_sender_needs_both_signatures() {
        let laptop = DeviceIdentity::generate("laptop".into());
        let bob = DeviceIdentity::generate("bob".into());
        let pq = laptop.device_pq_public().unwrap();
        let other_pq = bob.device_pq_public().unwrap();
        let env =
            Envelope::seal(&laptop, "p1", "m1", 1, 2, &[recipient(&bob, "p2")], b"hi").unwrap();
        assert!(env.is_signed(Some(&pq)));
        assert_eq!(env.open(&bob, "p2", Some(&pq)).unwrap(), b"hi");
        // Another ML-DSA key, or none at all, does not pass for the sender's.
        assert!(!env.is_signed(Some(&other_pq)));
        let stripped = Envelope {
            pq_sig: None,
            ..env.clone()
        };
        assert!(!stripped.is_signed(Some(&pq)));
        assert!(stripped.open(&bob, "p2", Some(&pq)).is_err());
        // Tampering breaks the ML-DSA half as well.
        let mut tampered = env.clone();
        tampered.ts += 1;
        tampered.sig = Envelope::seal(&laptop, "p1", "m1", 2, 2, &[], b"")
            .unwrap()
            .sig;
        assert!(!tampered.is_signed(Some(&pq)));

        let key = DmKey::of(&laptop).unwrap();
        let device_key = laptop.device_pubkey_hex().unwrap();
        assert!(key.verified(&device_key, Some(&pq)).is_some());
        assert!(key.verified(&device_key, Some(&other_pq)).is_none());
        let unsigned = DmKey {
            pq_sig: None,
            ..key
        };
        assert!(unsigned.verified(&device_key, Some(&pq)).is_none());
    }
}
