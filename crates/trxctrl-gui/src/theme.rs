//! Colours and style. Everything visual that is likely to be adjusted
//! is collected here.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x16, 0x19, 0x1d);
pub const PANEL: Color32 = Color32::from_rgb(0x1e, 0x22, 0x27);
/// Background of the radio-like display.
pub const DISPLAY_BG: Color32 = Color32::from_rgb(0x08, 0x0d, 0x11);
pub const DISPLAY_BORDER: Color32 = Color32::from_rgb(0x2c, 0x3a, 0x44);
/// Frequency digits.
pub const DIGITS: Color32 = Color32::from_rgb(0xe6, 0xf4, 0xff);
/// Frequency digits outside the band edges (slightly dimmed).
pub const DIGITS_OUT_OF_BAND: Color32 = Color32::from_rgb(0x8f, 0x9c, 0xa6);
/// Unlit segments of the seven-segment display.
pub const DIGITS_DIM: Color32 = Color32::from_rgb(0x16, 0x21, 0x28);
pub const ACCENT: Color32 = Color32::from_rgb(0x4f, 0xc3, 0xf7);
pub const TEXT_DIM: Color32 = Color32::from_rgb(0x8a, 0x96, 0xa0);

pub const GREEN: Color32 = Color32::from_rgb(0x4c, 0xaf, 0x50);
pub const YELLOW: Color32 = Color32::from_rgb(0xff, 0xc1, 0x07);
pub const RED: Color32 = Color32::from_rgb(0xf4, 0x43, 0x36);
pub const GREY: Color32 = Color32::from_rgb(0x60, 0x68, 0x70);
pub const TX: Color32 = Color32::from_rgb(0xd3, 0x2f, 0x2f);

pub const METER_BG: Color32 = Color32::from_rgb(0x12, 0x18, 0x1d);
pub const METER_OFF: Color32 = Color32::from_rgb(0x22, 0x2b, 0x32);

/// Height of the frequency digits (before scaling).
pub const FREQ_SIZE: f32 = 58.0;

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = PANEL;
    v.extreme_bg_color = DISPLAY_BG;
    v.selection.bg_fill = ACCENT.linear_multiply(0.45);
    v.hyperlink_color = ACCENT;
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT.linear_multiply(0.6));
    ctx.set_visuals(v);

    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.text_styles.insert(TextStyle::Body, FontId::new(15.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Button, FontId::new(15.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Heading, FontId::new(20.0, FontFamily::Proportional));
        s.text_styles.insert(TextStyle::Monospace, FontId::new(14.0, FontFamily::Monospace));
    });
}

/// Rounded frame for a group of controls.
pub fn group_frame() -> egui::Frame {
    egui::Frame::new().fill(PANEL).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(10))
}
