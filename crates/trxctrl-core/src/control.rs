//! Frontend-independent control of TrxCtrl: one active profile with its
//! station (rigctld + rig controller), audio, band memory and tuning.
//!
//! The TUI (and later the web interface) drive everything through
//! [`Control`]; they only draw the state and call its methods. [`Control::tick`]
//! must be called regularly (e.g. every 50–100 ms).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio::runtime::Runtime;
use tokio::sync::{broadcast, watch};

use crate::audio::{AudioHandle, AudioState, Direction};
use crate::bands;
use crate::config::{Profile, Settings, TuneMethod};
use crate::i18n::I18n;
use crate::mode::Mode;
use crate::rig::{RigCommand, RigState, other_vfo};
use crate::station::{StationHandle, StationStatus};
use crate::tune::{TuneProgress, TuneRun};

/// Band memory is written this long after the last change (spec BW-4).
const BAND_SAVE_DELAY: Duration = Duration::from_secs(5);
/// Lines of the rigctld log kept in memory.
pub const LOG_LINES: usize = 500;

/// Something the frontend should tell the user.
#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// Tuning was stopped after the timeout.
    TuneTimedOut,
    /// Saving the settings failed.
    SaveFailed(String),
}

pub struct Control {
    rt: Runtime,
    path: PathBuf,
    settings: Settings,
    station: StationHandle,
    /// Profile the station was created with.
    station_profile: Profile,
    status: watch::Receiver<StationStatus>,
    rig: watch::Receiver<RigState>,
    log_rx: broadcast::Receiver<String>,
    log: VecDeque<String>,
    audio: AudioHandle,
    audio_devices: (String, String),
    tune: Option<TuneRun>,
    bands_dirty: Option<Instant>,
    notices: Vec<Notice>,
    shut_down: bool,
}

impl Control {
    /// Create the control for the active profile (or `profile`, name or id).
    /// Starts rigctld when the profile asks for it (spec S-5).
    pub fn new(path: PathBuf, mut settings: Settings, profile: Option<&str>) -> Result<Control, String> {
        if let Some(name) = profile {
            let id = settings.find_profile(name).map(|p| p.id).ok_or_else(|| format!("unknown profile '{name}'"))?;
            settings.general.active_profile = id;
        }
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| format!("tokio runtime: {e}"))?;
        let profile = settings.active_profile().clone();
        let station = {
            let _guard = rt.enter();
            StationHandle::spawn(profile.clone())
        };
        let audio_devices = (profile.audio.input_device.clone(), profile.audio.output_device.clone());
        let control = Control {
            status: station.status(),
            rig: station.rig_state(),
            log_rx: station.subscribe_log(),
            log: VecDeque::new(),
            audio: AudioHandle::start(&audio_devices.0, &audio_devices.1),
            audio_devices,
            station,
            station_profile: profile.clone(),
            rt,
            path,
            settings,
            tune: None,
            bands_dirty: None,
            notices: Vec::new(),
            shut_down: false,
        };
        if profile.autostart {
            control.start();
        }
        Ok(control)
    }

    // -------------------------------------------------------------------
    // State

    pub fn settings_path(&self) -> &std::path::Path {
        &self.path
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    pub fn profile(&self) -> &Profile {
        self.settings.active_profile()
    }

    pub fn status(&self) -> StationStatus {
        self.status.borrow().clone()
    }

    pub fn rig(&self) -> RigState {
        self.rig.borrow().clone()
    }

    pub fn audio(&self) -> AudioState {
        self.audio.state()
    }

    /// rigctld runs, the rig answers: commands make sense.
    pub fn running(&self) -> bool {
        matches!(*self.status.borrow(), StationStatus::Running { .. }) && self.rig.borrow().rig_responding
    }

    pub fn is_tuning(&self) -> bool {
        self.tune.is_some()
    }

    /// Tuning is possible with the method of the profile.
    pub fn can_tune(&self) -> bool {
        self.profile().tune.method == TuneMethod::Tuner
    }

    pub fn log(&self) -> &VecDeque<String> {
        &self.log
    }

    /// Notices since the last call.
    pub fn take_notices(&mut self) -> Vec<Notice> {
        std::mem::take(&mut self.notices)
    }

    /// TrxCtrl started rigctld itself and it is still active.
    pub fn owns_rigctld(&self) -> bool {
        let st = self.status.borrow();
        st.is_active() && !st.is_external()
    }

    /// Index of the band of the current frequency.
    pub fn current_band(&self) -> Option<usize> {
        let f = self.rig.borrow().freq?;
        bands::band_index_for(&self.profile().bands, f)
    }

    pub fn runtime(&self) -> &Runtime {
        &self.rt
    }

    // -------------------------------------------------------------------
    // Regular work

    /// Process log lines, band memory, tuning and delayed saving.
    pub fn tick(&mut self) {
        loop {
            match self.log_rx.try_recv() {
                Ok(line) => {
                    if self.log.len() >= LOG_LINES {
                        self.log.pop_front();
                    }
                    self.log.push_back(line);
                }
                Err(broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
        let rig = self.rig();
        self.track_bands(&rig);
        self.track_tune(&rig);
        if self.bands_dirty.is_some_and(|t| t.elapsed() > BAND_SAVE_DELAY) {
            self.save_bands_now();
        }
    }

    /// Spec BW-2: remember frequency and mode of VFO A for the current band.
    fn track_bands(&mut self, rig: &RigState) {
        if !rig.rig_responding || rig.ptt || !rig.on_vfo_a() {
            return;
        }
        if let (Some(f), Some(m)) = (rig.freq, rig.mode.as_ref()) {
            if bands::remember(&mut self.settings.active_profile_mut().bands, f, m) {
                self.bands_dirty = Some(Instant::now());
            }
        }
    }

    fn track_tune(&mut self, rig: &RigState) {
        let Some(run) = &mut self.tune else { return };
        match run.track(rig) {
            TuneProgress::Running => {}
            TuneProgress::Done => self.finish_tune(false),
            TuneProgress::TimedOut => {
                self.notices.push(Notice::TuneTimedOut);
                self.finish_tune(true);
            }
        }
    }

    // -------------------------------------------------------------------
    // rigctld

    pub fn start(&self) {
        let h = self.station.clone();
        self.rt.spawn(async move { h.start().await });
    }

    pub fn stop(&self) {
        let h = self.station.clone();
        self.rt.spawn(async move { h.stop().await });
    }

    pub fn toggle_rigctld(&mut self) {
        if self.status.borrow().is_active() {
            self.stop();
        } else {
            // Settings changed since the station was created: use the new ones.
            if self.station_profile.rigctld != self.profile().rigctld {
                self.replace_station(false, false);
            }
            self.start();
        }
    }

    /// The rigctld settings were changed since the station was created.
    pub fn rigctld_settings_changed(&self) -> bool {
        self.station_profile.rigctld != self.profile().rigctld
    }

    /// Restart rigctld with the current settings of the profile.
    pub fn restart_rigctld(&mut self) {
        self.tune = None;
        self.replace_station(true, true);
    }

    fn replace_station(&mut self, stop_old: bool, start_new: bool) {
        let external = self.status.borrow().is_external();
        self.rt.block_on(self.station.shutdown(stop_old && !external));
        let profile = self.profile().clone();
        let station = {
            let _guard = self.rt.enter();
            StationHandle::spawn(profile.clone())
        };
        self.status = station.status();
        self.rig = station.rig_state();
        self.log_rx = station.subscribe_log();
        self.station = station;
        self.station_profile = profile;
        if start_new {
            self.start();
        }
    }

    /// Switch to another profile; `stop_old` stops the own rigctld of the
    /// current profile first and then starts the new one.
    pub fn switch_profile(&mut self, id: u32, stop_old: bool) {
        if id == self.profile().id || self.settings.set_active(id).is_err() {
            return;
        }
        self.tune = None;
        self.save_bands_now();
        self.save();
        let autostart = self.profile().autostart;
        self.replace_station(stop_old, stop_old || autostart);
        self.sync_audio_devices();
    }

    /// Use changed settings (e.g. from a settings dialog) and save them.
    pub fn apply_settings(&mut self, new: Settings) {
        let switch = new.general.active_profile != self.station_profile.id;
        self.settings = new;
        self.save();
        if switch {
            self.tune = None;
            self.replace_station(true, false);
        }
        self.sync_audio_devices();
    }

    fn sync_audio_devices(&mut self) {
        let a = &self.profile().audio;
        let wanted = (a.input_device.clone(), a.output_device.clone());
        if wanted != self.audio_devices {
            self.audio.set_devices(&wanted.0, &wanted.1);
            self.audio_devices = wanted;
        }
    }

    // -------------------------------------------------------------------
    // Rig

    pub fn send(&self, cmd: RigCommand) {
        self.station.command_nowait(cmd);
    }

    pub fn set_freq(&self, hz: u64) {
        self.send(RigCommand::SetFreq(hz));
    }

    pub fn set_mode(&self, mode: Mode) {
        self.send(RigCommand::SetMode(mode));
    }

    /// Power setting in watts (needs the maximum power reported by the rig).
    pub fn set_power_watts(&self, watts: f64) {
        let rig = self.rig.borrow();
        if let Some(max) = rig.max_power_w.filter(|m| *m > 0.0) {
            self.send(RigCommand::SetLevel("RFPOWER".into(), (watts / max).clamp(0.0, 1.0)));
        }
    }

    pub fn set_ptt(&self, on: bool) {
        self.send(RigCommand::SetPtt(on));
    }

    /// Spec H-4: switch to the other VFO (not while transmitting).
    pub fn toggle_vfo(&self) {
        let rig = self.rig.borrow();
        if rig.ptt {
            return;
        }
        if let Some(v) = &rig.vfo {
            self.send(RigCommand::SetVfo(other_vfo(v).into()));
        }
    }

    /// Spec BW-3: save the band we leave (VFO A only), then recall the target.
    /// Not while transmitting (BW-5).
    pub fn select_band(&mut self, idx: usize) {
        let rig = self.rig();
        if rig.ptt || idx >= self.profile().bands.len() {
            return;
        }
        if let (Some(f), Some(m), true) = (rig.freq, rig.mode.as_ref(), rig.on_vfo_a()) {
            if bands::remember(&mut self.settings.active_profile_mut().bands, f, m) {
                self.bands_dirty = Some(Instant::now());
            }
        }
        let (f, m) = self.profile().bands[idx].recall();
        self.set_freq(f);
        self.set_mode(m);
    }

    /// Start tuning, or stop a running tune (spec T-*).
    pub fn toggle_tune(&mut self) {
        if self.tune.is_some() {
            self.finish_tune(true);
            return;
        }
        let rig = self.rig();
        if !self.can_tune() || rig.ptt {
            return;
        }
        let (run, commands) = TuneRun::start(&self.profile().tune, &rig);
        for c in commands {
            self.send(c);
        }
        self.tune = Some(run);
    }

    fn finish_tune(&mut self, stop_tx: bool) {
        let Some(run) = self.tune.take() else { return };
        for c in run.finish(stop_tx) {
            self.send(c);
        }
    }

    /// Esc: stop tuning and transmitting at once (spec Q-1).
    pub fn abort_tx(&mut self) {
        if self.tune.is_some() {
            self.finish_tune(true);
        } else if self.rig.borrow().ptt {
            self.set_ptt(false);
        }
    }

    // -------------------------------------------------------------------
    // Audio

    pub fn set_volume(&self, dir: Direction, volume: f32) {
        self.audio.set_volume(dir, volume);
    }

    pub fn set_mute(&self, dir: Direction, mute: bool) {
        self.audio.set_mute(dir, mute);
    }

    // -------------------------------------------------------------------
    // Saving and shutdown

    pub fn save(&mut self) {
        if let Err(e) = self.settings.save(&self.path) {
            self.notices.push(Notice::SaveFailed(e.to_string()));
        }
    }

    fn save_bands_now(&mut self) {
        if self.bands_dirty.take().is_some() {
            self.save();
        }
    }

    /// End everything (spec D-6, Q-1): stop tuning/transmitting, save the
    /// band memory and end the station. Idempotent.
    pub fn shutdown(&mut self, stop_rigctld: bool) {
        if self.shut_down {
            return;
        }
        if self.tune.is_some() || self.rig.borrow().ptt {
            self.abort_tx();
            let station = self.station.clone();
            let _ =
                self.rt.block_on(async { tokio::time::timeout(Duration::from_secs(1), station.set_ptt(false)).await });
        }
        self.save_bands_now();
        self.rt.block_on(self.station.shutdown(stop_rigctld));
        self.shut_down = true;
    }
}

impl Drop for Control {
    fn drop(&mut self) {
        // Not closed through a frontend: be safe, leave rigctld as is.
        self.shutdown(false);
    }
}

/// Status text of the station, translated (spec Q-3).
pub fn status_text(st: &StationStatus, i: &I18n) -> String {
    let ext = |e: bool| if e { format!(" · {}", i.t("status-external")) } else { String::new() };
    match st {
        StationStatus::Stopped => i.t("status-stopped").into(),
        StationStatus::Starting => i.t("status-starting").into(),
        StationStatus::Connecting { external } => format!("{}{}", i.t("status-connecting"), ext(*external)),
        StationStatus::Running { external } => format!("{}{}", i.t("status-running"), ext(*external)),
        StationStatus::NoRigResponse { external } => format!("{}{}", i.t("status-no-rig"), ext(*external)),
        StationStatus::Stopping => i.t("status-stopping").into(),
        StationStatus::Error(e) => i.tf("status-error", &[("error", e)]),
    }
}
