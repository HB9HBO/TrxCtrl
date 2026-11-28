//! Colours and style. Everything visual that is likely to be adjusted
//! is collected here.

use std::sync::RwLock;

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Theme, ThemePreference, Visuals};
use trxctrl_core::config::{DisplayColor, ThemeMode, UiConfig};

// ---------------------------------------------------------------------------
// Fixed colours: signal colours look the same in every theme.

/// Brightest text, used on coloured buttons (TX) – slightly below white.
pub const TEXT_BRIGHT: Color32 = Color32::from_rgb(0xdc, 0xe0, 0xe4);
/// Out of band marker.
pub const ORANGE: Color32 = Color32::from_rgb(0xff, 0x98, 0x00);
pub const GREEN: Color32 = Color32::from_rgb(0x4c, 0xaf, 0x50);
pub const YELLOW: Color32 = Color32::from_rgb(0xff, 0xc1, 0x07);
pub const RED: Color32 = Color32::from_rgb(0xf4, 0x43, 0x36);
pub const GREY: Color32 = Color32::from_rgb(0x60, 0x68, 0x70);
pub const TX: Color32 = Color32::from_rgb(0xd3, 0x2f, 0x2f);

/// Height of the frequency digits (before scaling).
pub const FREQ_SIZE: f32 = 58.0;

// ---------------------------------------------------------------------------
// Palettes

/// Colours of the window (dark or light).
#[derive(Clone, Copy, PartialEq)]
struct UiPalette {
    bg: Color32,
    panel: Color32,
    text_dim: Color32,
    accent: Color32,
    meter_bg: Color32,
    meter_off: Color32,
    /// Value text next to the meters.
    meter_text: Color32,
}

const UI_DARK: UiPalette = UiPalette {
    bg: Color32::from_rgb(0x16, 0x19, 0x1d),
    panel: Color32::from_rgb(0x1e, 0x22, 0x27),
    text_dim: Color32::from_rgb(0x8a, 0x96, 0xa0),
    accent: Color32::from_rgb(0x4f, 0xc3, 0xf7),
    meter_bg: Color32::from_rgb(0x12, 0x18, 0x1d),
    meter_off: Color32::from_rgb(0x22, 0x2b, 0x32),
    meter_text: Color32::from_rgb(0xcc, 0xd8, 0xe0),
};

const UI_LIGHT: UiPalette = UiPalette {
    bg: Color32::from_rgb(0xe9, 0xec, 0xef),
    panel: Color32::from_rgb(0xf6, 0xf7, 0xf8),
    text_dim: Color32::from_rgb(0x5c, 0x66, 0x70),
    accent: Color32::from_rgb(0x02, 0x6e, 0xb0),
    meter_bg: Color32::from_rgb(0xd5, 0xda, 0xdf),
    meter_off: Color32::from_rgb(0xbf, 0xc6, 0xcd),
    meter_text: Color32::from_rgb(0x2a, 0x30, 0x36),
};

/// Colours of the radio-like display. It stays dark in every theme,
/// like the display of a transceiver.
#[derive(Clone, Copy, PartialEq)]
struct DisplayPalette {
    bg: Color32,
    border: Color32,
    digits: Color32,
    /// Digits outside the band edges (slightly dimmed).
    digits_oob: Color32,
    /// Unlit segments of the seven-segment display.
    digits_dim: Color32,
    /// VFO and mode.
    accent: Color32,
    /// "MHz" and other secondary text.
    text_dim: Color32,
}

const DISPLAY_BLUE: DisplayPalette = DisplayPalette {
    bg: Color32::from_rgb(0x08, 0x0d, 0x11),
    border: Color32::from_rgb(0x2c, 0x3a, 0x44),
    digits: Color32::from_rgb(0xcc, 0xd8, 0xe0),
    digits_oob: Color32::from_rgb(0x84, 0x90, 0x9a),
    digits_dim: Color32::from_rgb(0x16, 0x21, 0x28),
    accent: Color32::from_rgb(0x4f, 0xc3, 0xf7),
    text_dim: Color32::from_rgb(0x8a, 0x96, 0xa0),
};

const DISPLAY_AMBER: DisplayPalette = DisplayPalette {
    bg: Color32::from_rgb(0x0e, 0x0b, 0x07),
    border: Color32::from_rgb(0x3c, 0x31, 0x22),
    digits: Color32::from_rgb(0xf2, 0xa9, 0x3b),
    digits_oob: Color32::from_rgb(0x9c, 0x70, 0x2e),
    digits_dim: Color32::from_rgb(0x27, 0x1c, 0x0c),
    accent: Color32::from_rgb(0xf7, 0xcf, 0x7e),
    text_dim: Color32::from_rgb(0xa0, 0x8a, 0x68),
};

const DISPLAY_GREEN: DisplayPalette = DisplayPalette {
    bg: Color32::from_rgb(0x05, 0x0e, 0x0c),
    border: Color32::from_rgb(0x21, 0x3b, 0x35),
    digits: Color32::from_rgb(0x6e, 0xe6, 0xc0),
    digits_oob: Color32::from_rgb(0x46, 0x93, 0x7b),
    digits_dim: Color32::from_rgb(0x0c, 0x24, 0x1e),
    accent: Color32::from_rgb(0xa8, 0xf0, 0xd8),
    text_dim: Color32::from_rgb(0x6c, 0x9c, 0x8e),
};

const DISPLAY_RED: DisplayPalette = DisplayPalette {
    bg: Color32::from_rgb(0x0f, 0x07, 0x07),
    border: Color32::from_rgb(0x3e, 0x25, 0x23),
    digits: Color32::from_rgb(0xf2, 0x52, 0x42),
    digits_oob: Color32::from_rgb(0x9a, 0x3e, 0x34),
    digits_dim: Color32::from_rgb(0x2a, 0x0d, 0x0b),
    accent: Color32::from_rgb(0xff, 0x9a, 0x82),
    text_dim: Color32::from_rgb(0xa6, 0x7c, 0x76),
};

fn display_palette(c: DisplayColor) -> DisplayPalette {
    match c {
        DisplayColor::Blue => DISPLAY_BLUE,
        DisplayColor::Amber => DISPLAY_AMBER,
        DisplayColor::Green => DISPLAY_GREEN,
        DisplayColor::Red => DISPLAY_RED,
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Palette {
    ui: UiPalette,
    display: DisplayPalette,
}

/// The palette in use. Set by [`sync`] at the start of every frame.
static CURRENT: RwLock<Palette> = RwLock::new(Palette { ui: UI_DARK, display: DISPLAY_BLUE });

fn current() -> Palette {
    *CURRENT.read().unwrap_or_else(|e| e.into_inner())
}

pub fn panel() -> Color32 {
    current().ui.panel
}
/// Secondary text in the window.
pub fn text_dim() -> Color32 {
    current().ui.text_dim
}
pub fn accent() -> Color32 {
    current().ui.accent
}
/// Accent blended towards the background: present, but not distracting.
pub fn accent_muted() -> Color32 {
    let (a, b) = (accent(), panel());
    let mix = |x: u8, y: u8| (x as f32 * 0.6 + y as f32 * 0.4).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}
pub fn meter_bg() -> Color32 {
    current().ui.meter_bg
}
pub fn meter_off() -> Color32 {
    current().ui.meter_off
}
pub fn meter_text() -> Color32 {
    current().ui.meter_text
}
pub fn display_bg() -> Color32 {
    current().display.bg
}
pub fn display_border() -> Color32 {
    current().display.border
}
pub fn digits() -> Color32 {
    current().display.digits
}
pub fn digits_oob() -> Color32 {
    current().display.digits_oob
}
pub fn digits_dim() -> Color32 {
    current().display.digits_dim
}
pub fn display_accent() -> Color32 {
    current().display.accent
}
pub fn display_text_dim() -> Color32 {
    current().display.text_dim
}
/// Background of the RX badge in the display.
pub fn display_badge() -> Color32 {
    current().display.border
}

// ---------------------------------------------------------------------------

fn visuals(dark: bool) -> Visuals {
    let p = if dark { UI_DARK } else { UI_LIGHT };
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.bg;
    v.window_fill = p.panel;
    v.selection.bg_fill = p.accent.linear_multiply(if dark { 0.45 } else { 0.30 });
    v.hyperlink_color = p.accent;
    v.widgets.noninteractive.corner_radius = CornerRadius::same(4);
    v.widgets.inactive.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.corner_radius = CornerRadius::same(4);
    v.widgets.active.corner_radius = CornerRadius::same(4);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent.linear_multiply(0.6));
    if dark {
        v.extreme_bg_color = DISPLAY_BLUE.bg;
        // Slightly less contrast than egui's default (white text).
        v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(0xb4);
        v.widgets.inactive.fg_stroke.color = Color32::from_gray(0xc4);
        v.widgets.hovered.fg_stroke.color = Color32::from_gray(0xd8);
        v.widgets.active.fg_stroke.color = TEXT_BRIGHT;
        v.widgets.open.fg_stroke.color = Color32::from_gray(0xd0);
    } else {
        // Dark grey instead of black text.
        v.widgets.noninteractive.fg_stroke.color = Color32::from_gray(0x3c);
        v.widgets.inactive.fg_stroke.color = Color32::from_gray(0x30);
        v.widgets.hovered.fg_stroke.color = Color32::from_gray(0x20);
        v.widgets.active.fg_stroke.color = Color32::from_gray(0x18);
        v.widgets.open.fg_stroke.color = Color32::from_gray(0x20);
    }
    v
}

/// Set up style and the visuals of both themes once at start.
pub fn apply(ctx: &egui::Context) {
    ctx.set_visuals_of(Theme::Dark, visuals(true));
    ctx.set_visuals_of(Theme::Light, visuals(false));
    ctx.all_styles_mut(|s| {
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
    egui::Frame::new().fill(panel()).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::same(10))
}

/// Apply theme and display colour of `cfg`; called every frame so that
/// "System" follows the operating system and the settings preview works.
pub fn sync(ctx: &egui::Context, cfg: &UiConfig) {
    let pref = match cfg.theme {
        ThemeMode::Dark => ThemePreference::Dark,
        ThemeMode::Light => ThemePreference::Light,
        ThemeMode::System => ThemePreference::System,
    };
    if ctx.options(|o| o.theme_preference) != pref {
        ctx.set_theme(pref);
    }
    let ui = if ctx.theme() == Theme::Light { UI_LIGHT } else { UI_DARK };
    let wanted = Palette { ui, display: display_palette(cfg.display_color) };
    if current() != wanted {
        *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = wanted;
    }
}
