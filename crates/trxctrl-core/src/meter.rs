//! Conversions for the meters, shared by all frontends.

/// S-meter (dB relative to S9) → bar fraction: S0–S9 fill 60 %, +60 dB the rest.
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

/// Audio peak (linear 0–1) → bar fraction on a −60…0 dB scale and text.
pub fn peak_level(peak: f32) -> (f32, String) {
    if peak <= 0.001 {
        return (0.0, "−60 dB".into());
    }
    let db = 20.0 * peak.log10();
    (((db + 60.0) / 60.0).clamp(0.0, 1.0), format!("{db:.0} dB"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn s_meter() {
        assert_eq!(s_meter_text(-12.0), "S7");
        assert_eq!(s_meter_text(20.0), "S9+20");
        assert!((s_meter_fraction(0.0) - 0.6).abs() < 1e-6);
        assert_eq!(peak_level(1.0).0, 1.0);
    }
}
