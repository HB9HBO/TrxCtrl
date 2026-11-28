//! Custom widgets: frequency display, meter bars, status LED.

use egui::{
    Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, vec2,
};

use crate::theme;

/// Number of digit positions of the frequency display (up to 999.999.999 Hz).
const DIGITS: usize = 9;

pub struct FreqDisplayResponse {
    pub response: Response,
    /// Frequency change in Hz requested with the mouse wheel.
    pub step: Option<i64>,
}

/// Radio-like frequency display drawn as seven-segment digits. The mouse
/// wheel over a digit changes exactly that digit (spec H-1).
///
/// `height` is the digit height in points; `wheel_accum` keeps fractional
/// touchpad scrolling between frames.
pub fn freq_display(
    ui: &mut Ui,
    freq: Option<u64>,
    height: f32,
    color: Color32,
    wheel_accum: &mut f32,
) -> FreqDisplayResponse {
    let seg = SevenSeg::new(height);
    let digit_w = seg.width;
    let gap = digit_w * 0.28;
    let dot_w = digit_w * 0.45;
    let width = digit_w * DIGITS as f32 + gap * (DIGITS - 1) as f32 + dot_w * 2.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height + 6.0), Sense::click());

    // x position of each digit (index 0 = most significant)
    let mut xs = Vec::with_capacity(DIGITS);
    let mut x = rect.left();
    for i in 0..DIGITS {
        if i > 0 {
            x += gap;
            if (DIGITS - i) % 3 == 0 {
                x += dot_w;
            }
        }
        xs.push(x);
        x += digit_w;
    }

    let text = freq.map(|f| format!("{:0width$}", f.min(999_999_999), width = DIGITS));
    let first_significant = text.as_ref().and_then(|t| t.find(|c| c != '0')).unwrap_or(DIGITS - 1);

    let hovered_digit = response
        .hover_pos()
        .and_then(|p| xs.iter().position(|&x0| p.x >= x0 - gap / 2.0 && p.x < x0 + digit_w + gap / 2.0));

    let painter = ui.painter_at(rect.expand(6.0));
    let top = rect.top() + 3.0;
    for (i, &x0) in xs.iter().enumerate() {
        if Some(i) == hovered_digit && freq.is_some() {
            let r = Rect::from_min_size(
                Pos2::new(x0 - gap / 3.0, rect.top()),
                vec2(digit_w + gap * 2.0 / 3.0, rect.height()),
            );
            painter.rect_filled(r, CornerRadius::same(3), theme::display_accent().linear_multiply(0.10));
            painter.line_segment(
                [Pos2::new(r.left() + 2.0, rect.bottom() + 2.0), Pos2::new(r.right() - 2.0, rect.bottom() + 2.0)],
                Stroke::new(2.0, theme::display_accent()),
            );
        }
        let ch = match &text {
            Some(t) if i >= first_significant => Some(t.as_bytes()[i] as char),
            Some(_) => None, // leading zero: blank
            None => Some('-'),
        };
        seg.draw(&painter, Pos2::new(x0, top), ch, color, theme::digits_dim());
        if i > 0 && (DIGITS - i) % 3 == 0 {
            let lit = text.is_some() && i > first_significant;
            let size = seg.thickness;
            let c = Pos2::new(x0 - gap / 2.0 - dot_w / 2.0, top + height - size / 2.0);
            painter.rect_filled(
                Rect::from_center_size(c, vec2(size, size)),
                CornerRadius::same(1),
                if lit { color } else { theme::digits_dim() },
            );
        }
    }

    let mut step = None;
    if let (Some(d), Some(_)) = (hovered_digit, freq) {
        let notches = wheel_notches(ui, wheel_accum);
        if notches != 0 {
            let place = 10i64.pow((DIGITS - 1 - d) as u32);
            step = Some(notches * place);
        }
    } else {
        *wheel_accum = 0.0;
    }
    FreqDisplayResponse { response, step }
}

/// Seven-segment digit renderer with slightly slanted digits and
/// dimmed unlit segments, like an LCD/VFD display.
struct SevenSeg {
    height: f32,
    width: f32,
    thickness: f32,
    slant: f32,
}

impl SevenSeg {
    fn new(height: f32) -> Self {
        SevenSeg { height, width: height * 0.52, thickness: height * 0.11, slant: 0.08 }
    }

    /// Segments a, b, c, d, e, f, g that are lit for a character.
    fn segments(ch: Option<char>) -> [bool; 7] {
        let bits: u8 = match ch {
            Some('0') => 0b0111111,
            Some('1') => 0b0000110,
            Some('2') => 0b1011011,
            Some('3') => 0b1001111,
            Some('4') => 0b1100110,
            Some('5') => 0b1101101,
            Some('6') => 0b1111101,
            Some('7') => 0b0000111,
            Some('8') => 0b1111111,
            Some('9') => 0b1101111,
            Some('-') => 0b1000000,
            _ => 0,
        };
        std::array::from_fn(|i| bits & (1 << i) != 0)
    }

    fn draw(&self, painter: &egui::Painter, origin: Pos2, ch: Option<char>, on: Color32, off: Color32) {
        let t = self.thickness;
        let h = t / 2.0;
        let g = t * 0.12; // gap between segments
        let left = origin.x + h;
        let right = origin.x + self.width - h;
        let top = origin.y + h;
        let bottom = origin.y + self.height - h;
        let mid = origin.y + self.height / 2.0;
        let center_y = mid;
        let slant = self.slant;
        let skew = |p: Pos2| Pos2::new(p.x + (center_y - p.y) * slant, p.y);

        let horiz = |y: f32| -> Vec<Pos2> {
            let (x1, x2) = (left + g, right - g);
            vec![
                Pos2::new(x1, y),
                Pos2::new(x1 + h, y - h),
                Pos2::new(x2 - h, y - h),
                Pos2::new(x2, y),
                Pos2::new(x2 - h, y + h),
                Pos2::new(x1 + h, y + h),
            ]
        };
        let vert = |x: f32, y1: f32, y2: f32| -> Vec<Pos2> {
            let (y1, y2) = (y1 + g, y2 - g);
            vec![
                Pos2::new(x, y1),
                Pos2::new(x + h, y1 + h),
                Pos2::new(x + h, y2 - h),
                Pos2::new(x, y2),
                Pos2::new(x - h, y2 - h),
                Pos2::new(x - h, y1 + h),
            ]
        };
        let shapes = [
            horiz(top),               // a
            vert(right, top, mid),    // b
            vert(right, mid, bottom), // c
            horiz(bottom),            // d
            vert(left, mid, bottom),  // e
            vert(left, top, mid),     // f
            horiz(mid),               // g
        ];
        let lit = Self::segments(ch);
        for (points, is_on) in shapes.into_iter().zip(lit) {
            let points: Vec<Pos2> = points.into_iter().map(skew).collect();
            painter.add(egui::Shape::convex_polygon(points, if is_on { on } else { off }, Stroke::NONE));
        }
    }
}

/// Mouse wheel movement of this frame in notches (up = positive).
/// Consumes the scroll events so nothing else scrolls.
pub fn wheel_notches(ui: &Ui, accum: &mut f32) -> i64 {
    use egui::{Event, MouseWheelUnit};
    let mut lines = 0.0f32;
    ui.input(|i| {
        for e in &i.events {
            if let Event::MouseWheel { unit, delta, .. } = e {
                lines += match unit {
                    MouseWheelUnit::Line => delta.y,
                    MouseWheelUnit::Point => delta.y / 40.0,
                    MouseWheelUnit::Page => delta.y * 10.0,
                };
            }
        }
    });
    *accum += lines;
    let n = accum.trunc();
    *accum -= n;
    n as i64
}

/// Colour zone of a meter.
pub struct Zone {
    /// Start as fraction 0..1 of the bar.
    pub from: f32,
    pub color: Color32,
}

/// Segmented bar meter with label and value text.
pub fn meter(
    ui: &mut Ui,
    label: &str,
    fraction: Option<f32>,
    value_text: &str,
    zones: &[Zone],
    width: f32,
) -> Response {
    const SEGMENTS: usize = 30;
    let label_w = 42.0;
    let value_w = 70.0;
    let h = 18.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    let painter = ui.painter_at(rect);
    let label_font = FontId::new(13.0, FontFamily::Proportional);
    painter.text(
        Pos2::new(rect.left(), rect.center().y),
        Align2::LEFT_CENTER,
        label,
        label_font.clone(),
        theme::text_dim(),
    );

    let bar = Rect::from_min_max(
        Pos2::new(rect.left() + label_w, rect.top() + 2.0),
        Pos2::new(rect.right() - value_w, rect.bottom() - 2.0),
    );
    painter.rect_filled(bar, CornerRadius::same(2), theme::meter_bg());
    let seg_w = bar.width() / SEGMENTS as f32;
    let lit = fraction.map(|f| (f.clamp(0.0, 1.0) * SEGMENTS as f32).round() as usize).unwrap_or(0);
    for s in 0..SEGMENTS {
        let pos = s as f32 / SEGMENTS as f32;
        let color = zones.iter().rev().find(|z| pos >= z.from).map(|z| z.color).unwrap_or(theme::GREEN);
        let r = Rect::from_min_size(
            Pos2::new(bar.left() + s as f32 * seg_w + 1.0, bar.top() + 2.0),
            vec2(seg_w - 2.0, bar.height() - 4.0),
        );
        painter.rect_filled(r, CornerRadius::same(1), if s < lit { color } else { theme::meter_off() });
    }
    let text_color = if fraction.is_some() { theme::meter_text() } else { theme::text_dim() };
    painter.text(
        Pos2::new(rect.right(), rect.center().y),
        Align2::RIGHT_CENTER,
        value_text,
        FontId::new(14.0, FontFamily::Monospace),
        text_color,
    );
    response
}

/// Round status LED.
pub fn led(ui: &mut Ui, color: Color32, radius: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(radius * 2.0 + 4.0, radius * 2.0 + 4.0), Sense::hover());
    let p = ui.painter();
    p.circle_filled(rect.center(), radius + 2.0, color.linear_multiply(0.25));
    p.circle_filled(rect.center(), radius, color);
    response
}

/// Box with the display look (dark background, thin border).
pub fn display_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(theme::display_bg())
        .stroke(Stroke::new(1.0, theme::display_border()))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::symmetric(18, 12))
}

/// Draw a thin frame around a rect (used for focus).
#[allow(dead_code)]
pub fn outline(ui: &Ui, rect: Rect, color: Color32) {
    ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, color), StrokeKind::Outside);
}

/// S-meter: dB relative to S9 → bar fraction (S0..S9 = 0..0.6, +60 dB = 1.0).
pub fn s_meter_fraction(db: f64) -> f32 {
    let f = if db <= 0.0 { (db + 54.0) / 54.0 * 0.6 } else { 0.6 + db / 60.0 * 0.4 };
    f.clamp(0.0, 1.0) as f32
}

/// S-meter text, e.g. `S7`, `S9+20`.
pub fn s_meter_text(db: f64) -> String {
    if db >= 0.0 {
        if db < 1.0 { "S9".into() } else { format!("S9+{db:.0}") }
    } else {
        format!("S{}", ((54.0 + db) / 6.0).round().clamp(0.0, 9.0) as i32)
    }
}

/// SWR 1..5 → bar fraction.
pub fn swr_fraction(swr: f64) -> f32 {
    ((swr - 1.0) / 4.0).clamp(0.0, 1.0) as f32
}

/// Clickable text in the display (band, mode, VFO). A frame appears
/// while the mouse is over it.
pub fn display_selector(ui: &mut Ui, text: &str, size: f32, color: Color32, enabled: bool) -> Response {
    let font = FontId::proportional(size);
    let galley = ui.painter().layout_no_wrap(text.to_string(), font, color);
    let pad = vec2(6.0, 2.0);
    let desired = galley.size() + 2.0 * pad;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(desired, sense);
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        if enabled && (response.hovered() || response.has_focus()) {
            p.rect_stroke(rect, CornerRadius::same(4), Stroke::new(1.0, theme::display_border()), StrokeKind::Inside);
        }
        let fg = if enabled { color } else { color.gamma_multiply(0.5) };
        p.galley(rect.min + pad, galley, fg);
    }
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}
