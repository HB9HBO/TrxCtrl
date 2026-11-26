//! Formatting and parsing of frequencies.

/// Format a frequency in Hz like a radio display: `14074000` → `14.074.000`.
pub fn format_freq(hz: u64) -> String {
    let digits = hz.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Parse a frequency entered by the user. Returns Hz.
///
/// Accepted forms:
/// - `14074000` – plain integer: Hz
/// - `14.074` or `14,074` – one decimal separator: MHz
/// - `14.074.000` – display format with digit groups: Hz
/// - suffixes `hz`, `k`/`khz`, `m`/`mhz` (case-insensitive), e.g. `7074k`
pub fn parse_freq(input: &str) -> Option<u64> {
    let s = input.trim().to_ascii_lowercase().replace([' ', '_', '\''], "");
    if s.is_empty() {
        return None;
    }
    let (num, mult) = if let Some(n) = s.strip_suffix("mhz").or_else(|| s.strip_suffix('m')) {
        (n.to_string(), Some(1e6))
    } else if let Some(n) = s.strip_suffix("khz").or_else(|| s.strip_suffix('k')) {
        (n.to_string(), Some(1e3))
    } else if let Some(n) = s.strip_suffix("hz") {
        (n.to_string(), Some(1.0))
    } else {
        (s.clone(), None)
    };
    let num = num.replace(',', ".");
    let dots = num.matches('.').count();

    let hz = match (mult, dots) {
        // display format "14.074.000"
        (None, d) if d > 1 => num.replace('.', "").parse::<u64>().ok()?,
        (None, 0) => num.parse::<u64>().ok()?,
        (None, _) => to_hz(&num, 1e6)?,
        (Some(m), _) => to_hz(&num, m)?,
    };
    (hz > 0).then_some(hz)
}

fn to_hz(num: &str, mult: f64) -> Option<u64> {
    let v: f64 = num.parse().ok()?;
    let hz = (v * mult).round();
    (hz.is_finite() && hz > 0.0 && hz < 1e12).then_some(hz as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format() {
        assert_eq!(format_freq(14_074_000), "14.074.000");
        assert_eq!(format_freq(1_840_000), "1.840.000");
        assert_eq!(format_freq(145_000_000), "145.000.000");
        assert_eq!(format_freq(999), "999");
    }

    #[test]
    fn parse() {
        assert_eq!(parse_freq("14074000"), Some(14_074_000));
        assert_eq!(parse_freq("14.074"), Some(14_074_000));
        assert_eq!(parse_freq("14,0745"), Some(14_074_500));
        assert_eq!(parse_freq("14.074.000"), Some(14_074_000));
        assert_eq!(parse_freq("7074k"), Some(7_074_000));
        assert_eq!(parse_freq("7074 kHz"), Some(7_074_000));
        assert_eq!(parse_freq("50.313MHz"), Some(50_313_000));
        assert_eq!(parse_freq(""), None);
        assert_eq!(parse_freq("abc"), None);
        assert_eq!(parse_freq("0"), None);
    }
}
