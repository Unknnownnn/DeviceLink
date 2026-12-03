use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

/// Message type constants used by the Android app and Windows/Python agents.
pub struct MsgType;

impl MsgType {
    // Handshake, heartbeat & transport
    pub const HELLO: &'static str = "HELLO";
    pub const HELLO_ACK: &'static str = "HELLO_ACK";
    pub const HELLO_CONFIRM: &'static str = "HELLO_CONFIRM";
    pub const PING: &'static str = "ping";
    pub const PONG: &'static str = "pong";
    pub const ERROR: &'static str = "error";
    pub const STUN_INITIATE: &'static str = "stun_initiate";
    pub const STUN_RESPONSE: &'static str = "stun_response";
    pub const UDP_DISCONNECT: &'static str = "udp_disconnect";
    pub const CLOUD_DISCONNECT: &'static str = "cloud_disconnect";
    pub const REQUEST_SYNC: &'static str = "request_sync";

    // Clipboard, files & gallery
    pub const CLIPBOARD_UPDATE: &'static str = "CLIPBOARD_UPDATE";
    pub const FILE_TRANSFER_START: &'static str = "file_transfer_start";
    pub const FILE_CHUNK: &'static str = "file_chunk";
    pub const FILE_TRANSFER_COMPLETE: &'static str = "file_transfer_complete";
    pub const QUERY_GALLERY: &'static str = "query_gallery";
    pub const SYNC_GALLERY: &'static str = "sync_gallery";
    pub const DOWNLOAD_GALLERY_ITEM: &'static str = "download_gallery_item";
    pub const DELETE_GALLERY_ITEM: &'static str = "delete_gallery_item";
    pub const DELETE_GALLERY_RESPONSE: &'static str = "delete_gallery_response";

    // Windows remote desktop (direct WebSocket only)
    pub const DESKTOP_START: &'static str = "desktop_start";
    pub const DESKTOP_STOP: &'static str = "desktop_stop";
    pub const DESKTOP_STATUS: &'static str = "desktop_status";
    pub const DESKTOP_DISPLAYS_REQUEST: &'static str = "desktop_displays_request";
    pub const DESKTOP_DISPLAYS: &'static str = "desktop_displays";
    pub const DESKTOP_SELECT_DISPLAY: &'static str = "desktop_select_display";
    pub const DESKTOP_FRAME_REQUEST: &'static str = "desktop_frame_request";
    /// Echoes the request sequence with either a JPEG or `retry: true`.
    pub const DESKTOP_FRAME: &'static str = "desktop_frame";
    pub const DESKTOP_INPUT: &'static str = "desktop_input";

    // AI agent, consent, deck & power
    pub const NLP_COMMAND: &'static str = "nlp_command";
    pub const NLP_RESPONSE: &'static str = "nlp_response";
    pub const LAUNCH_CONSENT_REQUEST: &'static str = "launch_consent_request";
    pub const LAUNCH_CONSENT_CANCEL: &'static str = "launch_consent_cancel";
    pub const LAUNCH_CONSENT_RESPONSE: &'static str = "launch_consent_response";
    pub const POWER_COMMAND: &'static str = "power_command";
    pub const LAUNCH_APP: &'static str = "launch_app";
    pub const SYNC_SHORTCUTS: &'static str = "sync_shortcuts";
    pub const SYNC_SHORTCUT_ICON: &'static str = "sync_shortcut_icon";
    pub const SYNC_DESKTOP_DECK: &'static str = "sync_desktop_deck";

    // Notifications, telemetry, SMS, calls & remote actions
    pub const TELEMETRY_CONTROL: &'static str = "telemetry_control";
    pub const REQUEST_PHONE_STATUS: &'static str = "request_phone_status";
    pub const SYNC_PHONE_STATUS: &'static str = "sync_phone_status";
    pub const SYNC_NOTIFICATIONS: &'static str = "sync_notifications";
    pub const DISMISS_NOTIFICATION: &'static str = "dismiss_notification";
    pub const START_SMS_SYNC: &'static str = "start_sms_sync";
    pub const STOP_SMS_SYNC: &'static str = "stop_sms_sync";
    pub const SYNC_SMS: &'static str = "sync_sms";
    pub const REQUEST_CONTACTS: &'static str = "request_contacts";
    pub const SYNC_CONTACTS: &'static str = "sync_contacts";
    pub const INCOMING_CALL: &'static str = "incoming_call";
    pub const CALL_STATUS: &'static str = "call_status";
    pub const BT_STATUS: &'static str = "bt_status";
    pub const MAKE_CALL: &'static str = "make_call";
    pub const CALL_ACTION: &'static str = "call_action";
    pub const SUBSCRIBE_LOGS: &'static str = "subscribe_logs";
    pub const PC_LOG: &'static str = "pc_log";
    pub const ANDROID_ACTION: &'static str = "android_action";
}

fn new_id() -> String {
    Uuid::new_v4().to_string()
}

/// JSON envelope: `{"type":"...","id":"...","payload":{...}}`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NexusMessage {
    #[serde(rename = "type")]
    pub msg_type: String,
    #[serde(default = "new_id")]
    pub id: String,
    #[serde(default)]
    pub payload: Value,
}

impl NexusMessage {
    pub fn new(msg_type: impl Into<String>, payload: impl Serialize) -> Self {
        Self {
            msg_type: msg_type.into(),
            id: new_id(),
            payload: serde_json::to_value(payload).unwrap_or(Value::Object(Default::default())),
        }
    }

    pub fn with_payload(msg_type: impl Into<String>, payload: Value) -> Self {
        Self {
            msg_type: msg_type.into(),
            id: new_id(),
            payload,
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| {
            format!(
                r#"{{"type":"{}","id":"{}","payload":{{}}}}"#,
                self.msg_type, self.id
            )
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        self.to_json().into_bytes()
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, serde_json::Error> {
        serde_json::from_slice(data)
    }

    pub fn from_json(data: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(data)
    }

    pub fn payload_str(&self, key: &str) -> Option<&str> {
        self.payload.get(key).and_then(Value::as_str)
    }

    pub fn payload_bool(&self, key: &str) -> Option<bool> {
        self.payload.get(key).and_then(Value::as_bool)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelope_uses_type_field() {
        let msg = NexusMessage::new("ping", serde_json::json!({"x": 1}));
        let json = msg.to_json();
        assert!(json.contains("\"type\":\"ping\""));
        let parsed = NexusMessage::from_json(&json).unwrap();
        assert_eq!(parsed.msg_type, "ping");
        assert_eq!(parsed.payload["x"], 1);
    }

    #[test]
    fn missing_id_is_generated() {
        let parsed = NexusMessage::from_json(r#"{"type":"HELLO","payload":{}}"#).unwrap();
        assert!(!parsed.id.is_empty());
    }
}
