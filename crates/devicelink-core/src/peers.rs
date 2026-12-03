use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::paths::peers_path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PeerRecord {
    pub fingerprint: String,
    #[serde(default)]
    pub device_name: String,
    #[serde(default)]
    pub last_seen_ms: u64,
}

/// Small persisted peer list. The Python build reserved `peers.json` but did
/// not write to it yet; keeping the same path lets both versions coexist.
#[derive(Debug, Clone, Default)]
pub struct PeerStore {
    path: PathBuf,
    peers: Vec<PeerRecord>,
}

impl PeerStore {
    pub fn load() -> Self {
        Self::load_from(peers_path())
    }

    pub fn load_from(path: PathBuf) -> Self {
        let peers = fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<PeerRecord>>(&raw).ok())
            .unwrap_or_default();
        Self { path, peers }
    }

    pub fn peers(&self) -> &[PeerRecord] {
        &self.peers
    }

    pub fn upsert(&mut self, record: PeerRecord) {
        if let Some(existing) = self
            .peers
            .iter_mut()
            .find(|p| p.fingerprint == record.fingerprint)
        {
            *existing = record;
        } else {
            self.peers.push(record);
        }
        self.save();
    }

    pub fn save(&self) {
        let _ = self.write_records(&self.peers);
    }

    pub fn replace(&mut self, peers: Vec<PeerRecord>) -> io::Result<()> {
        self.write_records(&peers)?;
        self.peers = peers;
        Ok(())
    }

    fn write_records(&self, peers: &[PeerRecord]) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(peers).map_err(io::Error::other)?;
        let temp = self.path.with_extension(format!("{}.tmp", Uuid::new_v4()));
        let mut file = fs::File::create_new(&temp)?;
        let written = file.write_all(&json).and_then(|()| file.sync_all());
        drop(file);
        let saved = written.and_then(|()| fs::rename(&temp, &self.path));
        if saved.is_err() {
            let _ = fs::remove_file(&temp);
        }
        saved
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_record_json_round_trip() {
        let record = PeerRecord {
            fingerprint: "fp-abc123".to_string(),
            device_name: "Pixel 9".to_string(),
            last_seen_ms: 1_700_000_000_000,
        };
        let json = serde_json::to_string(&record).expect("serialize PeerRecord");
        let decoded: PeerRecord = serde_json::from_str(&json).expect("deserialize PeerRecord");
        assert_eq!(decoded.fingerprint, record.fingerprint);
        assert_eq!(decoded.device_name, record.device_name);
        assert_eq!(decoded.last_seen_ms, record.last_seen_ms);

        let minimal: PeerRecord =
            serde_json::from_str(r#"{"fingerprint":"fp-min"}"#).expect("defaults");
        assert_eq!(minimal.fingerprint, "fp-min");
        assert_eq!(minimal.device_name, "");
        assert_eq!(minimal.last_seen_ms, 0);
    }

    #[test]
    fn peer_store_upsert_persists_and_reloads() {
        let path = std::env::temp_dir().join(format!(
            "devicelink_peers_test_{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);

        let mut store = PeerStore::load_from(path.clone());
        assert_eq!(store.path(), path.as_path());
        assert!(store.peers().is_empty());

        store.upsert(PeerRecord {
            fingerprint: "fp-1".to_string(),
            device_name: "Phone A".to_string(),
            last_seen_ms: 100,
        });
        assert_eq!(store.peers().len(), 1);

        // Upsert with same fingerprint updates existing record in place.
        store.upsert(PeerRecord {
            fingerprint: "fp-1".to_string(),
            device_name: "Phone A Renamed".to_string(),
            last_seen_ms: 200,
        });
        assert_eq!(store.peers().len(), 1);
        assert_eq!(store.peers()[0].device_name, "Phone A Renamed");
        assert_eq!(store.peers()[0].last_seen_ms, 200);

        store.upsert(PeerRecord {
            fingerprint: "fp-2".to_string(),
            device_name: "Phone B".to_string(),
            last_seen_ms: 300,
        });
        assert_eq!(store.peers().len(), 2);

        let reloaded = PeerStore::load_from(path.clone());
        assert_eq!(reloaded.peers().len(), 2);
        assert_eq!(reloaded.peers()[0].fingerprint, "fp-1");
        assert_eq!(reloaded.peers()[0].device_name, "Phone A Renamed");
        assert_eq!(reloaded.peers()[1].fingerprint, "fp-2");
        assert_eq!(reloaded.peers()[1].last_seen_ms, 300);

        let _ = fs::remove_file(&path);
    }
}
