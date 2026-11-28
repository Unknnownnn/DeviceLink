use serde::{Deserialize, Serialize};

use crate::paths::{local_ip, WS_PORT};

fn default_version() -> u8 {
    1
}

/// Compact QR payload used by the Android app:
/// `{"v":1,"fp":"<sha256 hex>","host":"<LAN IP>","port":47200}`
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PairingPayload {
    #[serde(default = "default_version")]
    pub v: u8,
    pub fp: String,
    pub host: String,
    pub port: u16,
}

impl PairingPayload {
    pub fn build(fingerprint: &str, port: u16) -> Self {
        Self {
            v: 1,
            fp: fingerprint.to_string(),
            host: local_ip().to_string(),
            port,
        }
    }

    pub fn build_default(fingerprint: &str) -> Self {
        Self::build(fingerprint, WS_PORT)
    }

    pub fn to_compact_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn parse(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_shape() {
        let p = PairingPayload {
            v: 1,
            fp: "abc".into(),
            host: "192.168.1.5".into(),
            port: 47200,
        };
        assert_eq!(
            p.to_compact_json(),
            r#"{"v":1,"fp":"abc","host":"192.168.1.5","port":47200}"#
        );
    }
}
