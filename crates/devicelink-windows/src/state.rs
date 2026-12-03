use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crossbeam_channel::Sender;
use parking_lot::Mutex;
use serde_json::Value;
use tokio::sync::{mpsc::UnboundedSender, oneshot};

use devicelink_core::paths::data_dir;
use devicelink_core::peers::PeerStore;
use devicelink_core::{Identity, NexusMessage, Settings};

use crate::server::files::RecvTransfer;
use crate::server::remote_desktop::RemoteDesktop;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub ws_peers: Vec<String>,
    pub udp_peer: Option<String>,
    pub cloud_active: bool,
    pub device_name: String,
}

impl StatusSnapshot {
    pub fn connected(&self) -> bool {
        !self.ws_peers.is_empty() || self.udp_peer.is_some() || self.cloud_active
    }
}

#[derive(Clone, Debug)]
pub enum UiEvent {
    Log(String),
    Status(StatusSnapshot),
    PhoneStatus(Value),
    Notifications(Value),
    Sms(Value),
    DesktopDeck(Value),
    Gallery(Value),
    GalleryDeleted(Value),
    AgentReply { prompt: String, result: String },
    AgentError { prompt: String, error: String },
    ConsentRequest {
        id: String,
        title: String,
        detail: String,
    },
    ConsentCancelled(String),
    FileProgress {
        name: String,
        done: u64,
        total: u64,
        direction: &'static str,
    },
    TransferDone {
        name: String,
        path: String,
    },
    ShortcutsChanged,
    ShowWindow,
    UpdateAvailable {
        version: String,
        url: String,
        notes: String,
    },
    ReloadQr,
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub enum Command {
    Send {
        msg_type: String,
        payload: Value,
    },
    SyncShortcuts,
    RequestSync,
    RequestPhoneStatus,
    Power(String),
    LaunchApp(String),
    DismissNotification(String),
    AndroidAction(Value),
    QueryGallery(Value),
    DownloadGalleryItem(String),
    DeleteGalleryItem(String),
    SendFile(PathBuf),
    StartSmsSync,
    StopSmsSync,
    SetTelemetry(bool),
    AgentPrompt(String),
    AgentCancel,
    ConsentResponse {
        id: String,
        approved: bool,
    },
    OpenDownloads,
    RefreshQr,
    SaveSettings(Settings),
    CheckUpdates,
    InstallUpdate(String),
    Shutdown,
}

pub struct Peer {
    pub id: u64,
    pub addr: String,
    pub tx: UnboundedSender<Vec<u8>>,
}

pub struct UdpLink {
    pub addr: SocketAddr,
    pub tx: UnboundedSender<Vec<u8>>,
}

#[allow(dead_code)]
pub struct PendingConsent {
    pub title: String,
    pub detail: String,
    pub tx: oneshot::Sender<bool>,
}

pub struct Hub {
    pub identity: Arc<Identity>,
    pub settings: Mutex<Settings>,
    pub ui_tx: Sender<UiEvent>,
    pub peers: Mutex<Vec<Peer>>,
    pub udp: Mutex<Option<UdpLink>>,
    pub firebase: Mutex<Option<UnboundedSender<Vec<u8>>>>,
    pub status: Mutex<StatusSnapshot>,
    pub remote_desktop: RemoteDesktop,
    pub connected_name: Mutex<String>,
    pub transfers: Mutex<HashMap<String, RecvTransfer>>,
    pub pending_consents: Mutex<HashMap<String, PendingConsent>>,
    pub log_subscribers: Mutex<HashSet<u64>>,
    pub last_clipboard_text: Mutex<String>,
    pub last_clipboard_image: Mutex<String>,
    pub sms_active: AtomicBool,
    pub telemetry_active: AtomicBool,
    pub cloud_active: AtomicBool,
    #[allow(dead_code)]
    pub gallery_downloads: Mutex<Vec<Value>>,
    pub next_peer_id: AtomicU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Ws,
    Udp,
    Firebase,
}

impl Hub {
    pub fn new(identity: Identity, settings: Settings, ui_tx: Sender<UiEvent>) -> Arc<Self> {
        Arc::new(Self {
            identity: Arc::new(identity),
            settings: Mutex::new(settings),
            ui_tx,
            peers: Mutex::new(Vec::new()),
            udp: Mutex::new(None),
            firebase: Mutex::new(None),
            status: Mutex::new(StatusSnapshot::default()),
            remote_desktop: RemoteDesktop::new(PeerStore::load_from(
                data_dir().join("remote-desktop-peers.json"),
            )),
            connected_name: Mutex::new("Android Device".to_string()),
            transfers: Mutex::new(HashMap::new()),
            pending_consents: Mutex::new(HashMap::new()),
            log_subscribers: Mutex::new(HashSet::new()),
            last_clipboard_text: Mutex::new(String::new()),
            last_clipboard_image: Mutex::new(String::new()),
            sms_active: AtomicBool::new(false),
            telemetry_active: AtomicBool::new(false),
            cloud_active: AtomicBool::new(false),
            gallery_downloads: Mutex::new(Vec::new()),
            next_peer_id: AtomicU64::new(1),
        })
    }

    pub fn emit(&self, event: UiEvent) {
        let _ = self.ui_tx.send(event);
    }

    pub fn is_connected(&self) -> bool {
        self.status.lock().connected()
    }

    pub fn new_peer_id(&self) -> u64 {
        self.next_peer_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn add_peer(&self, id: u64, addr: String, tx: UnboundedSender<Vec<u8>>) {
        self.peers.lock().push(Peer { id, addr, tx });
        self.refresh_status();
    }

    pub fn remove_peer(&self, id: u64) {
        {
            let mut peers = self.peers.lock();
            peers.retain(|p| p.id != id);
            self.remote_desktop.disconnect(id, peers.is_empty());
        }
        self.log_subscribers.lock().remove(&id);
        self.refresh_status();
    }

    pub fn set_device_name(&self, name: &str) {
        *self.connected_name.lock() = name.to_string();
        self.refresh_status();
    }

    pub fn set_udp(&self, link: Option<UdpLink>) {
        *self.udp.lock() = link;
        self.refresh_status();
    }

    pub fn set_firebase_sender(&self, sender: Option<UnboundedSender<Vec<u8>>>) {
        *self.firebase.lock() = sender;
        self.refresh_status();
    }

    pub fn set_cloud_active(&self, active: bool) {
        self.cloud_active.store(active, Ordering::Relaxed);
        self.refresh_status();
    }

    pub fn refresh_status(&self) {
        let peers: Vec<String> = self.peers.lock().iter().map(|p| p.addr.clone()).collect();
        let udp_peer = self.udp.lock().as_ref().map(|u| u.addr.to_string());
        let cloud_active = self.cloud_active.load(Ordering::Relaxed);
        let device_name = self.connected_name.lock().clone();
        let snapshot = StatusSnapshot {
            ws_peers: peers,
            udp_peer,
            cloud_active,
            device_name,
        };
        *self.status.lock() = snapshot.clone();
        self.emit(UiEvent::Status(snapshot));
    }

    /// Mirror of Python `send_to_all_peers`: WS first, UDP fallback, then
    /// Firebase cloud relay.
    pub fn send_message(&self, msg_type: &str, payload: Value) {
        let msg = NexusMessage::with_payload(msg_type, payload);
        self.send_envelope(&msg);
    }

    pub fn send_envelope(&self, msg: &NexusMessage) {
        let bytes = msg.to_bytes();
        let is_log = msg.msg_type == "pc_log";

        let peers = self.peers.lock();
        let subscribers = self.log_subscribers.lock();
        let mut sent = false;
        for peer in peers.iter() {
            if is_log && !subscribers.contains(&peer.id) {
                continue;
            }
            if peer.tx.send(bytes.clone()).is_ok() {
                sent = true;
            }
        }
        drop(subscribers);
        drop(peers);

        if !sent && !is_log {
            if let Some(udp) = self.udp.lock().as_ref() {
                if udp.tx.send(bytes.clone()).is_ok() {
                    sent = true;
                }
            }
        }

        if !sent && !is_log {
            if let Some(fb) = self.firebase.lock().as_ref() {
                let _ = fb.send(bytes);
            }
        }
    }

    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}
