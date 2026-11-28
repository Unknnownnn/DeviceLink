//! Shared, wire-compatible core for the DeviceLink Rust rewrite.
//!
//! This crate deliberately mirrors the Python implementation byte-for-byte on
//! the wire:
//!   * Ed25519 identity persisted as `{"version":1,"ed25519_seed_b64":"..."}`
//!   * SHA-256(raw public key) lowercase hex fingerprint
//!   * X25519 + Ed25519 signed transcript handshake
//!   * HKDF-SHA256(salt = "devicelink-hkdf-salt-v1",
//!                  info = "devicelink-session-v1", 32 bytes)
//!   * ChaCha20-Poly1305 IETF frames: nonce(12) || ciphertext || tag(16)
//!   * JSON `{type,id,payload}` messages
//!   * AES-256-GCM cloud relay with SHA-256(fingerprint) key

pub mod crypto;
pub mod identity;
pub mod message;
pub mod paths;
pub mod peers;
pub mod qr;
pub mod settings;
pub mod stun;

pub use crypto::{Handshake, SessionCipher};
pub use identity::Identity;
pub use message::{MsgType, NexusMessage};
pub use paths::*;
pub use qr::PairingPayload;
pub use settings::{DeckShortcut, Settings};
pub use stun::{build_stun_binding_request, parse_stun_response, STUN_MAGIC_COOKIE, STUN_SERVERS};
