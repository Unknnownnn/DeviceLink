use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio::sync::mpsc;

use devicelink_core::crypto::RelayCipher;
use devicelink_core::paths::FIREBASE_DB_URL;
use devicelink_core::NexusMessage;

use crate::server::dispatch;
use crate::state::{Hub, Source};

pub async fn run(hub: Arc<Hub>) {
    let fingerprint = hub.identity.fingerprint();
    let client = match reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            log::warn!("[Firebase] Could not create HTTP client: {}", err);
            return;
        }
    };

    let (tx, mut rx) = mpsc::unbounded_channel::<Vec<u8>>();
    hub.set_firebase_sender(Some(tx));

    let send_hub = hub.clone();
    let send_client = client.clone();
    let send_fingerprint = fingerprint.clone();
    tokio::spawn(async move {
        let cipher = RelayCipher::for_fingerprint(&send_fingerprint);
        while let Some(plaintext) = rx.recv().await {
            let encrypted = cipher.encrypt(&plaintext);
            let url = format!(
                "{}/devices/{}/to_phone.json",
                FIREBASE_DB_URL, send_fingerprint
            );
            match send_client.post(&url).json(&encrypted).send().await {
                Ok(resp) if !resp.status().is_success() => {
                    log::warn!("[Firebase] Send failed: HTTP {}", resp.status());
                }
                Err(err) => {
                    log::warn!("[Firebase] Send failed: {}", err);
                }
                Ok(_) => {}
            }
        }
        let _ = send_hub;
    });

    let heartbeat_hub = hub.clone();
    let heartbeat_client = client.clone();
    let heartbeat_fingerprint = fingerprint.clone();
    tokio::spawn(async move {
        loop {
            if heartbeat_hub
                .cloud_active
                .load(std::sync::atomic::Ordering::Relaxed)
            {
                let url = format!(
                    "{}/devices/{}/pc_online.json",
                    FIREBASE_DB_URL, heartbeat_fingerprint
                );
                match heartbeat_client
                    .put(&url)
                    .json(&json!({"timestamp": Hub::now_ms()}))
                    .send()
                    .await
                {
                    Ok(resp) if !resp.status().is_success() => {
                        log::warn!("[Firebase] Heartbeat HTTP {}", resp.status());
                    }
                    Err(err) => {
                        log::warn!("[Firebase] Heartbeat failed: {}", err);
                    }
                    Ok(_) => {}
                }
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });

    log::info!(
        "[Firebase] Relay listening for {}",
        &fingerprint[..fingerprint.len().min(8)]
    );

    loop {
        let url = format!("{}/devices/{}/to_pc.json", FIREBASE_DB_URL, fingerprint);
        let response = match client
            .get(&url)
            .header("Accept", "text/event-stream")
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => response,
            Ok(response) => {
                let status = response.status();
                if status == reqwest::StatusCode::UNAUTHORIZED
                    || status == reqwest::StatusCode::FORBIDDEN
                {
                    log::error!(
                        "[Firebase] RTDB permission denied (HTTP {}). Check Firebase Realtime Database security rules.",
                        status
                    );
                    tokio::time::sleep(Duration::from_secs(30)).await;
                } else {
                    log::warn!("[Firebase] Listener HTTP {}", status);
                    tokio::time::sleep(Duration::from_secs(5)).await;
                }
                continue;
            }
            Err(err) => {
                log::debug!("[Firebase] Listener error: {}", err);
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };

        let mut stream = response.bytes_stream();
        let mut buffer = String::new();
        let mut event_name = String::new();
        let mut event_data = String::new();

        while let Ok(Some(chunk)) =
            tokio::time::timeout(Duration::from_secs(45), stream.next()).await
        {
            let Ok(chunk) = chunk else { break };
            buffer.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buffer.find('\n') {
                let line = buffer[..pos].trim_end_matches('\r').to_string();
                buffer.drain(..=pos);
                if line.is_empty() {
                    if event_name == "put" && !event_data.is_empty() {
                        process_put(&hub, &client, &fingerprint, &event_data).await;
                    }
                    event_name.clear();
                    event_data.clear();
                } else if let Some(rest) = line.strip_prefix("event:") {
                    event_name = rest.trim().to_string();
                } else if let Some(rest) = line.strip_prefix("data:") {
                    event_data.push_str(rest.trim());
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

async fn process_put(
    hub: &Arc<Hub>,
    client: &reqwest::Client,
    fingerprint: &str,
    raw: &str,
) {
    let Ok(data) = serde_json::from_str::<Value>(raw) else {
        return;
    };
    let path = data.get("path").and_then(Value::as_str).unwrap_or("");
    let Some(payload) = data.get("data") else {
        return;
    };
    if payload.is_null() {
        return;
    }
    let cipher = RelayCipher::for_fingerprint(fingerprint);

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

    for (key, encrypted) in entries {
        if let Ok(plaintext) = cipher.decrypt(&encrypted) {
            if let Ok(msg) = NexusMessage::from_bytes(&plaintext) {
                log::debug!("[Firebase] <- {} [{}]", msg.msg_type, msg.id);
                dispatch::handle(hub, &msg, Source::Firebase, None).await;
            }
        }
        let delete_url = format!(
            "{}/devices/{}/to_pc/{}.json",
            FIREBASE_DB_URL, fingerprint, key
        );
        let _ = client.delete(&delete_url).send().await;
    }
}
