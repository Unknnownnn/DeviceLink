use eframe::egui::{self, Align, Layout, RichText, ScrollArea, Vec2};

use crate::state::Command;
use crate::ui::theme::*;
use crate::ui::{now_hms, App, ChatEntry};

pub fn show(app: &mut App, ui: &mut egui::Ui) {
    let running = crate::server::agent::is_running();

    ui.horizontal(|ui| {
        ui.label(heading("AI Agent"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let model = app
                .settings_form
                .model
                .split('/')
                .next_back()
                .unwrap_or("model")
                .to_string();
            ui.label(RichText::new(model).size(11.0).color(MUTED));
            ui.label(RichText::new("|").size(11.0).color(DIM));
            let status_color = if running { CYAN } else { GREEN };
            ui.label(
                RichText::new(if running { "Thinking" } else { "Ready" })
                    .size(11.0)
                    .color(status_color),
            );
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
            ui.painter().circle_filled(dot_rect.center(), 3.5, status_color);
        });
    });
    ui.label(subtitle(
        "Ask the assistant to launch apps, inspect files, or control your phone.",
    ));
    ui.add_space(10.0);

    let mut submit = false;
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add(ghost_button("History")).clicked() {
                app.agent_history_open = true;
            }
            let chat_label = if app.agent_chat_open {
                "Hide Chat".to_string()
            } else if app.agent_messages.is_empty() {
                "Show Chat".to_string()
            } else {
                format!("Show Chat ({})", app.agent_messages.len())
            };
            if ui.add(ghost_button(chat_label)).clicked() {
                app.agent_chat_open = !app.agent_chat_open;
            }
            if running {
                if ui.add(red_button("Cancel")).clicked() {
                    app.cmd(Command::AgentCancel);
                    app.toast("Cancelling agent request…");
                }
            } else if ui.add(primary_button("Run")).clicked() {
                submit = true;
            }
            let response = ui.add_sized(
                [ui.available_width(), 34.0],
                egui::TextEdit::singleline(&mut app.agent_input)
                    .hint_text("Type a command (e.g., open youtube, sync clipboard...)"),
            );
            if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
        });
    });

    if submit {
        send_prompt(app);
    }

    ui.add_space(8.0);

    let canvas_height = if app.agent_chat_open { 145.0 } else { (ui.available_height() - 68.0).max(200.0) };
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), canvas_height),
        egui::Sense::hover(),
    );
    let time = ui.input(|i| i.time);
    draw_agent_orb(ui, rect, time, running);
    ui.painter().text(
        rect.center() + egui::vec2(0.0, 56.0),
        egui::Align2::CENTER_CENTER,
        if running {
            "Working on your request…"
        } else {
            "Ready for a command"
        },
        egui::FontId::proportional(13.0),
        if running { CYAN } else { TEXT },
    );

    if !app.agent_chat_open {
        if let Some(last) = app.agent_messages.last() {
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(CARD)
                .corner_radius(egui::CornerRadius::same(10))
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let status_color = if last.is_error {
                            RED
                        } else if last.result == "Thinking..." {
                            YELLOW
                        } else {
                            GREEN
                        };
                        let (dot_rect, _) =
                            ui.allocate_exact_size(Vec2::splat(8.0), egui::Sense::hover());
                        ui.painter()
                            .circle_filled(dot_rect.center(), 3.5, status_color);
                        let preview = last.result.lines().next().unwrap_or("").trim();
                        let clipped: String = if preview.chars().count() > 80 {
                            format!("{}…", preview.chars().take(79).collect::<String>())
                        } else {
                            preview.to_string()
                        };
                        ui.label(RichText::new(clipped).size(12.0).color(MUTED));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.add(ghost_button("View")).clicked() {
                                app.agent_chat_open = true;
                            }
                        });
                    });
                });
        }
        return;
    }

    ui.add_space(4.0);
    egui::Frame::new()
        .fill(PANEL)
        .stroke(egui::Stroke::new(1.0, CARD))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_height((ui.available_height() - 8.0).max(120.0));
            ui.horizontal(|ui| {
                ui.label(RichText::new("Conversation").size(12.0).strong().color(TEXT));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !app.agent_messages.is_empty() && ui.add(ghost_button("Clear")).clicked() {
                        app.agent_messages.clear();
                    }
                });
            });
            ui.separator();
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    if app.agent_messages.is_empty() {
                        ui.add_space(18.0);
                        ui.vertical_centered(|ui| {
                            ui.label(small("No commands yet."));
                            ui.label(small(
                                "Try: “Open notepad and write a quick note” or “list my downloads”.",
                            ));
                        });
                    }
                    for entry in &app.agent_messages {
                        message_card(ui, entry);
                    }
                });
        });
}

fn send_prompt(app: &mut App) {
    let prompt = app.agent_input.trim().to_string();
    if prompt.is_empty() {
        return;
    }
    if crate::server::agent::is_running() {
        app.toast("The agent is already working on another request");
        return;
    }
    app.agent_input.clear();
    app.agent_messages.push(ChatEntry {
        prompt: prompt.clone(),
        result: "Thinking...".to_string(),
        timestamp: now_hms(),
        is_error: false,
    });
    app.cmd(Command::AgentPrompt(prompt));
}

fn message_card(ui: &mut egui::Ui, entry: &ChatEntry) {
    let thinking = entry.result == "Thinking...";
    let accent = if entry.is_error {
        RED
    } else if thinking {
        YELLOW
    } else {
        GREEN
    };
    egui::Frame::new()
        .fill(TAB_BG)
        .stroke(egui::Stroke::new(1.0, accent.gamma_multiply(0.35)))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new("You").size(10.0).strong().color(CYAN));
                ui.label(
                    RichText::new(&entry.prompt)
                        .size(12.0)
                        .strong()
                        .color(TEXT),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(RichText::new(&entry.timestamp).size(9.0).color(DIM));
                });
            });
            ui.add_space(3.0);
            ui.horizontal_top(|ui| {
                let (dot_rect, _) =
                    ui.allocate_exact_size(Vec2::new(8.0, 14.0), egui::Sense::hover());
                ui.painter().circle_filled(dot_rect.center(), 3.5, accent);
                ui.label(RichText::new(&entry.result).size(11.0).color(MUTED));
            });
        });
    ui.add_space(6.0);
}

fn draw_agent_orb(ui: &egui::Ui, rect: egui::Rect, time: f64, running: bool) {
    let painter = ui.painter();
    let center = rect.center() - egui::vec2(0.0, 14.0);
    let primary = if running { CYAN } else { PURPLE };
    let secondary = if running { ACCENT } else { CYAN };
    let t = time as f32;

    // Subtle soft aura behind the waveform.
    let breath = (t * if running { 3.2 } else { 1.4 }).sin() * 0.5 + 0.5;
    painter.circle_filled(
        center,
        36.0 + breath * 8.0,
        egui::Color32::from_rgba_unmultiplied(primary.r(), primary.g(), primary.b(), 18),
    );
    painter.circle_filled(
        center,
        22.0 + breath * 4.0,
        egui::Color32::from_rgba_unmultiplied(secondary.r(), secondary.g(), secondary.b(), 24),
    );

    // 9-bar neural audio/thought waveform (distinct from the Status radar).
    const BARS: usize = 9;
    let bar_w = 5.0;
    let gap = 7.0;
    let total_w = BARS as f32 * bar_w + (BARS - 1) as f32 * gap;
    let start_x = center.x - total_w * 0.5;

    for i in 0..BARS {
        let norm = (i as f32 - (BARS - 1) as f32 * 0.5).abs() / ((BARS - 1) as f32 * 0.5);
        let envelope = 1.0 - norm * 0.55;
        let speed = if running { 5.2 } else { 1.9 };
        let wave = (t * speed - i as f32 * 0.55).sin() * 0.5 + 0.5;
        let harmonic = (t * (speed * 0.6) + i as f32 * 0.9).cos() * 0.5 + 0.5;
        let h = if running {
            12.0 + (wave * 0.65 + harmonic * 0.35) * 44.0 * envelope
        } else {
            10.0 + (wave * 0.7 + harmonic * 0.3) * 20.0 * envelope
        };

        let x = start_x + i as f32 * (bar_w + gap);
        let bar_rect = egui::Rect::from_center_size(
            egui::pos2(x + bar_w * 0.5, center.y),
            egui::vec2(bar_w, h),
        );
        let color = blend(primary, secondary, i as f32 / (BARS - 1) as f32)
            .gamma_multiply(0.75 + wave * 0.25);
        painter.rect_filled(bar_rect, egui::CornerRadius::same(3), color);
    }

    // Small crisp 4-point AI spark above the waveform.
    let spark_center = center - egui::vec2(0.0, 38.0 + breath * 2.0);
    let r = if running { 6.5 } else { 5.0 };
    let pts = [
        spark_center + egui::vec2(0.0, -r),
        spark_center + egui::vec2(r * 0.32, -r * 0.32),
        spark_center + egui::vec2(r, 0.0),
        spark_center + egui::vec2(r * 0.32, r * 0.32),
        spark_center + egui::vec2(0.0, r),
        spark_center + egui::vec2(-r * 0.32, r * 0.32),
        spark_center + egui::vec2(-r, 0.0),
        spark_center + egui::vec2(-r * 0.32, -r * 0.32),
    ];
    painter.add(egui::Shape::convex_polygon(
        pts.to_vec(),
        primary.gamma_multiply(0.85),
        egui::Stroke::NONE,
    ));
}

pub fn show_history(app: &mut App, ctx: &egui::Context) {
    let mut open = app.agent_history_open;
    crate::ui::show_popout(
        ctx,
        "popout-agent-history",
        "AI Agent Chat History",
        [720.0, 540.0],
        true,
        &mut open,
        |ui| {
            ui.horizontal(|ui| {
                ui.label(heading("Chat History"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(ghost_button("Clear History")).clicked() {
                        app.agent_messages.clear();
                    }
                });
            });
            ui.label(subtitle("Local session history for the Rust agent."));
            ui.separator();
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if app.agent_messages.is_empty() {
                        ui.add_space(40.0);
                        ui.vertical_centered(|ui| {
                            ui.label(small("No conversations yet."));
                        });
                    }
                    for entry in app.agent_messages.iter().rev() {
                        egui::Frame::new()
                            .fill(TAB_BG)
                            .corner_radius(egui::CornerRadius::same(10))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(&entry.timestamp)
                                            .size(10.0)
                                            .color(DIM),
                                    );
                                    ui.label(
                                        RichText::new(&entry.prompt)
                                            .size(12.0)
                                            .strong()
                                            .color(TEXT),
                                    );
                                });
                                ui.add_space(3.0);
                                ui.label(
                                    RichText::new(&entry.result)
                                        .size(11.0)
                                        .color(if entry.is_error { RED } else { MUTED }),
                                );
                            });
                        ui.add_space(8.0);
                    }
                });
        });
    app.agent_history_open = open;
}
