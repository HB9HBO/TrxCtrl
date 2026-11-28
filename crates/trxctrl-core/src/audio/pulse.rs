//! Linux backend via the PulseAudio API; works with PulseAudio and with
//! PipeWire (pipewire-pulse) – spec AU-2.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use libpulse_binding as pa;
use pa::callbacks::ListResult;
use pa::context::subscribe::InterestMaskSet;
use pa::context::{Context, FlagSet as ContextFlags, State as ContextState};
use pa::def::{BufferAttr, SinkFlagSet};
use pa::mainloop::standard::{IterateResult, Mainloop};
use pa::proplist::{Proplist, properties};
use pa::sample::{Format, Spec};
use pa::stream::{FlagSet as StreamFlags, PeekResult, State as StreamState, Stream};
use pa::volume::{ChannelVolumes, Volume, VolumeLinear};

use super::{AudioDevice, AudioState, ChannelState, Command, Direction};

/// Peak values per second delivered by the server.
const PEAK_RATE: u32 = 40;
/// Decay of the shown peak per update (falls ~60 dB in about 0.6 s).
const PEAK_DECAY: f32 = 0.72;
/// Without new values (e.g. playback device suspended) the peak decays anyway.
const PEAK_STALE: Duration = Duration::from_millis(100);
const LOOP_SLEEP: Duration = Duration::from_millis(10);
const RECONNECT_DELAY: Duration = Duration::from_secs(2);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Field order matters: Rust drops fields top to bottom, and the context must
/// go before its main loop. Otherwise freeing the context removes its events
/// (e.g. the D-Bus watch of a connection still waiting for the server) from
/// a main loop that is already freed: crash "Assertion '!e->dead' failed".
struct Connection {
    context: Context,
    mainloop: Mainloop,
}

impl Connection {
    fn open() -> Result<Connection, String> {
        let mut proplist = Proplist::new().ok_or("proplist")?;
        let _ = proplist.set_str(properties::APPLICATION_NAME, "TrxCtrl");
        let _ = proplist.set_str(properties::APPLICATION_ID, "trxctrl");
        let mainloop = Mainloop::new().ok_or("cannot create PulseAudio main loop")?;
        let mut context =
            Context::new_with_proplist(&mainloop, "TrxCtrl", &proplist).ok_or("cannot create PulseAudio context")?;
        context.connect(None, ContextFlags::NOFAIL, None).map_err(|e| format!("sound server: {e}"))?;
        let mut conn = Connection { mainloop, context };
        let start = Instant::now();
        loop {
            conn.iterate()?;
            match conn.context.get_state() {
                ContextState::Ready => return Ok(conn),
                ContextState::Failed | ContextState::Terminated => {
                    return Err("cannot connect to the sound server (PulseAudio/PipeWire)".into());
                }
                _ if start.elapsed() > CONNECT_TIMEOUT => return Err("sound server does not answer".into()),
                _ => std::thread::sleep(LOOP_SLEEP),
            }
        }
    }

    /// Process everything the server sent. One iteration dispatches only one
    /// batch; with level meters (many small packets per second) a single
    /// iteration per loop falls behind and the meters lag by seconds.
    fn iterate(&mut self) -> Result<(), String> {
        for _ in 0..200 {
            match self.mainloop.iterate(false) {
                IterateResult::Success(0) => return Ok(()),
                IterateResult::Success(_) => {}
                IterateResult::Quit(_) => return Err("main loop ended".into()),
                IterateResult::Err(e) => return Err(format!("sound server: {e}")),
            }
        }
        Ok(())
    }

    fn check(&self) -> Result<(), String> {
        match self.context.get_state() {
            ContextState::Failed | ContextState::Terminated => Err("connection to the sound server lost".into()),
            _ => Ok(()),
        }
    }

    /// Run the main loop until `done` is set.
    fn wait(&mut self, done: &Rc<Cell<bool>>) -> Result<(), String> {
        let start = Instant::now();
        while !done.get() {
            self.iterate()?;
            self.check()?;
            if start.elapsed() > CONNECT_TIMEOUT {
                return Err("sound server does not answer".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(())
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.context.disconnect();
    }
}

fn usb_id(p: &Proplist) -> Option<String> {
    let v = p.get_str(properties::DEVICE_VENDOR_ID)?;
    let d = p.get_str(properties::DEVICE_PRODUCT_ID)?;
    Some(format!("{}:{}", v.trim_start_matches("0x"), d.trim_start_matches("0x")))
}

pub(super) fn list_devices() -> Result<Vec<AudioDevice>, String> {
    let mut conn = Connection::open()?;
    let found: Rc<RefCell<Vec<AudioDevice>>> = Rc::default();
    let intro = conn.context.introspect();

    let done_sinks = Rc::new(Cell::new(false));
    {
        let (found, done) = (found.clone(), done_sinks.clone());
        intro.get_sink_info_list(move |r| match r {
            ListResult::Item(s) => found.borrow_mut().push(AudioDevice {
                name: s.name.as_deref().unwrap_or_default().to_string(),
                description: s.description.as_deref().unwrap_or_default().to_string(),
                direction: Direction::Output,
                usb_id: usb_id(&s.proplist),
                bus_path: s.proplist.get_str(properties::DEVICE_BUS_PATH),
            }),
            _ => done.set(true),
        });
    }
    let done_sources = Rc::new(Cell::new(false));
    {
        let (found, done) = (found.clone(), done_sources.clone());
        intro.get_source_info_list(move |r| match r {
            // Monitor sources only mirror a playback device (spec A-1).
            ListResult::Item(s) if s.monitor_of_sink.is_none() => found.borrow_mut().push(AudioDevice {
                name: s.name.as_deref().unwrap_or_default().to_string(),
                description: s.description.as_deref().unwrap_or_default().to_string(),
                direction: Direction::Input,
                usb_id: usb_id(&s.proplist),
                bus_path: s.proplist.get_str(properties::DEVICE_BUS_PATH),
            }),
            ListResult::Item(_) => {}
            _ => done.set(true),
        });
    }
    conn.wait(&done_sinks)?;
    conn.wait(&done_sources)?;
    let mut list = found.take();
    list.sort_by_key(|d| d.description.to_lowercase());
    Ok(list)
}

/// What the server reported about one device.
#[derive(Debug, Clone, Default)]
struct DeviceInfo {
    present: bool,
    description: String,
    volume: Option<f32>,
    channels: u8,
    muted: bool,
    /// The monitor of this sink carries the signal before volume and mute.
    monitor_pre_volume: bool,
    /// Source to record the level from (sink: its monitor source).
    meter_source: Option<String>,
}

fn volume_fraction(cv: &ChannelVolumes) -> f32 {
    cv.avg().0 as f32 / Volume::NORMAL.0 as f32
}

/// Linear amplitude factor of a volume fraction (PulseAudio's cubic curve).
fn volume_gain(fraction: f32) -> f32 {
    let v = Volume((fraction.max(0.0) * Volume::NORMAL.0 as f32).round() as u32);
    VolumeLinear::from(v).0 as f32
}

/// Peak meter: a record stream with server-side peak detection
/// (like pavucontrol), delivering 25 values per second.
struct Meter {
    source: String,
    stream: Stream,
}

impl Meter {
    /// `keep_awake = false`: the meter does not keep the device running. Used for
    /// the monitor of the playback device; otherwise the idle playback device is
    /// started, which delays the capture of the same codec by seconds.
    fn open(ctx: &mut Context, source: &str, keep_awake: bool) -> Option<Meter> {
        let spec = Spec { format: Format::FLOAT32NE, channels: 1, rate: PEAK_RATE };
        let mut stream = Stream::new(ctx, "TrxCtrl level meter", &spec, None)?;
        let attr = BufferAttr {
            maxlength: u32::MAX,
            tlength: u32::MAX,
            prebuf: u32::MAX,
            minreq: u32::MAX,
            fragsize: std::mem::size_of::<f32>() as u32,
        };
        let mut flags = StreamFlags::PEAK_DETECT | StreamFlags::ADJUST_LATENCY | StreamFlags::DONT_MOVE;
        if !keep_awake {
            flags |= StreamFlags::DONT_INHIBIT_AUTO_SUSPEND;
        }
        stream.connect_record(Some(source), Some(&attr), flags).ok()?;
        Some(Meter { source: source.to_string(), stream })
    }

    /// Highest new peak value, if any arrived.
    fn read(&mut self) -> Option<f32> {
        if self.stream.get_state() != StreamState::Ready {
            return None;
        }
        let mut peak: Option<f32> = None;
        while self.stream.readable_size().is_some_and(|n| n > 0) {
            match self.stream.peek() {
                Ok(PeekResult::Data(data)) => {
                    for c in data.chunks_exact(4) {
                        let v = f32::from_ne_bytes([c[0], c[1], c[2], c[3]]).abs();
                        peak = Some(peak.map_or(v, |p| p.max(v)));
                    }
                    let _ = self.stream.discard();
                }
                Ok(PeekResult::Hole(_)) => {
                    let _ = self.stream.discard();
                }
                Ok(PeekResult::Empty) | Err(_) => break,
            }
        }
        peak
    }

    fn failed(&self) -> bool {
        matches!(self.stream.get_state(), StreamState::Failed | StreamState::Terminated)
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        let _ = self.stream.disconnect();
    }
}

struct Session {
    conn: Connection,
    input_name: String,
    output_name: String,
    input: Rc<RefCell<DeviceInfo>>,
    output: Rc<RefCell<DeviceInfo>>,
    /// Device information must be read again (server event).
    dirty: Rc<Cell<bool>>,
    /// Sound server is PipeWire (pipewire-pulse).
    pipewire: bool,
    input_meter: Option<Meter>,
    output_meter: Option<Meter>,
    peaks: [f32; 2],
    /// Time of the last value / last decay step per meter.
    peak_times: [Instant; 2],
}

impl Session {
    fn new(input: String, output: String) -> Result<Session, String> {
        let mut conn = Connection::open()?;
        let dirty = Rc::new(Cell::new(true));
        // Spec AU-3: changes made elsewhere (pavucontrol, …) are followed.
        {
            let d = dirty.clone();
            conn.context.set_subscribe_callback(Some(Box::new(move |_, _, _| d.set(true))));
        }
        conn.context.subscribe(InterestMaskSet::SINK | InterestMaskSet::SOURCE | InterestMaskSet::SERVER, |_| {});
        let pipewire = Rc::new(Cell::new(false));
        let done = Rc::new(Cell::new(false));
        {
            let (pw, done) = (pipewire.clone(), done.clone());
            conn.context.introspect().get_server_info(move |info| {
                pw.set(info.server_name.as_deref().is_some_and(|n| n.to_lowercase().contains("pipewire")));
                done.set(true);
            });
        }
        conn.wait(&done)?;
        Ok(Session {
            conn,
            input_name: input,
            output_name: output,
            input: Rc::default(),
            output: Rc::default(),
            dirty,
            pipewire: pipewire.get(),
            input_meter: None,
            output_meter: None,
            peaks: [0.0; 2],
            peak_times: [Instant::now(); 2],
        })
    }

    /// Ask the server for the state of both devices (answers arrive asynchronously).
    fn refresh(&mut self) {
        self.dirty.set(false);
        let intro = self.conn.context.introspect();
        if self.input_name.is_empty() {
            *self.input.borrow_mut() = DeviceInfo::default();
        } else {
            let target = self.input.clone();
            let mut seen = false;
            intro.get_source_info_by_name(&self.input_name, move |r| match r {
                ListResult::Item(s) => {
                    seen = true;
                    *target.borrow_mut() = DeviceInfo {
                        present: true,
                        description: s.description.as_deref().unwrap_or_default().to_string(),
                        volume: Some(volume_fraction(&s.volume)),
                        channels: s.volume.len(),
                        muted: s.mute,
                        meter_source: s.name.as_deref().map(str::to_string),
                        ..Default::default()
                    };
                }
                ListResult::End | ListResult::Error if !seen => *target.borrow_mut() = DeviceInfo::default(),
                _ => {}
            });
        }
        if self.output_name.is_empty() {
            *self.output.borrow_mut() = DeviceInfo::default();
        } else {
            let target = self.output.clone();
            let mut seen = false;
            let pipewire = self.pipewire;
            intro.get_sink_info_by_name(&self.output_name, move |r| match r {
                ListResult::Item(s) => {
                    seen = true;
                    *target.borrow_mut() = DeviceInfo {
                        present: true,
                        description: s.description.as_deref().unwrap_or_default().to_string(),
                        volume: Some(volume_fraction(&s.volume)),
                        channels: s.volume.len(),
                        muted: s.mute,
                        // PulseAudio: only with volume in the hardware. PipeWire:
                        // for every ALSA device (virtual sinks include the volume).
                        monitor_pre_volume: s.flags.contains(SinkFlagSet::HW_VOLUME_CTRL)
                            || (pipewire && s.proplist.get_str(properties::DEVICE_API).as_deref() == Some("alsa")),
                        meter_source: s.monitor_source_name.as_deref().map(str::to_string),
                    };
                }
                ListResult::End | ListResult::Error if !seen => *target.borrow_mut() = DeviceInfo::default(),
                _ => {}
            });
        }
    }

    /// Open or close the level meters to match the devices.
    fn update_meters(&mut self) {
        let [p_in, p_out] = &mut self.peaks;
        for (info, meter, peak, keep_awake) in
            [(&self.input, &mut self.input_meter, p_in, true), (&self.output, &mut self.output_meter, p_out, false)]
        {
            let wanted = info.borrow().meter_source.clone();
            let current = meter.as_ref().filter(|m| !m.failed()).map(|m| m.source.clone());
            if wanted != current {
                *meter = wanted.and_then(|src| Meter::open(&mut self.conn.context, &src, keep_awake));
                *peak = 0.0;
            }
        }
    }

    fn read_peaks(&mut self) {
        // With hardware volume the monitor of a playback device carries the
        // signal *before* the device volume, so the output meter would not
        // follow the slider. Apply volume and mute here so it shows what goes
        // to the transceiver. Software volume is already in the monitor.
        let out_gain = {
            let o = self.output.borrow();
            match (o.monitor_pre_volume, o.muted) {
                (false, _) => 1.0,
                (true, true) => 0.0,
                (true, false) => o.volume.map_or(1.0, volume_gain),
            }
        };
        let now = Instant::now();
        let [p_in, p_out] = &mut self.peaks;
        let [t_in, t_out] = &mut self.peak_times;
        for (meter, peak, time, gain) in
            [(&mut self.input_meter, p_in, t_in, 1.0), (&mut self.output_meter, p_out, t_out, out_gain)]
        {
            if meter.is_none() {
                *peak = 0.0;
                continue;
            }
            if let Some(v) = meter.as_mut().and_then(Meter::read) {
                *peak = (v * gain).max(*peak * PEAK_DECAY).min(1.0);
                *time = now;
            } else if now.duration_since(*time) >= PEAK_STALE {
                *peak *= PEAK_DECAY;
                if *peak < 1e-4 {
                    *peak = 0.0;
                }
                *time = now - (PEAK_STALE - Duration::from_secs(1) / PEAK_RATE);
            }
        }
    }

    fn set_volume(&mut self, dir: Direction, volume: f32) {
        let (name, info) = match dir {
            Direction::Input => (&self.input_name, &self.input),
            Direction::Output => (&self.output_name, &self.output),
        };
        let channels = info.borrow().channels;
        if name.is_empty() || channels == 0 {
            return;
        }
        let mut cv = ChannelVolumes::default();
        cv.set(channels, Volume((volume.clamp(0.0, 1.0) * Volume::NORMAL.0 as f32).round() as u32));
        // Show the new value at once; the server event confirms it.
        info.borrow_mut().volume = Some(volume);
        let mut intro = self.conn.context.introspect();
        match dir {
            Direction::Input => drop(intro.set_source_volume_by_name(name, &cv, None)),
            Direction::Output => drop(intro.set_sink_volume_by_name(name, &cv, None)),
        }
    }

    fn set_mute(&mut self, dir: Direction, mute: bool) {
        let name = match dir {
            Direction::Input => &self.input_name,
            Direction::Output => &self.output_name,
        };
        if name.is_empty() {
            return;
        }
        let mut intro = self.conn.context.introspect();
        match dir {
            Direction::Input => drop(intro.set_source_mute_by_name(name, mute, None)),
            Direction::Output => drop(intro.set_sink_mute_by_name(name, mute, None)),
        }
    }

    fn publish(&self, state: &Arc<Mutex<AudioState>>) {
        let channel = |name: &str, info: &DeviceInfo, peak: f32| ChannelState {
            device: name.to_string(),
            present: info.present,
            description: info.description.clone(),
            volume: info.volume,
            muted: info.muted,
            peak,
        };
        let new = AudioState {
            connected: true,
            error: None,
            input: channel(&self.input_name, &self.input.borrow(), self.peaks[0]),
            output: channel(&self.output_name, &self.output.borrow(), self.peaks[1]),
        };
        let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
        if *s != new {
            *s = new;
        }
    }
}

impl Drop for Session {
    /// The meter streams belong to the context: close them before `conn`
    /// frees context and main loop.
    fn drop(&mut self) {
        self.input_meter = None;
        self.output_meter = None;
    }
}

enum Next {
    Quit,
    Reconnect(String),
}

fn session(
    rx: &mpsc::Receiver<Command>,
    state: &Arc<Mutex<AudioState>>,
    input: &mut String,
    output: &mut String,
) -> Next {
    let mut s = match Session::new(input.clone(), output.clone()) {
        Ok(s) => s,
        Err(e) => return Next::Reconnect(e),
    };
    loop {
        // Commands; several volume changes in a row (slider drag) only need the last one.
        let mut volumes: [Option<f32>; 2] = [None; 2];
        loop {
            match rx.try_recv() {
                Ok(Command::Quit) | Err(TryRecvError::Disconnected) => return Next::Quit,
                Ok(Command::SetDevices { input: i, output: o }) => {
                    *input = i.clone();
                    *output = o.clone();
                    s.input_name = i;
                    s.output_name = o;
                    s.dirty.set(true);
                }
                Ok(Command::SetVolume(dir, v)) => volumes[dir as usize] = Some(v),
                Ok(Command::SetMute(dir, m)) => s.set_mute(dir, m),
                Err(TryRecvError::Empty) => break,
            }
        }
        if s.dirty.get() {
            s.refresh();
        }
        for (dir, v) in [(Direction::Input, volumes[0]), (Direction::Output, volumes[1])] {
            if let Some(v) = v {
                s.set_volume(dir, v);
            }
        }
        if let Err(e) = s.conn.iterate().and_then(|_| s.conn.check()) {
            return Next::Reconnect(e);
        }
        s.update_meters();
        s.read_peaks();
        s.publish(state);
        std::thread::sleep(LOOP_SLEEP);
    }
}

pub(super) fn run(rx: mpsc::Receiver<Command>, state: Arc<Mutex<AudioState>>) {
    let (mut input, mut output) = {
        let s = state.lock().unwrap_or_else(|e| e.into_inner());
        (s.input.device.clone(), s.output.device.clone())
    };
    loop {
        match session(&rx, &state, &mut input, &mut output) {
            Next::Quit => return,
            Next::Reconnect(e) => {
                tracing::warn!("audio: {e}");
                {
                    let mut s = state.lock().unwrap_or_else(|e| e.into_inner());
                    s.connected = false;
                    s.error = Some(e);
                    s.input.peak = 0.0;
                    s.output.peak = 0.0;
                }
                // Wait before reconnecting, but react to commands.
                let until = Instant::now() + RECONNECT_DELAY;
                while Instant::now() < until {
                    match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(Command::Quit) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        Ok(Command::SetDevices { input: i, output: o }) => {
                            input = i;
                            output = o;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}
