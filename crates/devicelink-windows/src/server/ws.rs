use std::sync::Arc;
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use devicelink_core::crypto::{verify_transcript, Handshake, SessionCipher};
use devicelink_core::paths::{b64url_decode, b64url_encode, WS_PORT};
use devicelink_core::{MsgType, NexusMessage};

use crate::server::dispatch;
use crate::server::remote_desktop::{DesktopFrame, DesktopPeer};
use crate::state::Hub;

pub async fn run(hub: Arc<Hub>) {
    let addr = format!("0.0.0.0:{}", WS_PORT);
    let listener = match TcpListener::bind(&addr).await {
        Ok(listener) => listener,
        Err(err) => {
            log::error!("[Server] Could not bind WebSocket port {}: {}", WS_PORT, err);
            return;
        }
    };
    log::info!("[Server] WebSocket listening on 0.0.0.0:{}", WS_PORT);

    let expiry_hub = hub.clone();
    tokio::spawn(async move { expiry_hub.remote_desktop.expire_sessions().await });

    loop {
        match listener.accept().await {
            Ok((stream, addr)) => {
                let hub = hub.clone();
                tokio::spawn(async move {
                    if let Err(err) = handle_connection(hub, stream, addr.to_string()).await {
                        log::warn!("[Server] Session with {} ended: {}", addr, err);
                    }
                });
            }
            Err(err) => {
                log::warn!("[Server] Accept error: {}", err);
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        }
    }
}

async fn handle_connection(
    hub: Arc<Hub>,
    stream: TcpStream,
    addr: String,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let ws = tokio_tungstenite::accept_async(stream).await?;
    let (mut sink, mut read) = ws.split();

    let hello = read_json_raw(&mut read).await?;
    if hello.msg_type != MsgType::HELLO {
        let _ = sink.close().await;
        return Err("expected HELLO".into());
    }
    let client_x25519 = hello
        .payload
        .get("x25519_public_key")
        .and_then(|v| v.as_str())
        .ok_or("missing x25519_public_key")?
        .to_string();
    let client_ed25519 = hello
        .payload
        .get("ed25519_public_key")
        .and_then(|v| v.as_str())
        .ok_or("missing ed25519_public_key")?
        .to_string();
    let device_name = hello
        .payload
        .get("device_name")
        .and_then(|v| v.as_str())
        .unwrap_or("Android Device")
        .to_string();

    let client_x_raw = b64url_decode(&client_x25519)?;
    if client_x_raw.len() != 32 {
        return Err("bad client X25519 key".into());
    }

    let hs = Handshake::new();
    let mut transcript = Vec::with_capacity(64);
    transcript.extend_from_slice(&hs.public_key_bytes());
    transcript.extend_from_slice(&client_x_raw);
    let signature = hub.identity.sign(&transcript);

    let ack = NexusMessage::with_payload(
        MsgType::HELLO_ACK,
        json!({
            "x25519_public_key": hs.public_key_b64(),
            "ed25519_public_key": hub.identity.public_key_b64(),
            "signature": b64url_encode(&signature),
            "device_name": devicelink_core::paths::hostname(),
        }),
    );
    sink.send(Message::Binary(ack.to_bytes().into())).await?;
    log::info!(
        "[Server] HELLO from {} ({}), ACK sent",
        device_name,
        &client_ed25519[..client_ed25519.len().min(12)]
    );

    let confirm = read_json_raw(&mut read).await?;
    if confirm.msg_type != MsgType::HELLO_CONFIRM {
        return Err("expected HELLO_CONFIRM".into());
    }
    let sig_b64 = confirm
        .payload
        .get("signature")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let sig_raw = b64url_decode(sig_b64).unwrap_or_default();

    let mut expected = Vec::with_capacity(64);
    expected.extend_from_slice(&client_x_raw);
    expected.extend_from_slice(&hs.public_key_bytes());
    verify_transcript(&client_ed25519, &expected, &sig_raw)
        .map_err(|_| "HELLO_CONFIRM signature verification failed")?;

    let key = hs
        .derive_session_key(&client_x25519)
        .map_err(|_| "HKDF failed")?;
    let cipher = SessionCipher::new(key);
    let writer_cipher = cipher.clone();

    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<u8>>();
    // One frame can wait for the writer while the next capture completes.
    let (desktop_frames, mut frame_rx) = mpsc::channel::<DesktopFrame>(2);
    let peer_id = hub.new_peer_id();
    let fingerprint = hex::encode(Sha256::digest(b64url_decode(&client_ed25519)?));
    let mut desktop_peer = DesktopPeer::new(peer_id, fingerprint, device_name.clone());
    hub.set_device_name(&device_name);
    hub.add_peer(peer_id, addr.clone(), tx.clone());

    let writer_hub = hub.clone();
    let mut writer = tokio::spawn(async move {
        loop {
            let plaintext = tokio::select! {
                message = rx.recv() => match message {
                    Some(message) => message,
                    None => break,
                },
                Some(frame) = frame_rx.recv() => {
                    if !writer_hub.remote_desktop.is_sharing(frame.session) {
                        continue;
                    }
                    frame.plaintext
                }
            };
            let frame = writer_cipher.encrypt(&plaintext);
            if sink.send(Message::Binary(frame.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    log::info!("[Server] Secure session established with {} at {}", device_name, addr);
    hub.send_message("request_phone_status", json!({}));
    dispatch::send_shortcuts(&hub).await;

    loop {
        let incoming = tokio::select! {
            _ = &mut writer => break,
            incoming = tokio::time::timeout(Duration::from_secs(25), read.next()) => incoming,
        };
        match incoming {
            Ok(Some(Ok(frame))) => match frame {
                Message::Binary(data) => {
                    if let Ok(plaintext) = cipher.decrypt(&data) {
                        if let Ok(msg) = NexusMessage::from_bytes(&plaintext) {
                            match msg.msg_type.as_str() {
                                MsgType::DESKTOP_START
                                | MsgType::DESKTOP_STOP
                                | MsgType::DESKTOP_DISPLAYS_REQUEST
                                | MsgType::DESKTOP_SELECT_DISPLAY
                                | MsgType::DESKTOP_FRAME_REQUEST
                                | MsgType::DESKTOP_INPUT => {
                                    hub.remote_desktop.handle(
                                        &mut desktop_peer,
                                        &msg,
                                        &tx,
                                        &desktop_frames,
                                    );
                                }
                                _ => {
                                    log::debug!("[WS] <- {} [{}]", msg.msg_type, msg.id);
                                    dispatch::handle(
                                        &hub,
                                        &msg,
                                        crate::state::Source::Ws,
                                        Some(peer_id),
                                    )
                                    .await;
                                }
                            }
                        }
                    }
                }
                Message::Text(text) => {
                    // Tolerate a stray plaintext control frame, but never treat it
                    // as trusted session data.
                    log::debug!("[WS] Ignoring plaintext frame ({} bytes)", text.len());
                }
                Message::Close(_) => break,
                _ => {}
            },
            Ok(Some(Err(_))) | Ok(None) => break,
            Err(_) => {
                log::info!("[WS] Session with {} timed out (no heartbeat)", addr);
                break;
            }
        }
    }

    hub.remove_peer(peer_id);
    writer.abort();
    log::info!("[Server] Session closed for {}", addr);
    Ok(())
}

async fn read_json_raw<S>(read: &mut S) -> Result<NexusMessage, Box<dyn std::error::Error + Send + Sync>>
where
    S: futures_util::Stream<Item = Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin,
{
    let frame = tokio::time::timeout(Duration::from_secs(10), read.next())
        .await
        .map_err(|_| "handshake timeout")?
        .ok_or("connection closed")??;
    let bytes = match frame {
        Message::Binary(data) => data.to_vec(),
        Message::Text(text) => text.as_bytes().to_vec(),
        _ => return Err("unexpected frame".into()),
    };
    Ok(NexusMessage::from_bytes(&bytes)?)
}
