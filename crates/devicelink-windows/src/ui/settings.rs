use eframe::egui::{self, Align, Layout, RichText, ScrollArea};

use devicelink_core::VERSION;

use crate::state::Command;
use crate::ui::theme::*;
use crate::ui::App;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE: &str = "DeviceLink";

#[cfg(windows)]
fn run_reg(args: &[&str]) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(not(windows))]
fn run_reg(_args: &[&str]) -> bool {
    false
}

pub fn startup_enabled() -> bool {
    run_reg(&["query", RUN_KEY, "/v", RUN_VALUE])
}

pub fn set_startup(enabled: bool, minimized: bool) {
    if enabled {
        let exe = std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "devicelink.exe".to_string());
        let value = if minimized {
            format!("\"{}\" --minimized", exe)
        } else {
            format!("\"{}\"", exe)
        };
        let _ = run_reg(&[
            "add",
            RUN_KEY,
            "/v",
            RUN_VALUE,
            "/t",
            "REG_SZ",
            "/d",
            &value,
            "/f",
        ]);
    } else {
        let _ = run_reg(&["delete", RUN_KEY, "/v", RUN_VALUE, "/f"]);
    }
}

pub fn show_settings(app: &mut App, ctx: &egui::Context) {
    let mut open = app.show_settings;
    let mut save = false;
    let mut cancel = false;
    let mut check_updates = false;
    let mut install = false;

    let show_key_id = egui::Id::unique("settings-show-key");
    let mut show_key = ctx.data(|d| d.get_temp::<bool>(show_key_id).unwrap_or(false));

    crate::ui::show_popout(
        ctx,
        "popout-settings",
        "Preferences & API Settings",
        [520.0, 620.0],
        false,
        &mut open,
        |ui| {
            ui.set_width(480.0);
            ui.label(
                RichText::new("Preferences & API Config")
                    .size(16.0)
                    .strong()
                    .color(TEXT),
            );
            ui.add_space(6.0);

            egui::Frame::new()
                .fill(TAB_BG)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .max_height(470.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.set_width(440.0);
                            ui.label(RichText::new("OpenRouter API Key:").size(12.0).strong().color(TEXT));
                            ui.horizontal(|ui| {
                                let edit = egui::TextEdit::singleline(&mut app.settings_form.api_key)
                                    .hint_text("sk-or-v1-...")
                                    .password(!show_key)
                                    .desired_width(380.0);
                                ui.add(edit);
                                if ui
                                    .add(ghost_button(if show_key { "Hide" } else { "Show" }))
                                    .clicked()
                                {
                                    show_key = !show_key;
                                }
                            });
                            ui.add_space(8.0);

                            ui.label(RichText::new("OpenRouter Model Name:").size(12.0).strong().color(TEXT));
                            ui.add_sized(
                                [440.0, 28.0],
                                egui::TextEdit::singleline(&mut app.settings_form.model)
                                    .hint_text("google/gemini-2.5-flash"),
                            );
                            ui.add_space(8.0);

                            ui.label(
                                RichText::new("Allowed Launch Directories (one per line):")
                                    .size(12.0)
                                    .strong()
                                    .color(TEXT),
                            );
                            ui.add_sized(
                                [440.0, 70.0],
                                egui::TextEdit::multiline(&mut app.settings_form.allowed_dirs)
                                    .hint_text("C:\\Games\nD:\\\nE:\\"),
                            );
                            ui.add_space(8.0);

                            ui.separator();
                            ui.label(RichText::new("System Preferences:").size(12.0).strong().color(TEXT));
                            ui.checkbox(
                                &mut app.settings_form.start_on_startup,
                                "Launch DeviceLink automatically on system startup",
                            );
                            ui.checkbox(
                                &mut app.settings_form.start_minimized,
                                "Start minimized to system tray on Windows launch",
                            );
                            ui.add_space(6.0);

                            #[cfg(windows)]
                            {
                                ui.separator();
                                ui.collapsing("Trusted phones", |ui| {
                                    super::remote_desktop::show_trusted_devices(app, ui);
                                });
                            }

                            ui.separator();
                            ui.label(RichText::new("App Updates:").size(12.0).strong().color(TEXT));
                            ui.label(
                                RichText::new(format!("Current Version: v{}", VERSION))
                                    .size(11.0)
                                    .color(DIM),
                            );
                            if ui.add(ghost_button("Check for Updates")).clicked() {
                                check_updates = true;
                            }
                            if let Some(update) = &app.update {
                                ui.add_space(6.0);
                                egui::Frame::new()
                                    .fill(ACCENT_DARK)
                                    .corner_radius(egui::CornerRadius::same(8))
                                    .inner_margin(egui::Margin::same(10))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "Update available: {}",
                                                update.version
                                            ))
                                            .size(11.0)
                                            .strong()
                                            .color(TEXT),
                                        );
                                        if !update.notes.is_empty() {
                                            ui.label(
                                                RichText::new(truncate(&update.notes, 220))
                                                    .size(10.0)
                                                    .color(MUTED),
                                            );
                                        }
                                        if ui.add(green_button("Download & Install")).clicked() {
                                            install = true;
                                        }
                                    });
                            }

                            ui.add_space(8.0);
                            ui.separator();
                            ui.label(RichText::new("About").size(12.0).strong().color(TEXT));
                            ui.label(
                                RichText::new(format!(
                                    "DeviceLink {} · Rust rewrite · protocol v1",
                                    VERSION
                                ))
                                .size(10.0)
                                .color(DIM),
                            );
                            ui.label(
                                RichText::new(format!(
                                    "Fingerprint: {}",
                                    app.hub.identity.fingerprint()
                                ))
                                .size(9.0)
                                .monospace()
                                .color(DIM),
                            );
                        });
                });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.add(primary_button("Save Settings")).clicked() {
                    save = true;
                }
                if ui.add(ghost_button("Cancel")).clicked() {
                    cancel = true;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new("Saved to ~/.devicelink/settings.json")
                            .size(9.0)
                            .color(DIM),
                    );
                });
            });
        });

    ctx.data_mut(|d| d.insert_temp(show_key_id, show_key));

    if save {
        app.save_settings();
    } else if cancel || !open {
        app.show_settings = false;
    }
    if check_updates {
        app.cmd(Command::CheckUpdates);
        app.toast("Checking for updates…");
    }
    if install {
        if let Some(update) = &app.update {
            app.cmd(Command::InstallUpdate(update.url.clone()));
            app.toast("Downloading update…");
        }
    }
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
