use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use devicelink_core::crypto::RelayCipher;
use devicelink_core::paths::FIREBASE_DB_URL;
use devicelink_core::{MsgType, NexusMessage};

use super::{ActiveTransport, DisconnectCallback, MsgCallback};

const PC_ONLINE_MAX_AGE_MS: i64 = 180_000;
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
const SSE_READ_TIMEOUT: Duration = Duration::from_secs(45);

#[derive(Clone)]
pub struct FirebaseClient {
    client: reqwest::Client,
}

impl FirebaseClient {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {}", e))?;
        Ok(Self { client })
    }

    /// Check `/devices/{fp}/pc_online.json` and return true if timestamp is within 180s of now.
    pub async fn is_pc_online(&self, fp: &str) -> bool {
        if fp.is_empty() {
            return false;
        }
        let url = format!("{}/devices/{}/pc_online.json", FIREBASE_DB_URL, fp);
        let resp = match tokio::time::timeout(Duration::from_secs(5), self.client.get(&url).send()).await {
            Ok(Ok(r)) if r.status().is_success() => r,
            _ => return false,
        };
        let Ok(val) = resp.json::<Value>().await else {
            return false;
        };
        let Some(ts) = val
            .get("timestamp")
            .and_then(|v| v.as_i64().or_else(|| v.as_u64().map(|u| u as i64)))
        else {
            return false;
        };
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0);
        (now_ms - ts).abs() <= PC_ONLINE_MAX_AGE_MS
    }

    /// Encrypt `plaintext` with `RelayCipher::for_fingerprint(fp)` and POST to `/devices/{fp}/to_pc.json`.
    pub async fn send_encrypted(&self, fp: &str, plaintext: &[u8]) -> Result<(), String> {
        let cipher = RelayCipher::for_fingerprint(fp);
        let encrypted = cipher.encrypt(plaintext);
        let url = format!("{}/devices/{}/to_pc.json", FIREBASE_DB_URL, fp);
        let resp = self
            .client
            .post(&url)
            .json(&encrypted)
            .send()
            .await
            .map_err(|e| format!("Firebase POST error: {}", e))?;
        if !resp.status().is_success() {
            return Err(format!("Firebase POST HTTP {}", resp.status()));
        }
        Ok(())
    }

    /// Open an SSE stream on `/devices/{fp}/to_phone.json`, probe with `request_sync` + `ping`,
    /// verify `pong` within 8s, and spawn the relay read/write loop.
    pub async fn connect_cloud(
        &self,
        fp: String,
        device_name: String,
        on_msg: MsgCallback,
        on_disconnect: DisconnectCallback,
    ) -> Result<ActiveTransport, String> {
        let resp = self.open_to_phone_sse(&fp).await?;
        let cipher = RelayCipher::for_fingerprint(&fp);

        let sync_msg = NexusMessage::with_payload(
            MsgType::REQUEST_SYNC,
            json!({ "device_name": device_name }),
        );
        self.send_encrypted(&fp, &sync_msg.to_bytes()).await?;

        let ping_msg = NexusMessage::with_payload(
            MsgType::PING,
            json!({ "connection_probe": true }),
        );
        self.send_encrypted(&fp, &ping_msg.to_bytes()).await?;

        let mut stream = Box::pin(resp.bytes_stream());
        let mut sse = SseParser::default();
        let mut got_pong = false;
        let deadline = tokio::time::Instant::now() + PROBE_TIMEOUT;

        while tokio::time::Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    for event_data in sse.feed(&chunk) {
                        for (key, msg) in decode_put_entries(&event_data, &cipher) {
                            self.delete_to_phone_key(&fp, &key).await;
                            if msg.msg_type == MsgType::PONG {
                                got_pong = true;
                            }
                            on_msg(msg);
                        }
                    }
                    if got_pong {
                        break;
                    }
                }
                Ok(Some(Err(err))) => {
                    return Err(format!("Cloud SSE error during probe: {}", err));
                }
                Ok(None) => {
                    return Err("Cloud SSE closed during probe".to_string());
                }
                Err(_) => break,
            }
        }

        if !got_pong {
            return Err("Cloud relay probe timed out (no pong within 8s)".to_string());
        }

        log::info!(
            "[Firebase] Cloud relay connected for {}",
            &fp[..fp.len().min(8)]
        );

        let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
        let this = self.clone();

        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    outgoing = rx.recv() => {
                        match outgoing {
                            Some(plaintext) => {
                                if let Err(err) = this.send_encrypted(&fp, &plaintext).await {
                                    log::warn!("[Firebase] Send failed: {}", err);
                                }
                            }
                            None => {
                                let bye = NexusMessage::with_payload(MsgType::CLOUD_DISCONNECT, json!({}));
                                let _ = this.send_encrypted(&fp, &bye.to_bytes()).await;
                                break;
                            }
                        }
                    }
                    chunk_res = tokio::time::timeout(SSE_READ_TIMEOUT, stream.next()) => {
                        match chunk_res {
                            Ok(Some(Ok(chunk))) => {
                                for event_data in sse.feed(&chunk) {
                                    for (key, msg) in decode_put_entries(&event_data, &cipher) {
                                        this.delete_to_phone_key(&fp, &key).await;
                                        on_msg(msg);
                                    }
                                }
                            }
                            Ok(Some(Err(_))) | Ok(None) | Err(_) => {
                                // Reconnect SSE stream on keepalive timeout or transient drop.
                                match this.open_to_phone_sse(&fp).await {
                                    Ok(new_resp) => {
                                        stream = Box::pin(new_resp.bytes_stream());
                                        sse = SseParser::default();
                                    }
                                    Err(err) => {
                                        on_disconnect(format!("Cloud SSE disconnected: {}", err));
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });

        Ok(ActiveTransport { tx, task })
    }

    /// Listen on `/devices/{fp}/to_phone.json` SSE for a decrypted `stun_response` within `timeout`.
    pub async fn poll_stun_response(
        &self,
        fp: &str,
        timeout: Duration,
    ) -> Option<Value> {
        let resp = self.open_to_phone_sse(fp).await.ok()?;
        let cipher = RelayCipher::for_fingerprint(fp);
        let mut stream = resp.bytes_stream();
        let mut sse = SseParser::default();
        let deadline = tokio::time::Instant::now() + timeout;

        while tokio::time::Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    for event_data in sse.feed(&chunk) {
                        for (key, msg) in decode_put_entries(&event_data, &cipher) {
                            if msg.msg_type == MsgType::STUN_RESPONSE {
                                self.delete_to_phone_key(fp, &key).await;
                                return Some(msg.payload);
                            }
                        }
                    }
                }
                _ => break,
            }
        }
        None
    }

    async fn open_to_phone_sse(&self, fp: &str) -> Result<reqwest::Response, String> {
        let url = format!("{}/devices/{}/to_phone.json", FIREBASE_DB_URL, fp);
        let resp = tokio::time::timeout(
            Duration::from_secs(10),
            self.client
                .get(&url)
                .header("Accept", "text/event-stream")
                .send(),
        )
        .await
        .map_err(|_| "Firebase SSE connect timeout".to_string())?
        .map_err(|e| format!("Firebase SSE error: {}", e))?;

        if !resp.status().is_success() {
            return Err(format!("Firebase SSE HTTP {}", resp.status()));
        }
        Ok(resp)
    }

    async fn delete_to_phone_key(&self, fp: &str, key: &str) {
        if key.is_empty() {
            return;
        }
        let url = format!("{}/devices/{}/to_phone/{}.json", FIREBASE_DB_URL, fp, key);
        let _ = self.client.delete(&url).send().await;
    }
}

#[derive(Default)]
struct SseParser {
    buffer: String,
    event_name: String,
    event_data: String,
}

impl SseParser {
    fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        let mut out = Vec::new();
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        while let Some(pos) = self.buffer.find('\n') {
            let line = self.buffer[..pos].trim_end_matches('\r').to_string();
            self.buffer.drain(..=pos);
            if line.is_empty() {
                if self.event_name == "put" && !self.event_data.is_empty() {
                    out.push(std::mem::take(&mut self.event_data));
                }
                self.event_name.clear();
                self.event_data.clear();
            } else if let Some(rest) = line.strip_prefix("event:") {
                self.event_name = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("data:") {
                self.event_data.push_str(rest.trim());
            }
        }
        out
    }
}

fn decode_put_entries(raw: &str, cipher: &RelayCipher) -> Vec<(String, NexusMessage)> {
    let Ok(data) = serde_json::from_str::<Value>(raw) else {
        return Vec::new();
    };
    let path = data.get("path").and_then(Value::as_str).unwrap_or("");
    let Some(payload) = data.get("data") else {
        return Vec::new();
    };
    if payload.is_null() {
        return Vec::new();
    }

    let entries: Vec<(String, String)> = if path == "/" {
        match payload {
            Value::Object(map) => map
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect(),
            _ => Vec::new(),
        }
    } else {
        let key = path.trim_matches('/').to_string();
        match payload.as_str() {
            Some(value) => vec![(key, value.to_string())],
            None => Vec::new(),
        }
    };

    entries
        .into_iter()
        .filter_map(|(key, encrypted)| {
            let plaintext = cipher.decrypt(&encrypted).ok()?;
            let msg = NexusMessage::from_bytes(&plaintext).ok()?;
            Some((key, msg))
        })
        .collect()
}
