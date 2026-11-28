use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Ui};

pub const BG: Color32 = Color32::from_rgb(0x16, 0x19, 0x20);
pub const TAB_BG: Color32 = Color32::from_rgb(0x1B, 0x1F, 0x28);
pub const PANEL: Color32 = Color32::from_rgb(0x0F, 0x17, 0x2A);
pub const CARD: Color32 = Color32::from_rgb(0x1E, 0x29, 0x3B);
pub const CARD_HOVER: Color32 = Color32::from_rgb(0x33, 0x41, 0x55);
pub const TEXT: Color32 = Color32::from_rgb(0xF8, 0xFA, 0xFC);
pub const MUTED: Color32 = Color32::from_rgb(0x94, 0xA3, 0xB8);
pub const DIM: Color32 = Color32::from_rgb(0x64, 0x74, 0x8B);
pub const ACCENT: Color32 = Color32::from_rgb(0x25, 0x63, 0xEB);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(0x1F, 0x53, 0x8D);
pub const GREEN: Color32 = Color32::from_rgb(0x10, 0xB9, 0x81);
pub const GREEN_DARK: Color32 = Color32::from_rgb(0x05, 0x96, 0x69);
pub const RED: Color32 = Color32::from_rgb(0xEF, 0x44, 0x44);
pub const RED_DARK: Color32 = Color32::from_rgb(0xB9, 0x1C, 0x1C);
pub const ORANGE: Color32 = Color32::from_rgb(0xE6, 0x7E, 0x22);
pub const CYAN: Color32 = Color32::from_rgb(0x38, 0xBD, 0xF8);
pub const PURPLE: Color32 = Color32::from_rgb(0xA8, 0x55, 0xF7);
pub const YELLOW: Color32 = Color32::from_rgb(0xF5, 0x9E, 0x0B);

pub fn heading(text: impl Into<String>) -> RichText {
    RichText::new(text).size(20.0).strong().color(TEXT)
}

pub fn subtitle(text: impl Into<String>) -> RichText {
    RichText::new(text).size(12.0).color(MUTED)
}

pub fn label(text: impl Into<String>) -> RichText {
    RichText::new(text).size(13.0).color(TEXT)
}

pub fn small(text: impl Into<String>) -> RichText {
    RichText::new(text).size(11.0).color(MUTED)
}

pub fn primary_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(13.0).strong().color(TEXT))
        .fill(ACCENT)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 32.0))
}

pub fn green_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(13.0).strong().color(TEXT))
        .fill(GREEN)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 32.0))
}

pub fn red_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(13.0).strong().color(TEXT))
        .fill(RED_DARK)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 32.0))
}

pub fn ghost_button(text: impl Into<String>) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).size(12.0).color(TEXT))
        .fill(CARD)
        .corner_radius(CornerRadius::same(8))
        .min_size(egui::vec2(0.0, 28.0))
}

pub fn pill(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(color));
        });
}

pub fn badge(ui: &mut Ui, text: impl Into<String>, fill: Color32) {
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.0).strong().color(TEXT));
        });
}

pub fn hex_to_color(hex: &str) -> Option<Color32> {
    let cleaned = hex.trim().trim_start_matches('#');
    if cleaned.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&cleaned[0..2], 16).ok()?;
    let g = u8::from_str_radix(&cleaned[2..4], 16).ok()?;
    let b = u8::from_str_radix(&cleaned[4..6], 16).ok()?;
    Some(Color32::from_rgb(r, g, b))
}

pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| ((x as f32) * (1.0 - t) + (y as f32) * t) as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

pub fn draw_pulse(ui: &Ui, center: egui::Pos2, radius: f32, time: f64, color: Color32) {
    let painter = ui.painter();
    let t = time as f32;
    // Soft breathing halo
    let breath = 0.5 + 0.5 * (t * 3.2).sin();
    painter.circle_filled(
        center,
        16.0 + breath * 5.0,
        color.gamma_multiply(0.08 + breath * 0.06),
    );
    for i in 0..3 {
        let phase = ((time * 0.85 + i as f64 * 0.333) % 1.0) as f32;
        // Cubic ease-out for fluid expansion
        let eased = 1.0 - (1.0 - phase).powi(3);
        let r = radius * (0.22 + eased * 0.78);
        let alpha = (1.0 - phase).powi(2) * 0.42;
        painter.circle_stroke(
            center,
            r,
            Stroke::new(1.6, color.gamma_multiply(alpha)),
        );
    }
    painter.circle_filled(center, 6.0 + breath * 1.0, color);
    painter.circle_stroke(
        center,
        13.0 + breath * 2.0,
        Stroke::new(1.2, color.gamma_multiply(0.45)),
    );
}

pub fn draw_connected(ui: &Ui, center: egui::Pos2, radius: f32, time: f64) {
    let painter = ui.painter();
    let t = time as f32;
    let breath = 0.5 + 0.5 * (t * 2.4).sin();

    // Subtle pulsing outer aura
    painter.circle_filled(
        center,
        radius * (0.58 + breath * 0.04),
        GREEN.gamma_multiply(0.04 + breath * 0.025),
    );
    painter.circle_stroke(center, radius * 0.52, Stroke::new(1.2, GREEN.gamma_multiply(0.28)));
    painter.circle_stroke(center, radius * 0.74, Stroke::new(1.0, GREEN.gamma_multiply(0.14)));

    // Fluid orbiting nodes with soft trail
    for i in 0..3 {
        let base_angle = t * 1.25 + i as f32 * std::f32::consts::TAU / 3.0;
        for trail in (1..=3).rev() {
            let a = base_angle - trail as f32 * 0.14;
            let p = center + egui::vec2(a.cos(), a.sin()) * radius * 0.52;
            let alpha = 0.28 / trail as f32;
            painter.circle_filled(p, 3.6 - trail as f32 * 0.6, GREEN.gamma_multiply(alpha));
        }
        let pos = center + egui::vec2(base_angle.cos(), base_angle.sin()) * radius * 0.52;
        painter.circle_filled(pos, 4.2, GREEN);
    }

    // Inner counter-orbiting accent dot
    let inner_angle = -t * 1.8;
    let inner_pos = center + egui::vec2(inner_angle.cos(), inner_angle.sin()) * radius * 0.30;
    painter.circle_stroke(center, radius * 0.30, Stroke::new(1.0, CYAN.gamma_multiply(0.18)));
    painter.circle_filled(inner_pos, 2.8, CYAN);

    // Glowing center node
    painter.circle_filled(center, 11.0 + breath * 2.0, GREEN.gamma_multiply(0.25));
    painter.circle_filled(center, 8.5, GREEN);
    painter.circle_filled(center, 3.8, Color32::WHITE);
}

pub fn paint_dot(ui: &mut Ui, diameter: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(diameter, diameter), egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), diameter * 0.5, color);
}
