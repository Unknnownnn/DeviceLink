use eframe::egui::{self, Align, Layout, RichText, Sense, Vec2};

use crate::state::Command;
use crate::ui::theme::*;
use crate::ui::{format_bytes, App};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        ui.label(heading("DeviceLink Server"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(
                RichText::new(format!("v{}", devicelink_core::VERSION))
                    .size(11.0)
                    .color(DIM),
            );
        });
    });

    ui.horizontal(|ui| {
        ui.label(subtitle(if app.status.connected() {
            "Secure end-to-end encrypted link is active."
        } else {
            "Open the Android app to connect."
        }));
        if ui
            .add(
                egui::Button::new(RichText::new("IP").size(10.0).color(MUTED))
                    .fill(egui::Color32::TRANSPARENT)
                    .corner_radius(egui::CornerRadius::same(4)),
            )
            .on_hover_text("Show IP address and port")
            .clicked()
        {
            app.show_ip = !app.show_ip;
        }
        if ui
            .add(
                egui::Button::new(RichText::new("Details").size(10.0).color(MUTED))
                    .fill(egui::Color32::TRANSPARENT)
                    .corner_radius(egui::CornerRadius::same(4)),
            )
            .clicked()
        {
            app.device_details = Some(device_details(app));
        }
    });

    if app.show_ip {
        ui.label(
            RichText::new(format!(
                "IP: {}   Port: 47200   Fingerprint: {}",
                devicelink_core::paths::local_ip(),
                app.hub.identity.fingerprint()
            ))
            .size(10.0)
            .monospace()
            .color(CYAN),
        );
    }

    if let Some(update) = &app.update {
        let mut install = false;
        let mut dismiss = false;
        egui::Frame::new()
            .fill(ACCENT_DARK)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Update available: {}", update.version))
                            .size(12.0)
                            .strong()
                            .color(TEXT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(ghost_button("Dismiss")).clicked() {
                            dismiss = true;
                        }
                        if ui.add(green_button("Download & Install")).clicked() {
                            install = true;
                        }
                    });
                });
            });
        if install {
            app.cmd(Command::InstallUpdate(update.url.clone()));
        }
        if dismiss {
            app.update = None;
        }
    }

    let extra_rows = if app.progress.is_some() { 82.0 } else { 0.0 }
        + if app.update.is_some() { 48.0 } else { 0.0 };
    let height = (ui.available_height() - (118.0 + extra_rows)).max(120.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let center = rect.center();
    let time = ui.input(|i| i.time);
    let orb_radius = (height * 0.42).clamp(62.0, 105.0);
    if app.status.connected() {
        draw_connected(ui, center, orb_radius, time);
    } else {
        draw_pulse(ui, center, orb_radius - 5.0, time, YELLOW);
    }

    ui.add_space(4.0);
    ui.vertical_centered(|ui| {
        egui::Frame::new()
            .fill(CARD)
            .corner_radius(egui::CornerRadius::same(10))
            .inner_margin(egui::Margin::symmetric(14, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let color = if app.status.connected() { GREEN } else { YELLOW };
                    paint_dot(ui, 10.0, color);
                    ui.label(
                        RichText::new(status_text(app))
                            .size(12.0)
                            .strong()
                            .color(TEXT),
                    );
                });
            });
    });

    if let Some(progress) = &app.progress {
        ui.add_space(6.0);
        let fraction = if progress.total == 0 {
            0.0
        } else {
            (progress.done as f32 / progress.total as f32).clamp(0.0, 1.0)
        };
        egui::Frame::new()
            .fill(egui::Color32::TRANSPARENT)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} {}  ({})",
                            if progress.direction == "send" {
                                "Sending"
                            } else {
                                "Receiving"
                            },
                            progress.name,
                            format_bytes(progress.done)
                        ))
                        .size(11.0)
                        .strong()
                        .color(TEXT),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{:.0}%",
                                fraction * 100.0
                            ))
                            .size(11.0)
                            .color(MUTED),
                        );
                    });
                });
                ui.add(
                    egui::ProgressBar::new(fraction)
                        .desired_width(ui.available_width())
                        .desired_height(10.0)
                        .fill(if progress.direction == "send" { ACCENT } else { GREEN }),
                );
                if ui.add(ghost_button("Open Downloads Folder")).clicked() {
                    let _ = open::that(devicelink_core::paths::downloads_dir());
                }
            });
    }

    let remaining = (ui.available_height() - 40.0).max(6.0);
    ui.add_space(remaining);
    ui.horizontal_wrapped(|ui| {
        if ui.add(primary_button("Show Pairing QR Code")).clicked() {
            if app.qr_texture.is_none() {
                app.cmd(Command::RefreshQr);
            }
            app.show_qr = true;
        }
        let send = ui.add_enabled(
            app.status.connected(),
            primary_button("Send File to Device"),
        );
        if send.clicked() {
            if let Some(path) = rfd::FileDialog::new().pick_file() {
                app.cmd(Command::SendFile(path));
            }
        }
        if ui.add(primary_button("Show System Logs")).clicked() {
            app.show_logs = true;
        }
        #[cfg(windows)]
        super::remote_desktop::show_actions(app, ui);

        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(ghost_button("Refresh QR")).clicked() {
                app.cmd(Command::RefreshQr);
            }
        });
    });
}

fn status_text(app: &App) -> String {
    if !app.status.ws_peers.is_empty() {
        format!(
            "Connected via Wi-Fi | {} | {}",
            app.status.device_name,
            app.status.ws_peers.join(", ")
        )
    } else if let Some(udp) = &app.status.udp_peer {
        format!("Connected via UDP hole punch | {} | {}", app.status.device_name, udp)
    } else if app.status.cloud_active {
        format!("Connected via Cloud Relay | {}", app.status.device_name)
    } else {
        "Waiting for Android connection".to_string()
    }
}

fn device_details(app: &App) -> String {
    let mut details = String::new();
    details.push_str(&format!("Device: {}\n", app.status.device_name));
    details.push_str(&format!("Hostname: {}\n", devicelink_core::paths::hostname()));
    details.push_str(&format!("LAN IP: {}\n", devicelink_core::paths::local_ip()));
    details.push_str(&format!("WebSocket port: 47200\n"));
    details.push_str(&format!("Fingerprint:\n{}\n\n", app.hub.identity.fingerprint()));
    details.push_str(&format!(
        "WebSocket peers: {}\n",
        if app.status.ws_peers.is_empty() {
            "none".to_string()
        } else {
            app.status.ws_peers.join(", ")
        }
    ));
    details.push_str(&format!(
        "UDP peer: {}\n",
        app.status.udp_peer.as_deref().unwrap_or("none")
    ));
    details.push_str(&format!(
        "Cloud relay: {}\n",
        if app.status.cloud_active { "active" } else { "idle" }
    ));
    details.push_str(&format!(
        "Data folder: {}",
        devicelink_core::paths::data_dir().display()
    ));
    details
}
