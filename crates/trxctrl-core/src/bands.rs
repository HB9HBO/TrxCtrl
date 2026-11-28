//! Band plan with per-band memory of the last frequency and mode (VFO A).

use std::fmt;

use crate::freq::format_freq;
use crate::mode::Mode;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Band {
    /// Label of the band button, e.g. `20m`.
    pub name: String,
    /// Only enabled bands get a button in the main window.
    pub enabled: bool,
    /// Lower band edge in Hz.
    pub lower: u64,
    /// Upper band edge in Hz.
    pub upper: u64,
    /// Frequency used when there is no last setting yet.
    pub start_freq: u64,
    /// Mode used when there is no last setting yet.
    pub start_mode: Mode,
    /// Last frequency and mode used on this band.
    pub last: Option<BandMemory>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BandMemory {
    pub freq: u64,
    pub mode: Mode,
}

impl Band {
    pub fn new(name: &str, lower: u64, upper: u64, start_freq: u64) -> Band {
        Band { name: name.to_string(), enabled: true, lower, upper, start_freq, start_mode: Mode::PktUsb, last: None }
    }

    pub fn contains(&self, freq: u64) -> bool {
        freq >= self.lower && freq <= self.upper
    }

    /// Frequency and mode to set when the band button is pressed.
    pub fn recall(&self) -> (u64, Mode) {
        match &self.last {
            Some(m) => (m.freq, m.mode.clone()),
            None => (self.start_freq, self.start_mode.clone()),
        }
    }

    /// Serialize to the INI value format
    /// `enabled | lower | upper | start freq | start mode | last freq | last mode`.
    pub(crate) fn to_ini_value(&self) -> String {
        let mut v = format!(
            "{} | {} | {} | {} | {}",
            self.enabled,
            self.lower,
            self.upper,
            self.start_freq,
            self.start_mode.hamlib()
        );
        if let Some(m) = &self.last {
            v.push_str(&format!(" | {} | {}", m.freq, m.mode.hamlib()));
        }
        v
    }

    pub(crate) fn from_ini_value(name: &str, value: &str) -> Option<Band> {
        let f: Vec<&str> = value.split('|').map(str::trim).collect();
        if f.len() < 5 {
            return None;
        }
        let enabled = matches!(f[0].to_ascii_lowercase().as_str(), "true" | "1" | "yes" | "on");
        let lower = f[1].parse().ok()?;
        let upper = f[2].parse().ok()?;
        let start_freq = f[3].parse().ok()?;
        let start_mode = if f[4].is_empty() { Mode::PktUsb } else { Mode::from_hamlib(f[4]) };
        let last = match (f.get(5), f.get(6)) {
            (Some(lf), Some(lm)) if !lf.is_empty() && !lm.is_empty() => {
                Some(BandMemory { freq: lf.parse().ok()?, mode: Mode::from_hamlib(lm) })
            }
            _ => None,
        };
        Some(Band { name: name.trim().to_string(), enabled, lower, upper, start_freq, start_mode, last })
    }
}

/// IARU region for the default band plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IaruRegion {
    /// Europe, Africa, Middle East, northern Asia
    #[default]
    Region1,
    /// Americas
    Region2,
    /// Asia-Pacific
    Region3,
}

impl IaruRegion {
    pub const ALL: [IaruRegion; 3] = [IaruRegion::Region1, IaruRegion::Region2, IaruRegion::Region3];

    pub fn number(self) -> u8 {
        match self {
            IaruRegion::Region1 => 1,
            IaruRegion::Region2 => 2,
            IaruRegion::Region3 => 3,
        }
    }
}

/// Default band plan of IARU Region 1 with common FT8 frequencies.
pub fn default_bands() -> Vec<Band> {
    default_bands_for(IaruRegion::Region1)
}

/// Default band plan of an IARU region: band edges of the amateur
/// allocation and the common FT8 frequency as start frequency.
/// National allocations may be narrower; all values can be edited.
pub fn default_bands_for(region: IaruRegion) -> Vec<Band> {
    use IaruRegion::*;
    let (b160, b80, b60, b40, b6) = match region {
        Region1 => (
            (1_810_000, 2_000_000),
            (3_500_000, 3_800_000),
            (5_351_500, 5_366_500),
            (7_000_000, 7_200_000),
            (50_000_000, 52_000_000),
        ),
        Region2 => (
            (1_800_000, 2_000_000),
            (3_500_000, 4_000_000),
            (5_330_500, 5_406_500),
            (7_000_000, 7_300_000),
            (50_000_000, 54_000_000),
        ),
        Region3 => (
            (1_800_000, 2_000_000),
            (3_500_000, 3_900_000),
            (5_351_500, 5_366_500),
            (7_000_000, 7_300_000),
            (50_000_000, 54_000_000),
        ),
    };
    vec![
        Band::new("160m", b160.0, b160.1, 1_840_000),
        Band::new("80m", b80.0, b80.1, 3_573_000),
        Band::new("60m", b60.0, b60.1, 5_357_000),
        Band::new("40m", b40.0, b40.1, 7_074_000),
        Band::new("30m", 10_100_000, 10_150_000, 10_136_000),
        Band::new("20m", 14_000_000, 14_350_000, 14_074_000),
        Band::new("17m", 18_068_000, 18_168_000, 18_100_000),
        Band::new("15m", 21_000_000, 21_450_000, 21_074_000),
        Band::new("12m", 24_890_000, 24_990_000, 24_915_000),
        Band::new("10m", 28_000_000, 29_700_000, 28_074_000),
        Band::new("6m", b6.0, b6.1, 50_313_000),
    ]
}

/// Index of the band containing `freq`.
pub fn band_index_for(bands: &[Band], freq: u64) -> Option<usize> {
    bands.iter().position(|b| b.contains(freq))
}

/// Store `freq`/`mode` as last setting of the band containing `freq`.
/// Returns `true` if something changed.
pub fn remember(bands: &mut [Band], freq: u64, mode: &Mode) -> bool {
    let Some(i) = band_index_for(bands, freq) else {
        return false;
    };
    let new = BandMemory { freq, mode: mode.clone() };
    if bands[i].last.as_ref() == Some(&new) {
        return false;
    }
    bands[i].last = Some(new);
    true
}

/// Sort bands by frequency (spec B-8).
pub fn sort_bands(bands: &mut [Band]) {
    bands.sort_by_key(|b| b.lower);
}

#[derive(Debug, Clone, PartialEq)]
pub enum BandIssue {
    EmptyName,
    DuplicateName(String),
    InvalidRange(String),
    StartOutside(String),
    LastOutside(String),
    Overlap(String, String),
}

impl fmt::Display for BandIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BandIssue::EmptyName => write!(f, "band without name"),
            BandIssue::DuplicateName(n) => write!(f, "band name '{n}' used more than once"),
            BandIssue::InvalidRange(n) => write!(f, "band {n}: lower edge must be below upper edge"),
            BandIssue::StartOutside(n) => write!(f, "band {n}: start frequency outside band edges"),
            BandIssue::LastOutside(n) => write!(f, "band {n}: last frequency outside band edges"),
            BandIssue::Overlap(a, b) => write!(f, "bands {a} and {b} overlap"),
        }
    }
}

/// Check a band list for consistency (spec B-3, B-4).
pub fn validate(bands: &[Band]) -> Vec<BandIssue> {
    let mut issues = Vec::new();
    for (i, b) in bands.iter().enumerate() {
        if b.name.trim().is_empty() {
            issues.push(BandIssue::EmptyName);
        } else if bands[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&b.name)) {
            issues.push(BandIssue::DuplicateName(b.name.clone()));
        }
        if b.lower >= b.upper {
            issues.push(BandIssue::InvalidRange(b.name.clone()));
            continue;
        }
        if !b.contains(b.start_freq) {
            issues.push(BandIssue::StartOutside(b.name.clone()));
        }
        if let Some(m) = &b.last {
            if !b.contains(m.freq) {
                issues.push(BandIssue::LastOutside(b.name.clone()));
            }
        }
        for o in &bands[..i] {
            if o.lower < o.upper && b.lower <= o.upper && o.lower <= b.upper {
                issues.push(BandIssue::Overlap(o.name.clone(), b.name.clone()));
            }
        }
    }
    issues
}

/// Short description of a band for listings, e.g. `20m  14.000.000 – 14.350.000`.
pub fn describe(b: &Band) -> String {
    format!("{:<5} {} – {}", b.name, format_freq(b.lower), format_freq(b.upper))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_valid() {
        for r in IaruRegion::ALL {
            assert!(validate(&default_bands_for(r)).is_empty(), "{r:?}");
        }
        assert_eq!(default_bands_for(IaruRegion::Region2)[3].upper, 7_300_000);
    }

    #[test]
    fn lookup_and_recall() {
        let mut bands = default_bands();
        let i = band_index_for(&bands, 14_074_000).unwrap();
        assert_eq!(bands[i].name, "20m");
        assert_eq!(bands[i].recall(), (14_074_000, Mode::PktUsb));
        assert!(remember(&mut bands, 14_076_500, &Mode::Usb));
        assert!(!remember(&mut bands, 14_076_500, &Mode::Usb));
        assert_eq!(bands[i].recall(), (14_076_500, Mode::Usb));
        assert!(!remember(&mut bands, 12_000_000, &Mode::Usb));
    }

    #[test]
    fn ini_roundtrip() {
        let mut b = Band::new("40m", 7_000_000, 7_200_000, 7_074_000);
        assert_eq!(Band::from_ini_value("40m", &b.to_ini_value()), Some(b.clone()));
        b.last = Some(BandMemory { freq: 7_047_500, mode: Mode::PktLsb });
        b.enabled = false;
        assert_eq!(Band::from_ini_value("40m", &b.to_ini_value()), Some(b));
        assert_eq!(Band::from_ini_value("x", "true | 1"), None);
    }

    #[test]
    fn detects_problems() {
        let mut bands = default_bands();
        bands.push(Band::new("20m", 14_300_000, 14_400_000, 14_500_000));
        let issues = validate(&bands);
        assert!(issues.contains(&BandIssue::DuplicateName("20m".into())));
        assert!(issues.contains(&BandIssue::StartOutside("20m".into())));
        assert!(issues.contains(&BandIssue::Overlap("20m".into(), "20m".into())));
    }
}
