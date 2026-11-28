use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce as AesNonce};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use ed25519_dalek::{Signature, Verifier, VerifyingKey};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};
use thiserror::Error;
use x25519_dalek::{PublicKey, StaticSecret};

use crate::paths::{
    b64_std_decode, b64_std_encode, b64url_decode, b64url_encode, HKDF_INFO, HKDF_SALT, NONCE_LEN,
    SESSION_KEY_LEN,
};

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("invalid base64 key: {0}")]
    Base64(String),
    #[error("invalid key length: expected {expected}, got {actual}")]
    KeyLength { expected: usize, actual: usize },
    #[error("invalid Ed25519 public key")]
    InvalidEd25519Key,
    #[error("signature verification failed")]
    BadSignature,
    #[error("decryption failed")]
    Decrypt,
    #[error("frame too short: {0} bytes")]
    ShortFrame(usize),
    #[error("HKDF expand failed")]
    Hkdf,
}

/// Ephemeral X25519 handshake state. One instance per connection/session.
pub struct Handshake {
    secret: StaticSecret,
    public: PublicKey,
}

impl Default for Handshake {
    fn default() -> Self {
        Self::new()
    }
}

impl Handshake {
    pub fn new() -> Self {
        let mut bytes = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut bytes);
        let secret = StaticSecret::from(bytes);
        let public = PublicKey::from(&secret);
        Self { secret, public }
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        self.public.to_bytes()
    }

    pub fn public_key_b64(&self) -> String {
        b64url_encode(&self.public.to_bytes())
    }

    /// Derive the session key using the exact Python HKDF parameters.
    pub fn derive_session_key(&self, peer_public_key_b64: &str) -> Result<[u8; 32], CryptoError> {
        let peer_bytes = b64url_decode(peer_public_key_b64)
            .map_err(|e| CryptoError::Base64(e.to_string()))?;
        if peer_bytes.len() != 32 {
            return Err(CryptoError::KeyLength {
                expected: 32,
                actual: peer_bytes.len(),
            });
        }
        let mut peer_arr = [0u8; 32];
        peer_arr.copy_from_slice(&peer_bytes);
        let peer_public = PublicKey::from(peer_arr);
        let shared = self.secret.diffie_hellman(&peer_public);

        let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), shared.as_bytes());
        let mut out = [0u8; SESSION_KEY_LEN];
        hk.expand(HKDF_INFO, &mut out)
            .map_err(|_| CryptoError::Hkdf)?;
        Ok(out)
    }
}

/// Verify a peer's Ed25519 transcript signature.
///
/// The signed transcript is `peer_x25519 || my_x25519` when verifying a
/// client confirmation, or `my_x25519 || peer_x25519` when verifying an ACK.
pub fn verify_transcript(
    peer_ed25519_public_key_b64: &str,
    transcript: &[u8],
    signature: &[u8],
) -> Result<(), CryptoError> {
    let key_bytes = b64url_decode(peer_ed25519_public_key_b64)
        .map_err(|e| CryptoError::Base64(e.to_string()))?;
    if key_bytes.len() != 32 {
        return Err(CryptoError::KeyLength {
            expected: 32,
            actual: key_bytes.len(),
        });
    }
    let mut key_arr = [0u8; 32];
    key_arr.copy_from_slice(&key_bytes);
    let verifying = VerifyingKey::from_bytes(&key_arr).map_err(|_| CryptoError::InvalidEd25519Key)?;
    if signature.len() != 64 {
        return Err(CryptoError::BadSignature);
    }
    let mut sig_arr = [0u8; 64];
    sig_arr.copy_from_slice(signature);
    let sig = Signature::from_bytes(&sig_arr);
    verifying
        .verify(transcript, &sig)
        .map_err(|_| CryptoError::BadSignature)
}

/// Stateless ChaCha20-Poly1305 IETF session cipher.
///
/// Frame format: `nonce(12) || ciphertext || Poly1305 tag(16)`.
#[derive(Clone)]
pub struct SessionCipher {
    key: [u8; 32],
}

impl SessionCipher {
    pub fn new(key: [u8; 32]) -> Self {
        Self { key }
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> Vec<u8> {
        let cipher = ChaCha20Poly1305::new_from_slice(&self.key).expect("32-byte key");
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .expect("ChaCha20-Poly1305 encryption cannot fail with a valid key");
        let mut frame = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        frame.extend_from_slice(&nonce_bytes);
        frame.extend_from_slice(&ciphertext);
        frame
    }

    pub fn decrypt(&self, frame: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if frame.len() < NONCE_LEN {
            return Err(CryptoError::ShortFrame(frame.len()));
        }
        let cipher = ChaCha20Poly1305::new_from_slice(&self.key).expect("32-byte key");
        let nonce = Nonce::from_slice(&frame[..NONCE_LEN]);
        cipher
            .decrypt(nonce, &frame[NONCE_LEN..])
            .map_err(|_| CryptoError::Decrypt)
    }
}

/// AES-256-GCM cloud relay cipher (Firebase fallback).
///
/// Key = SHA-256(fingerprint UTF-8). Wire value is standard base64 of
/// `nonce(12) || ciphertext || tag(16)`.
#[derive(Clone)]
pub struct RelayCipher {
    key: [u8; 32],
}

impl RelayCipher {
    pub fn for_fingerprint(fingerprint: &str) -> Self {
        let digest = Sha256::digest(fingerprint.as_bytes());
        let mut key = [0u8; 32];
        key.copy_from_slice(&digest);
        Self { key }
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> String {
        let cipher = Aes256Gcm::new_from_slice(&self.key).expect("32-byte key");
        let mut nonce_bytes = [0u8; NONCE_LEN];
        rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = AesNonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .expect("AES-GCM encryption cannot fail with a valid key");
        let mut frame = Vec::with_capacity(NONCE_LEN + ciphertext.len());
        frame.extend_from_slice(&nonce_bytes);
        frame.extend_from_slice(&ciphertext);
        b64_std_encode(&frame)
    }

    pub fn decrypt(&self, b64: &str) -> Result<Vec<u8>, CryptoError> {
        let frame = b64_std_decode(b64).map_err(|e| CryptoError::Base64(e.to_string()))?;
        if frame.len() < NONCE_LEN {
            return Err(CryptoError::ShortFrame(frame.len()));
        }
        let cipher = Aes256Gcm::new_from_slice(&self.key).expect("32-byte key");
        let nonce = AesNonce::from_slice(&frame[..NONCE_LEN]);
        cipher
            .decrypt(nonce, &frame[NONCE_LEN..])
            .map_err(|_| CryptoError::Decrypt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_derives_same_key_both_sides() {
        let a = Handshake::new();
        let b = Handshake::new();
        let ka = a.derive_session_key(&b.public_key_b64()).unwrap();
        let kb = b.derive_session_key(&a.public_key_b64()).unwrap();
        assert_eq!(ka, kb);
    }

    #[test]
    fn session_round_trip_and_wrong_key_fails() {
        let key = [7u8; 32];
        let cipher = SessionCipher::new(key);
        let frame = cipher.encrypt(b"hello device");
        assert_eq!(cipher.decrypt(&frame).unwrap(), b"hello device");
        assert!(SessionCipher::new([8u8; 32]).decrypt(&frame).is_err());
    }

    #[test]
    fn relay_round_trip() {
        let relay = RelayCipher::for_fingerprint("abc123");
        let encrypted = relay.encrypt(b"cloud payload");
        assert_eq!(relay.decrypt(&encrypted).unwrap(), b"cloud payload");
    }
}
