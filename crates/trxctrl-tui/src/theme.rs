//! Colours of the TUI: one scheme for dark and one for light terminals.
//!
//! The GUI settings (appearance, display colour) are not used here; the
//! scheme follows the terminal background:
//! 1. `TRXCTRL_TUI_THEME=light|dark` (override),
//! 2. `COLORFGBG` (set by rxvt, Konsole, …),
//! 3. asking the terminal for its background colour (OSC 11),
//! 4. otherwise dark.

use ratatui::style::Color;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    /// Frequency digits, mode, focus frame: the terminal's own text colour,
    /// so colour is left for signals (TX, levels, warnings).
    pub accent: Color,
    /// Frame of the selected field.
    pub focus: Color,
    /// Filled part of the bars.
    pub bar: Color,
    /// VFO name.
    pub vfo: Color,
    /// Out-of-band frequency digits.
    pub muted: Color,
    pub ok: Color,
    pub warn: Color,
    pub bad: Color,
    /// "OOB" marker.
    pub oob: Color,
}

impl Palette {
    pub const DARK: Palette = Palette {
        accent: Color::Reset,
        focus: Color::LightBlue,
        bar: Color::Gray,
        vfo: Color::Reset,
        muted: Color::Gray,
        ok: Color::Green,
        warn: Color::Yellow,
        bad: Color::Red,
        oob: Color::LightRed,
    };

    pub const LIGHT: Palette = Palette {
        accent: Color::Reset,
        focus: Color::Blue,
        bar: Color::Reset,
        vfo: Color::Reset,
        muted: Color::DarkGray,
        ok: Color::Green,
        // Plain yellow is unreadable on white: dark gold from the 256 palette.
        warn: Color::Indexed(136),
        bad: Color::Red,
        oob: Color::Red,
    };

    /// Detect the scheme. Must run in raw mode and before the first
    /// `event::poll`, so the terminal's answer is not taken for key presses.
    pub fn detect() -> Palette {
        if light_background() { Palette::LIGHT } else { Palette::DARK }
    }
}

fn light_background() -> bool {
    if let Ok(v) = std::env::var("TRXCTRL_TUI_THEME") {
        match v.trim().to_ascii_lowercase().as_str() {
            "light" | "hell" => return true,
            "dark" | "dunkel" => return false,
            _ => {}
        }
    }
    if let Some(light) = std::env::var("COLORFGBG").ok().and_then(|v| colorfgbg_light(&v)) {
        return light;
    }
    query_background().map(|(r, g, b)| luminance(r, g, b) > 0.5).unwrap_or(false)
}

/// `COLORFGBG="15;0"`: the last field is the background colour index.
fn colorfgbg_light(v: &str) -> Option<bool> {
    let bg: u8 = v.rsplit(';').next()?.trim().parse().ok()?;
    Some(matches!(bg, 7 | 9..=15))
}

fn luminance(r: f32, g: f32, b: f32) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Parse `rgb:RRRR/GGGG/BBBB` (1–4 hex digits per channel) to 0..1.
fn parse_rgb(s: &str) -> Option<(f32, f32, f32)> {
    let rest = &s[s.find("rgb:")? + 4..];
    let mut it = rest.split('/').map(|c| {
        let hex: String = c.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
        let v = u32::from_str_radix(&hex, 16).ok()?;
        let max = (1u32 << (4 * hex.len() as u32)) - 1;
        (max > 0).then(|| v as f32 / max as f32)
    });
    Some((it.next()??, it.next()??, it.next()??))
}

/// Ask for the background colour (OSC 11), followed by a device attributes
/// request (DA1) that every terminal answers: so we know when to stop
/// waiting even if OSC 11 is not supported.
#[cfg(unix)]
fn query_background() -> Option<(f32, f32, f32)> {
    use std::io::Write;
    use std::time::{Duration, Instant};

    // SAFETY: plain libc calls on stdin/stdout file descriptors.
    if unsafe { libc::isatty(0) != 1 || libc::isatty(1) != 1 } {
        return None;
    }
    let mut out = std::io::stdout();
    out.write_all(b"\x1b]11;?\x1b\\\x1b[c").ok()?;
    out.flush().ok()?;

    let deadline = Instant::now() + Duration::from_millis(300);
    let mut buf = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd.
        if unsafe { libc::poll(&mut fd, 1, left.as_millis() as libc::c_int) } <= 0 {
            break;
        }
        let mut chunk = [0u8; 256];
        // SAFETY: reading into a local buffer of the given size.
        let n = unsafe { libc::read(0, chunk.as_mut_ptr().cast(), chunk.len()) };
        if n <= 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n as usize]);
        if da1_complete(&buf) {
            break;
        }
    }
    let text = String::from_utf8_lossy(&buf);
    let start = text.find("\x1b]11;")?;
    parse_rgb(&text[start..])
}

#[cfg(not(unix))]
fn query_background() -> Option<(f32, f32, f32)> {
    None
}

/// The DA1 answer `ESC [ ? … c` has arrived.
#[cfg(unix)]
fn da1_complete(buf: &[u8]) -> bool {
    buf.windows(3).position(|w| w == b"\x1b[?").is_some_and(|p| buf[p..].contains(&b'c'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorfgbg() {
        assert_eq!(colorfgbg_light("15;0"), Some(false));
        assert_eq!(colorfgbg_light("0;15"), Some(true));
        assert_eq!(colorfgbg_light("0;default;15"), Some(true));
        assert_eq!(colorfgbg_light("x"), None);
    }

    #[test]
    fn rgb() {
        let (r, g, b) = parse_rgb("\x1b]11;rgb:ffff/ffff/ffff\x1b\\").unwrap();
        assert!(luminance(r, g, b) > 0.99);
        let (r, g, b) = parse_rgb("\x1b]11;rgb:1e/1e/2e\x07").unwrap();
        assert!(luminance(r, g, b) < 0.2);
        assert!(parse_rgb("rgb:zz").is_none());
    }
}
