use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;
use serde_json::{json, Value};

use devicelink_core::paths::b64_std_decode;
use devicelink_core::{MsgType, NexusMessage, PairingPayload};

use crate::client::firebase::FirebaseClient;
#[cfg(not(target_os = "android"))]
use crate::client::mdns;
use crate::client::{udp, ws, ActiveTransport, DisconnectCallback, MsgCallback};
use crate::state::{
    AndroidSettings, ConnectionState, ConsentRequest, DeckShortcut, DesktopApp, DiscoveredPc,
    IncomingFileBuffer, IncomingTransfers, SharedBridge, TransportKind, UiSnapshot,
};
use crate::storage::{AndroidStorage, TrustedPc};

struct EngineInner {
    connection: ConnectionState,
    transport_kind: TransportKind,
    active_transport: Option<ActiveTransport>,
    lan_pcs: HashMap<String, DiscoveredPc>,
    cloud_online: HashMap<String, bool>,
    deck_shortcuts: Vec<DeckShortcut>,
    logs: Vec<String>,
    logs_subscribed: bool,
    nlp_busy: bool,
    last_nlp_prompt: Option<String>,
    last_nlp_result: Option<String>,
    pending_consent: Option<ConsentRequest>,
    settings: AndroidSettings,
    incoming_transfers: IncomingTransfers,
}

/// Core Android DeviceLink engine: owns identity, storage, 3-stage networking,
/// protocol dispatch, and UI snapshot generation.
pub struct AndroidEngine {
    identity: devicelink_core::Identity,
    device_name: String,
    storage: AndroidStorage,
    firebase: FirebaseClient,
    bridge: SharedBridge,
    rt: tokio::runtime::Runtime,
    inner: Mutex<EngineInner>,
    #[cfg(not(target_os = "android"))]
    _mdns_daemon: Mutex<Option<mdns_sd::ServiceDaemon>>,
}

impl AndroidEngine {
    pub fn new(
        files_dir: impl Into<PathBuf>,
        device_name: impl Into<String>,
        bridge: SharedBridge,
    ) -> Result<Arc<Self>, String> {
        let storage = AndroidStorage::new(files_dir.into());
        let identity = storage.load_or_create_identity();
        let settings = storage.load_settings();
        let firebase = FirebaseClient::new()?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime error: {e}"))?;

        let engine = Arc::new(Self {
            identity,
            device_name: device_name.into(),
            storage,
            firebase,
            bridge,
            rt,
            inner: Mutex::new(EngineInner {
                connection: ConnectionState::Disconnected,
                transport_kind: TransportKind::None,
                active_transport: None,
                lan_pcs: HashMap::new(),
                cloud_online: HashMap::new(),
                deck_shortcuts: Vec::new(),
                logs: Vec::new(),
                logs_subscribed: false,
                nlp_busy: false,
                last_nlp_prompt: None,
                last_nlp_result: None,
                pending_consent: None,
                settings,
                incoming_transfers: HashMap::new(),
            }),
            #[cfg(not(target_os = "android"))]
            _mdns_daemon: Mutex::new(None),
        });

        // On Android, NsdHelper drives discovery via JNI to avoid running two mDNS daemons.
        #[cfg(not(target_os = "android"))]
        engine.start_mdns();
        engine.refresh_cloud_reachability();
        engine.emit_state();
        Ok(engine)
    }

    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    #[cfg(not(target_os = "android"))]
    fn start_mdns(self: &Arc<Self>) {
        let weak_found = Arc::downgrade(self);
        let weak_lost = Arc::downgrade(self);
        let daemon = mdns::start_discovery(
            move |name, host, port, fp| {
                if let Some(eng) = weak_found.upgrade() {
                    eng.on_mdns_discovered(name, host, port, fp);
                }
            },
            move |name| {
                if let Some(eng) = weak_lost.upgrade() {
                    eng.on_mdns_lost(&name);
                }
            },
        );
        *self._mdns_daemon.lock() = daemon;
    }

    pub fn on_mdns_discovered(&self, name: String, host: String, port: u16, fingerprint: String) {
        {
            let mut inner = self.inner.lock();
            let key = if fingerprint.is_empty() {
                format!("{host}:{port}")
            } else {
                fingerprint.clone()
            };
            inner.lan_pcs.insert(
                key,
                DiscoveredPc {
                    name,
                    host,
                    port,
                    fingerprint,
                    is_saved: false,
                    is_lan_reachable: true,
                    is_cloud_online: false,
                    last_seen_ms: Self::now_ms(),
                },
            );
        }
        self.emit_state();
    }

    pub fn on_mdns_lost(&self, name: &str) {
        {
            let mut inner = self.inner.lock();
            inner.lan_pcs.retain(|_, pc| pc.name != name);
        }
        self.emit_state();
    }

    pub fn refresh_cloud_reachability(self: &Arc<Self>) {
        let saved = self.storage.load_trusted_pcs();
        for pc in saved {
            let eng = self.clone();
            let fp = pc.fingerprint.clone();
            self.rt.spawn(async move {
                let online = eng.firebase.is_pc_online(&fp).await;
                eng.inner.lock().cloud_online.insert(fp, online);
                eng.emit_state();
            });
        }
    }

    pub fn remember_pairing(&self, qr_json: &str) -> Result<DiscoveredPc, String> {
        let payload: PairingPayload =
            serde_json::from_str(qr_json).map_err(|e| format!("Invalid QR JSON: {e}"))?;
        if payload.fp.len() != 64 || !payload.fp.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err("Invalid PC fingerprint in QR".to_string());
        }
        let name = self
            .inner
            .lock()
            .lan_pcs
            .get(&payload.fp)
            .map(|p| p.name.clone())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| "Paired PC".to_string());
        let trusted = TrustedPc {
            fingerprint: payload.fp.clone(),
            name: name.clone(),
            host: payload.host.clone(),
            port: payload.port,
            last_seen_ms: Self::now_ms(),
        };
        self.storage.upsert_trusted_pc(trusted);
        let pc = DiscoveredPc {
            name,
            host: payload.host,
            port: payload.port,
            fingerprint: payload.fp,
            is_saved: true,
            is_lan_reachable: true,
            is_cloud_online: false,
            last_seen_ms: Self::now_ms(),
        };
        self.emit_state();
        Ok(pc)
    }

    pub fn snapshot_json(&self) -> String {
        let saved = self.storage.load_trusted_pcs();
        let inner = self.inner.lock();

        let mut merged: HashMap<String, DiscoveredPc> = HashMap::new();
        for pc in saved {
            let cloud = inner.cloud_online.get(&pc.fingerprint).copied().unwrap_or(false);
            merged.insert(
                pc.fingerprint.clone(),
                DiscoveredPc {
                    name: pc.name,
                    host: pc.host,
                    port: pc.port,
                    fingerprint: pc.fingerprint,
                    is_saved: true,
                    is_lan_reachable: false,
                    is_cloud_online: cloud,
                    last_seen_ms: pc.last_seen_ms,
                },
            );
        }
        for (_, lan) in &inner.lan_pcs {
            let key = if lan.fingerprint.is_empty() {
                format!("{}:{}", lan.host, lan.port)
            } else {
                lan.fingerprint.clone()
            };
            merged
                .entry(key)
                .and_modify(|e| {
                    e.name = lan.name.clone();
                    e.host = lan.host.clone();
                    e.port = lan.port;
                    e.is_lan_reachable = true;
                    e.last_seen_ms = lan.last_seen_ms;
                })
                .or_insert_with(|| lan.clone());
        }

        let mut discovered_pcs: Vec<DiscoveredPc> = merged.into_values().collect();
        discovered_pcs.sort_by(|a, b| {
            b.is_lan_reachable
                .cmp(&a.is_lan_reachable)
                .then(b.is_cloud_online.cmp(&a.is_cloud_online))
                .then(a.name.cmp(&b.name))
        });

        let snap = UiSnapshot {
            connection: inner.connection.clone(),
            discovered_pcs,
            deck_shortcuts: inner.deck_shortcuts.clone(),
            logs: inner.logs.clone(),
            logs_subscribed: inner.logs_subscribed,
            nlp_busy: inner.nlp_busy,
            last_nlp_result: inner.last_nlp_result.clone(),
            pending_consent: inner.pending_consent.clone(),
            settings: inner.settings.clone(),
            device_fingerprint: self.identity.fingerprint(),
        };
        serde_json::to_string(&snap).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn emit_state(&self) {
        self.bridge.on_state_changed(self.snapshot_json());
    }

    /// 3-stage connection: Stage 1 LAN WebSocket -> Stage 2 STUN/UDP -> Stage 3 Firebase Cloud Relay.
    /// Enforces that the target PC has been paired via QR (`trusted_pcs.json`).
    pub fn connect(self: &Arc<Self>, host: String, port: u16, fingerprint: String) {
        self.disconnect_internal(false);

        let is_paired = !fingerprint.is_empty()
            && self
                .storage
                .load_trusted_pcs()
                .iter()
                .any(|p| p.fingerprint.eq_ignore_ascii_case(&fingerprint));
        if !is_paired {
            self.inner.lock().connection = ConnectionState::Error {
                message: "Pairing required: scan the QR code on this PC before connecting."
                    .to_string(),
            };
            self.emit_state();
            return;
        }

        {
            let mut inner = self.inner.lock();
            inner.connection = ConnectionState::Connecting {
                stage: "LAN WebSocket".to_string(),
            };
        }
        self.emit_state();

        let eng = self.clone();
        self.rt.spawn(async move {
            let weak_msg = Arc::downgrade(&eng);
            let on_msg: MsgCallback = Arc::new(move |msg| {
                if let Some(e) = weak_msg.upgrade() {
                    e.handle_incoming_message(msg);
                }
            });
            let weak_disc = Arc::downgrade(&eng);
            let on_disconnect: DisconnectCallback = Arc::new(move |reason| {
                if let Some(e) = weak_disc.upgrade() {
                    log::info!("[Manager] Transport disconnected: {reason}");
                    e.disconnect_internal(true);
                }
            });

            // Stage 1: LAN WebSocket
            if !host.is_empty() && port > 0 {
                let weak_lan = Arc::downgrade(&eng);
                let on_lan_msg: MsgCallback = Arc::new(move |msg| {
                    if let Some(e) = weak_lan.upgrade() {
                        e.handle_lan_message(msg);
                    }
                });
                match ws::connect(
                    host.clone(),
                    port,
                    fingerprint.clone(),
                    eng.device_name.clone(),
                    eng.identity.clone(),
                    on_lan_msg,
                    on_disconnect.clone(),
                )
                .await
                {
                    Ok((transport, pc_name)) => {
                        eng.finish_connect(
                            transport,
                            TransportKind::Lan,
                            pc_name,
                            host,
                            port,
                            fingerprint,
                        );
                        return;
                    }
                    Err(err) => {
                        log::info!("[Manager] Stage 1 LAN failed: {err}");
                    }
                }
            }

            // Stage 2: STUN / UDP Hole Punching (requires fingerprint for Firebase signaling)
            if !fingerprint.is_empty() {
                {
                    eng.inner.lock().connection = ConnectionState::Connecting {
                        stage: "STUN / UDP Hole Punch".to_string(),
                    };
                }
                eng.emit_state();

                match udp::connect(
                    host.clone(),
                    port,
                    fingerprint.clone(),
                    eng.device_name.clone(),
                    eng.identity.clone(),
                    eng.firebase.clone(),
                    on_msg.clone(),
                    on_disconnect.clone(),
                )
                .await
                {
                    Ok((transport, pc_name)) => {
                        eng.finish_connect(
                            transport,
                            TransportKind::Udp,
                            pc_name,
                            host,
                            port,
                            fingerprint,
                        );
                        return;
                    }
                    Err(err) => {
                        log::info!("[Manager] Stage 2 UDP failed: {err}");
                    }
                }

                // Stage 3: Firebase Cloud Relay
                {
                    eng.inner.lock().connection = ConnectionState::Connecting {
                        stage: "Firebase Cloud Relay".to_string(),
                    };
                }
                eng.emit_state();

                match eng
                    .firebase
                    .clone()
                    .connect_cloud(
                        fingerprint.clone(),
                        eng.device_name.clone(),
                        on_msg,
                        on_disconnect,
                    )
                    .await
                {
                    Ok(transport) => {
                        let pc_name = eng
                            .storage
                            .load_trusted_pcs()
                            .into_iter()
                            .find(|p| p.fingerprint == fingerprint)
                            .map(|p| p.name)
                            .unwrap_or_else(|| "Cloud PC".to_string());
                        eng.finish_connect(
                            transport,
                            TransportKind::Cloud,
                            pc_name,
                            host,
                            port,
                            fingerprint,
                        );
                        return;
                    }
                    Err(err) => {
                        log::warn!("[Manager] Stage 3 Cloud failed: {err}");
                        eng.inner.lock().connection = ConnectionState::Error {
                            message: format!("All connection stages failed: {err}"),
                        };
                        eng.emit_state();
                        return;
                    }
                }
            }

            eng.inner.lock().connection = ConnectionState::Error {
                message: "Could not reach PC on LAN (scan QR to enable UDP/Cloud)".to_string(),
            };
            eng.emit_state();
        });
    }

    fn finish_connect(
        &self,
        transport: ActiveTransport,
        kind: TransportKind,
        pc_name: String,
        host: String,
        port: u16,
        fingerprint: String,
    ) {
        if !fingerprint.is_empty() {
            self.storage.upsert_trusted_pc(TrustedPc {
                fingerprint: fingerprint.clone(),
                name: pc_name.clone(),
                host,
                port,
                last_seen_ms: Self::now_ms(),
            });
        }

        let desktop_apps = {
            let mut inner = self.inner.lock();
            inner.active_transport = Some(transport);
            inner.transport_kind = kind;
            inner.connection = ConnectionState::Connected {
                pc_name,
                fingerprint,
                transport: kind,
            };
            inner.settings.desktop_deck_apps.clone()
        };
        self.emit_state();

        self.send_message(
            MsgType::REQUEST_SYNC,
            json!({ "device_name": self.device_name }),
        );
        if !desktop_apps.is_empty() {
            self.send_message(MsgType::SYNC_DESKTOP_DECK, json!({ "apps": desktop_apps }));
        }
        self.bridge
            .on_pc_request("connected", json!({ "transport": kind }));
    }

    pub fn disconnect(&self) {
        self.disconnect_internal(true);
    }

    fn disconnect_internal(&self, emit: bool) {
        let (kind, transport) = {
            let mut inner = self.inner.lock();
            let kind = inner.transport_kind;
            let t = inner.active_transport.take();
            inner.transport_kind = TransportKind::None;
            inner.connection = ConnectionState::Disconnected;
            inner.deck_shortcuts.clear();
            inner.pending_consent = None;
            inner.nlp_busy = false;
            inner.logs_subscribed = false;
            (kind, t)
        };

        if let Some(t) = transport {
            if kind == TransportKind::Udp {
                let _ = t.tx.send(NexusMessage::new(MsgType::UDP_DISCONNECT, json!({})).to_bytes());
            } else if kind == TransportKind::Cloud {
                let _ = t.tx.send(
                    NexusMessage::new(MsgType::CLOUD_DISCONNECT, json!({"reason": "android_disconnected"}))
                        .to_bytes(),
                );
            }
            t.task.abort();
        }
        if emit {
            self.emit_state();
        }
    }

    pub fn send_message(&self, msg_type: &str, payload: Value) {
        let msg = NexusMessage::with_payload(msg_type, payload);
        let bytes = msg.to_bytes();
        let inner = self.inner.lock();
        if matches!(
            msg_type,
            MsgType::DESKTOP_START
                | MsgType::DESKTOP_STOP
                | MsgType::DESKTOP_DISPLAYS_REQUEST
                | MsgType::DESKTOP_SELECT_DISPLAY
                | MsgType::DESKTOP_FRAME_REQUEST
                | MsgType::DESKTOP_INPUT
        ) && inner.transport_kind != TransportKind::Lan
        {
            return;
        }
        if let Some(t) = &inner.active_transport {
            let _ = t.tx.send(bytes);
        }
    }

    pub fn send_nlp_command(&self, prompt: &str) {
        let trimmed = prompt.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        {
            let mut inner = self.inner.lock();
            inner.nlp_busy = true;
            inner.last_nlp_prompt = Some(trimmed.clone());
        }
        self.emit_state();
        self.send_message(MsgType::NLP_COMMAND, json!({ "prompt": trimmed }));
    }

    pub fn clear_nlp_result(&self) {
        self.inner.lock().last_nlp_result = None;
        self.emit_state();
    }

    pub fn respond_consent(&self, consent_id: &str, approved: bool) {
        {
            let mut inner = self.inner.lock();
            if inner
                .pending_consent
                .as_ref()
                .map(|c| c.consent_id == consent_id)
                .unwrap_or(false)
            {
                inner.pending_consent = None;
            }
        }
        self.emit_state();
        self.send_message(
            MsgType::LAUNCH_CONSENT_RESPONSE,
            json!({ "consent_id": consent_id, "approved": approved }),
        );
    }

    pub fn launch_pc_app(&self, app_id: &str) {
        self.send_message(MsgType::LAUNCH_APP, json!({ "app_name": app_id }));
    }

    pub fn send_power_command(&self, action: &str) {
        self.send_message(MsgType::POWER_COMMAND, json!({ "action": action }));
    }

    pub fn set_logs_subscribed(&self, enable: bool) {
        self.inner.lock().logs_subscribed = enable;
        self.emit_state();
        self.send_message(MsgType::SUBSCRIBE_LOGS, json!({ "enable": enable }));
    }

    pub fn push_clipboard_text(&self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.send_message(MsgType::CLIPBOARD_UPDATE, json!({ "text": text }));
    }

    pub fn update_settings_json(&self, settings_json: &str) {
        if let Ok(new_settings) = serde_json::from_str::<AndroidSettings>(settings_json) {
            self.storage.save_settings(&new_settings);
            self.inner.lock().settings = new_settings;
            self.emit_state();
        }
    }

    pub fn update_desktop_deck_json(&self, apps_json: &str) {
        if let Ok(apps) = serde_json::from_str::<Vec<DesktopApp>>(apps_json) {
            {
                let mut inner = self.inner.lock();
                AndroidStorage::set_desktop_deck_apps(&mut inner.settings, apps.clone());
                self.storage.save_settings(&inner.settings);
            }
            self.emit_state();
            self.send_message(MsgType::SYNC_DESKTOP_DECK, json!({ "apps": apps }));
        }
    }

    pub fn delete_trusted_pc(&self, fingerprint: &str) {
        self.storage.remove_trusted_pc(fingerprint);
        self.inner.lock().cloud_online.remove(fingerprint);
        self.emit_state();
    }

    pub fn send_file(self: &Arc<Self>, file_path: String, file_name: String, is_gallery: bool) {
        let eng = self.clone();
        self.rt.spawn(async move {
            let Ok(bytes) = tokio::fs::read(&file_path).await else {
                log::warn!("[FileTransfer] Could not read {file_path}");
                return;
            };
            let file_id = uuid::Uuid::new_v4().to_string();
            let file_size = bytes.len() as u64;
            eng.send_message(
                MsgType::FILE_TRANSFER_START,
                json!({
                    "file_id": file_id,
                    "file_name": file_name,
                    "file_size": file_size,
                    "is_gallery": is_gallery,
                }),
            );

            const CHUNK_RAW_BYTES: usize = 48 * 1024;
            for (seq, chunk) in bytes.chunks(CHUNK_RAW_BYTES).enumerate() {
                let encoded = devicelink_core::paths::b64_std_encode(chunk);
                eng.send_message(
                    MsgType::FILE_CHUNK,
                    json!({
                        "file_id": file_id,
                        "sequence": seq,
                        "data": encoded,
                    }),
                );
                tokio::time::sleep(Duration::from_millis(8)).await;
            }
            eng.send_message(MsgType::FILE_TRANSFER_COMPLETE, json!({ "file_id": file_id }));
        });
    }

    fn handle_lan_message(&self, msg: NexusMessage) {
        if !matches!(
            msg.msg_type.as_str(),
            MsgType::DESKTOP_STATUS | MsgType::DESKTOP_FRAME | MsgType::DESKTOP_DISPLAYS
        ) {
            self.handle_incoming_message(msg);
            return;
        }
        if self.inner.lock().transport_kind != TransportKind::Lan {
            return;
        }
        if msg.msg_type == MsgType::DESKTOP_DISPLAYS {
            self.bridge.on_desktop_displays(&msg.payload.to_string());
            return;
        }
        let Some(id) = msg.payload_str("session_id").filter(|id| id.len() == 36) else {
            return;
        };
        if msg.msg_type == MsgType::DESKTOP_STATUS {
            self.bridge.on_desktop_status(
                id,
                msg.payload_str("status").unwrap_or_default(),
                msg.payload_str("message").unwrap_or_default(),
            );
        } else if let Some(sequence) = msg.payload.get("sequence").and_then(Value::as_i64) {
            let display = msg
                .payload
                .get("display")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                .clamp(0, i32::MAX as i64) as i32;
            if msg.payload_bool("retry") == Some(true) {
                self.bridge.on_desktop_frame(id, sequence, None, display);
            } else if let Some(encoded) = msg
                .payload_str("jpeg")
                .filter(|s| s.len() <= 2 * 1024 * 1024)
            {
                if let Ok(jpeg) = b64_std_decode(encoded) {
                    self.bridge.on_desktop_frame(id, sequence, Some(&jpeg), display);
                }
            }
        }
    }

    pub fn handle_incoming_message(&self, msg: NexusMessage) {
        match msg.msg_type.as_str() {
            MsgType::SYNC_SHORTCUTS => {
                if let Some(arr) = msg.payload.get("shortcuts") {
                    if let Ok(list) = serde_json::from_value::<Vec<DeckShortcut>>(arr.clone()) {
                        self.inner.lock().deck_shortcuts = list;
                        self.emit_state();
                    }
                }
            }
            MsgType::SYNC_SHORTCUT_ICON => {
                if let (Some(id), Some(icon)) = (
                    msg.payload_str("id"),
                    msg.payload_str("icon"),
                ) {
                    let mut inner = self.inner.lock();
                    if let Some(s) = inner.deck_shortcuts.iter_mut().find(|s| s.id == id) {
                        s.icon = icon.to_string();
                    }
                }
                self.emit_state();
            }
            MsgType::CLIPBOARD_UPDATE => {
                let text = msg.payload_str("text").map(str::to_string);
                let image = msg.payload_str("image").map(str::to_string);
                let allow_image = self.inner.lock().settings.clip_image_sync_enabled;
                if text.is_some() || (image.is_some() && allow_image) {
                    self.bridge
                        .on_clipboard_received(text, if allow_image { image } else { None });
                }
            }
            MsgType::FILE_TRANSFER_START => {
                let file_id = msg.payload_str("file_id").unwrap_or_default().to_string();
                let file_name = msg
                    .payload_str("file_name")
                    .unwrap_or("received_file")
                    .to_string();
                let file_size = msg
                    .payload
                    .get("file_size")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let is_gallery = msg.payload_bool("is_gallery").unwrap_or(false);
                if !file_id.is_empty() {
                    let temp_path = self.storage.temp_dir().join(format!("{file_id}_{file_name}"));
                    let _ = std::fs::remove_file(&temp_path);
                    self.inner.lock().incoming_transfers.insert(
                        file_id,
                        IncomingFileBuffer {
                            file_name,
                            file_size,
                            is_gallery,
                            temp_path,
                            received_bytes: 0,
                        },
                    );
                }
            }
            MsgType::FILE_CHUNK => {
                let file_id = msg.payload_str("file_id").unwrap_or_default();
                let data_b64 = msg.payload_str("data").unwrap_or_default();
                if let Ok(bytes) = b64_std_decode(data_b64) {
                    let mut inner = self.inner.lock();
                    if let Some(buf) = inner.incoming_transfers.get_mut(file_id) {
                        if let Ok(mut f) = OpenOptions::new()
                            .create(true)
                            .append(true)
                            .open(&buf.temp_path)
                        {
                            let _ = f.write_all(&bytes);
                            buf.received_bytes += bytes.len() as u64;
                        }
                    }
                }
            }
            MsgType::FILE_TRANSFER_COMPLETE => {
                let file_id = msg.payload_str("file_id").unwrap_or_default();
                let completed = self.inner.lock().incoming_transfers.remove(file_id);
                if let Some(buf) = completed {
                    self.bridge.on_file_received(
                        buf.file_name,
                        buf.temp_path.to_string_lossy().to_string(),
                        buf.is_gallery,
                    );
                }
            }
            MsgType::NLP_RESPONSE => {
                let result = msg.payload_str("result").unwrap_or("").to_string();
                {
                    let mut inner = self.inner.lock();
                    inner.nlp_busy = false;
                    inner.last_nlp_result = Some(result.clone());
                    if let Some(prompt) = inner.last_nlp_prompt.take() {
                        AndroidStorage::append_chat_entry(
                            &mut inner.settings,
                            prompt,
                            result,
                            Self::now_ms(),
                        );
                        self.storage.save_settings(&inner.settings);
                    }
                }
                self.emit_state();
            }
            MsgType::LAUNCH_CONSENT_REQUEST => {
                if let Some(consent_id) = msg.payload_str("consent_id") {
                    let req = ConsentRequest {
                        consent_id: consent_id.to_string(),
                        target: msg.payload_str("target").unwrap_or("").to_string(),
                        arguments: msg.payload_str("arguments").unwrap_or("").to_string(),
                        app_desc: msg.payload_str("app_desc").unwrap_or("").to_string(),
                    };
                    self.inner.lock().pending_consent = Some(req);
                    self.emit_state();
                }
            }
            MsgType::LAUNCH_CONSENT_CANCEL => {
                let id = msg.payload_str("consent_id").unwrap_or_default();
                let mut inner = self.inner.lock();
                if inner
                    .pending_consent
                    .as_ref()
                    .map(|c| c.consent_id == id)
                    .unwrap_or(false)
                {
                    inner.pending_consent = None;
                }
                drop(inner);
                self.emit_state();
            }
            MsgType::PC_LOG => {
                if let Some(line) = msg.payload_str("log") {
                    let mut inner = self.inner.lock();
                    inner.logs.push(line.to_string());
                    if inner.logs.len() > 200 {
                        let drain = inner.logs.len() - 200;
                        inner.logs.drain(0..drain);
                    }
                }
                self.emit_state();
            }
            MsgType::ANDROID_ACTION => {
                self.bridge.on_android_action(msg.payload);
            }
            MsgType::QUERY_GALLERY
            | MsgType::DOWNLOAD_GALLERY_ITEM
            | MsgType::DELETE_GALLERY_ITEM
            | MsgType::TELEMETRY_CONTROL
            | MsgType::REQUEST_PHONE_STATUS
            | MsgType::DISMISS_NOTIFICATION
            | MsgType::START_SMS_SYNC
            | MsgType::STOP_SMS_SYNC => {
                self.bridge.on_pc_request(&msg.msg_type, msg.payload);
            }
            MsgType::PONG | MsgType::ERROR => {}
            _ => {
                log::debug!("[Manager] Unhandled msg type: {}", msg.msg_type);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::NoopBridge;

    #[test]
    fn engine_initializes_and_parses_qr_pairing() {
        let dir = std::env::temp_dir().join(format!("dl_engine_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let engine = AndroidEngine::new(&dir, "Test Phone", Arc::new(NoopBridge)).unwrap();

        let fp = "a".repeat(64);
        let qr = format!(r#"{{"fp":"{fp}","host":"192.168.1.44","port":47200}}"#);
        let pc = engine.remember_pairing(&qr).unwrap();
        assert_eq!(pc.host, "192.168.1.44");
        assert_eq!(pc.port, 47200);

        let snap: UiSnapshot = serde_json::from_str(&engine.snapshot_json()).unwrap();
        assert_eq!(snap.discovered_pcs.len(), 1);
        assert_eq!(snap.discovered_pcs[0].fingerprint, fp);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn incoming_shortcuts_and_nlp_update_snapshot() {
        let dir = std::env::temp_dir().join(format!("dl_engine_msg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let engine = AndroidEngine::new(&dir, "Test Phone", Arc::new(NoopBridge)).unwrap();

        engine.handle_incoming_message(NexusMessage::new(
            MsgType::SYNC_SHORTCUTS,
            json!({"shortcuts": [{"id": "calc", "label": "Calculator", "type": "app"}]}),
        ));
        engine.send_nlp_command("open calculator");
        engine.handle_incoming_message(NexusMessage::new(
            MsgType::NLP_RESPONSE,
            json!({"result": "Opened Calculator"}),
        ));

        let snap: UiSnapshot = serde_json::from_str(&engine.snapshot_json()).unwrap();
        assert_eq!(snap.deck_shortcuts.len(), 1);
        assert_eq!(snap.deck_shortcuts[0].label, "Calculator");
        assert!(!snap.nlp_busy);
        assert_eq!(snap.last_nlp_result.as_deref(), Some("Opened Calculator"));
        assert_eq!(snap.settings.chat_history.len(), 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn connect_requires_qr_pairing() {
        let dir = std::env::temp_dir().join(format!("dl_engine_pair_gate_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let engine = AndroidEngine::new(&dir, "Test Phone", Arc::new(NoopBridge)).unwrap();

        engine.connect("192.168.1.50".to_string(), 47200, "b".repeat(64));
        let snap: UiSnapshot = serde_json::from_str(&engine.snapshot_json()).unwrap();
        match snap.connection {
            ConnectionState::Error { message } => {
                assert!(message.contains("Pairing required"), "unexpected: {message}");
            }
            other => panic!("expected Error state, got {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
