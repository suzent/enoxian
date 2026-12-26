//! Hybrid key encapsulation: X25519 and ML-KEM-768 together.
//!
//! Every place enoxian seals something to another device's public key goes
//! through here, so they all combine the two halves the same way. The shared
//! key comes from both a classical X25519 secret and an ML-KEM-768 secret, so
//! reading what it protects takes breaking both. ML-KEM is the half that holds
//! against a future quantum computer, which matters for anything recorded
//! today and kept ("harvest now, decrypt later"); X25519 is the half that
//! holds if ML-KEM itself turns out to be weaker than believed.
//!
//! The combiner hashes both public keys and both ciphertexts into the salt, so
//! neither half can be lifted into another exchange, and every caller passes
//! its own `label` so no two protocols ever derive the same key.

use anyhow::{Context, Result};
use hkdf::Hkdf;
use ml_kem::{Decapsulate, KeyExport, MlKem768};
use rand::TryRng;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

/// Size of an ML-KEM-768 encapsulation (public) key.
pub const MLKEM_PUBLIC_LEN: usize = 1184;
/// Size of an ML-KEM-768 ciphertext.
pub const MLKEM_CIPHERTEXT_LEN: usize = 1088;

type DecapsulationKey = ml_kem::DecapsulationKey<MlKem768>;
type EncapsulationKey = ml_kem::EncapsulationKey<MlKem768>;

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut out = [0u8; N];
    rand::rngs::SysRng
        .try_fill_bytes(&mut out)
        .map_err(|e| anyhow::anyhow!("reading OS entropy failed: {e}"))?;
    Ok(out)
}

// ── ML-KEM on its own ────────────────────────────────────────────────────────

/// An ML-KEM-768 key pair. Used on its own where an X25519 exchange already
/// exists and only the post-quantum half has to be added (see `pairing`).
pub struct MlKemSecret(DecapsulationKey);

impl MlKemSecret {
    /// A key pair from 64 bytes of seed (FIPS 203 `d || z`).
    pub fn from_seed(seed: [u8; 64]) -> Self {
        Self(DecapsulationKey::from_seed(ml_kem::Seed::from(seed)))
    }

    /// A fresh key pair, for one exchange.
    pub fn generate() -> Result<Self> {
        Ok(Self::from_seed(random::<64>()?))
    }

    /// The encapsulation key, to publish.
    pub fn public(&self) -> Vec<u8> {
        self.0.encapsulation_key().to_bytes().to_vec()
    }

    /// The shared secret inside `ciphertext`. ML-KEM never fails here: a
    /// ciphertext that was tampered with yields an unrelated secret, so the
    /// AEAD that uses the result is what refuses it.
    pub fn decapsulate(&self, ciphertext: &[u8]) -> Result<[u8; 32]> {
        let ct = ml_kem::Ciphertext::<MlKem768>::try_from(ciphertext)
            .map_err(|_| anyhow::anyhow!("the ML-KEM ciphertext is malformed"))?;
        Ok(self.0.decapsulate(&ct).into())
    }
}

/// Encapsulate to an ML-KEM-768 public key: `(ciphertext, shared secret)`.
pub fn mlkem_encapsulate(public: &[u8]) -> Result<(Vec<u8>, [u8; 32])> {
    anyhow::ensure!(
        public.len() == MLKEM_PUBLIC_LEN,
        "the ML-KEM key is {} bytes, not {MLKEM_PUBLIC_LEN}",
        public.len()
    );
    let bytes = ml_kem::array::Array::try_from(public)
        .map_err(|_| anyhow::anyhow!("the ML-KEM key is malformed"))?;
    let ek =
        EncapsulationKey::new(&bytes).map_err(|_| anyhow::anyhow!("the ML-KEM key is invalid"))?;
    let m = ml_kem::B32::from(random::<32>()?);
    let (ct, shared) = ek.encapsulate_deterministic(&m);
    Ok((ct.to_vec(), shared.into()))
}

// ── X25519 + ML-KEM-768 ──────────────────────────────────────────────────────

/// A device's public key for hybrid sealing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridPublic {
    pub x25519: [u8; 32],
    pub mlkem: Vec<u8>,
}

impl HybridPublic {
    /// `x25519 || mlkem`, the form signed and published.
    pub fn to_bytes(&self) -> Vec<u8> {
        [self.x25519.as_slice(), &self.mlkem].concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        anyhow::ensure!(
            bytes.len() == 32 + MLKEM_PUBLIC_LEN,
            "a hybrid public key is {} bytes, not {}",
            bytes.len(),
            32 + MLKEM_PUBLIC_LEN
        );
        Ok(Self {
            x25519: bytes[..32].try_into().expect("checked length"),
            mlkem: bytes[32..].to_vec(),
        })
    }
}

/// The secret half of a [`HybridPublic`].
pub struct HybridSecret {
    x25519: StaticSecret,
    mlkem: MlKemSecret,
}

/// What travels with a hybrid-sealed message so the recipient can rebuild the
/// key: a fresh X25519 key and an ML-KEM ciphertext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridCiphertext {
    pub epk: [u8; 32],
    pub mlkem: Vec<u8>,
}

impl HybridCiphertext {
    pub fn to_bytes(&self) -> Vec<u8> {
        [self.epk.as_slice(), &self.mlkem].concat()
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        anyhow::ensure!(
            bytes.len() == 32 + MLKEM_CIPHERTEXT_LEN,
            "a hybrid ciphertext is {} bytes, not {}",
            bytes.len(),
            32 + MLKEM_CIPHERTEXT_LEN
        );
        Ok(Self {
            epk: bytes[..32].try_into().expect("checked length"),
            mlkem: bytes[32..].to_vec(),
        })
    }
}

impl HybridSecret {
    /// A key pair from a 32-byte X25519 secret and a 64-byte ML-KEM seed, both
    /// derived by the caller from a key it already keeps.
    pub fn from_parts(x25519: [u8; 32], mlkem_seed: [u8; 64]) -> Self {
        Self {
            x25519: StaticSecret::from(x25519),
            mlkem: MlKemSecret::from_seed(mlkem_seed),
        }
    }

    pub fn public(&self) -> HybridPublic {
        HybridPublic {
            x25519: *PublicKey::from(&self.x25519).as_bytes(),
            mlkem: self.mlkem.public(),
        }
    }

    /// The X25519 half, for a caller that still has to open messages sealed to
    /// it alone by an older peer.
    pub fn x25519(&self) -> &StaticSecret {
        &self.x25519
    }

    /// Rebuild the key a sender derived with [`encapsulate`].
    pub fn decapsulate(&self, ct: &HybridCiphertext, label: &[u8]) -> Result<[u8; 32]> {
        let x_shared = self.x25519.diffie_hellman(&PublicKey::from(ct.epk));
        anyhow::ensure!(
            x_shared.was_contributory(),
            "the sender's X25519 key is not usable"
        );
        let kem_shared = self.mlkem.decapsulate(&ct.mlkem)?;
        Ok(combine(
            x_shared.as_bytes(),
            &kem_shared,
            ct,
            &self.public(),
            label,
        ))
    }
}

/// A fresh key for `recipient`, and what it needs to rebuild it.
pub fn encapsulate(recipient: &HybridPublic, label: &[u8]) -> Result<([u8; 32], HybridCiphertext)> {
    let ephemeral = StaticSecret::from(random::<32>()?);
    let epk = *PublicKey::from(&ephemeral).as_bytes();
    let x_shared = ephemeral.diffie_hellman(&PublicKey::from(recipient.x25519));
    anyhow::ensure!(
        x_shared.was_contributory(),
        "the recipient's X25519 key is not usable"
    );
    let (mlkem, kem_shared) = mlkem_encapsulate(&recipient.mlkem)?;
    let ct = HybridCiphertext { epk, mlkem };
    let key = combine(x_shared.as_bytes(), &kem_shared, &ct, recipient, label);
    Ok((key, ct))
}

/// HKDF-SHA256 over both secrets, salted with a hash of everything public in
/// the exchange.
fn combine(
    x_shared: &[u8; 32],
    kem_shared: &[u8; 32],
    ct: &HybridCiphertext,
    recipient: &HybridPublic,
    label: &[u8],
) -> [u8; 32] {
    let mut salt = Sha256::new();
    salt.update(b"enoxian-hybrid-kem-v1");
    salt.update(ct.epk);
    salt.update(&ct.mlkem);
    salt.update(recipient.x25519);
    salt.update(&recipient.mlkem);
    let salt = salt.finalize();
    let ikm = [x_shared.as_slice(), kem_shared].concat();
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(&salt), &ikm)
        .expand(label, &mut out)
        .expect("32 bytes is a valid HKDF length");
    out
}

/// Seed bytes for a hybrid key, derived from a 32-byte device secret under
/// `label`: `(x25519 secret, ML-KEM seed)`.
pub fn derive_parts(device_seed: &[u8; 32], label: &str) -> Result<([u8; 32], [u8; 64])> {
    let hk = Hkdf::<Sha256>::new(Some(b"enoxian-device-v1"), device_seed);
    let mut x = [0u8; 32];
    hk.expand(format!("{label}/x25519").as_bytes(), &mut x)
        .map_err(|_| anyhow::anyhow!("HKDF expand failed"))?;
    let mut kem = [0u8; 64];
    hk.expand(format!("{label}/ml-kem-768").as_bytes(), &mut kem)
        .map_err(|_| anyhow::anyhow!("HKDF expand failed"))?;
    Ok((x, kem))
}

/// Parse hex into a [`HybridPublic`].
pub fn public_from_hex(x25519_hex: &str, mlkem_hex: &str) -> Result<HybridPublic> {
    let x: [u8; 32] = hex::decode(x25519_hex.trim())
        .context("the X25519 key is not hex")?
        .try_into()
        .map_err(|_| anyhow::anyhow!("the X25519 key is not 32 bytes"))?;
    let mlkem = hex::decode(mlkem_hex.trim()).context("the ML-KEM key is not hex")?;
    anyhow::ensure!(
        mlkem.len() == MLKEM_PUBLIC_LEN,
        "the ML-KEM key is {} bytes, not {MLKEM_PUBLIC_LEN}",
        mlkem.len()
    );
    Ok(HybridPublic { x25519: x, mlkem })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair() -> HybridSecret {
        HybridSecret::from_parts(random::<32>().unwrap(), random::<64>().unwrap())
    }

    #[test]
    fn both_sides_derive_the_same_key() {
        let me = pair();
        let (key, ct) = encapsulate(&me.public(), b"test").unwrap();
        assert_eq!(me.decapsulate(&ct, b"test").unwrap(), key);
        let back = HybridCiphertext::from_bytes(&ct.to_bytes()).unwrap();
        assert_eq!(me.decapsulate(&back, b"test").unwrap(), key);
    }

    #[test]
    fn another_label_or_recipient_gets_another_key() {
        let me = pair();
        let (key, ct) = encapsulate(&me.public(), b"one").unwrap();
        assert_ne!(me.decapsulate(&ct, b"two").unwrap(), key);
        assert_ne!(pair().decapsulate(&ct, b"one").unwrap(), key);
    }

    #[test]
    fn swapping_either_half_changes_the_key() {
        let me = pair();
        let (key, ct) = encapsulate(&me.public(), b"l").unwrap();
        let (_, other) = encapsulate(&me.public(), b"l").unwrap();
        let mixed_epk = HybridCiphertext {
            epk: other.epk,
            mlkem: ct.mlkem.clone(),
        };
        let mixed_kem = HybridCiphertext {
            epk: ct.epk,
            mlkem: other.mlkem.clone(),
        };
        assert_ne!(me.decapsulate(&mixed_epk, b"l").unwrap(), key);
        assert_ne!(me.decapsulate(&mixed_kem, b"l").unwrap(), key);
    }

    #[test]
    fn keys_round_trip_as_bytes_and_hex() {
        let public = pair().public();
        assert_eq!(public.mlkem.len(), MLKEM_PUBLIC_LEN);
        assert_eq!(
            HybridPublic::from_bytes(&public.to_bytes()).unwrap(),
            public
        );
        let parsed =
            public_from_hex(&hex::encode(public.x25519), &hex::encode(&public.mlkem)).unwrap();
        assert_eq!(parsed, public);
        assert!(HybridPublic::from_bytes(&[0u8; 40]).is_err());
    }

    #[test]
    fn the_same_seed_gives_the_same_key() {
        let seed = [7u8; 32];
        let (x, k) = derive_parts(&seed, "offer").unwrap();
        let (x2, k2) = derive_parts(&seed, "offer").unwrap();
        assert_eq!((x, k), (x2, k2));
        let (x3, _) = derive_parts(&seed, "other").unwrap();
        assert_ne!(x, x3);
        assert_eq!(
            HybridSecret::from_parts(x, k).public(),
            HybridSecret::from_parts(x2, k2).public()
        );
    }

    #[test]
    fn mlkem_alone_round_trips() {
        let me = MlKemSecret::generate().unwrap();
        let (ct, shared) = mlkem_encapsulate(&me.public()).unwrap();
        assert_eq!(ct.len(), MLKEM_CIPHERTEXT_LEN);
        assert_eq!(me.decapsulate(&ct).unwrap(), shared);
        assert!(mlkem_encapsulate(&[0u8; 10]).is_err());
    }
}
