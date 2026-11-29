//! The look of the window: a graphite ground, a cyan accent, and magenta for printer's marks.

use egui::{Color32, CornerRadius, RichText, Stroke, Ui};

pub const GROUND: Color32 = Color32::from_rgb(0x0B, 0x0E, 0x14);
pub const BAR: Color32 = Color32::from_rgb(0x0E, 0x12, 0x19);
pub const PANEL: Color32 = Color32::from_rgb(0x11, 0x15, 0x1D);
pub const RAISED: Color32 = Color32::from_rgb(0x15, 0x1A, 0x24);
pub const LINE: Color32 = Color32::from_rgb(0x23, 0x2A, 0x37);
pub const EDGE: Color32 = Color32::from_rgb(0x2B, 0x33, 0x42);
pub const TEXT: Color32 = Color32::from_rgb(0xE6, 0xEA, 0xF2);
pub const SOFT: Color32 = Color32::from_rgb(0xC5, 0xCC, 0xDA);
pub const MUTED: Color32 = Color32::from_rgb(0x9A, 0xA4, 0xB5);
pub const ACCENT: Color32 = Color32::from_rgb(0x3D, 0xE0, 0xF5);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x0F, 0x2A, 0x31);
pub const ACCENT_LINE: Color32 = Color32::from_rgb(0x1F, 0x5A, 0x66);
pub const ON_ACCENT: Color32 = Color32::from_rgb(0x04, 0x14, 0x1A);
pub const MARKS: Color32 = Color32::from_rgb(0xFF, 0x4F, 0xA3);

/// Sets the colours and shapes of every widget.
pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = GROUND;
    v.faint_bg_color = RAISED;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT_DIM;
    v.selection.stroke = Stroke::new(1.0, ACCENT);
    v.hyperlink_color = ACCENT;
    let radius = CornerRadius::same(8);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = radius;
    }
    v.widgets.noninteractive.bg_fill = PANEL;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    v.widgets.inactive.bg_fill = RAISED;
    v.widgets.inactive.weak_bg_fill = RAISED;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE);
    v.widgets.hovered.bg_fill = Color32::from_rgb(0x1B, 0x22, 0x2F);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x1B, 0x22, 0x2F);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT_LINE);
    v.widgets.active.bg_stroke = Stroke::new(1.0, ACCENT);
    ctx.set_theme(egui::Theme::Dark);
    ctx.set_visuals_of(egui::Theme::Dark, v);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        s.spacing.item_spacing = egui::vec2(8.0, 8.0);
        s.spacing.button_padding = egui::vec2(12.0, 8.0);
        s.spacing.interact_size.y = 34.0;
    });
}

/// Small grey text over a field.
pub fn caption(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(MUTED));
}

/// A heading for a group of settings.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).size(16.0).strong());
}

/// One of a set of choices: filled with the accent when `on`.
pub fn choice(ui: &mut Ui, on: bool, text: &str, width: f32) -> egui::Response {
    let (fill, stroke, color) = if on { (ACCENT_DIM, ACCENT, ACCENT) } else { (RAISED, EDGE, SOFT) };
    ui.add(
        egui::Button::new(RichText::new(text).size(13.0).color(color)).fill(fill).stroke(Stroke::new(1.0, stroke)).min_size(egui::vec2(width, 36.0)),
    )
}

/// The main action: solid accent.
pub fn primary(ui: &mut Ui, enabled: bool, text: &str) -> egui::Response {
    ui.add_enabled(enabled, egui::Button::new(RichText::new(text).size(14.0).strong().color(ON_ACCENT)).fill(ACCENT).min_size(egui::vec2(0.0, 38.0)))
}

/// A quiet action: outline only.
pub fn quiet(ui: &mut Ui, enabled: bool, text: &str) -> egui::Response {
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(text).size(14.0).color(SOFT))
            .fill(Color32::TRANSPARENT)
            .stroke(Stroke::new(1.0, EDGE))
            .min_size(egui::vec2(0.0, 38.0)),
    )
}

/// A tab in the rail on the left.
pub fn tab(ui: &mut Ui, on: bool, text: &str) -> egui::Response {
    let (fill, stroke, color) = if on { (ACCENT_DIM, ACCENT_LINE, ACCENT) } else { (Color32::TRANSPARENT, Color32::TRANSPARENT, SOFT) };
    let size = egui::vec2(ui.available_width(), 38.0);
    ui.add_sized(size, egui::Button::new(RichText::new(text).size(14.0).color(color)).fill(fill).stroke(Stroke::new(1.0, stroke)).frame(true))
}
