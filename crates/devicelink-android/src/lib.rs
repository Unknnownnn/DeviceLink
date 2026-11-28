//! DeviceLink Android core engine in Rust.
//!
//! Handles 3-stage networking (LAN WebSocket -> STUN/UDP -> Firebase Cloud Relay),
//! X25519 + Ed25519 + ChaCha20-Poly1305 / AES-256-GCM cryptography via `devicelink-core`,
//! local persistence, and JNI callbacks to the thin Kotlin/Compose Android shell.

pub mod client;
pub mod jni_bridge;
pub mod manager;
pub mod state;
pub mod storage;

pub use manager::AndroidEngine;
pub use state::{
    AndroidSettings, ChatEntry, ConnectionState, ConsentRequest, DeckShortcut, DesktopApp,
    DiscoveredPc, NoopBridge, PlatformBridge, TransportKind, UiSnapshot,
};
