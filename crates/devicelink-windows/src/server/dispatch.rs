use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

use devicelink_core::{MsgType, NexusMessage};

use crate::server::{agent, clipboard, files, udp};
use crate::state::{Hub, Source, UiEvent};

pub async fn send_shortcuts(hub: &Arc<Hub>) {
    let shortcuts = hub.settings.lock().deck_shortcuts.clone();
    let mut list = Vec::new();
    for shortcut in &shortcuts {
        let mut value = serde_json::to_value(shortcut).unwrap_or_else(|_| json!({}));
        if let Some(obj) = value.as_object_mut() {
            obj.insert("icon".to_string(), Value::String(String::new()));
        }
        list.push(value);
    }
    hub.send_message("sync_shortcuts", json!({ "shortcuts": list }));

    let hub = hub.clone();
    tokio::spawn(async move {
        for shortcut in shortcuts {
            let icon = match shortcut.custom_icon.clone() {
                Some(icon) if !icon.is_empty() => Some(icon),
                _ => {
                    if shortcut.kind == "url" {
                        fetch_favicon(&shortcut.target).await
                    } else {
                        let target = shortcut.target.clone();
                        let label = shortcut.label.clone();
                        tokio::task::spawn_blocking(move || {
                            extract_windows_icon_png_b64(&target, &label)
                        })
                        .await
                        .ok()
                        .flatten()
                    }
                }
            };
            if let Some(icon) = icon {
                tokio::time::sleep(Duration::from_millis(80)).await;
                hub.send_message(
                    "sync_shortcut_icon",
                    json!({"id": shortcut.id, "icon": icon}),
                );
            }
        }
    });
}

fn extract_windows_icon_png_b64(target: &str, label: &str) -> Option<String> {
    let (w, h, rgba) = crate::ui::deck_tab::extract_windows_icon_rgba(target, label)?;
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    img.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(devicelink_core::paths::b64_std_encode(png.get_ref()))
}

async fn fetch_favicon(url: &str) -> Option<String> {
    let domain = url
        .split("://")
        .nth(1)
        .unwrap_or(url)
        .split('/')
        .next()
        .unwrap_or(url);
    if domain.is_empty() {
        return None;
    }
    let endpoint = format!(
        "https://www.google.com/s2/favicons?domain={}&sz=64",
        domain
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
        .ok()?;
    let response = client.get(endpoint).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let bytes = response.bytes().await.ok()?;
    Some(devicelink_core::paths::b64_std_encode(&bytes))
}

fn now_secs_f64() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

pub async fn handle(hub: &Arc<Hub>, msg: &NexusMessage, source: Source, peer_id: Option<u64>) {
    match msg.msg_type.as_str() {
        MsgType::PING => {
            hub.send_message(
                MsgType::PONG,
                json!({"echo": msg.payload, "server_ts": now_secs_f64()}),
            );
        }
        "subscribe_logs" => {
            if let Some(id) = peer_id {
                let enable = msg
                    .payload
                    .get("enable")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                if enable {
                    hub.log_subscribers.lock().insert(id);
                    log::info!("[Server] Peer {} subscribed to logs", id);
                } else {
                    hub.log_subscribers.lock().remove(&id);
                    log::info!("[Server] Peer {} unsubscribed from logs", id);
                }
            }
        }
        "request_sync" => {
            if let Some(name) = msg.payload.get("device_name").and_then(Value::as_str) {
                hub.set_device_name(name);
            }
            if source == Source::Firebase {
                hub.set_cloud_active(true);
            }
            send_shortcuts(hub).await;
            hub.send_message("request_phone_status", json!({}));
        }
        "sync_phone_status" => {
            hub.emit(UiEvent::PhoneStatus(msg.payload.clone()));
        }
        "sync_notifications" => {
            hub.emit(UiEvent::Notifications(msg.payload.clone()));
        }
        "sync_sms" => {
            hub.emit(UiEvent::Sms(msg.payload.clone()));
        }
        "sync_desktop_deck" => {
            hub.emit(UiEvent::DesktopDeck(msg.payload.clone()));
        }
        "sync_gallery" => {
            hub.emit(UiEvent::Gallery(msg.payload.clone()));
        }
        "delete_gallery_response" => {
            hub.emit(UiEvent::GalleryDeleted(msg.payload.clone()));
        }
        "nlp_response" => {
            hub.emit(UiEvent::AgentReply {
                prompt: msg
                    .payload
                    .get("prompt")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                result: msg
                    .payload
                    .get("result")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
            });
        }
        "nlp_command" => {
            let prompt = msg
                .payload
                .get("prompt")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if !prompt.is_empty() {
                let hub = hub.clone();
                tokio::spawn(async move {
                    agent::run_prompt(hub, prompt).await;
                });
            }
        }
        "launch_consent_response" => {
            let consent_id = msg
                .payload
                .get("consent_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let approved = msg
                .payload
                .get("approved")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if let Some(consent) = hub.pending_consents.lock().remove(&consent_id) {
                let _ = consent.tx.send(approved);
            }
        }
        "CLIPBOARD_UPDATE" => {
            clipboard::apply_incoming(hub, &msg.payload);
        }
        "file_transfer_start" => files::handle_start(hub, &msg.payload),
        "file_chunk" => files::handle_chunk(hub, &msg.payload),
        "file_transfer_complete" => files::handle_complete(hub, &msg.payload),
        "power_command" => {
            if let Some(action) = msg.payload.get("action").and_then(Value::as_str) {
                crate::server::power::execute(action);
            }
        }
        "launch_app" => {
            if let Some(name) = msg.payload.get("app_name").and_then(Value::as_str) {
                if let Err(err) = agent::launch_approved_app(hub, name) {
                    log::warn!("[Server] Launch denied for '{}': {}", name, err);
                }
            }
        }
        "stun_initiate" => {
            let payload = msg.payload.clone();
            let hub = hub.clone();
            tokio::spawn(async move {
                udp::handle_stun_initiate(hub, payload).await;
            });
        }
        "cloud_disconnect" => {
            hub.set_cloud_active(false);
            log::info!("[Server] Cloud relay disconnect requested by phone");
        }
        "udp_disconnect" => {
            hub.set_udp(None);
            log::info!("[Server] UDP session closed by phone");
        }
        "make_call" | "call_action" | "android_action" | "dismiss_notification" => {
            // These are PC -> phone commands; ignore echoes.
        }
        other => {
            log::debug!("[Server] No handler for message type '{}'", other);
        }
    }
}
