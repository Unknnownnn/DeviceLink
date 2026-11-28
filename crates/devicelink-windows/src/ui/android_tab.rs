use std::time::{SystemTime, UNIX_EPOCH};

use eframe::egui::{
    self, Align, Color32, Layout, Rect, RichText, ScrollArea, Stroke, StrokeKind, Vec2,
};
use serde_json::json;

use crate::state::Command;
use crate::ui::theme::*;
use crate::ui::{format_bytes, App, GalleryItem, NotifView};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let available = ui.available_size();
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(340.0, available.y),
            Layout::top_down(Align::Min),
            |ui| {
                phone_mockup(app, ui);
            },
        );
        ui.add_space(10.0);
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), available.y),
            Layout::top_down(Align::Min),
            |ui| {
                status_panel(app, ui);
            },
        );
    });
}

fn phone_mockup(app: &mut App, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, CARD))
        .corner_radius(egui::CornerRadius::same(16))
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(312.0);
            ui.set_height(ui.available_height() - 2.0);
            ui.vertical_centered(|ui| {
                ui.label(heading("Android"));
                ui.label(small("Live phone mirror"));
            });
            ui.add_space(6.0);

            let frame_size = Vec2::new(268.0, 452.0);
            let (frame_rect, _) = ui.allocate_exact_size(frame_size, egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(
                frame_rect,
                egui::CornerRadius::same(24),
                Color32::from_rgb(0x1E, 0x29, 0x3B),
            );
            painter.rect_stroke(
                frame_rect,
                egui::CornerRadius::same(24),
                Stroke::new(1.0, CARD_HOVER),
                StrokeKind::Inside,
            );
            let screen = Rect::from_center_size(
                frame_rect.center(),
                Vec2::new(244.0, 420.0),
            );
            paint_wallpaper(app, ui, screen);

            // Status bar
            let status = app.status.clone();
            let time = local_hhmm();
            painter.text(
                screen.left_top() + egui::vec2(14.0, 12.0),
                egui::Align2::LEFT_TOP,
                &time,
                egui::FontId::proportional(11.0),
                Color32::WHITE,
            );
            let battery = format!("{}%{}", app.phone.battery, if app.phone.charging { " (Charging)" } else { "" });
            painter.text(
                screen.right_top() + egui::vec2(-14.0, 12.0),
                egui::Align2::RIGHT_TOP,
                battery,
                egui::FontId::proportional(10.0),
                Color32::WHITE,
            );
            painter.text(
                screen.center_top() + egui::vec2(0.0, 34.0),
                egui::Align2::CENTER_TOP,
                format!(
                    "{}  ·  {}",
                    if status.connected() { "Connected" } else { "Offline" },
                    status.device_name
                ),
                egui::FontId::proportional(9.0),
                Color32::from_white_alpha(170),
            );

            // Home-screen app grid (2 columns, up to 10 apps)
            let mut launch: Option<String> = None;
            let grid_top = screen.top() + 62.0;
            let cell_w = 112.0;
            let cell_h = 68.0;
            for index in 0..10 {
                let col = index % 2;
                let row = index / 2;
                let cell = Rect::from_min_size(
                    egui::pos2(
                        screen.left() + 10.0 + col as f32 * (cell_w + 4.0),
                        grid_top + row as f32 * (cell_h + 4.0),
                    ),
                    Vec2::new(cell_w, cell_h),
                );
                let Some(deck_app) = app.desktop_deck.get(index) else {
                    continue;
                };
                let response = ui.interact(
                    cell,
                    egui::Id::unique(("phone-deck", index)),
                    egui::Sense::click(),
                );
                if response.hovered() {
                    ui.painter().rect_filled(
                        cell,
                        egui::CornerRadius::same(12),
                        Color32::from_white_alpha(22),
                    );
                }
                let icon_rect = Rect::from_center_size(
                    egui::pos2(cell.center().x, cell.top() + 24.0),
                    Vec2::new(36.0, 36.0),
                );
                if let Some(texture) = &deck_app.icon {
                    ui.painter().image(
                        texture.id(),
                        icon_rect,
                        Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );
                } else {
                    ui.painter().circle_filled(
                        icon_rect.center(),
                        18.0,
                        Color32::from_white_alpha(45),
                    );
                    ui.painter().text(
                        icon_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::ui::initial(&deck_app.label),
                        egui::FontId::proportional(12.0),
                        Color32::WHITE,
                    );
                }
                ui.painter().text(
                    egui::pos2(cell.center().x, cell.bottom() - 16.0),
                    egui::Align2::CENTER_CENTER,
                    truncate(&deck_app.label, 14),
                    egui::FontId::proportional(9.0),
                    Color32::WHITE,
                );
                if response.clicked() {
                    launch = Some(deck_app.package.clone());
                }
            }

            if app.desktop_deck.is_empty() {
                ui.painter().text(
                    screen.center() + egui::vec2(0.0, 20.0),
                    egui::Align2::CENTER_CENTER,
                    "No desktop deck apps synced",
                    egui::FontId::proportional(10.0),
                    Color32::from_white_alpha(170),
                );
            }

            // Page dots + dock
            for i in 0..3 {
                let pos = screen.center_bottom() + egui::vec2((i as f32 - 1.0) * 12.0, -24.0);
                ui.painter().circle_filled(
                    pos,
                    if i == 0 { 3.0 } else { 2.0 },
                    Color32::from_white_alpha(if i == 0 { 230 } else { 120 }),
                );
            }

            if let Some(package) = launch {
                if !package.is_empty() {
                    app.cmd(Command::AndroidAction(
                        json!({"action": "launch_app", "package": package}),
                    ));
                    app.toast("Launch request sent to the phone");
                }
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(ghost_button("Refresh Deck")).clicked() {
                    app.cmd(Command::RequestSync);
                }
                if ui.add(ghost_button("Wallpaper")).clicked() {
                    app.cmd(Command::RequestPhoneStatus);
                }
            });
        });
}

fn paint_wallpaper(app: &App, ui: &egui::Ui, rect: Rect) {
    let painter = ui.painter();
    if let Some(texture) = &app.phone.wallpaper {
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    } else {
        let start = hex_to_color(&app.phone.primary)
            .unwrap_or(Color32::from_rgb(0x0F, 0x17, 0x2A));
        let end = hex_to_color(&app.phone.secondary).unwrap_or_else(|| {
            Color32::from_rgb(0x2D, 0x0F, 0x46)
        });
        let bands = 28;
        for i in 0..bands {
            let t = i as f32 / (bands - 1) as f32;
            let band = Rect::from_min_max(
                egui::pos2(rect.left(), rect.top() + rect.height() * t),
                egui::pos2(
                    rect.right(),
                    rect.top() + rect.height() * (t + 1.0 / bands as f32) + 1.0,
                ),
            );
            painter.rect_filled(band, egui::CornerRadius::ZERO, blend(start, end, t));
        }
    }
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(18),
        Stroke::new(1.0, Color32::from_white_alpha(40)),
        StrokeKind::Inside,
    );
}

fn status_panel(app: &mut App, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, CARD))
        .corner_radius(egui::CornerRadius::same(16))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_height(ui.available_height() - 2.0);
            ui.horizontal(|ui| {
                ui.label(heading("System Status"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(ghost_button("Refresh")).clicked() {
                        app.cmd(Command::RequestPhoneStatus);
                        app.cmd(Command::RequestSync);
                    }
                    pill(
                        ui,
                        if app.status.connected() { "Online" } else { "Waiting" },
                        if app.status.connected() { GREEN } else { YELLOW },
                    );
                });
            });

            battery_card(app, ui);
            ui.add_space(8.0);
            toggle_cards(app, ui);
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.label(RichText::new("Notifications").size(13.0).strong().color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(ghost_button("Refresh")).clicked() {
                        app.cmd(Command::Send {
                            msg_type: "request_notifications".to_string(),
                            payload: json!({}),
                        });
                    }
                });
            });
            ui.add_space(4.0);

            let list_height = (ui.available_height() - 54.0).max(120.0);
            egui::Frame::new()
                .fill(TAB_BG)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_height(list_height);
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if let Some(error) = &app.notification_error {
                                ui.add_space(16.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(notification_error_text(error))
                                            .size(11.0)
                                            .color(RED),
                                    );
                                    if ui.add(ghost_button("Open Notification Settings")).clicked() {
                                        app.cmd(Command::AndroidAction(
                                            json!({"action": "open_notification_settings"}),
                                        ));
                                    }
                                });
                                ui.add_space(16.0);
                            } else if app.notifications.is_empty() {
                                ui.add_space(40.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(small("No active notifications"));
                                });
                            } else {
                                let mut dismiss: Option<String> = None;
                                for notif in &app.notifications {
                                    notification_card(ui, notif, &mut dismiss);
                                }
                                if let Some(id) = dismiss {
                                    app.cmd(Command::DismissNotification(id));
                                }
                            }
                        });
                });

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [ui.available_width() / 2.0 - 4.0, 34.0],
                        primary_button("Messages (SMS)"),
                    )
                    .clicked()
                {
                    app.show_sms = true;
                    app.cmd(Command::StartSmsSync);
                }
                if ui
                    .add_sized(
                        [ui.available_width(), 34.0],
                        primary_button("Photo Gallery"),
                    )
                    .clicked()
                {
                    if app.gallery_status.starts_with("Gallery not loaded") {
                        query_gallery(app, 0, false);
                    }
                    app.show_gallery = true;
                }
            });
        });
}

fn battery_card(app: &App, ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(CARD)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(34.0, 34.0), egui::Sense::hover());
                let bat_color = if app.phone.charging { GREEN } else { CYAN };
                ui.painter().circle_filled(
                    rect.center(),
                    17.0,
                    bat_color.gamma_multiply(0.18),
                );
                let body = Rect::from_center_size(
                    rect.center() - egui::vec2(1.0, 0.0),
                    Vec2::new(16.0, 10.0),
                );
                ui.painter().rect_stroke(
                    body,
                    egui::CornerRadius::same(2),
                    Stroke::new(1.5, bat_color),
                    StrokeKind::Inside,
                );
                let nub = Rect::from_min_size(
                    egui::pos2(body.right(), body.center().y - 2.5),
                    Vec2::new(2.5, 5.0),
                );
                ui.painter()
                    .rect_filled(nub, egui::CornerRadius::same(1), bat_color);
                let pct = (app.phone.battery.clamp(0, 100) as f32) / 100.0;
                let inner_max_w = (body.width() - 5.0).max(0.0);
                let fill_rect = Rect::from_min_size(
                    body.left_top() + egui::vec2(2.5, 2.5),
                    Vec2::new((inner_max_w * pct).max(1.5), body.height() - 5.0),
                );
                ui.painter()
                    .rect_filled(fill_rect, egui::CornerRadius::same(1), bat_color);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(format!("{}%", app.phone.battery))
                            .size(19.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.label(small(if app.phone.charging {
                        "Charging"
                    } else {
                        "Discharging"
                    }));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add(
                        egui::ProgressBar::new((app.phone.battery.clamp(0, 100) as f32) / 100.0)
                            .desired_width(170.0)
                            .desired_height(9.0)
                            .fill(if app.phone.battery <= 20 {
                                RED
                            } else if app.phone.charging {
                                GREEN
                            } else {
                                CYAN
                            }),
                    );
                });
            });
        });
}

fn toggle_cards(app: &mut App, ui: &mut egui::Ui) {
    let gap = 6.0;
    let width = (ui.available_width() - gap * 3.0) / 4.0;
    let mut action: Option<serde_json::Value> = None;
    ui.horizontal(|ui| {
        let ringer_active = app.phone.ringer != "normal";
        if toggle_card(
            ui,
            "RNG",
            &format!("Ringer: {}", capitalize(&app.phone.ringer)),
            width,
            ringer_active,
            if ringer_active { ORANGE } else { GREEN },
        ) {
            let next = match app.phone.ringer.as_str() {
                "normal" => "silent",
                "silent" => "vibrate",
                _ => "normal",
            };
            app.phone.ringer = next.to_string();
            action = Some(json!({"action": "set_ringer_mode", "mode": next}));
        }
        ui.add_space(gap);
        if toggle_card(
            ui,
            "VIB",
            &format!("Vibrate: {}", if app.phone.vibrate { "On" } else { "Off" }),
            width,
            app.phone.vibrate,
            YELLOW,
        ) {
            app.phone.vibrate = !app.phone.vibrate;
            action = Some(json!({"action": "set_vibrate", "state": app.phone.vibrate}));
        }
        ui.add_space(gap);
        if toggle_card(
            ui,
            "DND",
            &format!("DND: {}", if app.phone.dnd { "On" } else { "Off" }),
            width,
            app.phone.dnd,
            PURPLE,
        ) {
            app.phone.dnd = !app.phone.dnd;
            action = Some(json!({"action": "set_dnd", "state": app.phone.dnd}));
        }
        ui.add_space(gap);
        if toggle_card(
            ui,
            "AIR",
            &format!(
                "Airplane: {}",
                if app.phone.airplane { "On" } else { "Off" }
            ),
            width,
            app.phone.airplane,
            CYAN,
        ) {
            action = Some(json!({"action": "set_airplane_mode"}));
        }
    });
    if let Some(action) = action {
        app.cmd(Command::AndroidAction(action));
    }
}

fn toggle_card(
    ui: &mut egui::Ui,
    icon: &str,
    label: &str,
    width: f32,
    active: bool,
    color: Color32,
) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 76.0), egui::Sense::click());
    let painter = ui.painter();
    let fill = if active {
        color.gamma_multiply(0.18)
    } else {
        CARD
    };
    painter.rect_filled(rect, egui::CornerRadius::same(10), fill);
    painter.rect_stroke(
        rect,
        egui::CornerRadius::same(10),
        Stroke::new(1.0, if active { color } else { CARD }),
        StrokeKind::Inside,
    );
    let icon_color = if active { color } else { MUTED };
    let pill_rect = Rect::from_center_size(
        egui::pos2(rect.center().x, rect.top() + 24.0),
        Vec2::new(40.0, 22.0),
    );
    painter.rect_filled(
        pill_rect,
        egui::CornerRadius::same(6),
        icon_color.gamma_multiply(0.16),
    );
    painter.rect_stroke(
        pill_rect,
        egui::CornerRadius::same(6),
        Stroke::new(1.0, icon_color.gamma_multiply(0.55)),
        StrokeKind::Inside,
    );
    painter.text(
        pill_rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        egui::FontId::proportional(10.5),
        icon_color,
    );
    painter.text(
        egui::pos2(rect.center().x, rect.bottom() - 18.0),
        egui::Align2::CENTER_CENTER,
        truncate(label, 16),
        egui::FontId::proportional(9.5),
        if active { color } else { MUTED },
    );
    response.clicked()
}

fn notification_card(ui: &mut egui::Ui, notif: &NotifView, dismiss: &mut Option<String>) {
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, CARD))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(&notif.package)
                                .size(9.0)
                                .strong()
                                .color(CYAN),
                        );
                        ui.label(
                            RichText::new(&notif.title)
                                .size(11.0)
                                .strong()
                                .color(TEXT),
                        );
                    });
                    if !notif.text.is_empty() {
                        ui.label(RichText::new(&notif.text).size(10.0).color(MUTED));
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if notif.clearable
                        && ui
                            .add(
                                egui::Button::new(RichText::new("x").size(10.0).color(MUTED))
                                    .fill(egui::Color32::TRANSPARENT),
                            )
                            .on_hover_text("Dismiss notification")
                            .clicked()
                    {
                        *dismiss = Some(notif.id.clone());
                    }
                });
            });
        });
    ui.add_space(5.0);
}

fn notification_error_text(error: &str) -> &'static str {
    match error {
        "permission_denied" => {
            "Notification Access Restricted.\nPlease enable Notification Access in Android settings.\n\n(If blocked, go to Phone Settings -> Apps -> DeviceLink -> tap ... -> 'Allow restricted settings')"
        }
        "listener_not_bound" => {
            "Notification listener is not bound.\nOpen the DeviceLink Android app and re-enable notification access."
        }
        _ => "Notifications are unavailable on the phone.",
    }
}

pub fn show_gallery(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_gallery;
    let mut request_refresh = false;
    let mut request_more = false;
    let mut request_all = false;
    let mut open_downloads = false;
    let mut download: Option<String> = None;
    let mut delete: Option<String> = None;

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("android_gallery_viewport"),
        egui::ViewportBuilder::default()
            .with_title("Android Photo & Video Gallery")
            .with_inner_size([1020.0, 680.0])
            .with_min_inner_size([720.0, 480.0])
            .with_resizable(true),
        |vp_ctx, _class| {
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                open = false;
            }

            egui::Panel::left("gallery_sidebar")
                .exact_size(220.0)
                .resizable(false)
                .frame(egui::Frame::new().fill(PANEL).inner_margin(egui::Margin::same(12)))
                .show(vp_ctx, |ui| {
                    ui.label(RichText::new("Filters").size(13.0).strong().color(TEXT));
                    ui.add_space(6.0);
                    ui.checkbox(&mut app.gallery_photos, "Include Photos");
                    ui.checkbox(&mut app.gallery_videos, "Include Videos");
                    ui.add_space(8.0);
                    ui.label(small("Sort By"));
                    ui.horizontal(|ui| {
                        for (label, value) in [("Date", "date"), ("Size", "size")] {
                            let selected = app.gallery_sort_by == value;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label).size(11.0).color(if selected {
                                            TEXT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .fill(if selected { ACCENT_DARK } else { CARD }),
                                )
                                .clicked()
                            {
                                app.gallery_sort_by = value.to_string();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(small("Sort Order"));
                    ui.horizontal(|ui| {
                        for (label, value) in [("Latest", "DESC"), ("Oldest", "ASC")] {
                            let selected = app.gallery_sort_order == value;
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(label).size(11.0).color(if selected {
                                            TEXT
                                        } else {
                                            MUTED
                                        }),
                                    )
                                    .fill(if selected { ACCENT_DARK } else { CARD }),
                                )
                                .clicked()
                            {
                                app.gallery_sort_order = value.to_string();
                            }
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(small(format!(
                        "Items to Load Next: {}",
                        app.gallery_limit
                    )));
                    ui.add(egui::Slider::new(&mut app.gallery_limit, 5..=100).step_by(5.0));
                    ui.add_space(10.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            primary_button("Refresh / Load Recent"),
                        )
                        .clicked()
                    {
                        request_refresh = true;
                    }
                    ui.add_space(4.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            green_button("Download Entire Gallery"),
                        )
                        .clicked()
                    {
                        request_all = true;
                    }
                    ui.add_space(4.0);
                    if ui
                        .add_sized(
                            [ui.available_width(), 30.0],
                            ghost_button("Load Next Items"),
                        )
                        .clicked()
                    {
                        request_more = true;
                    }
                    ui.add_space(8.0);
                    ui.label(small(&app.gallery_status));
                    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                        if ui
                            .add_sized(
                                [ui.available_width(), 30.0],
                                ghost_button("Open Downloads Folder"),
                            )
                            .clicked()
                        {
                            open_downloads = true;
                        }
                    });
                });

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::same(12)))
                .show(vp_ctx, |ui| {
                    let is_loading = app.gallery_status.to_ascii_lowercase().contains("loading")
                        || app.gallery_status.to_ascii_lowercase().contains("downloading");
                    if is_loading {
                        let t = (ui.input(|i| i.time) * 0.75) % 1.0;
                        ui.horizontal(|ui| {
                            ui.label(small(&app.gallery_status));
                        });
                        ui.add(
                            egui::ProgressBar::new(t as f32)
                                .desired_width(ui.available_width())
                                .desired_height(6.0)
                                .animate(true)
                                .fill(ACCENT),
                        );
                        ui.add_space(8.0);
                    }

                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if app.gallery.is_empty() {
                                ui.add_space(100.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(small(if is_loading {
                                        "Syncing thumbnails from your phone..."
                                    } else {
                                        "No gallery items loaded."
                                    }));
                                    if !is_loading {
                                        ui.label(small(
                                            "Tap “Refresh / Load Recent” to pull thumbnails from the phone.",
                                        ));
                                    }
                                });
                                return;
                            }
                            let avail = (ui.available_width() - 8.0).max(260.0);
                            let spacing = 10.0;
                            let columns = if avail >= 740.0 {
                                4
                            } else if avail >= 480.0 {
                                3
                            } else {
                                2
                            };
                            let card_width = ((avail - (columns - 1) as f32 * spacing)
                                / columns as f32)
                                .floor()
                                .max(130.0);
                            let card_height = (card_width * 0.68 + 86.0).round();

                            for row in app.gallery.chunks(columns) {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    for (idx, item) in row.iter().enumerate() {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(card_width, card_height),
                                            Layout::top_down(Align::Min),
                                            |ui| {
                                                gallery_card(
                                                    ui,
                                                    item,
                                                    card_width,
                                                    &mut download,
                                                    &mut delete,
                                                );
                                            },
                                        );
                                        if idx + 1 < row.len() {
                                            ui.add_space(spacing);
                                        }
                                    }
                                });
                                ui.add_space(spacing);
                            }
                        });
                });
        },
    );

    if open_downloads {
        app.cmd(Command::OpenDownloads);
    }
    if request_refresh {
        app.gallery.clear();
        app.gallery_offset = 0;
        query_gallery(app, 0, false);
    }
    if request_more {
        let offset = app.gallery_offset;
        query_gallery(app, offset, false);
    }
    if request_all {
        app.gallery_queue.clear();
        query_gallery(app, 0, true);
    }
    if let Some(uri) = download {
        app.cmd(Command::DownloadGalleryItem(uri));
        app.toast("Download requested");
    }
    if let Some(uri) = delete {
        app.cmd(Command::DeleteGalleryItem(uri));
        app.toast("Delete requested");
    }
    app.show_gallery = open;
}

fn gallery_card(
    ui: &mut egui::Ui,
    item: &GalleryItem,
    card_width: f32,
    download: &mut Option<String>,
    delete: &mut Option<String>,
) {
    let thumb_w = (card_width - 14.0).max(100.0);
    let thumb_h = (thumb_w * 0.68).round();
    egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, CARD))
        .corner_radius(egui::CornerRadius::same(9))
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_width(thumb_w);
            ui.set_max_width(thumb_w);
            if let Some(texture) = &item.thumb {
                ui.add_sized(
                    Vec2::new(thumb_w, thumb_h),
                    egui::Image::new(texture)
                        .fit_to_exact_size(Vec2::new(thumb_w, thumb_h))
                        .corner_radius(egui::CornerRadius::same(6)),
                );
            } else {
                let (rect, _) =
                    ui.allocate_exact_size(Vec2::new(thumb_w, thumb_h), egui::Sense::hover());
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(6), CARD);
                ui.painter().text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    if item.media_type.contains("video") {
                        "VIDEO"
                    } else {
                        "IMAGE"
                    },
                    egui::FontId::proportional(11.0),
                    DIM,
                );
            }
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(truncate(&item.name, 18))
                        .size(10.0)
                        .strong()
                        .color(TEXT),
                )
                .truncate(),
            );
            ui.label(RichText::new(format_bytes(item.size)).size(9.0).color(DIM));
            ui.add_space(4.0);
            let btn_w = ((thumb_w - 6.0) * 0.5).floor().max(40.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui
                    .add_sized(
                        [btn_w, 24.0],
                        egui::Button::new(RichText::new("Save").size(10.0).color(TEXT))
                            .fill(ACCENT_DARK)
                            .corner_radius(egui::CornerRadius::same(5)),
                    )
                    .clicked()
                {
                    *download = Some(item.uri.clone());
                }
                if ui
                    .add_sized(
                        [btn_w, 24.0],
                        egui::Button::new(RichText::new("Delete").size(10.0).color(TEXT))
                            .fill(RED_DARK)
                            .corner_radius(egui::CornerRadius::same(5)),
                    )
                    .clicked()
                {
                    *delete = Some(item.uri.clone());
                }
            });
        });
}

pub fn show_sms(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_sms;
    let mut refresh = false;

    ctx.show_viewport_immediate(
        egui::ViewportId::from_hash_of("android_sms_viewport"),
        egui::ViewportBuilder::default()
            .with_title("Phone Messages (SMS)")
            .with_inner_size([620.0, 520.0])
            .with_min_inner_size([440.0, 360.0])
            .with_resizable(true),
        |vp_ctx, _class| {
            if vp_ctx.input(|i| i.viewport().close_requested()) {
                open = false;
            }

            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin::same(14)))
                .show(vp_ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(heading("Phone Messages"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(ghost_button("Refresh")).clicked() {
                                refresh = true;
                            }
                        });
                    });
                    ui.label(subtitle("SMS messages synced from the Android device."));
                    ui.separator();
                    ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if let Some(error) = &app.sms_error {
                                ui.add_space(40.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(
                                        RichText::new(if error == "permission_denied" {
                                            "Permission Restricted.\nPlease grant SMS permission on the Android app."
                                        } else {
                                            "SMS sync failed."
                                        })
                                        .size(12.0)
                                        .strong()
                                        .color(RED),
                                    );
                                });
                            } else if app.sms.is_empty() {
                                ui.add_space(40.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(small("No SMS messages found."));
                                });
                            } else {
                                for message in &app.sms {
                                    egui::Frame::new()
                                        .fill(TAB_BG)
                                        .corner_radius(egui::CornerRadius::same(9))
                                        .inner_margin(egui::Margin::symmetric(12, 8))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    RichText::new(&message.sender)
                                                        .size(12.0)
                                                        .strong()
                                                        .color(if message.read { TEXT } else { CYAN }),
                                                );
                                                if !message.read {
                                                    badge(ui, "NEW", GREEN);
                                                }
                                                ui.with_layout(
                                                    Layout::right_to_left(Align::Center),
                                                    |ui| {
                                                        ui.label(
                                                            RichText::new(format_timestamp(
                                                                message.date,
                                                            ))
                                                            .size(9.0)
                                                            .color(DIM),
                                                        );
                                                    },
                                                );
                                            });
                                            ui.label(
                                                RichText::new(&message.body)
                                                    .size(11.0)
                                                    .color(MUTED),
                                            );
                                        });
                                    ui.add_space(6.0);
                                }
                            }
                        });
                });
        },
    );

    if refresh {
        app.cmd(Command::StartSmsSync);
    }
    if !open && app.show_sms {
        app.cmd(Command::StopSmsSync);
    }
    app.show_sms = open;
}

fn query_gallery(app: &mut App, offset: usize, exclude_thumbnails: bool) {
    let limit = if exclude_thumbnails {
        10_000
    } else {
        app.gallery_limit
    };
    let payload = json!({
        "offset": offset,
        "limit": limit,
        "include_images": app.gallery_photos,
        "include_videos": app.gallery_videos,
        "sort_by": app.gallery_sort_by,
        "sort_order": app.gallery_sort_order,
        "exclude_thumbnails": exclude_thumbnails,
    });
    app.gallery_status = if exclude_thumbnails {
        "Retrieving gallery file list from Android...".to_string()
    } else if offset == 0 {
        "Requesting recent photos/videos from Android...".to_string()
    } else {
        format!("Requesting more items (offset {})...", offset)
    };
    app.cmd(Command::QueryGallery(payload));
}

fn truncate(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        text.to_string()
    } else {
        let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

fn local_hhmm() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    // The phone mockup is cosmetic; use local system time via the environment
    // offset when available, otherwise UTC.
    let offset = std::env::var("DEVICELINK_UTC_OFFSET")
        .ok()
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    let total = secs as i64 + offset;
    let day = total.rem_euclid(86_400);
    format!("{:02}:{:02}", day / 3600, (day % 3600) / 60)
}

fn format_timestamp(ms: u64) -> String {
    if ms == 0 {
        return String::new();
    }
    let total_secs = (ms / 1000) as i64;
    let days = total_secs.div_euclid(86_400);
    let day_secs = total_secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        year,
        month,
        day,
        day_secs / 3600,
        (day_secs % 3600) / 60
    )
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}
