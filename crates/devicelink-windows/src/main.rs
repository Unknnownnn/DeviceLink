#![windows_subsystem = "windows"]

mod logger;
mod server;
mod state;
mod ui;

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{unbounded, Receiver, Sender};
use serde_json::json;

use devicelink_core::paths::{
    self, hostname, local_ip, log_path, qr_path, settings_path, SINGLE_INSTANCE_PORT, WS_PORT,
};
use devicelink_core::{Identity, Settings};

use crate::server::{agent, dispatch, files, firebase, mdns, qr, udp, updater, ws};
use crate::state::{Command, Hub, UiEvent};
use crate::ui::App;

enum Instance {
    Primary(TcpListener),
    Woke,
    Unavailable,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let minimized = args.iter().any(|arg| arg == "--minimized");
    let (ui_tx, ui_rx) = unbounded::<UiEvent>();
    let (cmd_tx, cmd_rx) = unbounded::<Command>();

    let instance = acquire_instance(ui_tx.clone());
    if matches!(instance, Instance::Woke) {
        std::process::exit(0);
    }

    let _ = paths::ensure_data_dir();
    logger::init(&log_path(), ui_tx.clone());
    updater::cleanup_old();
    log::info!("[Boot] DeviceLink Rust agent v{}", devicelink_core::VERSION);

    let identity = match Identity::load_or_generate() {
        Ok(identity) => identity,
        Err(err) => {
            log::error!("[Boot] Could not load identity: {}", err);
            eprintln!("DeviceLink could not load its identity: {err}");
            std::process::exit(1);
        }
    };
    let settings = Settings::load();
    let start_hidden = minimized || settings.start_minimized_on_launch;
    let fingerprint = identity.fingerprint();
    let hub = Hub::new(identity, settings, ui_tx.clone());

    if let Err(err) = qr::generate(&fingerprint) {
        log::warn!("[QR] Could not generate pairing code: {}", err);
    }

    // Keep the mDNS daemon alive for the process lifetime.
    let _mdns = mdns::start(&fingerprint);

    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("devicelink-net")
        .build()
    {
        Ok(runtime) => runtime,
        Err(err) => {
            log::error!("[Boot] Could not start network runtime: {}", err);
            std::process::exit(1);
        }
    };
    let handle = runtime.handle().clone();

    {
        let hub = hub.clone();
        runtime.spawn(async move {
            tokio::spawn(ws::run(hub.clone()));
            tokio::spawn(udp::start(hub.clone()));
            tokio::spawn(firebase::run(hub.clone()));
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_secs(3)).await;
                updater::check(hub).await;
            });
        });
    }

    server::clipboard::start(hub.clone());

    if let Instance::Primary(listener) = instance {
        let ui_tx = ui_tx.clone();
        std::thread::Builder::new()
            .name("single-instance".to_string())
            .spawn(move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { continue };
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let mut buffer = [0u8; 64];
                    if let Ok(len) = stream.read(&mut buffer) {
                        if buffer[..len].windows(4).any(|w| w == b"show") {
                            let _ = ui_tx.send(UiEvent::ShowWindow);
                        }
                    }
                }
            })
            .ok();
    }

    spawn_command_loop(hub.clone(), cmd_rx, handle.clone());

    log::info!(
        "[Boot] Ready on {}:{} (fingerprint {})",
        local_ip(),
        WS_PORT,
        &fingerprint[..16]
    );
    log::info!("[Boot] Settings: {}", settings_path().display());
    log::info!("[Boot] Pairing QR: {}", qr_path().display());
    log::info!("[Boot] Host: {}", hostname());

    let icon = load_window_icon();
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title("DeviceLink Dashboard")
        .with_inner_size([1050.0, 650.0])
        .with_min_inner_size([920.0, 600.0])
        .with_resizable(true)
        .with_visible(!start_hidden);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    let result = eframe::run_native(
        "DeviceLink Dashboard",
        options,
        Box::new(move |cc| {
            Ok(Box::new(App::new(
                cc,
                hub,
                cmd_tx,
                ui_rx,
                start_hidden,
            )))
        }),
    );

    if let Err(err) = result {
        log::error!("[Boot] GUI failed: {}", err);
        eprintln!("DeviceLink GUI failed: {err}");
    }
}

fn acquire_instance(ui_tx: Sender<UiEvent>) -> Instance {
    match TcpListener::bind(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
        Ok(listener) => Instance::Primary(listener),
        Err(_) => {
            if let Ok(mut stream) = TcpStream::connect(("127.0.0.1", SINGLE_INSTANCE_PORT)) {
                let _ = stream.write_all(b"show");
                let _ = stream.flush();
                Instance::Woke
            } else {
                // The port may be stuck in TIME_WAIT after a crash. Continue
                // starting without the single-instance lock, exactly like the
                // Python build.
                let _ = ui_tx;
                Instance::Unavailable
            }
        }
    }
}

fn spawn_command_loop(hub: Arc<Hub>, rx: Receiver<Command>, handle: tokio::runtime::Handle) {
    std::thread::Builder::new()
        .name("command-loop".to_string())
        .spawn(move || {
            while let Ok(command) = rx.recv() {
                match command {
                    Command::Send { msg_type, payload } => {
                        hub.send_message(&msg_type, payload);
                    }
                    Command::SyncShortcuts => {
                        let hub = hub.clone();
                        handle.spawn(async move {
                            dispatch::send_shortcuts(&hub).await;
                        });
                    }
                    Command::RequestSync => {
                        let hub_task = Arc::clone(&hub);
                        handle.spawn(async move {
                            dispatch::send_shortcuts(&hub_task).await;
                        });
                        hub.send_message("request_contacts", json!({}));
                        hub.send_message("request_phone_status", json!({}));
                        hub.send_message(
                            "telemetry_control",
                            json!({"action": "start"}),
                        );
                    }
                    Command::RequestPhoneStatus => {
                        hub.send_message("request_phone_status", json!({}));
                    }
                    Command::Power(action) => {
                        server::power::execute(&action);
                    }
                    Command::LaunchApp(name) => {
                        if let Err(err) = agent::launch_approved_app(&hub, &name) {
                            log::warn!("[UI] Launch denied for '{}': {}", name, err);
                        }
                    }
                    Command::DismissNotification(id) => {
                        hub.send_message("dismiss_notification", json!({"id": id}));
                    }
                    Command::AndroidAction(payload) => {
                        hub.send_message("android_action", payload);
                    }
                    Command::QueryGallery(payload) => {
                        hub.send_message("query_gallery", payload);
                    }
                    Command::DownloadGalleryItem(uri) => {
                        hub.send_message("download_gallery_item", json!({"uri": uri}));
                    }
                    Command::DeleteGalleryItem(uri) => {
                        hub.send_message("delete_gallery_item", json!({"uri": uri}));
                    }
                    Command::SendFile(path) => {
                        let hub = hub.clone();
                        handle.spawn(async move {
                            files::send_file(hub, path).await;
                        });
                    }
                    Command::StartSmsSync => {
                        hub.sms_active
                            .store(true, std::sync::atomic::Ordering::Relaxed);
                        hub.send_message("start_sms_sync", json!({}));
                    }
                    Command::StopSmsSync => {
                        hub.sms_active
                            .store(false, std::sync::atomic::Ordering::Relaxed);
                        hub.send_message("stop_sms_sync", json!({}));
                    }
                    Command::SetTelemetry(active) => {
                        hub.telemetry_active
                            .store(active, std::sync::atomic::Ordering::Relaxed);
                        hub.send_message(
                            "telemetry_control",
                            json!({"action": if active { "start" } else { "stop" }}),
                        );
                    }
                    Command::AgentPrompt(prompt) => {
                        let hub = hub.clone();
                        handle.spawn(async move {
                            agent::run_prompt(hub, prompt).await;
                        });
                    }
                    Command::AgentCancel => {
                        agent::cancel();
                    }
                    Command::ConsentResponse { id, approved } => {
                        if let Some(consent) = hub.pending_consents.lock().remove(&id) {
                            let _ = consent.tx.send(approved);
                        }
                    }
                    Command::OpenDownloads => {
                        let _ = open::that(paths::downloads_dir());
                    }
                    Command::RefreshQr => {
                        if let Err(err) = qr::generate(&hub.identity.fingerprint()) {
                            log::warn!("[QR] Regenerate failed: {}", err);
                        } else {
                            hub.emit(UiEvent::ReloadQr);
                        }
                    }
                    Command::SaveSettings(settings) => {
                        if let Err(err) = settings.save() {
                            log::error!("[Settings] Save failed: {}", err);
                        } else {
                            log::info!("[Settings] Preferences saved");
                        }
                        *hub.settings.lock() = settings;
                        let hub_task = Arc::clone(&hub);
                        handle.spawn(async move {
                            dispatch::send_shortcuts(&hub_task).await;
                        });
                        hub.emit(UiEvent::ShortcutsChanged);
                    }
                    Command::CheckUpdates => {
                        let hub = hub.clone();
                        handle.spawn(async move {
                            updater::check(hub).await;
                        });
                    }
                    Command::InstallUpdate(url) => {
                        handle.spawn(async move {
                            updater::install(url).await;
                        });
                    }
                    Command::Shutdown => {
                        hub.remote_desktop.stop();
                        log::info!("[Boot] Shutdown requested");
                        std::process::exit(0);
                    }
                }
            }
        })
        .ok();
}

fn load_window_icon() -> Option<eframe::egui::IconData> {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png"))
        .ok()?
        .to_rgba8();
    Some(eframe::egui::IconData {
        rgba: image.as_raw().clone(),
        width: image.width(),
        height: image.height(),
    })
}
