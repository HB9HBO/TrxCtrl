//! Operating modes, mapped to Hamlib mode names.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Mode {
    Usb,
    Lsb,
    /// USB-Data (Hamlib `PKTUSB`)
    PktUsb,
    /// LSB-Data (Hamlib `PKTLSB`)
    PktLsb,
    Cw,
    CwR,
    Am,
    Fm,
    PktFm,
    Rtty,
    RttyR,
    /// Any other mode reported by Hamlib, stored with its Hamlib name.
    Other(String),
}

/// Stored with its Hamlib name, as in the INI file.
impl serde::Serialize for Mode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.hamlib())
    }
}

impl<'de> serde::Deserialize<'de> for Mode {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = <String as serde::Deserialize>::deserialize(d)?;
        Ok(Mode::from_hamlib(&s))
    }
}

impl Mode {
    /// Modes shown by default in the user interface.
    pub const MAIN: [Mode; 4] = [Mode::Usb, Mode::Lsb, Mode::PktUsb, Mode::PktLsb];

    /// Optional additional modes.
    pub const EXTRA: [Mode; 4] = [Mode::Cw, Mode::Am, Mode::Fm, Mode::Rtty];

    /// Name as used by Hamlib / rigctld.
    pub fn hamlib(&self) -> &str {
        match self {
            Mode::Usb => "USB",
            Mode::Lsb => "LSB",
            Mode::PktUsb => "PKTUSB",
            Mode::PktLsb => "PKTLSB",
            Mode::Cw => "CW",
            Mode::CwR => "CWR",
            Mode::Am => "AM",
            Mode::Fm => "FM",
            Mode::PktFm => "PKTFM",
            Mode::Rtty => "RTTY",
            Mode::RttyR => "RTTYR",
            Mode::Other(s) => s,
        }
    }

    /// Parse a Hamlib mode name. Unknown names become [`Mode::Other`].
    pub fn from_hamlib(s: &str) -> Mode {
        let s = s.trim().to_ascii_uppercase();
        match s.as_str() {
            "USB" => Mode::Usb,
            "LSB" => Mode::Lsb,
            "PKTUSB" => Mode::PktUsb,
            "PKTLSB" => Mode::PktLsb,
            "CW" => Mode::Cw,
            "CWR" => Mode::CwR,
            "AM" => Mode::Am,
            "FM" => Mode::Fm,
            "PKTFM" => Mode::PktFm,
            "RTTY" => Mode::Rtty,
            "RTTYR" => Mode::RttyR,
            _ => Mode::Other(s),
        }
    }

    /// Label shown to the user, e.g. `USB-Data`.
    pub fn label(&self) -> &str {
        match self {
            Mode::PktUsb => "USB-Data",
            Mode::PktLsb => "LSB-Data",
            Mode::PktFm => "FM-Data",
            Mode::CwR => "CW-R",
            Mode::RttyR => "RTTY-R",
            other => other.hamlib(),
        }
    }

    /// Parse user input: accepts Hamlib names and display labels
    /// (`usb-data`, `USB-D`, `DATA-U`, `pktusb`, …).
    pub fn parse_user(s: &str) -> Option<Mode> {
        let norm: String = s.trim().to_ascii_uppercase().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let mode = match norm.as_str() {
            "USB" => Mode::Usb,
            "LSB" => Mode::Lsb,
            "PKTUSB" | "USBDATA" | "USBD" | "DATAU" | "DATAUSB" => Mode::PktUsb,
            "PKTLSB" | "LSBDATA" | "LSBD" | "DATAL" | "DATALSB" => Mode::PktLsb,
            "CW" => Mode::Cw,
            "CWR" => Mode::CwR,
            "AM" => Mode::Am,
            "FM" => Mode::Fm,
            "PKTFM" | "FMDATA" | "FMD" | "DATAFM" => Mode::PktFm,
            "RTTY" => Mode::Rtty,
            "RTTYR" => Mode::RttyR,
            _ => return None,
        };
        Some(mode)
    }
}

impl fmt::Display for Mode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hamlib_roundtrip() {
        for m in Mode::MAIN.iter().chain(Mode::EXTRA.iter()) {
            assert_eq!(&Mode::from_hamlib(m.hamlib()), m);
        }
        assert_eq!(Mode::from_hamlib("wfm"), Mode::Other("WFM".into()));
    }

    #[test]
    fn user_input() {
        assert_eq!(Mode::parse_user("usb-data"), Some(Mode::PktUsb));
        assert_eq!(Mode::parse_user("DATA-L"), Some(Mode::PktLsb));
        assert_eq!(Mode::parse_user("pktusb"), Some(Mode::PktUsb));
        assert_eq!(Mode::parse_user("xyz"), None);
    }
}
