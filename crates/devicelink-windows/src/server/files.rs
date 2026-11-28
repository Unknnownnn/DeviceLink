use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine;
use serde_json::{json, Value};
use tokio::io::AsyncReadExt;

use devicelink_core::paths::{b64_std_encode, downloads_dir};

use crate::state::{Hub, UiEvent};

pub struct RecvTransfer {
    pub file: File,
    pub name: String,
    pub size: u64,
    pub received: u64,
    pub path: PathBuf,
}

fn sanitize_name(name: &str) -> String {
    Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string()
}

pub fn handle_start(hub: &Hub, payload: &Value) {
    let file_id = payload.get("file_id").and_then(Value::as_str).unwrap_or("");
    let file_name = payload
        .get("file_name")
        .and_then(Value::as_str)
        .unwrap_or("file");
    let file_size = payload
        .get("file_size")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let is_gallery = payload
        .get("is_gallery")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if file_id.is_empty() {
        return;
    }
    let safe_name = sanitize_name(file_name);
    let mut dir = downloads_dir();
    if is_gallery {
        dir = dir.join("gallery");
    }
    if let Err(err) = std::fs::create_dir_all(&dir) {
        log::error!("[Files] Could not create {}: {}", dir.display(), err);
        return;
    }
    let dest = unique_path(&dir.join(&safe_name));
    match File::create(&dest) {
        Ok(file) => {
            hub.transfers.lock().insert(
                file_id.to_string(),
                RecvTransfer {
                    file,
                    name: safe_name.clone(),
                    size: file_size,
                    received: 0,
                    path: dest.clone(),
                },
            );
            log::info!("[Files] Receiving '{}' ({} bytes)", safe_name, file_size);
            hub.emit(UiEvent::FileProgress {
                name: safe_name,
                done: 0,
                total: file_size,
                direction: "receive",
            });
        }
        Err(err) => log::error!("[Files] Could not create {}: {}", dest.display(), err),
    }
}

fn unique_path(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    for i in 1..10_000 {
        let candidate = if ext.is_empty() {
            path.with_file_name(format!("{} ({})", stem, i))
        } else {
            path.with_file_name(format!("{} ({}).{}", stem, i, ext))
        };
        if !candidate.exists() {
            return candidate;
        }
    }
    path.to_path_buf()
}

pub fn handle_chunk(hub: &Hub, payload: &Value) {
    let file_id = payload.get("file_id").and_then(Value::as_str).unwrap_or("");
    let data = payload.get("data").and_then(Value::as_str).unwrap_or("");
    if file_id.is_empty() || data.is_empty() {
        return;
    }
    let Ok(chunk) = base64::engine::general_purpose::STANDARD.decode(data) else {
        return;
    };
    let mut transfers = hub.transfers.lock();
    let Some(transfer) = transfers.get_mut(file_id) else {
        return;
    };
    if transfer.file.write_all(&chunk).is_err() {
        return;
    }
    transfer.received += chunk.len() as u64;
    let done = transfer.received;
    let total = transfer.size;
    let name = transfer.name.clone();
    drop(transfers);
    hub.emit(UiEvent::FileProgress {
        name,
        done,
        total,
        direction: "receive",
    });
}

pub fn handle_complete(hub: &Hub, payload: &Value) {
    let file_id = payload.get("file_id").and_then(Value::as_str).unwrap_or("");
    let transfer = hub.transfers.lock().remove(file_id);
    if let Some(mut transfer) = transfer {
        let _ = transfer.file.flush();
        log::info!("[Files] Saved {}", transfer.path.display());
        hub.emit(UiEvent::FileProgress {
            name: transfer.name.clone(),
            done: transfer.size,
            total: transfer.size,
            direction: "receive",
        });
        hub.emit(UiEvent::TransferDone {
            name: transfer.name,
            path: transfer.path.display().to_string(),
        });
    }
}

/// Send a file to every connected phone in 64 KiB chunks, matching the
/// Python agent's payload shape.
pub async fn send_file(hub: Arc<Hub>, path: PathBuf) {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    let Ok(mut file) = tokio::fs::File::open(&path).await else {
        log::error!("[Files] Cannot open {}", path.display());
        return;
    };
    let size = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    let file_id = uuid::Uuid::new_v4().to_string();

    hub.send_message(
        "file_transfer_start",
        json!({"file_id": file_id, "file_name": name, "file_size": size}),
    );
    hub.emit(UiEvent::FileProgress {
        name: name.clone(),
        done: 0,
        total: size,
        direction: "send",
    });

    let mut buf = vec![0u8; 64 * 1024];
    let mut sent = 0u64;
    let mut seq = 0u64;
    loop {
        let read = match file.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => n,
            Err(err) => {
                log::error!("[Files] Read error: {}", err);
                return;
            }
        };
        let data = b64_std_encode(&buf[..read]);
        hub.send_message(
            "file_chunk",
            json!({"file_id": file_id, "sequence": seq, "data": data}),
        );
        seq += 1;
        sent += read as u64;
        hub.emit(UiEvent::FileProgress {
            name: name.clone(),
            done: sent,
            total: size,
            direction: "send",
        });
        // Pace large transfers the same way the Python agent does.
        tokio::time::sleep(std::time::Duration::from_millis(8)).await;
    }

    hub.send_message("file_transfer_complete", json!({"file_id": file_id}));
    log::info!("[Files] Sent '{}' ({} bytes)", name, size);
    hub.emit(UiEvent::TransferDone {
        name,
        path: path.display().to_string(),
    });
}
