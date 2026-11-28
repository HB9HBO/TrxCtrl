//! Audio devices of the transceiver: volume, mute and level meters
//! (spec chapter 9).
//!
//! The volume works like in pavucontrol on the sound server's device
//! (Linux: PulseAudio or PipeWire). The backend runs in its own thread;
//! [`AudioHandle`] sends commands to it and reads its state.

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

#[cfg(target_os = "linux")]
mod pulse;

/// Input = RX audio from the transceiver (capture device),
/// output = TX audio to the transceiver (playback device).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Input,
    Output,
}

/// An audio device as offered in the settings (spec G-7).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioDevice {
    /// Stable internal name (Linux: sink/source name), stored in the configuration.
    pub name: String,
    pub description: String,
    pub direction: Direction,
    /// USB vendor:product, e.g. `08bb:29c3`.
    pub usb_id: Option<String>,
    /// Device path, e.g. `pci-0000:07:00.3-usb-0:1.2:1.0`.
    pub bus_path: Option<String>,
}

impl AudioDevice {
    /// One line for the device list: description, USB ID and USB port.
    pub fn label(&self) -> String {
        let mut parts = vec![self.description.clone()];
        if let Some(id) = &self.usb_id {
            parts.push(id.clone());
        }
        if let Some(port) = self.bus_path.as_deref().and_then(usb_port) {
            parts.push(format!("USB {port}"));
        }
        parts.join(" · ")
    }
}

/// USB port chain of a device path: `…-usb-0:1.2:1.0` → `1.2`.
pub fn usb_port(path: &str) -> Option<&str> {
    let idx = path.find("-usb")?;
    let rest = &path[idx + 4..];
    let start = rest.find(':')? + 1;
    let chain = &rest[start..];
    let end = chain.find(':').unwrap_or(chain.len());
    let chain = &chain[..end];
    (!chain.is_empty()).then_some(chain)
}

/// Key of the USB hub a device is connected to (controller + parent port).
/// Transceivers like the FTDX-10 contain a hub with the serial and the
/// audio chip, so both share this key (spec G-9).
pub fn usb_hub(path: &str) -> Option<String> {
    // Accept full paths like `/dev/serial/by-path/pci-…`.
    let path = path.rsplit('/').next().unwrap_or(path);
    let controller = &path[..path.find("-usb")?];
    let (parent, _) = usb_port(path)?.rsplit_once('.')?;
    Some(format!("{controller}|{parent}"))
}

/// State of one direction.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ChannelState {
    /// Configured device name; empty = none configured.
    pub device: String,
    /// The device exists on the sound server.
    pub present: bool,
    pub description: String,
    /// Volume 0.0–1.0 (= 0–100 % in pavucontrol); may be above 1.0 if set elsewhere.
    pub volume: Option<f32>,
    pub muted: bool,
    /// Signal peak 0.0–1.0 (linear), decaying.
    pub peak: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AudioState {
    /// Connected to the sound server.
    pub connected: bool,
    pub error: Option<String>,
    pub input: ChannelState,
    pub output: ChannelState,
}

impl AudioState {
    pub fn channel(&self, dir: Direction) -> &ChannelState {
        match dir {
            Direction::Input => &self.input,
            Direction::Output => &self.output,
        }
    }
}

#[derive(Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
enum Command {
    SetDevices { input: String, output: String },
    SetVolume(Direction, f32),
    SetMute(Direction, bool),
    Quit,
}

/// Handle to the audio backend thread.
pub struct AudioHandle {
    tx: mpsc::Sender<Command>,
    state: Arc<Mutex<AudioState>>,
    thread: Option<JoinHandle<()>>,
}

impl AudioHandle {
    /// Start the backend for the given devices (empty = none).
    pub fn start(input: &str, output: &str) -> AudioHandle {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(AudioState {
            input: ChannelState { device: input.to_string(), ..Default::default() },
            output: ChannelState { device: output.to_string(), ..Default::default() },
            ..Default::default()
        }));
        let shared = state.clone();
        let thread = std::thread::Builder::new().name("audio".into()).spawn(move || backend_main(rx, shared)).ok();
        AudioHandle { tx, state, thread }
    }

    pub fn set_devices(&self, input: &str, output: &str) {
        let _ = self.tx.send(Command::SetDevices { input: input.to_string(), output: output.to_string() });
    }

    /// Set the volume 0.0–1.0 (spec AU-6: never above 100 %).
    pub fn set_volume(&self, dir: Direction, volume: f32) {
        let _ = self.tx.send(Command::SetVolume(dir, volume.clamp(0.0, 1.0)));
    }

    pub fn set_mute(&self, dir: Direction, mute: bool) {
        let _ = self.tx.send(Command::SetMute(dir, mute));
    }

    pub fn state(&self) -> AudioState {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Quit);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// All capture and playback devices (without monitor sources).
pub fn list_devices() -> Result<Vec<AudioDevice>, String> {
    #[cfg(target_os = "linux")]
    {
        pulse::list_devices()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err(NOT_SUPPORTED.to_string())
    }
}

#[cfg(not(target_os = "linux"))]
const NOT_SUPPORTED: &str = "audio control is not available on this platform yet";

#[cfg(target_os = "linux")]
fn backend_main(rx: mpsc::Receiver<Command>, state: Arc<Mutex<AudioState>>) {
    pulse::run(rx, state);
}

#[cfg(not(target_os = "linux"))]
fn backend_main(rx: mpsc::Receiver<Command>, state: Arc<Mutex<AudioState>>) {
    state.lock().unwrap_or_else(|e| e.into_inner()).error = Some(NOT_SUPPORTED.to_string());
    while let Ok(cmd) = rx.recv() {
        if matches!(cmd, Command::Quit) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usb_paths() {
        let audio = "pci-0000:07:00.3-usb-0:1.2:1.0";
        let serial = "/dev/serial/by-path/pci-0000:07:00.3-usb-0:1.1:1.0-port0";
        let serial_v2 = "pci-0000:07:00.3-usbv2-0:1.1:1.0-port0";
        assert_eq!(usb_port(audio), Some("1.2"));
        assert_eq!(usb_port(serial_v2), Some("1.1"));
        assert_eq!(usb_hub(audio), usb_hub(serial));
        assert_eq!(usb_hub(audio), usb_hub(serial_v2));
        assert_ne!(usb_hub(audio), usb_hub("pci-0000:0e:00.3-usb-0:4.1.1:1.0-port0"));
        // Directly at a root port: no hub.
        assert_eq!(usb_hub("pci-0000:07:00.3-usb-0:3:1.0"), None);
    }

    #[test]
    fn label() {
        let d = AudioDevice {
            name: "x".into(),
            description: "PCM2903C Audio CODEC".into(),
            direction: Direction::Output,
            usb_id: Some("08bb:29c3".into()),
            bus_path: Some("pci-0000:07:00.3-usb-0:1.2:1.0".into()),
        };
        assert_eq!(d.label(), "PCM2903C Audio CODEC · 08bb:29c3 · USB 1.2");
    }
}
