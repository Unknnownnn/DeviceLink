use std::net::SocketAddr;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

use devicelink_core::crypto::{verify_transcript, Handshake, SessionCipher};
use devicelink_core::paths::{b64url_decode, b64url_encode, local_ip};
use devicelink_core::{
    build_stun_binding_request, parse_stun_response, Identity, MsgType, NexusMessage, STUN_SERVERS,
};

use super::firebase::FirebaseClient;
use super::{ActiveTransport, DisconnectCallback, MsgCallback};

const STUN_TIMEOUT: Duration = Duration::from_millis(1500);
const STUN_SIGNAL_TIMEOUT: Duration = Duration::from_secs(6);
const HOLE_PUNCH_TIMEOUT: Duration = Duration::from_secs(4);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(15);

/// Establish a STUN hole-punched UDP session with the Windows agent.
pub async fn connect(
    host: String,
    port: u16,
    expected_fp: String,
    device_name: String,
    identity: Identity,
    firebase: FirebaseClient,
    on_msg: MsgCallback,
    on_disconnect: DisconnectCallback,
) -> Result<(ActiveTransport, String), String> {
    let socket = UdpSocket::bind("0.0.0.0:0")
        .await
        .map_err(|e| format!("UDP bind failed: {}", e))?;
    let lan_ip = local_ip().to_string();
    let lan_port = socket
        .local_addr()
        .map_err(|e| format!("UDP local_addr failed: {}", e))?
        .port();

    let (public_ip, public_port) = query_stun(&socket)
        .await
        .unwrap_or_else(|| (lan_ip.clone(), lan_port));

    let mut candidates: Vec<SocketAddr> = Vec::new();
    if !expected_fp.is_empty() {
        let initiate = NexusMessage::with_payload(
            MsgType::STUN_INITIATE,
            json!({
                "local_ip": lan_ip,
                "local_port": lan_port,
                "public_ip": public_ip,
                "public_port": public_port,
            }),
        );
        firebase
            .send_encrypted(&expected_fp, &initiate.to_bytes())
            .await?;

        if let Some(resp) = firebase
            .poll_stun_response(&expected_fp, STUN_SIGNAL_TIMEOUT)
            .await
        {
            if let (Some(ip), Some(p)) = (
                resp.get("local_ip").and_then(Value::as_str),
                resp.get("local_port").and_then(Value::as_u64),
            ) {
                push_candidate(&mut candidates, ip, p as u16).await;
            }
            if let (Some(ip), Some(p)) = (
                resp.get("public_ip").and_then(Value::as_str),
                resp.get("public_port").and_then(Value::as_u64),
            ) {
                push_candidate(&mut candidates, ip, p as u16).await;
            }
        }
    }

    if !host.is_empty() && port > 0 {
        push_candidate(&mut candidates, &host, port).await;
    }

    if candidates.is_empty() {
        return Err("No UDP candidate endpoints available".to_string());
    }

    let peer_addr = hole_punch(&socket, &candidates).await?;
    log::info!("[UDP] Hole punch succeeded with {}", peer_addr);

    let hs = Handshake::new();
    let hello = NexusMessage::with_payload(
        MsgType::HELLO,
        json!({
            "x25519_public_key": hs.public_key_b64(),
            "ed25519_public_key": identity.public_key_b64(),
            "device_name": device_name,
        }),
    );
    socket
        .send_to(&hello.to_bytes(), peer_addr)
        .await
        .map_err(|e| format!("UDP send HELLO failed: {}", e))?;

    let ack = recv_hello_ack(&socket, peer_addr).await?;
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
            return Err(format!(
                "Fingerprint mismatch: expected {}, got {}",
                expected_fp, actual_fp
            ));
        }
    }

    let pc_x_raw = b64url_decode(&pc_x25519).map_err(|e| format!("Invalid pc x25519 key: {}", e))?;
    if pc_x_raw.len() != 32 {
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
    socket
        .send_to(&confirm.to_bytes(), peer_addr)
        .await
        .map_err(|e| format!("UDP send HELLO_CONFIRM failed: {}", e))?;

    let cipher = SessionCipher::new(session_key);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();

    let task = tokio::spawn(async move {
        let mut buf = vec![0u8; 65_535];
        let mut last_seen = Instant::now();
        let mut ping_interval = tokio::time::interval(KEEPALIVE_INTERVAL);
        ping_interval.tick().await;
        let mut idle_interval = tokio::time::interval(Duration::from_secs(3));
        idle_interval.tick().await;

        loop {
            tokio::select! {
                outgoing = rx.recv() => {
                    match outgoing {
                        Some(plaintext) => {
                            let frame = cipher.encrypt(&plaintext);
                            if let Err(err) = socket.send_to(&frame, peer_addr).await {
                                on_disconnect(format!("UDP send error: {}", err));
                                break;
                            }
                        }
                        None => {
                            let bye = NexusMessage::with_payload(MsgType::UDP_DISCONNECT, json!({}));
                            let frame = cipher.encrypt(&bye.to_bytes());
                            let _ = socket.send_to(&frame, peer_addr).await;
                            break;
                        }
                    }
                }
                _ = ping_interval.tick() => {
                    let ping = NexusMessage::with_payload(MsgType::PING, json!({}));
                    let frame = cipher.encrypt(&ping.to_bytes());
                    if let Err(err) = socket.send_to(&frame, peer_addr).await {
                        on_disconnect(format!("UDP keepalive error: {}", err));
                        break;
                    }
                }
                _ = idle_interval.tick() => {
                    if last_seen.elapsed() > IDLE_TIMEOUT {
                        on_disconnect("UDP idle timeout".to_string());
                        break;
                    }
                }
                recv_res = socket.recv_from(&mut buf) => {
                    match recv_res {
                        Ok((len, _addr)) => {
                            let data = &buf[..len];
                            if data == b"HOLE_PUNCH" {
                                let _ = socket.send_to(b"HOLE_PUNCH_ACK", peer_addr).await;
                                continue;
                            }
                            if data == b"HOLE_PUNCH_ACK" {
                                continue;
                            }
                            if let Ok(plaintext) = cipher.decrypt(data) {
                                if let Ok(msg) = NexusMessage::from_bytes(&plaintext) {
                                    last_seen = Instant::now();
                                    on_msg(msg);
                                }
                            }
                        }
                        Err(err) => {
                            on_disconnect(format!("UDP receive error: {}", err));
                            break;
                        }
                    }
                }
            }
        }
    });

    log::info!("[UDP] Secure session established with {} at {}", pc_name, peer_addr);
    Ok((ActiveTransport { tx, task }, pc_name))
}

async fn query_stun(socket: &UdpSocket) -> Option<(String, u16)> {
    let mut resolved = Vec::new();
    for &(host, port) in STUN_SERVERS {
        if let Ok(mut addrs) = tokio::net::lookup_host((host, port)).await {
            if let Some(addr) = addrs.find(|a| a.is_ipv4()) {
                resolved.push(addr);
            }
        }
    }
    if resolved.is_empty() {
        return None;
    }

    let (tx_id, pkt) = build_stun_binding_request();
    for addr in resolved {
        let _ = socket.send_to(&pkt, addr).await;
    }

    let mut buf = [0u8; 512];
    let deadline = tokio::time::Instant::now() + STUN_TIMEOUT;
    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((len, _))) => {
                if let Some((resp_tx, ip, port)) = parse_stun_response(&buf[..len]) {
                    if resp_tx == tx_id {
                        return Some((ip, port));
                    }
                }
            }
            _ => break,
        }
    }
    None
}

async fn push_candidate(candidates: &mut Vec<SocketAddr>, host: &str, port: u16) {
    if host.is_empty() || port == 0 {
        return;
    }
    if let Ok(addrs) = tokio::net::lookup_host((host, port)).await {
        for addr in addrs.filter(|a| a.is_ipv4()) {
            if !candidates.contains(&addr) {
                candidates.push(addr);
            }
        }
    }
}

async fn hole_punch(socket: &UdpSocket, candidates: &[SocketAddr]) -> Result<SocketAddr, String> {
    let mut buf = [0u8; 256];
    let deadline = tokio::time::Instant::now() + HOLE_PUNCH_TIMEOUT;

    while tokio::time::Instant::now() < deadline {
        for &addr in candidates {
            let _ = socket.send_to(b"HOLE_PUNCH", addr).await;
        }
        let step_deadline = (tokio::time::Instant::now() + Duration::from_millis(200)).min(deadline);
        while tokio::time::Instant::now() < step_deadline {
            let remaining = step_deadline.saturating_duration_since(tokio::time::Instant::now());
            match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
                Ok(Ok((len, addr))) => {
                    let pkt = &buf[..len];
                    if pkt == b"HOLE_PUNCH_ACK" {
                        return Ok(addr);
                    }
                    if pkt == b"HOLE_PUNCH" {
                        let _ = socket.send_to(b"HOLE_PUNCH_ACK", addr).await;
                        return Ok(addr);
                    }
                }
                Ok(Err(err)) => return Err(format!("UDP hole punch error: {}", err)),
                Err(_) => break,
            }
        }
    }
    Err("UDP hole punch timed out".to_string())
}

async fn recv_hello_ack(socket: &UdpSocket, peer_addr: SocketAddr) -> Result<NexusMessage, String> {
    let mut buf = vec![0u8; 8192];
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;

    while tokio::time::Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let (len, addr) = tokio::time::timeout(remaining, socket.recv_from(&mut buf))
            .await
            .map_err(|_| "UDP HELLO_ACK timeout".to_string())?
            .map_err(|e| format!("UDP HELLO_ACK recv error: {}", e))?;

        let data = &buf[..len];
        if data == b"HOLE_PUNCH" {
            let _ = socket.send_to(b"HOLE_PUNCH_ACK", addr).await;
            continue;
        }
        if data == b"HOLE_PUNCH_ACK" {
            continue;
        }
        if addr != peer_addr {
            continue;
        }
        if let Ok(msg) = NexusMessage::from_bytes(data) {
            if msg.msg_type == MsgType::HELLO_ACK {
                return Ok(msg);
            }
        }
    }
    Err("UDP HELLO_ACK timeout".to_string())
}
