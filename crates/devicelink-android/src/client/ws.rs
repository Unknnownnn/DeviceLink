use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use devicelink_core::crypto::{verify_transcript, Handshake, SessionCipher};
use devicelink_core::paths::{b64url_decode, b64url_encode};
use devicelink_core::{Identity, MsgType, NexusMessage};

use super::{ActiveTransport, DisconnectCallback, MsgCallback};

const CONNECT_TIMEOUT: Duration = Duration::from_millis(3500);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const PING_INTERVAL: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(25);

/// Connect to the Windows agent over LAN WebSocket and perform the X25519 + Ed25519 handshake.
pub async fn connect(
    host: String,
    port: u16,
    expected_fp: String,
    device_name: String,
    identity: Identity,
    on_msg: MsgCallback,
    on_disconnect: DisconnectCallback,
) -> Result<(ActiveTransport, String), String> {
    let url = format!("ws://{}:{}", host, port);
    let (ws_stream, _) = tokio::time::timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(&url))
        .await
        .map_err(|_| format!("WebSocket connect timeout ({})", url))?
        .map_err(|e| format!("WebSocket connect failed ({}): {}", url, e))?;

    let (mut sink, mut read) = ws_stream.split();

    let hs = Handshake::new();
    let hello = NexusMessage::with_payload(
        MsgType::HELLO,
        json!({
            "x25519_public_key": hs.public_key_b64(),
            "ed25519_public_key": identity.public_key_b64(),
            "device_name": device_name,
        }),
    );
    sink.send(Message::Binary(hello.to_bytes().into()))
        .await
        .map_err(|e| format!("Failed to send HELLO: {}", e))?;

    let ack = read_handshake_msg(&mut read).await?;
    if ack.msg_type != MsgType::HELLO_ACK {
        let _ = sink.close().await;
        return Err(format!("Expected HELLO_ACK, got {}", ack.msg_type));
    }

    let pc_x25519 = ack
        .payload
        .get("x25519_public_key")
        .and_then(Value::as_str)
        .ok_or("HELLO_ACK missing x25519_public_key")?
        .to_string();
    let pc_ed25519 = ack
        .payload
        .get("ed25519_public_key")
        .and_then(Value::as_str)
        .ok_or("HELLO_ACK missing ed25519_public_key")?
        .to_string();
    let sig_b64 = ack
        .payload
        .get("signature")
        .and_then(Value::as_str)
        .ok_or("HELLO_ACK missing signature")?;
    let pc_name = ack
        .payload
        .get("device_name")
        .and_then(Value::as_str)
        .unwrap_or(&host)
        .to_string();

    let ed_raw = b64url_decode(&pc_ed25519).map_err(|e| format!("Invalid pc ed25519 key: {}", e))?;
    if !expected_fp.is_empty() {
        let actual_fp = hex::encode(Sha256::digest(&ed_raw));
        if !actual_fp.eq_ignore_ascii_case(&expected_fp) {
            let _ = sink.close().await;
            return Err(format!(
                "Fingerprint mismatch: expected {}, got {}",
                expected_fp, actual_fp
            ));
        }
    }

    let pc_x_raw = b64url_decode(&pc_x25519).map_err(|e| format!("Invalid pc x25519 key: {}", e))?;
    if pc_x_raw.len() != 32 {
        let _ = sink.close().await;
        return Err("Invalid pc x25519 key length".to_string());
    }
    let sig_bytes = b64url_decode(sig_b64).map_err(|e| format!("Invalid signature base64: {}", e))?;

    // Server signs `pc_x25519 || client_x25519` in HELLO_ACK.
    let mut ack_transcript = Vec::with_capacity(64);
    ack_transcript.extend_from_slice(&pc_x_raw);
    ack_transcript.extend_from_slice(&hs.public_key_bytes());
    verify_transcript(&pc_ed25519, &ack_transcript, &sig_bytes)
        .map_err(|e| format!("HELLO_ACK signature verification failed: {}", e))?;

    let session_key = hs
        .derive_session_key(&pc_x25519)
        .map_err(|e| format!("Session key derivation failed: {}", e))?;

    // Client signs `client_x25519 || pc_x25519` in HELLO_CONFIRM.
    let mut confirm_transcript = Vec::with_capacity(64);
    confirm_transcript.extend_from_slice(&hs.public_key_bytes());
    confirm_transcript.extend_from_slice(&pc_x_raw);
    let confirm_sig = identity.sign(&confirm_transcript);

    let confirm = NexusMessage::with_payload(
        MsgType::HELLO_CONFIRM,
        json!({
            "signature": b64url_encode(&confirm_sig),
        }),
    );
    sink.send(Message::Binary(confirm.to_bytes().into()))
        .await
        .map_err(|e| format!("Failed to send HELLO_CONFIRM: {}", e))?;

    let cipher = SessionCipher::new(session_key);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();

    let task = tokio::spawn(async move {
        let mut ping_interval = tokio::time::interval(PING_INTERVAL);
        ping_interval.tick().await;
        let mut last_rx = tokio::time::Instant::now();

        loop {
            tokio::select! {
                outgoing = rx.recv() => {
                    match outgoing {
                        Some(plaintext) => {
                            let frame = cipher.encrypt(&plaintext);
                            if let Err(err) = sink.send(Message::Binary(frame.into())).await {
                                on_disconnect(format!("WebSocket send error: {}", err));
                                break;
                            }
                        }
                        None => {
                            let _ = sink.close().await;
                            break;
                        }
                    }
                }
                _ = ping_interval.tick() => {
                    if last_rx.elapsed() > IDLE_TIMEOUT {
                        on_disconnect("WebSocket heartbeat timeout".to_string());
                        break;
                    }
                    let ping = NexusMessage::with_payload(MsgType::PING, json!({}));
                    let frame = cipher.encrypt(&ping.to_bytes());
                    if let Err(err) = sink.send(Message::Binary(frame.into())).await {
                        on_disconnect(format!("WebSocket heartbeat failed: {}", err));
                        break;
                    }
                }
                incoming = read.next() => {
                    match incoming {
                        Some(Ok(Message::Binary(data))) => {
                            if let Ok(plaintext) = cipher.decrypt(&data) {
                                if let Ok(msg) = NexusMessage::from_bytes(&plaintext) {
                                    last_rx = tokio::time::Instant::now();
                                    on_msg(msg);
                                }
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => {
                            on_disconnect("WebSocket connection closed".to_string());
                            break;
                        }
                        Some(Err(err)) => {
                            on_disconnect(format!("WebSocket read error: {}", err));
                            break;
                        }
                        Some(Ok(_)) => {
                            last_rx = tokio::time::Instant::now();
                        }
                    }
                }
            }
        }
    });

    log::info!("[WS] Secure session established with {} ({})", pc_name, url);
    Ok((ActiveTransport { tx, task }, pc_name))
}

async fn read_handshake_msg<S>(read: &mut S) -> Result<NexusMessage, String>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let frame = tokio::time::timeout(HANDSHAKE_TIMEOUT, read.next())
        .await
        .map_err(|_| "HELLO_ACK timeout".to_string())?
        .ok_or_else(|| "Connection closed during handshake".to_string())?
        .map_err(|e| format!("Handshake read error: {}", e))?;

    let bytes = match frame {
        Message::Binary(data) => data.to_vec(),
        Message::Text(text) => text.as_bytes().to_vec(),
        _ => return Err("Unexpected WebSocket frame during handshake".to_string()),
    };
    NexusMessage::from_bytes(&bytes).map_err(|e| format!("Invalid handshake JSON: {}", e))
}
