//! Discovery of serial ports with unique identification (spec 5.6).
//!
//! On Linux the information is read directly from sysfs and the udev links
//! in `/dev/serial/by-id` and `/dev/serial/by-path`, so no libudev is needed.
//! Other platforms use the `serialport` crate.

use std::fmt;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsbInfo {
    pub vid: u16,
    pub pid: u16,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
    pub serial: Option<String>,
    /// USB interface number (multi-port adapters like the CP2105).
    pub interface: Option<u8>,
    /// Physical USB location, e.g. `3-1.1` (bus 3, port 1, hub port 1).
    pub usb_path: Option<String>,
}

/// Hint for well-known adapters (spec G-4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortHint {
    YaesuEnhanced,
    YaesuStandard,
}

impl PortHint {
    pub fn text(self) -> &'static str {
        match self {
            PortHint::YaesuEnhanced => "Yaesu Enhanced port (CAT)",
            PortHint::YaesuStandard => "Yaesu Standard port (PTT/keying)",
        }
    }

    pub fn for_usb(u: &UsbInfo) -> Option<PortHint> {
        // Silicon Labs CP2105 dual UART, used in Yaesu FTDX-10, FTDX-101, FT-991, FT-710, …
        if u.vid == 0x10c4 && u.pid == 0xea70 {
            return match u.interface {
                Some(0) => Some(PortHint::YaesuEnhanced),
                Some(1) => Some(PortHint::YaesuStandard),
                _ => None,
            };
        }
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SerialPortInfo {
    /// Recommended path to store in the configuration (stable if possible).
    pub path: String,
    /// Kernel device path, e.g. `/dev/ttyUSB2` or `COM3`.
    pub dev_path: String,
    /// Short name, e.g. `ttyUSB2`.
    pub name: String,
    pub by_id: Option<String>,
    pub by_path: Option<String>,
    pub usb: Option<UsbInfo>,
    pub hint: Option<PortHint>,
}

impl SerialPortInfo {
    /// Does a stored configuration value refer to this port?
    pub fn matches(&self, stored: &str) -> bool {
        let stored = stored.trim();
        if stored.is_empty() {
            return false;
        }
        if stored == self.path
            || stored == self.dev_path
            || self.by_id.as_deref() == Some(stored)
            || self.by_path.as_deref() == Some(stored)
        {
            return true;
        }
        match (std::fs::canonicalize(stored), std::fs::canonicalize(&self.dev_path)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        }
    }

    /// Single line description, e.g.
    /// `ttyUSB2  Silicon Labs CP2105 … · 10c4:ea70 · SN 00F40D33 · interface 0 · Yaesu Enhanced port (CAT)`
    pub fn description(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(u) = &self.usb {
            let name = match (&u.manufacturer, &u.product) {
                (Some(m), Some(p)) if p.starts_with(m.as_str()) => p.clone(),
                (Some(m), Some(p)) => format!("{m} {p}"),
                (None, Some(p)) => p.clone(),
                (Some(m), None) => m.clone(),
                (None, None) => "USB serial".to_string(),
            };
            parts.push(name);
            parts.push(format!("{:04x}:{:04x}", u.vid, u.pid));
            if let Some(s) = &u.serial {
                parts.push(format!("SN {s}"));
            }
            if let Some(i) = u.interface {
                parts.push(format!("interface {i}"));
            }
            if let Some(p) = &u.usb_path {
                parts.push(format!("USB {p}"));
            }
        }
        if let Some(h) = self.hint {
            parts.push(h.text().to_string());
        }
        if parts.is_empty() { self.name.clone() } else { format!("{}  {}", self.name, parts.join(" · ")) }
    }
}

impl SerialPortInfo {
    /// Compact description for a selection field, e.g.
    /// `ttyUSB2 · CP2105 Dual USB to UART Bridge Controller · Yaesu Enhanced port (CAT)`.
    pub fn short_description(&self) -> String {
        let mut parts = vec![self.name.clone()];
        if let Some(p) = self.usb.as_ref().and_then(|u| u.product.clone()) {
            parts.push(p);
        }
        match self.hint {
            Some(h) => parts.push(h.text().to_string()),
            None => {
                if let Some(sn) = self.usb.as_ref().and_then(|u| u.serial.clone()) {
                    parts.push(format!("SN {sn}"));
                }
            }
        }
        parts.join(" · ")
    }
}

impl fmt::Display for SerialPortInfo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.description())
    }
}

/// All serial ports, sorted by name.
pub fn list_ports() -> Vec<SerialPortInfo> {
    let mut ports = imp::list();
    for p in &mut ports {
        p.hint = p.usb.as_ref().and_then(PortHint::for_usb);
    }
    choose_stable_paths(&mut ports);
    ports.sort_by_key(|p| natural_key(&p.name));
    ports
}

/// Port matching a stored configuration value.
pub fn find_port<'a>(ports: &'a [SerialPortInfo], stored: &str) -> Option<&'a SerialPortInfo> {
    ports.iter().find(|p| p.matches(stored))
}

/// Pick the path to store (spec G-2):
/// - `by-id` if the device can be identified uniquely (serial number, or no
///   identical device present). Survives moving to another USB socket.
/// - otherwise `by-path` (bound to the physical USB socket).
/// - otherwise the kernel device path.
fn choose_stable_paths(ports: &mut [SerialPortInfo]) {
    let ident = |p: &SerialPortInfo| p.usb.as_ref().map(|u| (u.vid, u.pid, u.serial.clone(), u.interface));
    let idents: Vec<_> = ports.iter().map(ident).collect();
    for (i, p) in ports.iter_mut().enumerate() {
        let unique = match &idents[i] {
            Some(id) => id.2.is_some() || idents.iter().filter(|o| o.as_ref() == Some(id)).count() == 1,
            None => false,
        };
        let by_id_valid = p.by_id.is_some() && unique;
        p.path = if by_id_valid {
            p.by_id.clone()
        } else {
            p.by_path.clone().or_else(|| if unique { p.by_id.clone() } else { None })
        }
        .unwrap_or_else(|| p.dev_path.clone());
    }
}

/// Sort `ttyUSB10` after `ttyUSB2`.
fn natural_key(name: &str) -> (String, u64) {
    let split = name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    (name[..split].to_string(), name[split..].parse().unwrap_or(0))
}

#[allow(dead_code)]
fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{SerialPortInfo, UsbInfo, file_name};
    use std::collections::HashMap;
    use std::fs;
    use std::path::{Path, PathBuf};

    const PREFIXES: [&str; 3] = ["ttyUSB", "ttyACM", "ttyAMA"];

    pub fn list() -> Vec<SerialPortInfo> {
        let by_id = links("/dev/serial/by-id");
        let by_path = links("/dev/serial/by-path");
        let Ok(entries) = fs::read_dir("/sys/class/tty") else {
            return Vec::new();
        };
        let mut ports = Vec::new();
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !PREFIXES.iter().any(|p| name.starts_with(p)) {
                continue;
            }
            let Ok(dev) = fs::canonicalize(e.path().join("device")) else {
                continue;
            };
            let dev_path = format!("/dev/{name}");
            let pick = |m: &HashMap<String, Vec<String>>| -> Option<String> {
                let v = m.get(&dev_path)?;
                // by-path has a "usb" and a "usbv2" variant; prefer the classic one.
                v.iter().find(|l| !l.contains("-usbv2-")).or(v.first()).cloned()
            };
            ports.push(SerialPortInfo {
                path: dev_path.clone(),
                by_id: pick(&by_id),
                by_path: pick(&by_path),
                usb: usb_info(&dev),
                hint: None,
                dev_path,
                name,
            });
        }
        ports
    }

    /// Map kernel device path → udev links pointing to it.
    fn links(dir: &str) -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                if let Ok(target) = fs::canonicalize(e.path()) {
                    map.entry(target.to_string_lossy().into_owned())
                        .or_default()
                        .push(e.path().to_string_lossy().into_owned());
                }
            }
        }
        for v in map.values_mut() {
            v.sort();
        }
        map
    }

    fn read(p: PathBuf) -> Option<String> {
        fs::read_to_string(p).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// Walk up the sysfs device path: interface directory (bInterfaceNumber),
    /// then the USB device directory (idVendor, idProduct, …).
    fn usb_info(dev: &Path) -> Option<UsbInfo> {
        let mut interface = None;
        let mut cur = Some(dev);
        while let Some(p) = cur {
            if p == Path::new("/sys/devices") || p == Path::new("/") {
                break;
            }
            if interface.is_none() {
                if let Some(n) = read(p.join("bInterfaceNumber")) {
                    interface = u8::from_str_radix(&n, 16).ok();
                }
            }
            if let Some(vid) = read(p.join("idVendor")) {
                return Some(UsbInfo {
                    vid: u16::from_str_radix(&vid, 16).ok()?,
                    pid: u16::from_str_radix(&read(p.join("idProduct"))?, 16).ok()?,
                    manufacturer: read(p.join("manufacturer")),
                    product: read(p.join("product")),
                    serial: read(p.join("serial")),
                    interface,
                    usb_path: Some(file_name(p)),
                });
            }
            cur = p.parent();
        }
        None
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use super::{SerialPortInfo, UsbInfo};

    pub fn list() -> Vec<SerialPortInfo> {
        let Ok(ports) = serialport::available_ports() else {
            return Vec::new();
        };
        ports
            .into_iter()
            // macOS: use the call-out devices (spec G-3).
            .filter(|p| !cfg!(target_os = "macos") || p.port_name.starts_with("/dev/cu."))
            .map(|p| {
                let usb = match p.port_type {
                    serialport::SerialPortType::UsbPort(u) => Some(UsbInfo {
                        vid: u.vid,
                        pid: u.pid,
                        manufacturer: u.manufacturer,
                        product: u.product,
                        serial: u.serial_number,
                        interface: None,
                        usb_path: None,
                    }),
                    _ => None,
                };
                let name = p.port_name.rsplit('/').next().unwrap_or(&p.port_name).to_string();
                SerialPortInfo {
                    path: p.port_name.clone(),
                    dev_path: p.port_name,
                    name,
                    by_id: None,
                    by_path: None,
                    usb,
                    hint: None,
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn port(name: &str, serial: Option<&str>, by_id: Option<&str>, by_path: &str) -> SerialPortInfo {
        SerialPortInfo {
            path: String::new(),
            dev_path: format!("/dev/{name}"),
            name: name.into(),
            by_id: by_id.map(str::to_string),
            by_path: Some(by_path.into()),
            usb: Some(UsbInfo {
                vid: 0x067b,
                pid: 0x2303,
                manufacturer: Some("Prolific Technology Inc.".into()),
                product: Some("USB-Serial Controller".into()),
                serial: serial.map(str::to_string),
                interface: Some(0),
                usb_path: None,
            }),
            hint: None,
        }
    }

    #[test]
    fn identical_adapters_without_serial_use_by_path() {
        // Situation on the test system: two Prolific adapters, udev creates only one by-id link.
        let mut ports = vec![
            port("ttyUSB0", None, None, "/dev/serial/by-path/a"),
            port("ttyUSB1", None, Some("/dev/serial/by-id/usb-Prolific"), "/dev/serial/by-path/b"),
        ];
        choose_stable_paths(&mut ports);
        assert_eq!(ports[0].path, "/dev/serial/by-path/a");
        assert_eq!(ports[1].path, "/dev/serial/by-path/b");
    }

    #[test]
    fn adapter_with_serial_uses_by_id() {
        let mut ports = vec![port("ttyUSB2", Some("00F40D33"), Some("/dev/serial/by-id/x"), "/dev/serial/by-path/c")];
        choose_stable_paths(&mut ports);
        assert_eq!(ports[0].path, "/dev/serial/by-id/x");
        assert!(ports[0].matches("/dev/ttyUSB2"));
        assert!(ports[0].matches("/dev/serial/by-path/c"));
    }

    #[test]
    fn yaesu_hint() {
        let mut u = port("ttyUSB2", Some("1"), None, "p").usb.unwrap();
        u.vid = 0x10c4;
        u.pid = 0xea70;
        assert_eq!(PortHint::for_usb(&u), Some(PortHint::YaesuEnhanced));
        u.interface = Some(1);
        assert_eq!(PortHint::for_usb(&u), Some(PortHint::YaesuStandard));
    }

    #[test]
    fn natural_sort() {
        assert!(natural_key("ttyUSB2") < natural_key("ttyUSB10"));
    }
}
