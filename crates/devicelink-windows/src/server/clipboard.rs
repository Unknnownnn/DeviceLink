use std::io::Cursor;
use std::sync::Arc;

use base64::Engine;
use serde_json::{json, Value};

use crate::state::Hub;

/// Windows clipboard sequence number. Increments whenever any application
/// writes to the clipboard, which lets us avoid re-reading it while idle.
#[cfg(windows)]
fn clipboard_sequence() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}

#[cfg(not(windows))]
fn clipboard_sequence() -> u32 {
    0
}

pub fn start(hub: Arc<Hub>) {
    std::thread::Builder::new()
        .name("clipboard-watch".to_string())
        .spawn(move || {
            let mut clipboard = arboard::Clipboard::new().ok();
            let mut last_sequence = clipboard_sequence();
            let mut was_connected = false;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                if !hub.is_connected() {
                    was_connected = false;
                    continue;
                }
                let sequence = clipboard_sequence();
                if !was_connected {
                    // Snapshot current clipboard on connect so pre-existing content is not pushed.
                    was_connected = true;
                    last_sequence = sequence;
                    continue;
                }
                if sequence == last_sequence {
                    continue;
                }
                last_sequence = sequence;
                // Give the clipboard owner a moment to finish writing.
                std::thread::sleep(std::time::Duration::from_millis(60));

                if clipboard.is_none() {
                    clipboard = arboard::Clipboard::new().ok();
                }
                let Some(cb) = clipboard.as_mut() else {
                    continue;
                };

                let text = cb.get_text().unwrap_or_default();
                if !text.is_empty() {
                    let mut last = hub.last_clipboard_text.lock();
                    if text != *last {
                        *last = text.clone();
                        *hub.last_clipboard_image.lock() = String::new();
                        drop(last);
                        log::info!("[Clipboard] Text changed, sending {} chars", text.len());
                        hub.send_message("CLIPBOARD_UPDATE", json!({ "text": text }));
                    }
                    continue;
                }

                if let Ok(image) = cb.get_image() {
                    if let Some(encoded) = encode_png(&image) {
                        let mut last = hub.last_clipboard_image.lock();
                        if encoded != *last {
                            *last = encoded.clone();
                            *hub.last_clipboard_text.lock() = String::new();
                            drop(last);
                            log::info!("[Clipboard] Image changed, sending {} bytes", encoded.len());
                            hub.send_message("CLIPBOARD_UPDATE", json!({ "image": encoded }));
                        }
                    }
                }
            }
        })
        .ok();
}

fn encode_png(image: &arboard::ImageData<'_>) -> Option<String> {
    let buffer = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.to_vec())?;
    let mut png = Vec::new();
    image::DynamicImage::ImageRgba8(buffer)
        .write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png)
        .ok()?;
    Some(base64::engine::general_purpose::STANDARD.encode(png))
}

pub fn apply_incoming(hub: &Arc<Hub>, payload: &Value) {
    let text = payload.get("text").and_then(Value::as_str).unwrap_or("");
    if text.is_empty() {
        return;
    }
    let mut last = hub.last_clipboard_text.lock();
    if text == *last {
        return;
    }
    *last = text.to_string();
    *hub.last_clipboard_image.lock() = String::new();
    drop(last);
    let text = text.to_string();
    log::info!("[Clipboard] Received {} chars from phone", text.len());
    std::thread::spawn(move || {
        if let Ok(mut clipboard) = arboard::Clipboard::new() {
            if let Err(err) = clipboard.set_text(text) {
                log::warn!("[Clipboard] Could not write clipboard: {}", err);
            }
        }
    });
}
