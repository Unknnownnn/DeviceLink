use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use devicelink_core::paths::GITHUB_REPO;
use devicelink_core::VERSION;

use crate::state::{Hub, UiEvent};

fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let cleaned = raw.trim().trim_start_matches(['v', 'V']);
    let mut parts = cleaned.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts
        .next()
        .unwrap_or("0")
        .split(['-', '+'])
        .next()?
        .parse()
        .ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(current: &str, candidate: &str) -> bool {
    match (parse_version(current), parse_version(candidate)) {
        (Some(a), Some(b)) => b > a,
        _ => false,
    }
}

pub async fn check(hub: Arc<Hub>) {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .build()
    {
        Ok(client) => client,
        Err(_) => return,
    };
    let response = match client
        .get(url)
        .header("User-Agent", "DeviceLink-Updater/1.0")
        .send()
        .await
    {
        Ok(response) if response.status().is_success() => response,
        _ => return,
    };
    let Ok(release) = response.json::<Value>().await else {
        return;
    };
    let tag = release
        .get("tag_name")
        .and_then(Value::as_str)
        .unwrap_or("");
    if tag.is_empty() || !is_newer(VERSION, tag) {
        return;
    }
    let mut download_url = String::new();
    if let Some(assets) = release.get("assets").and_then(Value::as_array) {
        for asset in assets {
            let name = asset
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            if name.ends_with(".exe") {
                if let Some(url) = asset.get("browser_download_url").and_then(Value::as_str) {
                    download_url = url.to_string();
                    if name.contains("devicelink") {
                        break;
                    }
                }
            }
        }
    }
    if download_url.is_empty() {
        return;
    }
    let notes = release
        .get("body")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    log::info!("[Updater] Version {} is available", tag);
    hub.emit(UiEvent::UpdateAvailable {
        version: tag.to_string(),
        url: download_url,
        notes,
    });
}

/// Download the new executable, rename the running one to `.old`, place the
/// new build in its place, and relaunch. The old file is cleaned up on the
/// next start (same behaviour as the Python build).
pub async fn install(url: String) {
    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(120))
        .build()
    {
        Ok(client) => client,
        Err(err) => {
            log::error!("[Updater] {}", err);
            return;
        }
    };
    let response = match client.get(&url).send().await {
        Ok(response) if response.status().is_success() => response,
        Ok(response) => {
            log::error!("[Updater] Download HTTP {}", response.status());
            return;
        }
        Err(err) => {
            log::error!("[Updater] Download failed: {}", err);
            return;
        }
    };
    let bytes = match response.bytes().await {
        Ok(bytes) => bytes,
        Err(err) => {
            log::error!("[Updater] Download read failed: {}", err);
            return;
        }
    };

    let Ok(current) = std::env::current_exe() else {
        return;
    };
    let temp: PathBuf = std::env::temp_dir().join("DeviceLink_update.exe");
    if let Err(err) = std::fs::write(&temp, &bytes) {
        log::error!("[Updater] Could not write update: {}", err);
        return;
    }
    let old = PathBuf::from(format!("{}.old", current.display()));
    let _ = std::fs::remove_file(&old);
    if let Err(err) = std::fs::rename(&current, &old) {
        log::error!("[Updater] Could not stage current exe: {}", err);
        return;
    }
    if let Err(err) = std::fs::copy(&temp, &current) {
        log::error!("[Updater] Could not install update: {}", err);
        let _ = std::fs::rename(&old, &current);
        return;
    }
    log::info!("[Updater] Update installed, restarting");
    let _ = std::process::Command::new(&current)
        .arg("--minimized")
        .spawn();
    std::process::exit(0);
}

pub fn cleanup_old() {
    if let Ok(current) = std::env::current_exe() {
        let old = PathBuf::from(format!("{}.old", current.display()));
        if old.exists() {
            let _ = std::fs::remove_file(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison_handles_v_prefix() {
        assert!(is_newer("1.6.4", "v2.0.0"));
        assert!(is_newer("2.0.0", "v2.0.1"));
        assert!(is_newer("2.0.0", "2.1.0"));
        assert!(!is_newer("2.0.0", "v2.0.0"));
        assert!(!is_newer("2.0.0", "v1.6.4"));
    }
}
