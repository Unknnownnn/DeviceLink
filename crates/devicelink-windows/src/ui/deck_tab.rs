use std::path::{Path, PathBuf};

use base64::Engine;
use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Vec2};

use devicelink_core::DeckShortcut;

use crate::state::Command;
use crate::ui::theme::*;
use crate::ui::{shortcut_color, App, InstalledApp, ShortcutModal};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        ui.label(heading("Mobile Deck"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count = app.deck_shortcuts.len();
            let label = if count == 1 {
                "1 shortcut".to_string()
            } else {
                format!("{count} shortcuts")
            };
            ui.label(RichText::new(label).size(12.0).color(MUTED));
        });
    });
    ui.label(subtitle(
        "Shortcuts pushed to the Android home-screen deck over the encrypted link.",
    ));
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(ghost_button("Installed Apps")).clicked() {
                if app.installed_apps.is_empty() {
                    app.installed_apps = scan_installed_apps();
                }
                app.add_app_modal = true;
            }
            if ui.add(primary_button("+ Add Shortcut")).clicked() {
                app.shortcut_modal = Some(ShortcutModal {
                    editing: false,
                    original_id: String::new(),
                    label: String::new(),
                    kind: "app".to_string(),
                    target: String::new(),
                    custom_icon: None,
                    icon_name: String::new(),
                });
            }
            let search = egui::TextEdit::singleline(&mut app.app_search)
                .hint_text("Search shortcuts...");
            ui.add_sized([ui.available_width(), 32.0], search);
        });
    });
    ui.add_space(8.0);

    let query = app.app_search.trim().to_lowercase();
    let shortcuts: Vec<DeckShortcut> = app
        .deck_shortcuts
        .iter()
        .filter(|s| {
            query.is_empty()
                || s.label.to_lowercase().contains(&query)
                || s.target.to_lowercase().contains(&query)
                || s.kind.to_lowercase().contains(&query)
        })
        .cloned()
        .collect();

    for shortcut in &shortcuts {
        ensure_shortcut_icon(app, ui.ctx(), shortcut);
    }

    let mut remove: Option<String> = None;
    let mut edit: Option<DeckShortcut> = None;
    let mut launch: Option<String> = None;

    egui::Frame::new()
        .fill(CARD)
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let avail = (ui.available_width() - 4.0).max(160.0);
                    let spacing = 12.0;
                    let columns = ((avail + spacing) / 184.0).floor().max(1.0) as usize;
                    let card_width = ((avail - (columns.saturating_sub(1)) as f32 * spacing)
                        / columns as f32)
                        .floor()
                        .max(140.0);

                    egui::Grid::new("deck-grid")
                        .num_columns(columns)
                        .spacing(Vec2::new(spacing, spacing))
                        .show(ui, |ui| {
                            for (index, shortcut) in shortcuts.iter().enumerate() {
                                let icon_tex = app
                                    .shortcut_icons
                                    .get(&shortcut.id)
                                    .and_then(|t| t.as_ref());
                                shortcut_card(
                                    ui,
                                    shortcut,
                                    icon_tex,
                                    card_width,
                                    &mut edit,
                                    &mut remove,
                                    &mut launch,
                                );
                                if (index + 1) % columns == 0 {
                                    ui.end_row();
                                }
                            }
                            if shortcuts.len() % columns != 0 || shortcuts.is_empty() {
                                add_card(ui, card_width, &mut app.shortcut_modal);
                                if shortcuts.len() % columns != 0 {
                                    for _ in 0..(columns - shortcuts.len() % columns - 1) {
                                        ui.allocate_space(Vec2::new(card_width, 1.0));
                                    }
                                    ui.end_row();
                                }
                            }
                        });
                });
        });

    if let Some(shortcut) = edit {
        app.shortcut_modal = Some(ShortcutModal {
            editing: true,
            original_id: shortcut.id.clone(),
            label: shortcut.label.clone(),
            kind: shortcut.kind.clone(),
            target: shortcut.target.clone(),
            custom_icon: shortcut.custom_icon.clone(),
            icon_name: String::new(),
        });
    }
    if let Some(id) = remove {
        let mut settings = app.hub.settings.lock().clone();
        settings.remove_shortcut(&id);
        app.shortcut_icons.remove(&id);
        app.cmd(Command::SaveSettings(settings));
        app.cmd(Command::SyncShortcuts);
        app.toast("Shortcut removed");
    }
    if let Some(target) = launch {
        app.cmd(Command::Send {
            msg_type: "launch_app".to_string(),
            payload: serde_json::json!({ "app_name": target }),
        });
        app.toast("Launch request sent to the phone");
    }
}

fn shortcut_card(
    ui: &mut egui::Ui,
    shortcut: &DeckShortcut,
    icon_tex: Option<&egui::TextureHandle>,
    width: f32,
    edit: &mut Option<DeckShortcut>,
    remove: &mut Option<String>,
    launch: &mut Option<String>,
) {
    let color = shortcut_color(&shortcut.kind);
    let inner_width = (width - 22.0).max(118.0);
    egui::Frame::new()
        .fill(TAB_BG)
        .stroke(egui::Stroke::new(1.0, CARD_HOVER.gamma_multiply(0.5)))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(inner_width);
            ui.set_max_width(inner_width);
            ui.vertical_centered(|ui| {
                if let Some(tex) = icon_tex {
                    ui.add(
                        egui::Image::new(tex)
                            .fit_to_exact_size(Vec2::splat(44.0))
                            .corner_radius(egui::CornerRadius::same(8)),
                    );
                } else {
                    let (rect, _) =
                        ui.allocate_exact_size(Vec2::new(44.0, 44.0), egui::Sense::hover());
                    ui.painter().rect_filled(
                        rect,
                        egui::CornerRadius::same(10),
                        CARD,
                    );
                    ui.painter().rect_stroke(
                        rect,
                        egui::CornerRadius::same(10),
                        egui::Stroke::new(1.0, CARD_HOVER),
                        egui::StrokeKind::Inside,
                    );
                    ui.painter().text(
                        rect.center(),
                        egui::Align2::CENTER_CENTER,
                        crate::ui::initial(&shortcut.label),
                        egui::FontId::proportional(17.0),
                        color,
                    );
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new(truncate(&shortcut.label, 16))
                        .size(13.0)
                        .strong()
                        .color(TEXT),
                );
                ui.label(
                    RichText::new(truncate(&shortcut.target, 20))
                        .size(10.0)
                        .color(DIM),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(shortcut.kind.to_uppercase())
                        .size(9.0)
                        .strong()
                        .color(color),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Launch").size(10.0).color(TEXT))
                                .fill(CARD)
                                .corner_radius(egui::CornerRadius::same(5)),
                        )
                        .clicked()
                    {
                        *launch = Some(shortcut.label.clone());
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("Edit").size(10.0).color(MUTED))
                                .fill(TAB_BG)
                                .corner_radius(egui::CornerRadius::same(5)),
                        )
                        .clicked()
                    {
                        *edit = Some(shortcut.clone());
                    }
                    if ui
                        .add(
                            egui::Button::new(RichText::new("x").size(10.0).color(RED))
                                .fill(TAB_BG)
                                .corner_radius(egui::CornerRadius::same(5)),
                        )
                        .on_hover_text("Remove shortcut")
                        .clicked()
                    {
                        *remove = Some(shortcut.id.clone());
                    }
                });
            });
        });
}

fn add_card(ui: &mut egui::Ui, width: f32, modal: &mut Option<ShortcutModal>) {
    let inner_width = (width - 22.0).max(118.0);
    egui::Frame::new()
        .fill(egui::Color32::TRANSPARENT)
        .stroke(egui::Stroke::new(1.0, CARD_HOVER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(inner_width);
            ui.set_max_width(inner_width);
            let (rect, response) =
                ui.allocate_exact_size(Vec2::new(inner_width, 146.0), egui::Sense::click());
            let hovered = response.hovered();
            if hovered {
                ui.painter()
                    .rect_filled(rect, egui::CornerRadius::same(8), CARD.gamma_multiply(0.4));
            }
            ui.painter().text(
                rect.center() - egui::vec2(0.0, 10.0),
                egui::Align2::CENTER_CENTER,
                "+",
                egui::FontId::proportional(32.0),
                if hovered { CYAN } else { MUTED },
            );
            ui.painter().text(
                rect.center() + egui::vec2(0.0, 20.0),
                egui::Align2::CENTER_CENTER,
                "Add Shortcut",
                egui::FontId::proportional(11.0),
                MUTED,
            );
            if response.clicked() {
                *modal = Some(ShortcutModal {
                    editing: false,
                    original_id: String::new(),
                    label: String::new(),
                    kind: "app".to_string(),
                    target: String::new(),
                    custom_icon: None,
                    icon_name: String::new(),
                });
            }
        });
}

pub fn show_modals(app: &mut App, ctx: &egui::Context) {
    if app.shortcut_modal.is_some() {
        show_shortcut_modal(app, ctx);
    }
    if app.add_app_modal {
        show_app_modal(app, ctx);
    }
}

fn show_shortcut_modal(app: &mut App, ctx: &egui::Context) {
    let Some(modal) = app.shortcut_modal.as_mut() else {
        return;
    };
    let mut open = true;
    let mut save = false;
    let mut close = false;
    let title = if modal.editing {
        "Edit Shortcut"
    } else {
        "Add Shortcut"
    };
    crate::ui::show_popout(
        ctx,
        "popout-shortcut-modal",
        title,
        [460.0, 320.0],
        false,
        &mut open,
        |ui| {
        ui.set_width(420.0);
        ui.label(RichText::new("Add Mobile Deck Shortcut").size(15.0).strong().color(TEXT));
        ui.add_space(8.0);
        egui::Grid::new("shortcut-form")
            .num_columns(2)
            .spacing([10.0, 8.0])
            .show(ui, |ui| {
                ui.label(label("Label:"));
                ui.add_sized(
                    [280.0, 26.0],
                    egui::TextEdit::singleline(&mut modal.label).hint_text("e.g. Spotify"),
                );
                ui.end_row();

                ui.label(label("Target/Path:"));
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [220.0, 26.0],
                        egui::TextEdit::singleline(&mut modal.target)
                            .hint_text("Executable / Steam ID / URL"),
                    );
                    if ui.add(ghost_button("...")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Applications", &["exe", "lnk", "bat", "cmd"])
                            .pick_file()
                        {
                            modal.target = path.display().to_string();
                        }
                    }
                });
                ui.end_row();

                ui.label(label("Type:"));
                ui.horizontal(|ui| {
                    for kind in ["app", "steam", "url"] {
                        let selected = modal.kind == kind;
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(kind).size(11.0).color(if selected {
                                        TEXT
                                    } else {
                                        MUTED
                                    }),
                                )
                                .fill(if selected { shortcut_color(kind) } else { CARD })
                                .corner_radius(egui::CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            modal.kind = kind.to_string();
                        }
                    }
                });
                ui.end_row();

                ui.label(label("Custom icon:"));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if modal.custom_icon.is_some() {
                            "Custom icon selected"
                        } else {
                            "Optional PNG/JPG"
                        })
                        .size(10.0)
                        .color(DIM),
                    );
                    if ui.add(ghost_button("Browse")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("Images", &["png", "jpg", "jpeg", "ico"])
                            .pick_file()
                        {
                            if let Ok(bytes) = std::fs::read(&path) {
                                use base64::Engine;
                                modal.custom_icon = Some(
                                    base64::engine::general_purpose::STANDARD.encode(bytes),
                                );
                                modal.icon_name = path
                                    .file_name()
                                    .and_then(|n| n.to_str())
                                    .unwrap_or("icon")
                                    .to_string();
                            }
                        }
                    }
                    if modal.custom_icon.is_some() && ui.add(ghost_button("Clear")).clicked() {
                        modal.custom_icon = None;
                        modal.icon_name.clear();
                    }
                });
                ui.end_row();
            });
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.add(primary_button(if modal.editing { "Save Changes" } else { "Add Shortcut" })).clicked() {
                save = true;
            }
            if ui.add(ghost_button("Cancel")).clicked() {
                close = true;
            }
        });
    });

    if save {
        let label = modal.label.trim().to_string();
        let target = modal.target.trim().to_string();
        if label.is_empty() || target.is_empty() {
            app.toast("Label and target are required");
            return;
        }
        let mut settings = app.hub.settings.lock().clone();
        if modal.editing {
            let _ = settings.update_shortcut(
                &modal.original_id,
                &label,
                &modal.kind,
                &target,
                modal.custom_icon.clone(),
            );
        } else {
            let mut id = label.to_lowercase().replace(' ', "_");
            let base = id.clone();
            let mut n = 2;
            while settings.deck_shortcuts.iter().any(|s| s.id == id) {
                id = format!("{}_{}", base, n);
                n += 1;
            }
            let mut shortcut = DeckShortcut::new(id, label, modal.kind.clone(), target);
            shortcut.custom_icon = modal.custom_icon.clone();
            settings.add_shortcut(shortcut);
        }
        app.cmd(Command::SaveSettings(settings));
        app.cmd(Command::SyncShortcuts);
        app.shortcut_modal = None;
        app.toast("Shortcut saved");
    } else if close || !open {
        app.shortcut_modal = None;
    }
}

fn show_app_modal(app: &mut App, ctx: &egui::Context) {
    let mut open = app.add_app_modal;
    let mut add_shortcut: Option<(String, String)> = None;
    let mut refresh = false;
    let mut add_approved = false;
    let mut remove_approved: Option<String> = None;
    crate::ui::show_popout(
        ctx,
        "popout-app-modal",
        "Add Installed App",
        [640.0, 540.0],
        true,
        &mut open,
        |ui| {
            ui.set_width(590.0);
            ui.label(
                RichText::new("Add Installed or Windows Store App")
                    .size(15.0)
                    .strong()
                    .color(TEXT),
            );
            ui.label(small(
                "Start Menu shortcuts are discovered automatically. Pick one to add it to the deck.",
            ));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_sized(
                    [ui.available_width() - 150.0, 30.0],
                    egui::TextEdit::singleline(&mut app.app_search)
                        .hint_text("Search installed apps..."),
                );
                if ui.add(ghost_button("Rescan Start Menu")).clicked() {
                    refresh = true;
                }
            });
            ui.add_space(6.0);

            let query = app.app_search.trim().to_lowercase();
            let apps: Vec<InstalledApp> = app
                .installed_apps
                .iter()
                .filter(|a| {
                    query.is_empty()
                        || a.name.to_lowercase().contains(&query)
                        || a.path.to_lowercase().contains(&query)
                })
                .cloned()
                .collect();

            egui::Frame::new()
                .fill(TAB_BG)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ScrollArea::vertical()
                        .max_height(250.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if apps.is_empty() {
                                ui.add_space(30.0);
                                ui.vertical_centered(|ui| {
                                    ui.label(small("No matching installed apps."));
                                });
                                ui.add_space(30.0);
                            }
                            for item in &apps {
                                ui.horizontal(|ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        Vec2::splat(16.0),
                                        egui::Sense::hover(),
                                    );
                                    let painter = ui.painter();
                                    painter.rect_stroke(
                                        rect.shrink(2.0),
                                        egui::CornerRadius::same(3),
                                        egui::Stroke::new(1.5, CYAN),
                                        egui::StrokeKind::Inside,
                                    );
                                    painter.rect_filled(
                                        rect.shrink(5.5),
                                        egui::CornerRadius::same(1),
                                        CYAN,
                                    );
                                    ui.vertical(|ui| {
                                        ui.label(
                                            RichText::new(&item.name).size(12.0).color(TEXT),
                                        );
                                        ui.label(
                                            RichText::new(truncate(&item.path, 62))
                                                .size(9.0)
                                                .color(DIM),
                                        );
                                    });
                                    ui.with_layout(
                                        Layout::right_to_left(Align::Center),
                                        |ui| {
                                            if ui.add(ghost_button("Add to Deck")).clicked() {
                                                add_shortcut = Some((
                                                    item.name.clone(),
                                                    item.path.clone(),
                                                ));
                                            }
                                        },
                                    );
                                });
                                ui.separator();
                            }
                        });
                });

            ui.add_space(8.0);
            ui.collapsing("Add app manually", |ui| {
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 26.0],
                        egui::TextEdit::singleline(&mut app.new_app_name)
                            .hint_text("App name"),
                    );
                    ui.add_sized(
                        [260.0, 26.0],
                        egui::TextEdit::singleline(&mut app.new_app_exe)
                            .hint_text("C:\\Path\\to\\app.exe"),
                    );
                    if ui.add(primary_button("Add")).clicked() {
                        let name = app.new_app_name.trim().to_string();
                        let path = app.new_app_exe.trim().to_string();
                        if !name.is_empty() && !path.is_empty() {
                            add_shortcut = Some((name, path));
                            app.new_app_name.clear();
                            app.new_app_exe.clear();
                        }
                    }
                });
            });

            ui.add_space(4.0);
            ui.collapsing("Approved apps for the AI agent", |ui| {
                ui.label(small(
                    "The AI agent can launch these without asking for consent.",
                ));
                for (name, exe) in &app.approved_apps {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(11.0).color(TEXT));
                        ui.label(RichText::new(truncate(exe, 44)).size(9.0).color(DIM));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(ghost_button("Remove")).clicked() {
                                remove_approved = Some(name.clone());
                            }
                        });
                    });
                }
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [150.0, 26.0],
                        egui::TextEdit::singleline(&mut app.new_app_name)
                            .hint_text("App name"),
                    );
                    ui.add_sized(
                        [260.0, 26.0],
                        egui::TextEdit::singleline(&mut app.new_app_exe)
                            .hint_text("C:\\Path\\to\\app.exe"),
                    );
                    if ui.add(ghost_button("Approve")).clicked() {
                        add_approved = true;
                    }
                });
            });
        });

    if refresh {
        app.installed_apps = scan_installed_apps();
    }
    if let Some((name, path)) = add_shortcut {
        let mut settings = app.hub.settings.lock().clone();
        let mut id = name.to_lowercase().replace(' ', "_");
        let base = id.clone();
        let mut n = 2;
        while settings.deck_shortcuts.iter().any(|s| s.id == id) {
            id = format!("{}_{}", base, n);
            n += 1;
        }
        settings.add_shortcut(DeckShortcut::new(id, name.clone(), "app", path));
        app.cmd(Command::SaveSettings(settings));
        app.cmd(Command::SyncShortcuts);
        app.toast(format!("{} added to the deck", name));
    }
    if add_approved {
        let name = app.new_app_name.trim().to_string();
        let exe = app.new_app_exe.trim().to_string();
        if !name.is_empty() && !exe.is_empty() {
            let mut settings = app.hub.settings.lock().clone();
            settings.add_app(&name, &exe);
            app.cmd(Command::SaveSettings(settings));
            app.new_app_name.clear();
            app.new_app_exe.clear();
            app.toast("Approved app saved");
        }
    }
    if let Some(name) = remove_approved {
        let mut settings = app.hub.settings.lock().clone();
        settings.remove_app(&name);
        app.cmd(Command::SaveSettings(settings));
        app.toast("Approved app removed");
    }
    app.add_app_modal = open;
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

fn start_menu_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(
            PathBuf::from(appdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    if let Some(programdata) = std::env::var_os("PROGRAMDATA") {
        roots.push(
            PathBuf::from(programdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs"),
        );
    }
    roots
}

/// Enumerate Start Menu `.lnk` files, matching the Python helper. This runs
/// only when the "Add Installed App" dialog is opened, never in the background.
pub fn scan_installed_apps() -> Vec<InstalledApp> {
    let mut apps = Vec::new();
    for root in start_menu_roots() {
        collect_links(&root, &mut apps, 0);
    }
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    apps.dedup_by(|a, b| a.name.eq_ignore_ascii_case(&b.name));
    apps.truncate(400);
    apps
}

fn collect_links(dir: &Path, out: &mut Vec<InstalledApp>, depth: usize) {
    if depth > 5 || out.len() >= 400 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_links(&path, out, depth + 1);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("lnk"))
            .unwrap_or(false)
        {
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if !name.is_empty() {
                out.push(InstalledApp {
                    name,
                    path: path.display().to_string(),
                });
            }
        }
    }
}

fn ensure_shortcut_icon(app: &mut App, ctx: &egui::Context, shortcut: &DeckShortcut) {
    if app.shortcut_icons.contains_key(&shortcut.id) {
        return;
    }
    // Insert None sentinel so we only load/fetch once per shortcut.
    app.shortcut_icons.insert(shortcut.id.clone(), None);

    if let Some(b64) = &shortcut.custom_icon {
        let raw_b64 = b64.split(',').next_back().unwrap_or(b64);
        if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(raw_b64.trim()) {
            if let Ok(img) = image::load_from_memory(&bytes) {
                let rgba = img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let color_img = egui::ColorImage::from_rgba_unmultiplied(
                    [w as usize, h as usize],
                    rgba.as_raw(),
                );
                let tex = ctx.load_texture(
                    format!("shortcut-icon-{}", shortcut.id),
                    color_img,
                    egui::TextureOptions::LINEAR,
                );
                app.shortcut_icons.insert(shortcut.id.clone(), Some(tex));
                return;
            }
        }
    }

    let id = shortcut.id.clone();
    let kind = shortcut.kind.clone();
    let target = shortcut.target.clone();
    let label = shortcut.label.clone();
    let tx = app.icon_tx.clone();

    if kind == "url" || target.starts_with("http://") || target.starts_with("https://") {
        if let Some(host) = extract_host(&target) {
            std::thread::spawn(move || {
                if let Some((w, h, rgba)) = fetch_favicon_rgba(&host) {
                    let _ = tx.send((id, w, h, rgba));
                }
            });
        }
    } else if kind == "app" || kind == "file" || kind == "steam" {
        std::thread::spawn(move || {
            if let Some((w, h, rgba)) = extract_windows_icon_rgba(&target, &label) {
                let _ = tx.send((id, w, h, rgba));
            }
        });
    }
}

fn extract_host(url: &str) -> Option<String> {
    let stripped = url
        .trim()
        .strip_prefix("https://")
        .or_else(|| url.trim().strip_prefix("http://"))
        .unwrap_or(url.trim());
    let host = stripped.split('/').next()?.split(':').next()?.trim();
    if host.is_empty() || !host.contains('.') {
        None
    } else {
        Some(host.to_string())
    }
}

fn fetch_favicon_rgba(host: &str) -> Option<(u32, u32, Vec<u8>)> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    let url = format!("https://www.google.com/s2/favicons?domain={host}&sz=64");
    let bytes = rt.block_on(async move {
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(6))
            .build()
            .ok()?;
        let resp = client.get(url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        resp.bytes().await.ok()
    })?;
    let img = image::load_from_memory(&bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, rgba.into_raw()))
}

#[cfg(windows)]
fn extract_exe_token(target: &str) -> &str {
    let t = target.trim();
    if let Some(rest) = t.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            return rest[..end].trim();
        }
        return rest.trim();
    }
    let lower = t.to_ascii_lowercase();
    if let Some(idx) = lower.find(".exe") {
        let after = idx + 4;
        if after == t.len() || t.as_bytes()[after].is_ascii_whitespace() {
            return t[..after].trim();
        }
    }
    t.split_whitespace().next().unwrap_or("")
}

#[cfg(windows)]
fn resolve_windows_app_path(target: &str, label: &str) -> Option<PathBuf> {
    let trimmed = target.trim().trim_matches('"').trim();
    if !trimmed.is_empty() {
        let direct = Path::new(trimmed);
        if direct.exists() {
            return Some(direct.to_path_buf());
        }
    }

    let name = extract_exe_token(target);
    if !name.is_empty() {
        let token_path = Path::new(name);
        if token_path.exists() {
            return Some(token_path.to_path_buf());
        }

        let has_exe = name.to_ascii_lowercase().ends_with(".exe");
        if let Some(sys_root) = std::env::var_os("SystemRoot").or_else(|| std::env::var_os("WINDIR"))
        {
            let sys32 = PathBuf::from(sys_root).join("System32");
            let candidate = sys32.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
            if !has_exe {
                let candidate_exe = sys32.join(format!("{name}.exe"));
                if candidate_exe.is_file() {
                    return Some(candidate_exe);
                }
            }
        }

        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
                if !has_exe {
                    let candidate_exe = dir.join(format!("{name}.exe"));
                    if candidate_exe.is_file() {
                        return Some(candidate_exe);
                    }
                }
            }
        }
    }

    let target_stem = Path::new(name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim();
    let label_trimmed = label.trim();
    for env_key in ["APPDATA", "LOCALAPPDATA"] {
        if let Some(base) = std::env::var_os(env_key) {
            let base = PathBuf::from(base);
            for candidate_name in [target_stem, label_trimmed] {
                if candidate_name.is_empty() {
                    continue;
                }
                let direct = base.join(candidate_name).join(format!("{candidate_name}.exe"));
                if direct.is_file() {
                    return Some(direct);
                }
                let programs = base
                    .join("Programs")
                    .join(candidate_name)
                    .join(format!("{candidate_name}.exe"));
                if programs.is_file() {
                    return Some(programs);
                }
                let win_apps = base
                    .join("Microsoft")
                    .join("WindowsApps")
                    .join(format!("{candidate_name}.exe"));
                if win_apps.is_file() {
                    return Some(win_apps);
                }
            }
        }
    }

    if target_stem.is_empty() && label_trimmed.is_empty() {
        return None;
    }

    let mut links = Vec::new();
    for root in start_menu_roots() {
        collect_links(&root, &mut links, 0);
    }

    for item in &links {
        if (!target_stem.is_empty() && item.name.eq_ignore_ascii_case(target_stem))
            || (!label_trimmed.is_empty() && item.name.eq_ignore_ascii_case(label_trimmed))
        {
            return Some(PathBuf::from(&item.path));
        }
    }

    let stem_lower = target_stem.to_ascii_lowercase();
    let label_lower = label_trimmed.to_ascii_lowercase();
    for item in &links {
        let item_lower = item.name.to_ascii_lowercase();
        if (stem_lower.len() >= 3 && item_lower.contains(&stem_lower))
            || (label_lower.len() >= 3 && item_lower.contains(&label_lower))
        {
            return Some(PathBuf::from(&item.path));
        }
    }

    None
}

#[cfg(windows)]
pub(crate) fn extract_windows_icon_rgba(target: &str, label: &str) -> Option<(u32, u32, Vec<u8>)> {
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::{
        CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows_sys::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, ICONINFO};

    let resolved = resolve_windows_app_path(target, label)?;
    let wide: Vec<u16> = resolved
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();

    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(pv_reserved: *mut core::ffi::c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }

    unsafe {
        // Initialize COM on worker threads so SHGetFileInfoW resolves .lnk / Store shortcuts.
        let hr = CoInitializeEx(std::ptr::null_mut(), 0x2); // COINIT_APARTMENTTHREADED
        let com_init = hr == 0 || hr == 1;

        let mut shfi: SHFILEINFOW = std::mem::zeroed();
        let ok = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut shfi,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || shfi.hIcon.is_null() {
            if com_init {
                CoUninitialize();
            }
            return None;
        }

        let mut icon_info: ICONINFO = std::mem::zeroed();
        if GetIconInfo(shfi.hIcon, &mut icon_info) == 0 {
            DestroyIcon(shfi.hIcon);
            if com_init {
                CoUninitialize();
            }
            return None;
        }

        let hbm = if !icon_info.hbmColor.is_null() {
            icon_info.hbmColor
        } else {
            icon_info.hbmMask
        };

        let size: i32 = 32;
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = size;
        bmi.bmiHeader.biHeight = -size;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bgra = vec![0u8; (size * size * 4) as usize];
        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        let rows = if !hdc.is_null() && !hbm.is_null() {
            GetDIBits(
                hdc,
                hbm,
                0,
                size as u32,
                bgra.as_mut_ptr() as *mut _,
                &mut bmi,
                DIB_RGB_COLORS,
            )
        } else {
            0
        };

        if !hdc.is_null() {
            DeleteDC(hdc);
        }
        if !icon_info.hbmColor.is_null() {
            DeleteObject(icon_info.hbmColor);
        }
        if !icon_info.hbmMask.is_null() {
            DeleteObject(icon_info.hbmMask);
        }
        DestroyIcon(shfi.hIcon);
        if com_init {
            CoUninitialize();
        }

        if rows <= 0 {
            return None;
        }

        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2); // BGRA -> RGBA
        }
        Some((size as u32, size as u32, bgra))
    }
}

#[cfg(not(windows))]
fn extract_windows_icon_rgba(_target: &str, _label: &str) -> Option<(u32, u32, Vec<u8>)> {
    None
}
