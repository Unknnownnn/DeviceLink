use std::collections::HashMap;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Active transport used for the current PC session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransportKind {
    None,
    Lan,
    Udp,
    Cloud,
}

/// High-level connection lifecycle state observed by the Android UI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ConnectionState {
    Disconnected,
    Connecting { stage: String },
    Handshaking,
    Connected {
        pc_name: String,
        fingerprint: String,
        transport: TransportKind,
    },
    Error { message: String },
}

impl Default for ConnectionState {
    fn default() -> Self {
        Self::Disconnected
    }
}

/// A PC discovered via mDNS or loaded from trusted peers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredPc {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub fingerprint: String,
    pub is_saved: bool,
    pub is_lan_reachable: bool,
    pub is_cloud_online: bool,
    pub last_seen_ms: u64,
}

/// A PC-side Mobile Deck shortcut synced via `sync_shortcuts` / `sync_shortcut_icon`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeckShortcut {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub icon: String,
}

/// An Android app pinned to the Desktop Deck (`sync_desktop_deck`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DesktopApp {
    pub label: String,
    pub package: String,
    #[serde(default)]
    pub icon: String,
}

/// Persisted AI chat prompt/response entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatEntry {
    pub prompt: String,
    pub response: String,
    pub timestamp_ms: u64,
}

/// Pending AI security consent dialog from PC (`launch_consent_request`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConsentRequest {
    pub consent_id: String,
    pub target: String,
    pub arguments: String,
    pub app_desc: String,
}

/// Android-side user preferences persisted to `<files_dir>/android_settings.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AndroidSettings {
    #[serde(default)]
    pub auto_connect: bool,
    #[serde(default)]
    pub preferred_pc_fingerprint: Option<String>,
    #[serde(default)]
    pub battery_saver_enabled: bool,
    #[serde(default = "default_true")]
    pub bg_launch_enabled: bool,
    #[serde(default = "default_true")]
    pub notif_sync_enabled: bool,
    #[serde(default = "default_true")]
    pub phone_sync_enabled: bool,
    #[serde(default = "default_true")]
    pub clip_image_sync_enabled: bool,
    #[serde(default)]
    pub desktop_deck_apps: Vec<DesktopApp>,
    #[serde(default)]
    pub chat_history: Vec<ChatEntry>,
}

fn default_true() -> bool {
    true
}

impl Default for AndroidSettings {
    fn default() -> Self {
        Self {
            auto_connect: false,
            preferred_pc_fingerprint: None,
            battery_saver_enabled: false,
            bg_launch_enabled: true,
            notif_sync_enabled: true,
            phone_sync_enabled: true,
            clip_image_sync_enabled: true,
            desktop_deck_apps: Vec::new(),
            chat_history: Vec::new(),
        }
    }
}

/// Snapshot serialized to JSON for the Jetpack Compose UI.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSnapshot {
    pub connection: ConnectionState,
    pub discovered_pcs: Vec<DiscoveredPc>,
    pub deck_shortcuts: Vec<DeckShortcut>,
    pub logs: Vec<String>,
    pub logs_subscribed: bool,
    pub nlp_busy: bool,
    pub last_nlp_result: Option<String>,
    pub pending_consent: Option<ConsentRequest>,
    pub settings: AndroidSettings,
    pub device_fingerprint: String,
}

/// Platform actions that the Rust core delegates to the Android Kotlin layer.
pub trait PlatformBridge: Send + Sync {
    /// Notify the Android UI that state changed (push `UiSnapshot` JSON).
    fn on_state_changed(&self, snapshot_json: String);

    /// Show a clipboard update notification or write to Android clipboard.
    fn on_clipboard_received(&self, text: Option<String>, image_b64: Option<String>);

    /// Save an incoming file (already reassembled on disk or bytes) to Downloads/DeviceLink.
    fn on_file_received(&self, file_name: String, temp_path: String, is_gallery: bool);

    /// Forward an `android_action` JSON payload to Android OS handlers.
    fn on_android_action(&self, payload: Value);

    /// Trigger Android OS queries/actions for PC requests.
    fn on_pc_request(&self, msg_type: &str, payload: Value);

    fn on_desktop_status(&self, _id: &str, _status: &str, _message: &str) {}

    fn on_desktop_frame(
        &self,
        _id: &str,
        _sequence: i64,
        _jpeg: Option<&[u8]>,
        _display: i32,
    ) {
    }

    fn on_desktop_displays(&self, _json: &str) {}
}

/// No-op bridge used in unit tests and headless runs.
pub struct NoopBridge;

impl PlatformBridge for NoopBridge {
    fn on_state_changed(&self, _snapshot_json: String) {}
    fn on_clipboard_received(&self, _text: Option<String>, _image_b64: Option<String>) {}
    fn on_file_received(&self, _file_name: String, _temp_path: String, _is_gallery: bool) {}
    fn on_android_action(&self, _payload: Value) {}
    fn on_pc_request(&self, _msg_type: &str, _payload: Value) {}
}

/// Shared handle to incoming file assembly state.
#[derive(Default)]
pub struct IncomingFileBuffer {
    pub file_name: String,
    pub file_size: u64,
    pub is_gallery: bool,
    pub temp_path: std::path::PathBuf,
    pub received_bytes: u64,
}

pub type SharedBridge = Arc<dyn PlatformBridge>;
pub type IncomingTransfers = HashMap<String, IncomingFileBuffer>;
