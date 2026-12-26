use ::tls_codec::Serialize as _;
use anyhow::{Context, Result};
use openmls::prelude::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

use super::CIPHERSUITE;

// ── Persisted form ────────────────────────────────────────────────────────────

#[derive(Serialize, Deserialize)]
struct StoredIdentity {
    /// serde_json of the SignatureKeyPair (openmls_basic_credential supports this)
    signer_json: serde_json::Value,
    credential_with_key_json: serde_json::Value,
    peer_id: String,
}

// ── Public type ───────────────────────────────────────────────────────────────

pub struct MlsIdentity {
    pub provider: OpenMlsRustCrypto,
    pub credential_with_key: CredentialWithKey,
    pub signer: SignatureKeyPair,
    pub peer_id: String,
}

impl MlsIdentity {
    fn mls_dir(circle_dir: &Path) -> PathBuf {
        circle_dir.join("mls")
    }

    fn identity_path(circle_dir: &Path) -> PathBuf {
        Self::mls_dir(circle_dir).join("identity.json")
    }

    // ── Generate a brand-new identity ─────────────────────────────────────────

    pub fn generate(peer_id: &str) -> Result<Self> {
        let provider = OpenMlsRustCrypto::default();

        let signer = SignatureKeyPair::new(CIPHERSUITE.signature_algorithm())
            .context("generate MLS signing keypair")?;
        signer
            .store(provider.storage())
            .context("store MLS signer in key store")?;

        let credential = BasicCredential::new(peer_id.as_bytes().to_vec());
        let credential_with_key = CredentialWithKey {
            credential: credential.into(),
            signature_key: signer.to_public_vec().into(),
        };

        Ok(Self {
            provider,
            credential_with_key,
            signer,
            peer_id: peer_id.to_string(),
        })
    }

    // ── Persist to circle_dir/mls/identity.json ───────────────────────────────

    pub fn save(&self, circle_dir: &Path) -> Result<()> {
        let mls_dir = Self::mls_dir(circle_dir);
        std::fs::create_dir_all(&mls_dir)
            .with_context(|| format!("create {}", mls_dir.display()))?;

        let stored = StoredIdentity {
            signer_json: serde_json::to_value(&self.signer)?,
            credential_with_key_json: serde_json::to_value(&self.credential_with_key)?,
            peer_id: self.peer_id.clone(),
        };
        let json = serde_json::to_string_pretty(&stored)?;
        std::fs::write(Self::identity_path(circle_dir), json)?;
        Ok(())
    }

    // ── Load from disk, or generate + save if not present ─────────────────────

    pub fn load_or_generate(circle_dir: &Path, peer_id: &str) -> Result<Self> {
        let id_path = Self::identity_path(circle_dir);
        if id_path.exists() {
            return Self::load(circle_dir);
        }
        let identity = Self::generate(peer_id)?;
        identity.save(circle_dir)?;
        Ok(identity)
    }

    fn load(circle_dir: &Path) -> Result<Self> {
        let json = std::fs::read_to_string(Self::identity_path(circle_dir))?;
        let stored: StoredIdentity = serde_json::from_str(&json)?;

        let signer: SignatureKeyPair =
            serde_json::from_value(stored.signer_json).context("deserialize MLS signer")?;
        let credential_with_key: CredentialWithKey =
            serde_json::from_value(stored.credential_with_key_json)
                .context("deserialize MLS credential")?;

        let provider = OpenMlsRustCrypto::default();
        signer
            .store(provider.storage())
            .context("store loaded MLS signer")?;

        Ok(Self {
            provider,
            credential_with_key,
            signer,
            peer_id: stored.peer_id,
        })
    }

    // ── Generate a KeyPackage (serialised, ready for distribution) ────────────

    /// A KeyPackage for the post-quantum [`CIPHERSUITE`].
    pub fn generate_key_package(&self) -> Result<Vec<u8>> {
        self.key_package_with(KeyPackage::builder())
    }

    /// A KeyPackage for `suite`. A device publishes one for each suite a
    /// Circle's group may use (see `crate::control::MLS_PQ_KEY_PACKAGES_KEY`).
    pub fn generate_key_package_for(&self, suite: Ciphersuite) -> Result<Vec<u8>> {
        self.key_package_in(KeyPackage::builder(), suite)
    }

    /// A KeyPackage that became valid `seconds_ago`, for tests that need
    /// KeyPackages ordered in time without waiting between them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn generate_key_package_from(&self, seconds_ago: u64) -> Result<Vec<u8>> {
        self.generate_key_package_valid_from(unix_now()? - seconds_ago)
    }

    /// A KeyPackage that became valid at `not_before` (Unix seconds). Two made
    /// from the same value tie exactly, which `generate_key_package_from` only
    /// does if both calls land in the same second.
    #[cfg(any(test, feature = "test-support"))]
    pub fn generate_key_package_valid_from(&self, not_before: u64) -> Result<Vec<u8>> {
        let lifetime = Lifetime::init(not_before, unix_now()? + 60 * 60 * 24 * 28);
        self.key_package_with(KeyPackage::builder().key_package_lifetime(lifetime))
    }

    fn key_package_with(&self, builder: KeyPackageBuilder) -> Result<Vec<u8>> {
        self.key_package_in(builder, CIPHERSUITE)
    }

    fn key_package_in(&self, builder: KeyPackageBuilder, suite: Ciphersuite) -> Result<Vec<u8>> {
        let bundle = builder
            .build(
                suite,
                &self.provider,
                &self.signer,
                self.credential_with_key.clone(),
            )
            .map_err(|e| anyhow::anyhow!("build KeyPackage: {e:?}"))?;

        bundle
            .key_package()
            .tls_serialize_detached()
            .context("serialize KeyPackage")
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn unix_now() -> Result<u64> {
    Ok(std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)?
        .as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;
    use openmls_traits::{crypto::OpenMlsCrypto, signatures::Signer};

    #[test]
    fn legacy_ed25519_identity_survives_crypto_dependency_upgrade() {
        // Public RFC 8032 test vector 1, stored in the pre-upgrade JSON format.
        // This is test material, never a real Circle's private key.
        let private =
            hex::decode("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
                .unwrap();
        let public =
            hex::decode("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a")
                .unwrap();
        let signer_json = serde_json::json!({
            "private": private,
            "public": public,
            "signature_scheme": "ED25519",
        });
        let credential = CredentialWithKey {
            credential: BasicCredential::new(b"legacy-peer".to_vec()).into(),
            signature_key: public.clone().into(),
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(MlsIdentity::mls_dir(dir.path())).unwrap();
        std::fs::write(
            MlsIdentity::identity_path(dir.path()),
            serde_json::to_vec(&StoredIdentity {
                signer_json: signer_json.clone(),
                credential_with_key_json: serde_json::to_value(credential).unwrap(),
                peer_id: "legacy-peer".into(),
            })
            .unwrap(),
        )
        .unwrap();

        let identity = MlsIdentity::load_or_generate(dir.path(), "must-not-replace").unwrap();
        assert_eq!(identity.peer_id, "legacy-peer");
        let signature = identity.signer.sign(b"").unwrap();
        assert_eq!(hex::encode(&signature), "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b");
        identity
            .provider
            .crypto()
            .verify_signature(CIPHERSUITE.signature_algorithm(), b"", &public, &signature)
            .unwrap();
        identity.generate_key_package().unwrap();
        identity.save(dir.path()).unwrap();
        let reloaded = MlsIdentity::load(dir.path()).unwrap();
        assert_eq!(serde_json::to_value(&reloaded.signer).unwrap(), signer_json);
    }
}
