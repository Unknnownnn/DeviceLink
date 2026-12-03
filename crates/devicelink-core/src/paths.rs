use std::net::{IpAddr, UdpSocket};
use std::path::PathBuf;

/// WebSocket + UDP port used by the existing Android app.
pub const WS_PORT: u16 = 47200;
/// Local single-instance wake-up port (same as the Python build).
pub const SINGLE_INSTANCE_PORT: u16 = 47299;
pub const MDNS_SERVICE_TYPE: &str = "_devicelink._tcp.local.";
pub const MDNS_SERVICE_NAME: &str = "DeviceLink";
pub const PROTOCOL_VERSION: u8 = 1;

pub const HKDF_SALT: &[u8] = b"devicelink-hkdf-salt-v1";
pub const HKDF_INFO: &[u8] = b"devicelink-session-v1";
pub const SESSION_KEY_LEN: usize = 32;
pub const NONCE_LEN: usize = 12;

pub const FIREBASE_DB_URL: &str =
    "https://devicelink-d4665-default-rtdb.asia-southeast1.firebasedatabase.app";
pub const GITHUB_REPO: &str = "Unknnownnn/DeviceLink";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `%USERPROFILE%\.devicelink` (or the platform equivalent).
pub fn data_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".devicelink")
}

pub fn ensure_data_dir() -> std::io::Result<PathBuf> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn identity_path() -> PathBuf {
    data_dir().join("identity.key")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn peers_path() -> PathBuf {
    data_dir().join("peers.json")
}

pub fn qr_path() -> PathBuf {
    data_dir().join("pairing_qr.png")
}

pub fn log_path() -> PathBuf {
    data_dir().join("agent.log")
}

pub fn downloads_dir() -> PathBuf {
    dirs::download_dir()
        .unwrap_or_else(|| dirs::home_dir().unwrap_or_else(|| PathBuf::from(".")).join("Downloads"))
        .join("DeviceLink_Downloads")
}

/// Determine the LAN address without sending a packet (same trick as Python).
pub fn local_ip() -> IpAddr {
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("8.8.8.8:80")?;
            s.local_addr()
        })
        .map(|a| a.ip())
        .unwrap_or(IpAddr::from([127, 0, 0, 1]))
}

pub fn hostname() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "Windows-PC".to_string())
}

/// Base64url without padding, matching Python's `urlsafe_b64encode(...).rstrip(b"=")`.
pub fn b64url_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

/// Accept both padded and unpadded base64url. Falls back to standard base64.
pub fn b64url_decode(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine;
    let trimmed = s.trim_end_matches('=');
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(trimmed)
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(s))
}

/// Standard base64 with padding, as used by Python for identity files and
/// cloud relay frames.
pub fn b64_std_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(data)
}

pub fn b64_std_decode(s: &str) -> Result<Vec<u8>, base64::DecodeError> {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.decode(s)
}
