use std::fs;
use std::path::{Path, PathBuf};

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::paths::{b64_std_decode, b64_std_encode, b64url_decode, identity_path};

#[derive(Debug, Error)]
pub enum IdentityError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid seed length")]
    InvalidSeed,
    #[error("base64 error: {0}")]
    Base64(String),
}

#[derive(Serialize, Deserialize)]
struct IdentityFile {
    version: u32,
    ed25519_seed_b64: String,
}

/// Long-lived Ed25519 device identity. This is intentionally compatible with
/// the Python `identity.key` file, so existing paired phones keep working.
#[derive(Clone)]
pub struct Identity {
    signing: SigningKey,
}

impl Identity {
    pub fn load_or_generate() -> Result<Self, IdentityError> {
        Self::load_or_generate_at(&identity_path())
    }

    pub fn load_or_generate_at(path: &Path) -> Result<Self, IdentityError> {
        if path.exists() {
            return Self::load(path);
        }
        let mut seed = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut seed);
        let identity = Self::from_seed(seed);
        identity.save(path)?;
        log::info!("[Identity] New Ed25519 identity generated -> {}", path.display());
        Ok(identity)
    }

    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(&seed),
        }
    }

    pub fn load(path: &Path) -> Result<Self, IdentityError> {
        let raw = fs::read_to_string(path)?;
        let data: IdentityFile = serde_json::from_str(&raw)?;
        let seed = b64_std_decode(&data.ed25519_seed_b64)
            .map_err(|e| IdentityError::Base64(e.to_string()))?;
        if seed.len() != 32 {
            return Err(IdentityError::InvalidSeed);
        }
        let mut seed_arr = [0u8; 32];
        seed_arr.copy_from_slice(&seed);
        log::info!("[Identity] Loaded existing identity from {}", path.display());
        Ok(Self::from_seed(seed_arr))
    }

    pub fn save(&self, path: &Path) -> Result<(), IdentityError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let data = IdentityFile {
            version: 1,
            ed25519_seed_b64: b64_std_encode(&self.signing.to_bytes()),
        };
        fs::write(path, serde_json::to_string_pretty(&data)?)?;
        Ok(())
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.signing.verifying_key().to_bytes()
    }

    /// Base64url (no padding) Ed25519 public key, as used on the wire.
    pub fn public_key_b64(&self) -> String {
        crate::paths::b64url_encode(&self.public_key_bytes())
    }

    /// SHA-256 of the raw public key, lowercase hex. This is the QR fingerprint.
    pub fn fingerprint(&self) -> String {
        let digest = Sha256::digest(self.public_key_bytes());
        hex::encode(digest)
    }

    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.signing.sign(message).to_bytes()
    }

    pub fn verify(&self, message: &[u8], signature: &[u8]) -> bool {
        Self::verify_with_key_b64(&self.public_key_b64(), message, signature)
    }

    pub fn verify_with_key_b64(public_key_b64: &str, message: &[u8], signature: &[u8]) -> bool {
        let Ok(key_bytes) = b64url_decode(public_key_b64) else {
            return false;
        };
        if key_bytes.len() != 32 || signature.len() != 64 {
            return false;
        }
        let mut key = [0u8; 32];
        key.copy_from_slice(&key_bytes);
        let mut sig = [0u8; 64];
        sig.copy_from_slice(signature);
        let Ok(vk) = VerifyingKey::from_bytes(&key) else {
            return false;
        };
        vk.verify(message, &Signature::from_bytes(&sig)).is_ok()
    }

    pub fn signing_key(&self) -> &SigningKey {
        &self.signing
    }

    pub fn path() -> PathBuf {
        identity_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sign_verify_and_fingerprint() {
        let id = Identity::from_seed([42u8; 32]);
        let sig = id.sign(b"transcript");
        assert!(id.verify(b"transcript", &sig));
        assert!(!id.verify(b"other", &sig));
        assert_eq!(id.fingerprint().len(), 64);
        assert!(id.fingerprint().chars().all(|c| c.is_ascii_hexdigit()));
    }
}
