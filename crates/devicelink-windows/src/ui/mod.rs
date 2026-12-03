mod agent_tab;
mod android_tab;
pub(crate) mod deck_tab;
#[cfg(windows)]
mod remote_desktop;
mod settings;
mod status_tab;
mod theme;

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use eframe::egui::{self, Align, Align2, Color32, Layout, Margin, RichText, Stroke};
use serde_json::Value;

use devicelink_core::paths::qr_path;
use devicelink_core::DeckShortcut;

use crate::server::remote_desktop::DesktopStatus;
use crate::state::{Command, Hub, StatusSnapshot, UiEvent};
use theme::*;

/// Show an immediate OS pop-out viewport window with the standard background and margin.
pub fn show_popout(
    ctx: &egui::Context,
    id: &str,
    title: &str,
    size: [f32; 2],
    resizable: bool,
    open: &mut bool,
    mut add_contents: impl FnMut(&mut egui::Ui),
) {
    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of(id),
        egui::ViewportBuilder::default()
            .with_title(title)
            .with_inner_size(size)
            .with_resizable(resizable),
        |vp_ctx, _class| {
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                *open = false;
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(Margin::same(16)))
                .show(vp_ctx, &mut add_contents);
        },
    );
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Status,
    Deck,
    Agent,
    Android,
}

#[derive(Clone)]
pub struct ChatEntry {
    pub prompt: String,
    pub result: String,
    pub timestamp: String,
    pub is_error: bool,
}

pub struct TransferProgress {
    pub name: String,
    pub done: u64,
    pub total: u64,
    pub direction: String,
}

pub struct UpdateInfo {
    pub version: String,
    pub url: String,
    pub notes: String,
}

pub struct ShortcutModal {
    pub editing: bool,
    pub original_id: String,
    pub label: String,
    pub kind: String,
    pub target: String,
    pub custom_icon: Option<String>,
    pub icon_name: String,
}

#[derive(Clone)]
pub struct InstalledApp {
    pub name: String,
    pub path: String,
}

#[derive(Clone)]
pub struct ConsentView {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Default)]
pub struct NotifView {
    pub id: String,
    pub package: String,
    pub title: String,
    pub text: String,
    pub clearable: bool,
}

pub struct SmsView {
    pub sender: String,
    pub body: String,
    pub date: u64,
    pub read: bool,
}

pub struct DeckApp {
    pub label: String,
    pub package: String,
    pub icon: Option<egui::TextureHandle>,
}

pub struct GalleryItem {
    pub uri: String,
    pub name: String,
    pub media_type: String,
    pub size: u64,
    pub thumb: Option<egui::TextureHandle>,
}

pub struct PhoneStatus {
    pub battery: i64,
    pub charging: bool,
    pub ringer: String,
    pub vibrate: bool,
    pub dnd: bool,
    pub airplane: bool,
    pub primary: String,
    pub secondary: String,
    pub wallpaper: Option<egui::TextureHandle>,
}

impl Default for PhoneStatus {
    fn default() -> Self {
        Self {
            battery: 100,
            charging: false,
            ringer: "normal".to_string(),
            vibrate: false,
            dnd: false,
            airplane: false,
            primary: String::new(),
            secondary: String::new(),
            wallpaper: None,
        }
    }
}

pub struct Toast {
    pub message: String,
    pub until: Instant,
}

pub struct SettingsForm {
    pub api_key: String,
    pub model: String,
    pub start_minimized: bool,
    pub start_on_startup: bool,
    pub allowed_dirs: String,
}

pub struct App {
    pub hub: Arc<Hub>,
    pub cmd_tx: Sender<Command>,
    pub ui_rx: Receiver<UiEvent>,
    pub tab: Tab,
    pub accent: Color32,
    pub status: StatusSnapshot,
    pub logs: VecDeque<String>,
    pub show_ip: bool,
    #[allow(dead_code)]
    pub show_details: bool,
    pub progress: Option<TransferProgress>,
    pub update: Option<UpdateInfo>,
    pub qr_texture: Option<egui::TextureHandle>,
    pub show_qr: bool,
    pub show_logs: bool,
    pub show_settings: bool,
    pub settings_form: SettingsForm,
    pub deck_shortcuts: Vec<DeckShortcut>,
    pub shortcut_modal: Option<ShortcutModal>,
    pub add_app_modal: bool,
    pub app_search: String,
    pub installed_apps: Vec<InstalledApp>,
    pub approved_apps: Vec<(String, String)>,
    pub new_app_name: String,
    pub new_app_exe: String,
    pub agent_input: String,
    pub agent_messages: Vec<ChatEntry>,
    pub agent_chat_open: bool,
    pub agent_history_open: bool,
    pub shortcut_icons: std::collections::HashMap<String, Option<egui::TextureHandle>>,
    pub icon_tx: Sender<(String, u32, u32, Vec<u8>)>,
    pub icon_rx: Receiver<(String, u32, u32, Vec<u8>)>,
    pub consent: Option<ConsentView>,
    pub phone: PhoneStatus,
    pub notifications: Vec<NotifView>,
    pub notification_error: Option<String>,
    pub sms: Vec<SmsView>,
    pub sms_error: Option<String>,
    pub show_sms: bool,
    pub desktop_deck: Vec<DeckApp>,
    pub gallery: Vec<GalleryItem>,
    pub show_gallery: bool,
    pub gallery_photos: bool,
    pub gallery_videos: bool,
    pub gallery_sort_by: String,
    pub gallery_sort_order: String,
    pub gallery_status: String,
    pub gallery_offset: usize,
    pub gallery_limit: usize,
    pub gallery_queue: VecDeque<String>,
    pub last_gallery_send: Instant,
    pub tray: Option<tray_icon::TrayIcon>,
    desktop_sharing: bool,
    pub quitting: bool,
    pub start_hidden: bool,
    pub first_frame: bool,
    pub toast: Option<Toast>,
    pub telemetry_active: bool,
    pub device_details: Option<String>,
    #[cfg(windows)]
    rdp_controls_open: bool,
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        hub: Arc<Hub>,
        cmd_tx: Sender<Command>,
        ui_rx: Receiver<UiEvent>,
        start_hidden: bool,
    ) -> Self {
        cc.egui_ctx.set_theme(egui::Theme::Dark);
        let mut style = (*cc.egui_ctx.style_of(egui::Theme::Dark)).clone();
        style.visuals = egui::Visuals::dark();
        style.visuals.panel_fill = BG;
        style.visuals.window_fill = TAB_BG;
        style.visuals.window_stroke = Stroke::new(1.0, CARD);
        style.visuals.extreme_bg_color = Color32::from_rgb(0x0B, 0x10, 0x1A);
        style.visuals.faint_bg_color = CARD;
        style.visuals.widgets.inactive.bg_fill = CARD;
        style.visuals.widgets.inactive.weak_bg_fill = CARD;
        style.visuals.widgets.hovered.bg_fill = CARD_HOVER;
        style.visuals.widgets.active.bg_fill = ACCENT_DARK;
        style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
        style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        style.visuals.selection.bg_fill = ACCENT_DARK;
        style.visuals.selection.stroke = Stroke::new(1.0, TEXT);
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.interaction.selectable_labels = true;
        cc.egui_ctx.set_style_of(egui::Theme::Dark, style);

        let settings = hub.settings.lock().clone();
        let settings_form = SettingsForm {
            api_key: settings.openrouter_api_key.clone(),
            model: settings.openrouter_model.clone(),
            start_minimized: settings.start_minimized_on_launch,
            start_on_startup: settings::startup_enabled(),
            allowed_dirs: settings.allowed_launch_dirs.join("\n"),
        };
        let deck_shortcuts = settings.deck_shortcuts.clone();
        let approved_apps = settings
            .approved_apps
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();

        let tray = create_tray();
        let qr_texture = load_qr_texture(&cc.egui_ctx);
        let (icon_tx, icon_rx) = crossbeam_channel::unbounded();

        let mut app = Self {
            hub,
            cmd_tx,
            ui_rx,
            tab: Tab::Status,
            accent: ACCENT_DARK,
            status: StatusSnapshot::default(),
            logs: VecDeque::new(),
            show_ip: false,
            show_details: false,
            progress: None,
            update: None,
            qr_texture,
            show_qr: false,
            show_logs: false,
            show_settings: false,
            settings_form,
            deck_shortcuts,
            shortcut_modal: None,
            add_app_modal: false,
            app_search: String::new(),
            installed_apps: Vec::new(),
            approved_apps,
            new_app_name: String::new(),
            new_app_exe: String::new(),
            agent_input: String::new(),
            agent_messages: Vec::new(),
            agent_chat_open: false,
            agent_history_open: false,
            shortcut_icons: std::collections::HashMap::new(),
            icon_tx,
            icon_rx,
            consent: None,
            phone: PhoneStatus::default(),
            notifications: Vec::new(),
            notification_error: None,
            sms: Vec::new(),
            sms_error: None,
            show_sms: false,
            desktop_deck: Vec::new(),
            gallery: Vec::new(),
            show_gallery: false,
            gallery_photos: true,
            gallery_videos: false,
            gallery_sort_by: "date".to_string(),
            gallery_sort_order: "DESC".to_string(),
            gallery_status: "Gallery not loaded.".to_string(),
            gallery_offset: 0,
            gallery_limit: 20,
            gallery_queue: VecDeque::new(),
            last_gallery_send: Instant::now() - Duration::from_secs(2),
            tray,
            desktop_sharing: false,
            quitting: false,
            start_hidden,
            first_frame: true,
            toast: None,
            telemetry_active: false,
            device_details: None,
            #[cfg(windows)]
            rdp_controls_open: false,
        };
        app.logs.push_back("DeviceLink Rust agent ready.".to_string());
        app
    }

    pub fn cmd(&self, command: Command) {
        let _ = self.cmd_tx.send(command);
    }

    pub fn toast(&mut self, message: impl Into<String>) {
        self.toast = Some(Toast {
            message: message.into(),
            until: Instant::now() + Duration::from_secs(4),
        });
    }

    pub fn show_window(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn process_events(&mut self, ctx: &egui::Context) {
        while let Ok((id, w, h, rgba)) = self.icon_rx.try_recv() {
            if w > 0 && h > 0 && rgba.len() == (w * h * 4) as usize {
                let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
                let tex = ctx.load_texture(
                    format!("shortcut-icon-{id}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                self.shortcut_icons.insert(id, Some(tex));
            }
        }
        let mut events = Vec::new();
        for _ in 0..200 {
            match self.ui_rx.try_recv() {
                Ok(event) => events.push(event),
                Err(_) => break,
            }
        }
        for event in events {
            self.handle_event(ctx, event);
        }
    }

    fn handle_event(&mut self, ctx: &egui::Context, event: UiEvent) {
        match event {
            UiEvent::Log(line) => {
                self.logs.push_back(line);
                while self.logs.len() > 600 {
                    self.logs.pop_front();
                }
            }
            UiEvent::Status(status) => {
                let was = self.status.connected();
                let now = status.connected();
                self.status = status;
                if now && !was {
                    self.toast(format!("Connected to {}", self.status.device_name));
                } else if !now && was {
                    self.toast("Android device disconnected");
                    self.notifications.clear();
                    self.notification_error = None;
                    self.desktop_deck.clear();
                    self.phone = PhoneStatus::default();
                }
            }
            UiEvent::PhoneStatus(payload) => {
                self.apply_phone_status(ctx, &payload);
            }
            UiEvent::Notifications(payload) => {
                self.apply_notifications(payload);
            }
            UiEvent::Sms(payload) => {
                self.apply_sms(payload);
            }
            UiEvent::DesktopDeck(payload) => {
                let apps = payload
                    .get("apps")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                self.desktop_deck = apps
                    .iter()
                    .take(10)
                    .map(|app| {
                        let label = app
                            .get("label")
                            .or_else(|| app.get("name"))
                            .and_then(Value::as_str)
                            .unwrap_or("App")
                            .to_string();
                        let package = app
                            .get("package")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let icon = app
                            .get("icon")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .and_then(|b64| {
                                decode_base64_image(b64).map(|image| {
                                    ctx.load_texture(
                                        format!("deck-{}-{}", label, package),
                                        image,
                                        egui::TextureOptions::LINEAR,
                                    )
                                })
                            });
                        DeckApp {
                            label,
                            package,
                            icon,
                        }
                    })
                    .collect();
            }
            UiEvent::Gallery(payload) => {
                self.apply_gallery(ctx, payload);
            }
            UiEvent::GalleryDeleted(payload) => {
                let uri = payload.get("uri").and_then(Value::as_str).unwrap_or("");
                if payload.get("success").and_then(Value::as_bool).unwrap_or(false) {
                    self.gallery.retain(|item| item.uri != uri);
                    self.gallery_status = "Item deleted from phone.".to_string();
                } else {
                    self.gallery_status = format!(
                        "Delete failed: {}",
                        payload.get("error").and_then(Value::as_str).unwrap_or("unknown")
                    );
                }
            }
            UiEvent::AgentReply { prompt, result } => {
                if let Some(entry) = self
                    .agent_messages
                    .iter_mut()
                    .rev()
                    .find(|entry| entry.prompt == prompt && entry.result == "Thinking...")
                {
                    entry.result = result;
                    entry.is_error = false;
                } else {
                    self.agent_messages.push(ChatEntry {
                        prompt,
                        result,
                        timestamp: now_hms(),
                        is_error: false,
                    });
                }
            }
            UiEvent::AgentError { prompt, error } => {
                if let Some(entry) = self
                    .agent_messages
                    .iter_mut()
                    .rev()
                    .find(|entry| entry.prompt == prompt && entry.result == "Thinking...")
                {
                    entry.result = error;
                    entry.is_error = true;
                } else {
                    self.agent_messages.push(ChatEntry {
                        prompt,
                        result: error,
                        timestamp: now_hms(),
                        is_error: true,
                    });
                }
            }
            UiEvent::ConsentRequest { id, title, detail } => {
                self.consent = Some(ConsentView { id, title, detail });
                self.show_window(ctx);
            }
            UiEvent::ConsentCancelled(id) => {
                if self.consent.as_ref().map(|c| c.id == id).unwrap_or(false) {
                    self.consent = None;
                }
            }
            UiEvent::FileProgress {
                name,
                done,
                total,
                direction,
            } => {
                self.progress = Some(TransferProgress {
                    name,
                    done,
                    total,
                    direction: direction.to_string(),
                });
            }
            UiEvent::TransferDone { name, path } => {
                self.toast(format!("Transfer complete: {}", name));
                if let Some(progress) = self.progress.as_mut() {
                    progress.done = progress.total;
                }
                log::info!("[UI] Transfer saved to {}", path);
            }
            UiEvent::ShortcutsChanged => {
                self.deck_shortcuts = self.hub.settings.lock().deck_shortcuts.clone();
                self.approved_apps = self
                    .hub
                    .settings
                    .lock()
                    .approved_apps
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
            }
            UiEvent::ShowWindow => {
                self.show_window(ctx);
            }
            UiEvent::UpdateAvailable {
                version,
                url,
                notes,
            } => {
                self.update = Some(UpdateInfo {
                    version,
                    url,
                    notes,
                });
            }
            UiEvent::ReloadQr => {
                self.qr_texture = load_qr_texture(ctx);
            }
        }
    }

    fn apply_phone_status(&mut self, ctx: &egui::Context, payload: &Value) {
        self.phone.battery = payload
            .get("battery_level")
            .and_then(Value::as_i64)
            .unwrap_or(100);
        self.phone.charging = payload
            .get("is_charging")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.phone.ringer = payload
            .get("ringer_mode")
            .and_then(Value::as_str)
            .unwrap_or("normal")
            .to_string();
        self.phone.dnd = payload
            .get("dnd_enabled")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.phone.airplane = payload
            .get("airplane_mode")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        self.phone.primary = payload
            .get("primary_color")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        self.phone.secondary = payload
            .get("secondary_color")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        if let Some(primary) = hex_to_color(&self.phone.primary) {
            self.accent = primary;
        }

        let wallpaper = payload
            .get("wallpaper")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !wallpaper.is_empty() {
            if let Some(image) = decode_base64_image(wallpaper) {
                self.phone.wallpaper = Some(ctx.load_texture(
                    "phone-wallpaper",
                    image,
                    egui::TextureOptions::LINEAR,
                ));
            }
        } else if !self.phone.primary.is_empty() {
            self.phone.wallpaper = Some(make_gradient_texture(
                ctx,
                "phone-gradient",
                &self.phone.primary,
                &self.phone.secondary,
            ));
        } else {
            self.phone.wallpaper = None;
        }
    }

    fn apply_notifications(&mut self, payload: Value) {
        self.notification_error = payload
            .get("error")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        self.notifications = payload
            .get("notifications")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| NotifView {
                        id: item
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        package: item
                            .get("package")
                            .and_then(Value::as_str)
                            .unwrap_or("System")
                            .to_string(),
                        title: item
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        text: item
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        clearable: item
                            .get("is_clearable")
                            .and_then(Value::as_bool)
                            .unwrap_or(true),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    fn apply_sms(&mut self, payload: Value) {
        self.sms_error = payload
            .get("error")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        self.sms = payload
            .get("messages")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| SmsView {
                        sender: item
                            .get("sender")
                            .and_then(Value::as_str)
                            .unwrap_or("Unknown")
                            .to_string(),
                        body: item
                            .get("body")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        date: item.get("date").and_then(Value::as_u64).unwrap_or(0),
                        read: item.get("read").and_then(Value::as_bool).unwrap_or(true),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }

    fn apply_gallery(&mut self, ctx: &egui::Context, payload: Value) {
        if let Some(error) = payload.get("error").and_then(Value::as_str) {
            self.gallery_status = format!("Gallery error: {}", error);
            return;
        }
        let exclude = payload
            .get("exclude_thumbnails")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let items = payload
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if exclude {
            self.gallery_queue = items
                .iter()
                .filter_map(|item| item.get("uri").and_then(Value::as_str).map(|s| s.to_string()))
                .collect();
            self.gallery_status = format!("Queued {} files for download.", self.gallery_queue.len());
            return;
        }
        let offset = payload.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        if offset == 0 {
            self.gallery.clear();
        }
        for item in items {
            let uri = item
                .get("uri")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if uri.is_empty() {
                continue;
            }
            let thumb = item
                .get("thumbnail")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .and_then(|b64| {
                    decode_base64_image(b64).map(|image| {
                        ctx.load_texture(
                            format!("gallery-{}", uri),
                            image,
                            egui::TextureOptions::LINEAR,
                        )
                    })
                });
            self.gallery.push(GalleryItem {
                uri,
                name: item
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("Media")
                    .to_string(),
                media_type: item
                    .get("media_type")
                    .and_then(Value::as_str)
                    .unwrap_or("image")
                    .to_string(),
                size: item.get("size").and_then(Value::as_u64).unwrap_or(0),
                thumb,
            });
        }
        self.gallery_offset = self.gallery.len();
        self.gallery_status = format!("Loaded {} gallery items.", self.gallery.len());
    }

    fn save_settings(&mut self) {
        let mut settings = self.hub.settings.lock().clone();
        settings.openrouter_api_key = self.settings_form.api_key.trim().to_string();
        settings.openrouter_model = self.settings_form.model.trim().to_string();
        settings.start_minimized_on_launch = self.settings_form.start_minimized;
        settings.allowed_launch_dirs = self
            .settings_form
            .allowed_dirs
            .split([';', '\n'])
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect();
        if self.settings_form.start_on_startup || settings::startup_enabled() {
            settings::set_startup(
                self.settings_form.start_on_startup,
                self.settings_form.start_minimized,
            );
        }
        self.cmd(Command::SaveSettings(settings));
        self.show_settings = false;
        self.toast("Settings saved");
    }

    fn sync_telemetry(&mut self) {
        let should_be_active = self.tab == Tab::Android && self.status.connected();
        if should_be_active != self.telemetry_active {
            self.telemetry_active = should_be_active;
            self.cmd(Command::SetTelemetry(should_be_active));
        }
    }

    fn draw_tabs(&mut self, ui: &mut egui::Ui) {
        let connected = self.status.connected();
        egui::Panel::top("tabs")
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(20, 12)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    self.tab_button(ui, Tab::Status, "Status", true);
                    self.tab_button(ui, Tab::Deck, "Mobile Deck", true);
                    self.tab_button(ui, Tab::Agent, "AI Agent", true);
                    self.tab_button(ui, Tab::Android, "Android", connected);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(ghost_button("Settings")).clicked() {
                            self.show_settings = true;
                        }
                        let dot_color = if self.status.connected() { GREEN } else { YELLOW };
                        let hover_text = if self.status.connected() {
                            "Connected"
                        } else {
                            "Waiting for Android"
                        };
                        egui::Frame::new()
                            .fill(TAB_BG)
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(8, 6))
                            .show(ui, |ui| {
                                paint_dot(ui, 9.0, dot_color);
                            })
                            .response
                            .on_hover_text(hover_text);
                        if self.desktop_sharing {
                            if ui.add(red_button("Stop Sharing")).clicked() {
                                self.hub.remote_desktop.stop();
                            }
                            ui.label(RichText::new("Remote Desktop active").color(RED));
                        }
                    });
                });
            });
    }

    fn tab_button(&mut self, ui: &mut egui::Ui, tab: Tab, label: &str, enabled: bool) {
        let selected = self.tab == tab && enabled;
        let t = ui.ctx().animate_bool_responsive(ui.make_persistent_id(("tab-anim", label)), selected);
        let fill = if enabled {
            blend(TAB_BG, self.accent, t)
        } else {
            TAB_BG.gamma_multiply(0.6)
        };
        let text_color = if !enabled {
            DIM
        } else {
            blend(MUTED, TEXT, t)
        };
        let text = RichText::new(label)
            .size(13.0)
            .strong()
            .color(text_color);
        let response = ui.add_enabled(
            enabled,
            egui::Button::new(text)
                .fill(fill)
                .corner_radius(egui::CornerRadius::same(8))
                .min_size(egui::vec2(104.0, 32.0)),
        );
        if !enabled {
            response.on_disabled_hover_text("Connect to your Android device first");
        } else if response.clicked() {
            self.tab = tab;
        }
    }

    fn draw_windows(&mut self, ctx: &egui::Context) {
        if self.show_settings {
            settings::show_settings(self, ctx);
        }
        if self.show_qr {
            self.show_qr_window(ctx);
        }
        if self.show_logs {
            self.show_logs_window(ctx);
        }
        #[cfg(windows)]
        if self.rdp_controls_open {
            remote_desktop::show_controls(self, ctx);
        }
        if self.show_gallery {
            android_tab::show_gallery(self, ctx);
        }
        if self.show_sms {
            android_tab::show_sms(self, ctx);
        }
        if self.agent_history_open {
            agent_tab::show_history(self, ctx);
        }
        deck_tab::show_modals(self, ctx);
        if let Some(consent) = self.consent.clone() {
            self.show_consent(ctx, consent);
        }
        if let Some(details) = self.device_details.clone() {
            self.show_device_details(ctx, details);
        }
    }

    fn show_qr_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_qr;
        show_popout(
            ctx,
            "popout-qr",
            "Pairing QR Code",
            [340.0, 360.0],
            false,
            &mut open,
            |ui| {
                ui.vertical_centered(|ui| {
                    if let Some(texture) = &self.qr_texture {
                        ui.add(
                            egui::Image::new(texture)
                                .fit_to_exact_size(egui::vec2(260.0, 260.0))
                                .corner_radius(egui::CornerRadius::same(8)),
                        );
                    } else {
                        ui.add_space(80.0);
                        ui.label(RichText::new("QR code not generated yet.").color(YELLOW));
                        ui.add_space(80.0);
                    }
                    ui.add_space(8.0);
                    ui.label(small("Scan this QR code in the Android app to connect."));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!("Fingerprint: {}...", &self.hub.identity.fingerprint()[..16]))
                            .size(10.0)
                            .color(DIM),
                    );
                });
            },
        );
        self.show_qr = open;
    }

    fn show_logs_window(&mut self, ctx: &egui::Context) {
        let mut open = self.show_logs;
        show_popout(
            ctx,
            "popout-logs",
            "System Logs",
            [750.0, 500.0],
            true,
            &mut open,
            |ui| {
                ui.horizontal(|ui| {
                    if ui.add(ghost_button("Open agent.log")).clicked() {
                        let _ = open::that(devicelink_core::paths::log_path());
                    }
                    if ui.add(ghost_button("Open data folder")).clicked() {
                        let _ = open::that(devicelink_core::paths::data_dir());
                    }
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(
                                RichText::new(line)
                                    .monospace()
                                    .size(11.0)
                                    .color(MUTED),
                            );
                        }
                    });
            },
        );
        self.show_logs = open;
    }

    fn show_consent(&mut self, ctx: &egui::Context, consent: ConsentView) {
        let mut open = true;
        let mut decision: Option<bool> = None;
        show_popout(
            ctx,
            "popout-consent",
            "AI Agent Permission",
            [460.0, 200.0],
            false,
            &mut open,
            |ui| {
                ui.label(RichText::new(&consent.title).size(16.0).strong().color(TEXT));
                ui.add_space(6.0);
                ui.label(RichText::new(&consent.detail).size(12.0).color(MUTED));
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.add(green_button("Allow")).clicked() {
                        decision = Some(true);
                    }
                    if ui.add(red_button("Deny")).clicked() {
                        decision = Some(false);
                    }
                });
            },
        );
        if let Some(approved) = decision {
            self.cmd(Command::ConsentResponse {
                id: consent.id,
                approved,
            });
            self.consent = None;
        } else if !open {
            self.cmd(Command::ConsentResponse {
                id: consent.id,
                approved: false,
            });
            self.consent = None;
        }
    }

    fn show_device_details(&mut self, ctx: &egui::Context, details: String) {
        let mut open = true;
        show_popout(
            ctx,
            "popout-device-details",
            "Device Details",
            [460.0, 320.0],
            false,
            &mut open,
            |ui| {
                ui.label(RichText::new(&details).monospace().size(12.0).color(MUTED));
            },
        );
        if !open {
            self.device_details = None;
        }
    }

    fn tick_gallery_queue(&mut self) {
        if self.gallery_queue.is_empty() || !self.status.connected() {
            return;
        }
        if self.last_gallery_send.elapsed() < Duration::from_millis(1100) {
            return;
        }
        if let Some(uri) = self.gallery_queue.pop_front() {
            self.last_gallery_send = Instant::now();
            self.gallery_status = format!("Requesting download ({} left)...", self.gallery_queue.len());
            self.cmd(Command::DownloadGalleryItem(uri));
        }
    }

    fn draw_toast(&self, ctx: &egui::Context) {
        if let Some(toast) = &self.toast {
            egui::Area::new(egui::Id::unique("toast"))
                .anchor(Align2::CENTER_BOTTOM, egui::vec2(0.0, -24.0))
                .interactable(false)
                .show(ctx, |ui| {
                    egui::Frame::new()
                        .fill(CARD)
                        .stroke(Stroke::new(1.0, ACCENT))
                        .corner_radius(egui::CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(16, 9))
                        .show(ui, |ui| {
                            ui.label(RichText::new(&toast.message).size(12.0).color(TEXT));
                        });
                });
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Tray actions and sharing changes also need to run while the dashboard is hidden.
        if self.first_frame {
            self.first_frame = false;
            if self.start_hidden {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }
        self.process_events(ctx);

        while let Ok(event) = tray_icon::menu::MenuEvent::receiver().try_recv() {
            match event.id.as_ref() {
                "show" => self.show_window(ctx),
                "sync" => {
                    self.cmd(Command::RequestSync);
                    self.toast("Sync requested");
                }
                "stop-remote-desktop" => {
                    self.hub.remote_desktop.disable();
                    self.toast("Remote Desktop is turned off.");
                }
                "quit" => {
                    self.hub.remote_desktop.stop();
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                _ => {}
            }
        }
        while let Ok(event) = tray_icon::TrayIconEvent::receiver().try_recv() {
            if let tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            } = event
            {
                self.show_window(ctx);
            }
        }

        let sharing = matches!(
            self.hub.remote_desktop.status(),
            DesktopStatus::Sharing { .. }
        );
        if sharing != self.desktop_sharing {
            if let Some(tray) = &self.tray {
                tray.set_menu(Some(Box::new(tray_menu())));
            }
            self.desktop_sharing = sharing;
        }

        let minimized = ctx.input(|i| i.viewport().minimized.unwrap_or(false));
        let hidden = self.start_hidden || !ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let animating = self.tab == Tab::Status
            || self.tab == Tab::Agent
            || self.toast.is_some()
            || crate::server::agent::is_running();
        let repaint = if minimized {
            Duration::from_millis(1000)
        } else if !hidden && animating {
            if self.tab == Tab::Agent && !crate::server::agent::is_running() {
                Duration::from_millis(33)
            } else {
                Duration::from_millis(16)
            }
        } else if !hidden {
            Duration::from_millis(150)
        } else {
            Duration::from_millis(500)
        };
        ctx.request_repaint_after(repaint);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.toast("DeviceLink is still running in the tray");
        }

        if let Some(toast) = &self.toast {
            if Instant::now() > toast.until {
                self.toast = None;
            }
        }

        self.tick_gallery_queue();
        if !self.status.connected() && self.tab == Tab::Android {
            self.tab = Tab::Status;
        }
        self.sync_telemetry();

        self.draw_tabs(ui);
        egui::CentralPanel::no_frame()
            .frame(
                egui::Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(20, 8)),
            )
            .show(ui, |ui| match self.tab {
                Tab::Status => status_tab::show(self, ui),
                Tab::Deck => deck_tab::show(self, ui),
                Tab::Agent => agent_tab::show(self, ui),
                Tab::Android => android_tab::show(self, ui),
            });

        self.draw_windows(&ctx);
        self.draw_toast(&ctx);
    }
}

fn tray_menu() -> tray_icon::menu::Menu {
    use tray_icon::menu::{Menu, MenuItem};
    let menu = Menu::new();
    let show = MenuItem::with_id("show", "Show Dashboard", true, None);
    let sync = MenuItem::with_id("sync", "Sync with Phone", true, None);
    let disable = MenuItem::with_id(
        "stop-remote-desktop",
        "Turn Off Remote Desktop",
        true,
        None,
    );
    let quit = MenuItem::with_id("quit", "Quit DeviceLink", true, None);
    let _ = menu.append(&show);
    let _ = menu.append(&sync);
    let _ = menu.append(&disable);
    let _ = menu.append(&quit);
    menu
}

fn create_tray() -> Option<tray_icon::TrayIcon> {
    let icon = image::load_from_memory(include_bytes!("../../assets/icon.png"))
        .ok()
        .and_then(|image| {
            let resized = image
                .resize(64, 64, image::imageops::FilterType::Lanczos3)
                .to_rgba8();
            let mut canvas = image::RgbaImage::new(64, 64);
            let x = (64_i64 - resized.width() as i64) / 2;
            let y = (64_i64 - resized.height() as i64) / 2;
            image::imageops::overlay(&mut canvas, &resized, x, y);
            tray_icon::Icon::from_rgba(canvas.into_raw(), 64, 64).ok()
        })?;

    tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu()))
        .with_tooltip("DeviceLink")
        .with_icon(icon)
        .build()
        .ok()
}

fn load_qr_texture(ctx: &egui::Context) -> Option<egui::TextureHandle> {
    let bytes = std::fs::read(qr_path()).ok()?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    let color = egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw());
    Some(ctx.load_texture("pairing-qr", color, egui::TextureOptions::LINEAR))
}

fn decode_base64_image(b64: &str) -> Option<egui::ColorImage> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b64).ok()?;
    let image = image::load_from_memory(&bytes).ok()?.to_rgba8();
    let size = [image.width() as usize, image.height() as usize];
    Some(egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()))
}

fn make_gradient_texture(
    ctx: &egui::Context,
    name: &str,
    primary: &str,
    secondary: &str,
) -> egui::TextureHandle {
    let start = hex_to_color(primary).unwrap_or(Color32::from_rgb(0x1A, 0x2A, 0x4A));
    let end = if secondary.is_empty() {
        blend(start, Color32::BLACK, 0.65)
    } else {
        hex_to_color(secondary).unwrap_or_else(|| blend(start, Color32::BLACK, 0.65))
    };
    let width = 244;
    let height = 420;
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let t = y as f32 / height as f32;
        let row = blend(start, end, t);
        for _ in 0..width {
            rgba.extend_from_slice(&[row.r(), row.g(), row.b(), 255]);
        }
    }
    let image = egui::ColorImage::from_rgba_unmultiplied([width, height], &rgba);
    ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
}

pub fn now_hms() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let secs = now % 86_400;
    format!("{:02}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60)
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn shortcut_color(kind: &str) -> Color32 {
    match kind {
        "app" => ACCENT,
        "steam" => ORANGE,
        _ => GREEN,
    }
}

pub fn initial(text: &str) -> String {
    let parts: Vec<&str> = text.split_whitespace().collect();
    if parts.len() >= 2 {
        format!(
            "{}{}",
            parts[0].chars().next().unwrap_or('?'),
            parts[1].chars().next().unwrap_or('?')
        )
        .to_uppercase()
    } else {
        text.chars().take(2).collect::<String>().to_uppercase()
    }
}
