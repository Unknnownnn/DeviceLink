use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use serde_json::{json, Value};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, oneshot};

use devicelink_core::crypto::{verify_transcript, Handshake, SessionCipher};
use devicelink_core::paths::{b64url_decode, b64url_encode, WS_PORT};
use devicelink_core::{MsgType, NexusMessage};

use crate::server::dispatch;
use crate::state::{Hub, Source, UdpLink};

struct UdpState {
    handshake: Option<Handshake>,
    client_x25519: Option<String>,
    client_ed25519: Option<String>,
    device_name: String,
    cipher: Option<SessionCipher>,
    peer: Option<SocketAddr>,
    last_seen: Instant,
}

struct UdpRuntime {
    socket: Arc<UdpSocket>,
    port: u16,
    state: Mutex<UdpState>,
    stun_waiters: Mutex<HashMap<[u8; 12], oneshot::Sender<(String, u16)>>>,
    hub: Arc<Hub>,
}

static RUNTIME: OnceLock<Arc<UdpRuntime>> = OnceLock::new();

pub async fn start(hub: Arc<Hub>) {
    let socket = match UdpSocket::bind(("0.0.0.0", WS_PORT)).await {
        Ok(socket) => socket,
        Err(err) => {
            log::warn!(
                "[UDP] Could not bind port {} ({}), using a dynamic port",
                WS_PORT,
                err
            );
            match UdpSocket::bind(("0.0.0.0", 0)).await {
                Ok(socket) => socket,
                Err(err) => {
                    log::error!("[UDP] Could not bind a UDP socket: {}", err);
                    return;
                }
            }
        }
    };
    let port = socket.local_addr().map(|a| a.port()).unwrap_or(WS_PORT);
    log::info!("[UDP] Listening on 0.0.0.0:{}", port);
    let runtime = Arc::new(UdpRuntime {
        socket: Arc::new(socket),
        port,
        state: Mutex::new(UdpState {
            handshake: Some(Handshake::new()),
            client_x25519: None,
            client_ed25519: None,
            device_name: "Android Device".to_string(),
            cipher: None,
            peer: None,
            last_seen: Instant::now(),
        }),
        stun_waiters: Mutex::new(HashMap::new()),
        hub,
    });
    let _ = RUNTIME.set(runtime.clone());
    tokio::spawn(listen(runtime));
}

async fn listen(rt: Arc<UdpRuntime>) {
    let mut buf = vec![0u8; 65_535];
    loop {
        match tokio::time::timeout(Duration::from_secs(2), rt.socket.recv_from(&mut buf)).await {
            Ok(Ok((len, addr))) => {
                handle_packet(&rt, &buf[..len], addr).await;
            }
            Ok(Err(err)) => {
                log::warn!("[UDP] Receive error: {}", err);
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(_) => {
                let stale = {
                    let state = rt.state.lock();
                    state.cipher.is_some() && state.last_seen.elapsed() > Duration::from_secs(12)
                };
                if stale {
                    log::info!("[UDP] Session timed out");
                    let mut state = rt.state.lock();
                    state.cipher = None;
                    state.peer = None;
                    state.client_x25519 = None;
                    state.client_ed25519 = None;
                    state.handshake = Some(Handshake::new());
                    drop(state);
                    rt.hub.set_udp(None);
                }
            }
        }
    }
}

async fn handle_packet(rt: &Arc<UdpRuntime>, data: &[u8], addr: SocketAddr) {
    if data.len() >= 20 && u32::from_be_bytes([data[4], data[5], data[6], data[7]]) == 0x2112_A442 {
        handle_stun_response(rt, data);
        return;
    }

    if data == b"HOLE_PUNCH" {
        log::info!("[UDP] HOLE_PUNCH from {}", addr);
        let _ = rt.socket.send_to(b"HOLE_PUNCH_ACK", addr).await;
        let mut state = rt.state.lock();
        if state.peer.is_none() {
            state.peer = Some(addr);
        }
        return;
    }
    if data == b"HOLE_PUNCH_ACK" {
        log::info!("[UDP] HOLE_PUNCH_ACK from {}", addr);
        let mut state = rt.state.lock();
        if state.peer.is_none() {
            state.peer = Some(addr);
        }
        return;
    }

    if data.starts_with(b"{\"type\"") {
        if let Ok(msg) = NexusMessage::from_bytes(data) {
            if msg.msg_type == MsgType::HELLO {
                let had_cipher = {
                    let mut state = rt.state.lock();
                    let had = state.cipher.is_some();
                    if had {
                        state.cipher = None;
                        state.peer = None;
                        state.client_x25519 = None;
                        state.client_ed25519 = None;
                        state.handshake = Some(Handshake::new());
                    }
                    had
                };
                if had_cipher {
                    log::info!(
                        "[UDP] Re-handshake HELLO from {}, resetting active session",
                        addr
                    );
                    rt.hub.set_udp(None);
                }
                handle_hello(rt, &msg, addr).await;
                return;
            }
        }
    }

    let has_cipher = rt.state.lock().cipher.is_some();
    if !has_cipher {
        if data.starts_with(b"{\"type\"") {
            let Ok(msg) = NexusMessage::from_bytes(data) else {
                return;
            };
            match msg.msg_type.as_str() {
                MsgType::HELLO => handle_hello(rt, &msg, addr).await,
                MsgType::HELLO_CONFIRM => handle_confirm(rt, &msg, addr).await,
                _ => {}
            }
        }
        return;
    }

    let cipher = rt.state.lock().cipher.clone();
    if let Some(cipher) = cipher {
        if let Ok(plaintext) = cipher.decrypt(data) {
            if let Ok(msg) = NexusMessage::from_bytes(&plaintext) {
                rt.state.lock().last_seen = Instant::now();
                log::debug!("[UDP] <- {} [{}]", msg.msg_type, msg.id);
                dispatch::handle(&rt.hub, &msg, Source::Udp, None).await;
            }
        }
    }
}

async fn handle_hello(rt: &Arc<UdpRuntime>, msg: &NexusMessage, addr: SocketAddr) {
    let Some(client_x) = msg.payload.get("x25519_public_key").and_then(Value::as_str) else {
        return;
    };
    let Some(client_ed) = msg.payload.get("ed25519_public_key").and_then(Value::as_str) else {
        return;
    };
    let device_name = msg
        .payload
        .get("device_name")
        .and_then(Value::as_str)
        .unwrap_or("Android Device")
        .to_string();
    let Ok(client_raw) = b64url_decode(client_x) else {
        return;
    };
    if client_raw.len() != 32 {
        return;
    }
    let handshake = Handshake::new();
    let mut transcript = handshake.public_key_bytes().to_vec();
    transcript.extend_from_slice(&client_raw);
    let signature = rt.hub.identity.sign(&transcript);
    let ack = NexusMessage::with_payload(
        MsgType::HELLO_ACK,
        json!({
            "x25519_public_key": handshake.public_key_b64(),
            "ed25519_public_key": rt.hub.identity.public_key_b64(),
            "signature": b64url_encode(&signature),
            "device_name": devicelink_core::paths::hostname(),
        }),
    );
    let _ = rt.socket.send_to(&ack.to_bytes(), addr).await;

    let mut state = rt.state.lock();
    state.handshake = Some(handshake);
    state.client_x25519 = Some(client_x.to_string());
    state.client_ed25519 = Some(client_ed.to_string());
    state.device_name = device_name;
    state.cipher = None;
    state.peer = Some(addr);
    log::info!("[UDP] HELLO from {} at {}, ACK sent", state.device_name, addr);
}

async fn handle_confirm(rt: &Arc<UdpRuntime>, msg: &NexusMessage, addr: SocketAddr) {
    let sig = msg
        .payload
        .get("signature")
        .and_then(Value::as_str)
        .unwrap_or("");
    let Ok(sig_raw) = b64url_decode(sig) else {
        return;
    };

    let (client_x, client_ed, device_name, key) = {
        let state = rt.state.lock();
        let (Some(client_x), Some(client_ed), Some(handshake)) = (
            state.client_x25519.clone(),
            state.client_ed25519.clone(),
            state.handshake.as_ref(),
        ) else {
            return;
        };
        let Ok(client_raw) = b64url_decode(&client_x) else {
            return;
        };
        let mut expected = client_raw;
        expected.extend_from_slice(&handshake.public_key_bytes());
        if verify_transcript(&client_ed, &expected, &sig_raw).is_err() {
            log::warn!("[UDP] HELLO_CONFIRM signature verification failed");
            return;
        }
        let Ok(key) = handshake.derive_session_key(&client_x) else {
            return;
        };
        (client_x, client_ed, state.device_name.clone(), key)
    };
    let _ = (client_x, client_ed);

    let cipher = SessionCipher::new(key);
    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let socket = rt.socket.clone();
    let writer_cipher = cipher.clone();
    tokio::spawn(async move {
        while let Some(plaintext) = rx.recv().await {
            let frame = writer_cipher.encrypt(&plaintext);
            if socket.send_to(&frame, addr).await.is_err() {
                break;
            }
        }
    });

    {
        let mut state = rt.state.lock();
        state.cipher = Some(cipher);
        state.peer = Some(addr);
        state.last_seen = Instant::now();
    }
    rt.hub.set_udp(Some(UdpLink { addr, tx }));
    rt.hub.set_device_name(&device_name);
    log::info!("[UDP] Secure session established with {} at {}", device_name, addr);

    rt.hub.send_message("request_phone_status", json!({}));
    dispatch::send_shortcuts(&rt.hub).await;
}

fn parse_stun_response(data: &[u8]) -> Option<([u8; 12], String, u16)> {
    if data.len() < 20 {
        return None;
    }
    if u32::from_be_bytes([data[4], data[5], data[6], data[7]]) != 0x2112_A442 {
        return None;
    }
    let mut tx_id = [0u8; 12];
    tx_id.copy_from_slice(&data[8..20]);
    let mut pos = 20;
    while pos + 4 <= data.len() {
        let attr_type = u16::from_be_bytes([data[pos], data[pos + 1]]);
        let attr_len = u16::from_be_bytes([data[pos + 2], data[pos + 3]]) as usize;
        pos += 4;
        if pos + attr_len > data.len() {
            break;
        }
        let value = &data[pos..pos + attr_len];
        if attr_type == 0x0001 && value.len() >= 8 && value[1] == 0x01 {
            let port = u16::from_be_bytes([value[2], value[3]]);
            let ip = format!("{}.{}.{}.{}", value[4], value[5], value[6], value[7]);
            return Some((tx_id, ip, port));
        } else if (attr_type == 0x0020 || attr_type == 0x8020)
            && value.len() >= 8
            && value[1] == 0x01
        {
            let port = u16::from_be_bytes([value[2], value[3]]) ^ 0x2112;
            let raw = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) ^ 0x2112_A442;
            let ip = std::net::Ipv4Addr::from(raw).to_string();
            return Some((tx_id, ip, port));
        }
        pos += (attr_len + 3) & !3;
    }
    None
}

fn handle_stun_response(rt: &Arc<UdpRuntime>, data: &[u8]) {
    if let Some((tx_id, ip, port)) = parse_stun_response(data) {
        if let Some(waiter) = rt.stun_waiters.lock().remove(&tx_id) {
            let _ = waiter.send((ip, port));
        }
    }
}

async fn query_stun(rt: &Arc<UdpRuntime>) -> Option<(String, u16)> {
    let targets = [
        ("173.194.202.127", 19302u16),
        ("74.125.143.127", 19302),
        ("108.177.119.127", 19302),
        ("54.172.47.199", 3478),
        ("stun.l.google.com", 19302),
        ("stun1.l.google.com", 19302),
        ("stun.chat.twilio.com", 3478),
        ("stun.sipgate.net", 10000),
    ];
    let mut resolved = Vec::new();
    for (host, port) in targets {
        if let Ok(mut addrs) = tokio::net::lookup_host((host, port)).await {
            if let Some(addr) = addrs.find(|a| a.is_ipv4()) {
                resolved.push(addr);
            }
        }
    }

    for _ in 0..2 {
        let mut tx_id = [0u8; 12];
        use rand::RngCore;
        rand::rngs::OsRng.fill_bytes(&mut tx_id);
        let (tx, rx) = oneshot::channel();
        rt.stun_waiters.lock().insert(tx_id, tx);

        let mut request = Vec::with_capacity(20);
        request.extend_from_slice(&0x0001u16.to_be_bytes());
        request.extend_from_slice(&0u16.to_be_bytes());
        request.extend_from_slice(&0x2112_A442u32.to_be_bytes());
        request.extend_from_slice(&tx_id);

        for &addr in &resolved {
            let _ = rt.socket.send_to(&request, addr).await;
        }

        match tokio::time::timeout(Duration::from_millis(1500), rx).await {
            Ok(Ok(result)) => return Some(result),
            _ => {
                rt.stun_waiters.lock().remove(&tx_id);
            }
        }
    }
    None
}

pub async fn handle_stun_initiate(hub: Arc<Hub>, payload: Value) {
    let Some(rt) = RUNTIME.get().cloned() else {
        return;
    };
    let local_ip = devicelink_core::paths::local_ip().to_string();
    let local_port = rt.port;
    log::info!("[UDP] STUN initiate from phone, querying public endpoint");
    let public = query_stun(&rt).await;
    let (public_ip, public_port) = public.unwrap_or((local_ip.clone(), local_port));

    let response = NexusMessage::with_payload(
        "stun_response",
        json!({
            "local_ip": local_ip,
            "local_port": local_port,
            "public_ip": public_ip,
            "public_port": public_port,
        }),
    );
    let sent_via_firebase = {
        let guard = hub.firebase.lock();
        if let Some(fb) = guard.as_ref() {
            fb.send(response.to_bytes()).is_ok()
        } else {
            false
        }
    };
    if !sent_via_firebase {
        hub.send_envelope(&response);
    }

    let mut destinations = Vec::new();
    if let (Some(ip), Some(port)) = (
        payload.get("local_ip").and_then(Value::as_str),
        payload.get("local_port").and_then(Value::as_u64),
    ) {
        if !ip.is_empty() {
            destinations.push(format!("{}:{}", ip, port));
        }
    }
    if let (Some(ip), Some(port)) = (
        payload.get("public_ip").and_then(Value::as_str),
        payload.get("public_port").and_then(Value::as_u64),
    ) {
        if !ip.is_empty() {
            destinations.push(format!("{}:{}", ip, port));
        }
    }

    {
        let mut state = rt.state.lock();
        state.peer = None;
        state.cipher = None;
        state.handshake = Some(Handshake::new());
    }

    let socket = rt.socket.clone();
    tokio::spawn(async move {
        log::info!("[UDP] Hole punching toward {:?}", destinations);
        for _ in 0..40 {
            if rt.state.lock().peer.is_some() {
                break;
            }
            for dest in &destinations {
                if let Ok(addr) = tokio::net::lookup_host(dest.as_str()).await {
                    if let Some(addr) = addr.into_iter().next() {
                        let _ = socket.send_to(b"HOLE_PUNCH", addr).await;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::parse_stun_response;
    use std::net::Ipv4Addr;

    fn build_stun_packet(tx_id: [u8; 12], attrs: &[u8]) -> Vec<u8> {
        let mut pkt = Vec::with_capacity(20 + attrs.len());
        pkt.extend_from_slice(&0x0101u16.to_be_bytes()); // Binding Success Response
        pkt.extend_from_slice(&(attrs.len() as u16).to_be_bytes());
        pkt.extend_from_slice(&0x2112_A442u32.to_be_bytes());
        pkt.extend_from_slice(&tx_id);
        pkt.extend_from_slice(attrs);
        pkt
    }

    fn build_attr(attr_type: u16, value: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(4 + value.len() + 3);
        out.extend_from_slice(&attr_type.to_be_bytes());
        out.extend_from_slice(&(value.len() as u16).to_be_bytes());
        out.extend_from_slice(value);
        while out.len() % 4 != 0 {
            out.push(0);
        }
        out
    }

    #[test]
    fn stun_parses_mapped_address_ipv4() {
        let tx_id = [1u8; 12];
        let port: u16 = 51234;
        let ip = [203, 0, 113, 45];
        let mut val = vec![0x00, 0x01];
        val.extend_from_slice(&port.to_be_bytes());
        val.extend_from_slice(&ip);
        let pkt = build_stun_packet(tx_id, &build_attr(0x0001, &val));
        assert_eq!(
            parse_stun_response(&pkt),
            Some((tx_id, "203.0.113.45".to_string(), port))
        );
    }

    #[test]
    fn stun_parses_xor_mapped_address_ipv4() {
        let tx_id = [2u8; 12];
        let port: u16 = 45678;
        let ip = Ipv4Addr::new(198, 51, 100, 7);
        let xored_port = port ^ 0x2112;
        let xored_ip = u32::from(ip) ^ 0x2112_A442;
        let mut val = vec![0x00, 0x01];
        val.extend_from_slice(&xored_port.to_be_bytes());
        val.extend_from_slice(&xored_ip.to_be_bytes());

        for attr_type in [0x0020u16, 0x8020u16] {
            let pkt = build_stun_packet(tx_id, &build_attr(attr_type, &val));
            assert_eq!(
                parse_stun_response(&pkt),
                Some((tx_id, "198.51.100.7".to_string(), port))
            );
        }
    }

    #[test]
    fn stun_rejects_non_ipv4_family() {
        let tx_id = [3u8; 12];
        let mut val = vec![0x00, 0x02]; // IPv6 family
        val.extend_from_slice(&[0u8; 18]);
        for attr_type in [0x0001u16, 0x0020u16, 0x8020u16] {
            let pkt = build_stun_packet(tx_id, &build_attr(attr_type, &val));
            assert_eq!(parse_stun_response(&pkt), None);
        }
    }

    #[test]
    fn stun_rejects_truncated_packets() {
        assert_eq!(parse_stun_response(&[0u8; 19]), None);

        let tx_id = [4u8; 12];
        let short_val = vec![0x00, 0x01, 0x12, 0x34, 1, 2]; // < 8 bytes
        let pkt_short_attr = build_stun_packet(tx_id, &build_attr(0x0020, &short_val));
        assert_eq!(parse_stun_response(&pkt_short_attr), None);

        // Attribute claims 8 bytes but packet is truncated after 4 bytes of value.
        let mut pkt_truncated = build_stun_packet(tx_id, &[]);
        pkt_truncated.extend_from_slice(&0x0001u16.to_be_bytes());
        pkt_truncated.extend_from_slice(&8u16.to_be_bytes());
        pkt_truncated.extend_from_slice(&[0x00, 0x01, 0x12, 0x34]);
        assert_eq!(parse_stun_response(&pkt_truncated), None);
    }
}
