use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use devicelink_core::Identity;

use crate::state::{AndroidSettings, ChatEntry, DesktopApp};

/// Trusted PC entry stored on Android (`trusted_pcs.json`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrustedPc {
    pub fingerprint: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub last_seen_ms: u64,
}

/// Manages Android-local persistence inside `files_dir`.
pub struct AndroidStorage {
    files_dir: PathBuf,
}

impl AndroidStorage {
    pub fn new(files_dir: impl AsRef<Path>) -> Self {
        let dir = files_dir.as_ref().to_path_buf();
        let _ = fs::create_dir_all(&dir);
        Self { files_dir: dir }
    }

    pub fn files_dir(&self) -> &Path {
        &self.files_dir
    }

    pub fn temp_dir(&self) -> PathBuf {
        let dir = self.files_dir.join("tmp");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    pub fn load_or_create_identity(&self) -> Identity {
        let path = self.files_dir.join("identity.key");
        Identity::load_or_generate_at(&path).unwrap_or_else(|err| {
            log::error!("[Storage] Identity load failed ({}), using ephemeral", err);
            Identity::from_seed(rand::random())
        })
    }

    pub fn load_settings(&self) -> AndroidSettings {
        let path = self.files_dir.join("android_settings.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &AndroidSettings) {
        let path = self.files_dir.join("android_settings.json");
        if let Ok(json) = serde_json::to_string_pretty(settings) {
            let _ = fs::write(path, json);
        }
    }

    pub fn load_trusted_pcs(&self) -> Vec<TrustedPc> {
        let path = self.files_dir.join("trusted_pcs.json");
        fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    pub fn save_trusted_pcs(&self, pcs: &[TrustedPc]) {
        let path = self.files_dir.join("trusted_pcs.json");
        if let Ok(json) = serde_json::to_string_pretty(pcs) {
            let _ = fs::write(path, json);
        }
    }

    pub fn upsert_trusted_pc(&self, pc: TrustedPc) -> Vec<TrustedPc> {
        let mut pcs = self.load_trusted_pcs();
        if let Some(existing) = pcs.iter_mut().find(|p| p.fingerprint == pc.fingerprint) {
            *existing = pc;
        } else {
            pcs.push(pc);
        }
        self.save_trusted_pcs(&pcs);
        pcs
    }

    pub fn remove_trusted_pc(&self, fingerprint: &str) -> Vec<TrustedPc> {
        let mut pcs = self.load_trusted_pcs();
        pcs.retain(|p| p.fingerprint != fingerprint);
        self.save_trusted_pcs(&pcs);
        pcs
    }

    pub fn append_chat_entry(settings: &mut AndroidSettings, prompt: String, response: String, timestamp_ms: u64) {
        settings.chat_history.push(ChatEntry {
            prompt,
            response,
            timestamp_ms,
        });
        if settings.chat_history.len() > 30 {
            let drain = settings.chat_history.len() - 30;
            settings.chat_history.drain(0..drain);
        }
    }

    pub fn set_desktop_deck_apps(settings: &mut AndroidSettings, apps: Vec<DesktopApp>) {
        settings.desktop_deck_apps = apps.into_iter().take(10).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trusted_pcs_round_trip_and_removal() {
        let dir = std::env::temp_dir().join(format!("dl_android_storage_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let storage = AndroidStorage::new(&dir);

        let pcs = storage.upsert_trusted_pc(TrustedPc {
            fingerprint: "abc".into(),
            name: "Work PC".into(),
            host: "192.168.1.10".into(),
            port: 47200,
            last_seen_ms: 1000,
        });
        assert_eq!(pcs.len(), 1);
        assert_eq!(storage.load_trusted_pcs()[0].name, "Work PC");

        let pcs = storage.remove_trusted_pc("abc");
        assert!(pcs.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn chat_history_caps_at_30() {
        let mut s = AndroidSettings::default();
        for i in 0..35 {
            AndroidStorage::append_chat_entry(&mut s, format!("p{i}"), format!("r{i}"), i as u64);
        }
        assert_eq!(s.chat_history.len(), 30);
        assert_eq!(s.chat_history[0].prompt, "p5");
    }
}
