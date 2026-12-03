use eframe::egui::{self, RichText, ScrollArea};

use devicelink_core::peers::PeerRecord;

use crate::server::remote_desktop::{DesktopStatus, RemoteDesktop};

use super::theme::*;
use super::{show_popout, App};

const CONTROLS_VIEWPORT: &str = "popout-rdp-controls";

pub(super) fn show_actions(app: &mut App, ui: &mut egui::Ui) {
    let desktop = &app.hub.remote_desktop;
    let mut enabled = !matches!(desktop.status(), DesktopStatus::Disabled);
    let (button, hint) = if enabled {
        (
            primary_button("Disable Remote Desktop").fill(ACCENT_DARK),
            "End sharing and block new Remote Desktop sessions.",
        )
    } else {
        (
            primary_button("Enable Remote Desktop"),
            "Allow Remote Desktop connections. Trusted devices can connect without a code by default.",
        )
    };
    if ui.add(button).on_hover_text(hint).clicked() {
        if enabled {
            desktop.disable();
            app.rdp_controls_open = false;
        } else {
            desktop.enable();
        }
        enabled = !enabled;
    }
    if enabled && ui.add(primary_button("RDP Controls")).clicked() {
        if app.rdp_controls_open {
            ui.ctx().send_viewport_cmd_to(
                egui::ViewportId::from_hash_of(CONTROLS_VIEWPORT),
                egui::ViewportCommand::Focus,
            );
        }
        app.rdp_controls_open = true;
    }
}

pub(super) fn show_controls(app: &mut App, ctx: &egui::Context) {
    let status = app.hub.remote_desktop.status();
    if matches!(status, DesktopStatus::Disabled) {
        app.rdp_controls_open = false;
        return;
    }

    let mut open = app.rdp_controls_open;
    show_popout(
        ctx,
        CONTROLS_VIEWPORT,
        "RDP Controls",
        [500.0, 480.0],
        true,
        &mut open,
        |ui| {
            ui.label(heading("Remote Desktop"));
            ui.label(small("Direct LAN only · One active device at a time"));
            ui.separator();

            ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                show_connection_code(ui, &app.hub.remote_desktop, &status);
                ui.separator();

                show_active_device(app, ui, &status);
                ui.separator();

                ui.label(label("Trusted devices").strong());
                show_trusted_devices(app, ui);
                ui.separator();

                ui.label(label("Settings").strong());
                let desktop = &app.hub.remote_desktop;
                let mut require_code = desktop.requires_code_for_trusted_devices();
                if ui.checkbox(&mut require_code, "Require a code for trusted devices").changed() {
                    desktop.set_require_code_for_trusted_devices(require_code);
                }
                ui.label(small("When unchecked, trusted devices can connect without a code whenever Remote Desktop is enabled. This setting applies to new sessions until DeviceLink restarts."));
            });

            app.draw_toast(ui.ctx());
        },
    );
    app.rdp_controls_open = open;
}

fn show_connection_code(ui: &mut egui::Ui, desktop: &RemoteDesktop, status: &DesktopStatus) {
    ui.label(label("Connection code").strong());
    match status {
        DesktopStatus::Off => {
            ui.label(small(
                "Generate a one-time, four-digit code for a device that needs one.",
            ));
            if ui.add(primary_button("Generate Code")).clicked() {
                desktop.generate_code();
            }
        }
        DesktopStatus::Waiting(code) => {
            ui.horizontal(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(code)
                            .monospace()
                            .strong()
                            .size(28.0)
                            .color(CYAN),
                    )
                    .selectable(false),
                );
                if ui.add(ghost_button("Cancel Code")).clicked() {
                    desktop.cancel_code();
                }
            });
            ui.label(small("Enter this code in Remote Desktop on Android. It expires five minutes after generation or after five incorrect attempts."));
        }
        DesktopStatus::Sharing { .. } => {
            ui.label(small("Stop sharing to generate another code."));
        }
        DesktopStatus::Disabled => {}
    }
}

fn show_active_device(app: &mut App, ui: &mut egui::Ui, status: &DesktopStatus) {
    ui.label(label("Active device").strong());
    let DesktopStatus::Sharing {
        session,
        phone,
        trusted,
    } = status
    else {
        ui.label(small("No active Remote Desktop session."));
        return;
    };
    ui.label(label(device_label(phone)))
        .on_hover_text(&phone.fingerprint);
    ui.horizontal_wrapped(|ui| {
        if *trusted {
            ui.label(small("Trusted device"));
        } else if ui.add(ghost_button("Trust this phone")).clicked() {
            match app.hub.remote_desktop.trust_phone(*session) {
                Ok(()) => app.toast("Phone added to trusted devices."),
                Err(err) => app.toast(format!("Could not trust the phone: {err}")),
            }
        }
        if ui
            .add(red_button("Stop Sharing"))
            .on_hover_text("End this session. Disable Remote Desktop to block new connections.")
            .clicked()
        {
            app.hub.remote_desktop.stop();
        }
    });
}

pub(super) fn show_trusted_devices(app: &mut App, ui: &mut egui::Ui) {
    let phones = app.hub.remote_desktop.trusted_phones();
    if phones.is_empty() {
        ui.label(small(
            "No trusted devices. You can trust a phone while it is sharing.",
        ));
    }
    for phone in phones {
        ui.push_id(&phone.fingerprint, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(small(device_label(&phone)))
                    .on_hover_text(&phone.fingerprint);
                if ui.add(ghost_button("Remove access")).clicked() {
                    match app.hub.remote_desktop.revoke_phone(&phone.fingerprint) {
                        Ok(()) => app.toast("Code-free access removed."),
                        Err(err) => app.toast(format!("Could not remove access: {err}")),
                    }
                }
            });
        });
    }
}

fn device_label(phone: &PeerRecord) -> String {
    let name = if phone.device_name.is_empty() {
        "Android phone"
    } else {
        &phone.device_name
    };
    let fingerprint: String = phone.fingerprint.chars().take(12).collect();
    format!("{name} ({fingerprint})")
}
