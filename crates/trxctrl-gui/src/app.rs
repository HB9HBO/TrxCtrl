//! Main window (spec chapter 8).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};
use trxctrl_core::audio::{AudioHandle, Direction};

use egui::{Align, Button, Color32, ComboBox, Key, Layout, RichText, Ui, ViewportCommand};
use tokio::sync::{broadcast, watch};

use trxctrl_core::bands;
use trxctrl_core::config::{OnExit, TuneMethod, UI_SCALE_MAX, UI_SCALE_MIN};
use trxctrl_core::freq::{format_freq, parse_freq};
use trxctrl_core::i18n::I18n;
use trxctrl_core::rig::RigCommand;
use trxctrl_core::station::Indicator;
use trxctrl_core::tune::{TuneProgress, TuneRun};
use trxctrl_core::tune_lock::{TuneLock, TuneOwner};
use trxctrl_core::{Mode, Profile, RigState, Settings, StationHandle, StationStatus};

use crate::settings::{DialogResult, SettingsDialog};
use crate::theme;
use crate::widgets::{self, Zone};

/// Optimistic values (mouse wheel, slider) are shown this long before the
/// value reported by the rig takes over again.
const PENDING_HOLD: Duration = Duration::from_millis(1500);
/// Band memory is written this long after the last change (spec BW-4).
const BAND_SAVE_DELAY: Duration = Duration::from_secs(5);
const LOG_LINES: usize = 500;

/// Level meter: peak (linear 0..1) shown on a −60…0 dB scale.
/// Name of this frontend in the tune lock.
const GUI: &str = "GUI";

fn level_display(peak: f32, usable: bool) -> (Option<f32>, String) {
    if !usable {
        return (None, "--".into());
    }
    if peak <= 0.001 {
        return (Some(0.0), "−60 dB".into());
    }
    let db = 20.0 * peak.log10();
    (Some(((db + 60.0) / 60.0).clamp(0.0, 1.0)), format!("{db:.0} dB"))
}

pub struct TrxApp {
    rt: tokio::runtime::Runtime,
    path: PathBuf,
    settings: Settings,
    i18n: Rc<I18n>,
    first_run: bool,

    station: StationHandle,
    /// Profile the current station was created with.
    station_profile: Profile,
    status: watch::Receiver<StationStatus>,
    rig: watch::Receiver<RigState>,
    log_rx: broadcast::Receiver<String>,
    log: VecDeque<String>,
    show_log: bool,

    dialog: Option<SettingsDialog>,
    freq_input: Option<String>,
    pending_freq: Option<(u64, Instant)>,
    pending_power: Option<(f64, Instant)>,
    /// Audio backend (spec chapter 9).
    audio: AudioHandle,
    /// Devices handed to the audio backend (input, output).
    audio_devices: (String, String),
    /// Volume in % set with the controls, until the sound server confirms it.
    audio_pending: [Option<(f32, Instant)>; 2],
    tune: Option<TuneRun>,
    /// Tune lock shared with TUI/web programs on the same rigctld.
    tune_lock: TuneLock,
    locked_notice: Option<Instant>,
    wheel_accum: f32,
    /// Common height of the meter and power groups (from the last frame).
    row_height: f32,
    /// Frames until the window height is fitted to the content (0 = done).
    fit_frames: u8,
    /// Settings changed (band memory, scaling) and not yet saved.
    bands_dirty: Option<Instant>,
    /// Zoom factor last applied to egui.
    zoom_applied: f32,
    /// Frames to wait before detecting zoom changes made with Ctrl +/-.
    zoom_settle: u8,

    exit_dialog: bool,
    shut_down: bool,
    /// Termination signals received (Ctrl+C in the terminal, SIGTERM, SIGHUP).
    signals: Arc<AtomicU32>,
    /// Signals already handled.
    signals_seen: u32,
    switch_to: Option<u32>,
    restart_prompt: bool,
    error: Option<String>,
    #[cfg(feature = "dev-screenshot")]
    devshot: Option<crate::devshot::DevShot>,
}

/// Count termination signals and wake the GUI; replaces the default action
/// (end the process at once), so rigctld is handled as configured.
fn watch_signals(rt: &tokio::runtime::Runtime, ctx: &egui::Context) -> Arc<AtomicU32> {
    let count = Arc::new(AtomicU32::new(0));
    let (c, ctx) = (count.clone(), ctx.clone());
    rt.spawn(async move {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{SignalKind, signal};
            let (Ok(mut int), Ok(mut term), Ok(mut hup)) =
                (signal(SignalKind::interrupt()), signal(SignalKind::terminate()), signal(SignalKind::hangup()))
            else {
                return;
            };
            loop {
                tokio::select! {
                    _ = int.recv() => {}
                    _ = term.recv() => {}
                    _ = hup.recv() => {}
                }
                c.fetch_add(1, Ordering::SeqCst);
                ctx.request_repaint();
            }
        }
        #[cfg(not(unix))]
        while tokio::signal::ctrl_c().await.is_ok() {
            c.fetch_add(1, Ordering::SeqCst);
            ctx.request_repaint();
        }
    });
    count
}

/// Font size of the band and mode display.
const SELECTOR_SIZE: f32 = 22.0;

impl TrxApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        path: PathBuf,
        settings: Option<Settings>,
        profile: Option<String>,
    ) -> Self {
        theme::apply(&cc.egui_ctx);
        let first_run = settings.is_none();
        let mut settings = settings.unwrap_or_default();
        let mut error = None;
        if let Some(name) = profile {
            match settings.find_profile(&name).map(|p| p.id) {
                Some(id) => settings.general.active_profile = id,
                None => error = Some(format!("unknown profile '{name}'")),
            }
        }
        let rt =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("tokio runtime");
        let signals = watch_signals(&rt, &cc.egui_ctx);
        let profile = settings.active_profile().clone();
        let station = {
            let _guard = rt.enter();
            StationHandle::spawn(profile.clone())
        };
        let dialog = first_run.then(|| SettingsDialog::new(&settings, &path, true, None, &cc.egui_ctx));
        let app = TrxApp {
            i18n: Rc::new(I18n::new(&settings.general.language)),
            status: station.status(),
            rig: station.rig_state(),
            log_rx: station.subscribe_log(),
            station,
            station_profile: profile.clone(),
            rt,
            path,
            settings,
            first_run,
            log: VecDeque::new(),
            show_log: false,
            dialog,
            freq_input: None,
            pending_freq: None,
            pending_power: None,
            audio: AudioHandle::start(&profile.audio.input_device, &profile.audio.output_device),
            audio_devices: (profile.audio.input_device.clone(), profile.audio.output_device.clone()),
            audio_pending: [None; 2],
            tune: None,
            tune_lock: TuneLock::new(&profile.rigctld),
            locked_notice: None,
            wheel_accum: 0.0,
            row_height: 0.0,
            fit_frames: FIT_FRAMES,
            bands_dirty: None,
            zoom_applied: 1.0,
            zoom_settle: 0,
            exit_dialog: false,
            signals,
            signals_seen: 0,
            shut_down: false,
            switch_to: None,
            restart_prompt: false,
            error,
            #[cfg(feature = "dev-screenshot")]
            devshot: crate::devshot::DevShot::from_env(),
        };
        if !first_run && profile.autostart {
            app.start();
        }
        app
    }

    // -----------------------------------------------------------------------
    // Station handling

    fn start(&self) {
        let h = self.station.clone();
        self.rt.spawn(async move { h.start().await });
    }

    fn stop(&self) {
        let h = self.station.clone();
        self.rt.spawn(async move { h.stop().await });
    }

    /// Send a command to the rig; refused while anyone tunes.
    fn send(&mut self, cmd: RigCommand) {
        if !self.refuse() {
            self.cmd(cmd);
        }
    }

    fn cmd(&self, cmd: RigCommand) {
        self.station.command_nowait(cmd);
    }

    /// Who tunes: this GUI or another program on the same rigctld.
    fn tune_owner(&self) -> Option<TuneOwner> {
        if self.tune.is_some() {
            Some(TuneOwner::Own(GUI.into()))
        } else {
            self.tune_lock.other().map(|o| TuneOwner::Other(o.into()))
        }
    }

    /// While anyone tunes, the rig must not be changed (only the tuner stops it).
    fn rig_locked(&self) -> bool {
        self.tune_owner().is_some()
    }

    /// Refuse an action while tuning; tells the user (rate limited).
    fn refuse(&mut self) -> bool {
        let Some(owner) = self.tune_owner() else { return false };
        if self.locked_notice.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.locked_notice = Some(Instant::now());
            self.error = Some(self.i18n.tf("tune-locked", &[("who", owner.name())]));
        }
        true
    }

    fn spawn_station(&mut self) {
        let profile = self.settings.active_profile().clone();
        let station = {
            let _guard = self.rt.enter();
            StationHandle::spawn(profile.clone())
        };
        self.status = station.status();
        self.rig = station.rig_state();
        self.log_rx = station.subscribe_log();
        self.station = station;
        if profile.rigctld != self.station_profile.rigctld {
            self.tune = None;
            self.tune_lock = TuneLock::new(&profile.rigctld);
        }
        self.station_profile = profile;
    }

    /// Replace the station by one for the (new) active profile.
    fn replace_station(&mut self, stop_old: bool, start_new: bool) {
        let external = self.status.borrow().is_external();
        self.rt.block_on(self.station.shutdown(stop_old && !external));
        self.spawn_station();
        if start_new {
            self.start();
        }
    }

    fn toggle_rigctld(&mut self) {
        if self.refuse() {
            return;
        }
        let st = self.status.borrow().clone();
        if st.is_active() {
            self.stop();
        } else {
            // Settings changed since the station was created: use the new ones.
            if self.station_profile.rigctld != self.settings.active_profile().rigctld {
                self.replace_station(false, false);
            }
            self.start();
        }
    }

    /// End the station before closing (spec D-6, Q-1). Idempotent.
    fn shutdown(&mut self, stop_rigctld: bool) {
        if self.shut_down {
            return;
        }
        self.rt.block_on(self.station.shutdown(stop_rigctld));
        self.save_bands_now();
        self.shut_down = true;
    }

    /// Ctrl+C in the terminal etc.: close like the window button, i.e. with
    /// the configured behaviour for rigctld. A second signal (e.g. while the
    /// question is open) ends at once and leaves rigctld running.
    fn handle_signals(&mut self, ctx: &egui::Context) {
        let n = self.signals.load(Ordering::SeqCst);
        if n == self.signals_seen {
            return;
        }
        let first = self.signals_seen == 0;
        self.signals_seen = n;
        if first && n == 1 {
            tracing::info!("termination signal: closing");
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            tracing::info!("second termination signal: quitting, rigctld left as is");
            self.exit_dialog = false;
            self.shutdown(false);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.shut_down {
            return;
        }
        let st = self.status.borrow().clone();
        let own = st.is_active() && !st.is_external();
        if !own {
            self.shutdown(false);
            return;
        }
        match self.settings.general.on_exit {
            OnExit::Stop => self.shutdown(true),
            OnExit::Keep => self.shutdown(false),
            OnExit::Ask => {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.exit_dialog = true;
            }
        }
    }

    fn save_settings(&mut self) {
        if self.first_run {
            return;
        }
        if let Err(e) = self.settings.save(&self.path) {
            self.error = Some(e.to_string());
        }
    }

    fn save_bands_now(&mut self) {
        if self.bands_dirty.take().is_some() {
            self.save_settings();
        }
    }

    fn apply_settings(&mut self, new: Settings) {
        let lang_changed = new.general.language != self.settings.general.language;
        let was_first = self.first_run;
        self.settings = new;
        self.first_run = false;
        self.dialog = None;
        self.save_settings();
        if lang_changed {
            self.i18n = Rc::new(I18n::new(&self.settings.general.language));
        }
        let active = self.settings.active_profile().clone();
        let running = self.status.borrow().is_active();
        if active.id != self.station_profile.id {
            // The active profile was deleted.
            self.replace_station(true, false);
        } else if active.rigctld != self.station_profile.rigctld {
            if running {
                self.restart_prompt = true;
            } else {
                self.replace_station(false, false);
            }
        } else {
            self.station_profile = active.clone();
        }
        if was_first && active.autostart {
            self.start();
        }
    }

    fn switch_profile(&mut self, id: u32, stop_old: bool) {
        if self.refuse() || self.settings.set_active(id).is_err() {
            return;
        }
        self.save_bands_now();
        self.save_settings();
        let autostart = self.settings.active_profile().autostart;
        self.replace_station(stop_old, stop_old || autostart);
    }

    fn poll_log(&mut self) {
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
    }

    /// Track the band memory of VFO A (spec BW-2) and save delayed.
    fn track_bands(&mut self, rig: &RigState) {
        if !rig.rig_responding || rig.ptt {
            return;
        }
        if let (Some(f), Some(m), true) = (rig.freq, rig.mode.as_ref(), rig.on_vfo_a()) {
            if bands::remember(&mut self.settings.active_profile_mut().bands, f, m) {
                self.bands_dirty = Some(Instant::now());
            }
        }
    }

    /// Spec: the whole interface can be scaled – in the settings or with
    /// Ctrl + / Ctrl − / Ctrl 0. The value is remembered.
    fn track_zoom(&mut self, ctx: &egui::Context) {
        let wanted = self.settings.ui.scale;
        if (wanted - self.zoom_applied).abs() > 0.001 {
            ctx.set_zoom_factor(wanted);
            self.zoom_applied = wanted;
            self.zoom_settle = 3;
            return;
        }
        if self.zoom_settle > 0 {
            self.zoom_settle -= 1;
            return;
        }
        let z = ctx.zoom_factor();
        if (z - self.zoom_applied).abs() > 0.001 {
            let z = ((z * 100.0).round() / 100.0).clamp(UI_SCALE_MIN, UI_SCALE_MAX);
            self.settings.ui.scale = z;
            self.zoom_applied = z;
            if z != ctx.zoom_factor() {
                ctx.set_zoom_factor(z);
                self.zoom_settle = 3;
            }
            self.bands_dirty = Some(Instant::now());
        }
    }

    fn status_text(&self, st: &StationStatus) -> String {
        let i = &self.i18n;
        let ext = |e: bool| {
            if e { format!(" · {}", i.t("status-external")) } else { String::new() }
        };
        match st {
            StationStatus::Stopped => i.t("status-stopped").into(),
            StationStatus::Starting => i.t("status-starting").into(),
            StationStatus::Connecting { external } => {
                format!("{}{}", i.t("status-connecting"), ext(*external))
            }
            StationStatus::Running { external } => {
                format!("{}{}", i.t("status-running"), ext(*external))
            }
            StationStatus::NoRigResponse { external } => {
                format!("{}{}", i.t("status-no-rig"), ext(*external))
            }
            StationStatus::Stopping => i.t("status-stopping").into(),
            StationStatus::Error(e) => i.tf("status-error", &[("error", e)]),
        }
    }

    fn shown_freq(&mut self, rig: &RigState) -> Option<u64> {
        if let Some((f, t)) = self.pending_freq {
            if t.elapsed() < PENDING_HOLD && rig.freq != Some(f) {
                return Some(f);
            }
            self.pending_freq = None;
        }
        rig.freq
    }

    fn set_freq(&mut self, hz: u64) {
        let hz = hz.clamp(1, 999_999_999);
        self.pending_freq = Some((hz, Instant::now()));
        self.send(RigCommand::SetFreq(hz));
    }

    // -----------------------------------------------------------------------
    // UI parts

    fn top_bar(&mut self, ui: &mut Ui, st: &StationStatus) {
        let i = self.i18n.clone();
        let active = self.settings.active_profile().clone();
        let profiles: Vec<(u32, String)> = self.settings.profiles().iter().map(|p| (p.id, p.name.clone())).collect();
        let callsign = self.settings.general.callsign.clone();
        let status_text = self.status_text(st);
        let mut chosen = active.id;
        let mut show_log = self.show_log;
        let (mut open_settings, mut toggle) = (false, false);
        let locked = self.rig_locked();

        // Right side first: it must always stay visible, the left side shrinks.
        egui::containers::Sides::new().shrink_left().show(
            ui,
            |ui| {
                // Program name with the author's callsign below, small enough
                // that the bar keeps its height.
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new("TrxCtrl").size(14.0).strong().color(theme::accent()));
                    ui.label(RichText::new(AUTHOR_CALL).size(9.0).color(theme::accent_muted()));
                });
                ui.separator();
                ui.label(i.t("profile"));
                ComboBox::from_id_salt("main-profile").selected_text(&active.name).width(150.0).show_ui(ui, |ui| {
                    for (id, name) in &profiles {
                        ui.selectable_value(&mut chosen, *id, name);
                    }
                });
                if !callsign.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(&callsign).strong());
                }
            },
            |ui| {
                open_settings = ui.button(i.t("settings-title")).on_hover_text("Ctrl+,").clicked();
                if ui.selectable_label(show_log, i.t("log")).clicked() {
                    show_log = !show_log;
                }
                ui.separator();
                let label = if st.is_active() { i.t("rigctld-off") } else { i.t("rigctld-on") };
                let busy = matches!(st, StationStatus::Starting | StationStatus::Stopping);
                toggle = ui.add_enabled(!busy && !locked, Button::new(label)).clicked();
                widgets::led(ui, indicator_color(st.indicator()), 6.0).on_hover_text(status_text);
            },
        );

        self.show_log = show_log;
        if open_settings {
            self.open_settings(ui.ctx());
        }
        if toggle {
            self.toggle_rigctld();
        }
        if chosen != active.id && !self.refuse() {
            if st.is_active() {
                self.switch_to = Some(chosen);
            } else {
                self.switch_profile(chosen, false);
            }
        }
    }

    /// On start: make the window just as high as the content, with the same
    /// margin below the audio group as at the sides.
    fn fit_window(&mut self, ctx: &egui::Context, panel_bottom: f32, content_bottom: f32) {
        if self.fit_frames == 0 {
            return;
        }
        self.fit_frames -= 1;
        ctx.request_repaint();
        if self.fit_frames > 0 {
            return;
        }
        let slack = panel_bottom - (content_bottom + CENTRAL_MARGIN);
        // Size of the drawing area; `viewport().inner_rect` is unknown on Wayland.
        let inner = ctx.content_rect();
        if slack.abs() > 1.0 {
            let height = (inner.height() - slack).max(200.0);
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(inner.width(), height)));
        }
    }

    fn open_settings(&mut self, ctx: &egui::Context) {
        if self.dialog.is_none() {
            let active = self.status.borrow().is_active().then_some(self.station_profile.id);
            self.dialog = Some(SettingsDialog::new(&self.settings, &self.path, false, active, ctx));
        }
    }

    fn display(&mut self, ui: &mut Ui, rig: &RigState, running: bool) {
        let i = self.i18n.clone();
        // While anyone tunes, frequency, band, mode and VFO stay as they are.
        let locked = self.rig_locked();
        let freq = self.shown_freq(rig);
        let bands_list = self.settings.active_profile().bands.clone();
        let current_band = freq.and_then(|f| bands::band_index_for(&bands_list, f));

        widgets::display_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(70.0);
                    // Shown as reported by the rig (VFOA → VFO-A, Main stays Main); click switches.
                    let text = rig.vfo.as_deref().map(|v| v.replace("VFO", "VFO-")).unwrap_or_else(|| "VFO".into());
                    let enabled = running && !rig.ptt && !locked && rig.vfo.is_some();
                    let r = widgets::display_selector(ui, &text, 15.0, theme::display_accent(), enabled)
                        .on_hover_text(i.t("vfo-switch"));
                    if r.clicked() {
                        if let Some(v) = rig.vfo.as_deref() {
                            self.send(RigCommand::SetVfo(trxctrl_core::rig::other_vfo(v).into()));
                        }
                    }
                    let (txt, bg) = if rig.ptt { ("TX", theme::TX) } else { ("RX", theme::display_badge()) };
                    ui.label(RichText::new(format!(" {txt} ")).background_color(bg).color(theme::TEXT_BRIGHT).strong());
                });

                // Spec H-1: slightly dimmed outside the band edges set in the band settings.
                let out_of_band =
                    freq.is_some_and(|f| bands::band_index_for(&self.settings.active_profile().bands, f).is_none());
                let color = match (running, out_of_band) {
                    (false, _) => theme::digits_dim(),
                    (true, true) => theme::digits_oob(),
                    (true, false) => theme::digits(),
                };
                let r = widgets::freq_display(ui, freq, theme::FREQ_SIZE, color, &mut self.wheel_accum);
                let r = if running && out_of_band {
                    widgets::FreqDisplayResponse { response: r.response.on_hover_text(i.t("out-of-band")), ..r }
                } else {
                    r
                };
                if running && !locked {
                    if let (Some(step), Some(f)) = (r.step, freq) {
                        self.set_freq((f as i64 + step).max(1) as u64);
                    }
                    if r.response.clicked() {
                        self.freq_input = Some(freq.map(format_freq).unwrap_or_default());
                    }
                }
                r.response.on_hover_text(i.t("freq-hint"));

                // Spec H-2/B-1: band and mode are selected by clicking on their display.
                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("MHz").color(theme::display_text_dim()));
                });
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let band_enabled = running && !rig.ptt && !locked;
                    // Spec H-1: orange "OOB" (out of band) outside all bands of the profile.
                    let (text, color) = match (current_band, freq) {
                        (Some(idx), _) => (bands_list[idx].name.clone(), theme::digits()),
                        (None, Some(_)) => ("OOB".to_string(), theme::ORANGE),
                        (None, None) => ("--".to_string(), theme::display_text_dim()),
                    };
                    let r = widgets::display_selector(ui, &text, SELECTOR_SIZE, color, band_enabled);
                    let r = if band_enabled {
                        r.on_hover_text(i.t("band-select"))
                    } else {
                        r.on_hover_text(i.t("bands-locked"))
                    };
                    #[cfg(feature = "dev-screenshot")]
                    crate::devshot::open_popup(&r, "band");
                    egui::Popup::menu(&r).show(|ui| {
                        ui.set_min_width(100.0);
                        for (idx, b) in bands_list.iter().enumerate().filter(|(_, b)| b.enabled) {
                            let (f, m) = b.recall();
                            let item =
                                egui::Button::selectable(current_band == Some(idx), RichText::new(&b.name).size(16.0));
                            if ui.add(item).on_hover_text(format!("{} {}", format_freq(f), m)).clicked() {
                                self.select_band(idx, rig);
                            }
                        }
                    });

                    let mode = rig.mode.as_ref().map(|m| m.label().to_string()).unwrap_or_else(|| "--".into());
                    let r = widgets::display_selector(
                        ui,
                        &mode,
                        SELECTOR_SIZE,
                        theme::display_accent(),
                        running && !locked,
                    )
                    .on_hover_text(i.t("mode-select"));
                    #[cfg(feature = "dev-screenshot")]
                    crate::devshot::open_popup(&r, "mode");
                    egui::Popup::menu(&r).show(|ui| {
                        ui.set_min_width(140.0);
                        for (n, m) in Mode::MAIN.iter().chain(Mode::EXTRA.iter()).enumerate() {
                            if n == Mode::MAIN.len() {
                                ui.separator();
                            }
                            let item = egui::Button::selectable(
                                rig.mode.as_ref() == Some(m),
                                RichText::new(m.label()).size(16.0),
                            );
                            if ui.add(item).clicked() {
                                self.send(RigCommand::SetMode(m.clone()));
                            }
                        }
                    });
                });
            });

            if let Some(text) = &mut self.freq_input {
                let mut done: Option<bool> = None;
                ui.horizontal(|ui| {
                    ui.label(i.t("freq-input"));
                    let r = ui.add(egui::TextEdit::singleline(text).desired_width(160.0));
                    r.request_focus();
                    if ui.input(|inp| inp.key_pressed(Key::Enter)) {
                        done = Some(true);
                    }
                    if ui.input(|inp| inp.key_pressed(Key::Escape)) {
                        done = Some(false);
                    }
                    ui.label(RichText::new(i.t("freq-input-hint")).small().color(theme::text_dim()));
                });
                match done {
                    Some(true) => {
                        let parsed = parse_freq(text);
                        self.freq_input = None;
                        match parsed {
                            Some(hz) => self.set_freq(hz),
                            None => self.error = Some(i.t("freq-invalid").into()),
                        }
                    }
                    Some(false) => self.freq_input = None,
                    None => {}
                }
            }
        });
    }

    /// Hand the devices of the active profile to the audio backend when they change.
    fn track_audio_devices(&mut self) {
        let a = &self.settings.active_profile().audio;
        if (a.input_device.as_str(), a.output_device.as_str())
            != (self.audio_devices.0.as_str(), self.audio_devices.1.as_str())
        {
            self.audio_devices = (a.input_device.clone(), a.output_device.clone());
            self.audio.set_devices(&self.audio_devices.0, &self.audio_devices.1);
            self.audio_pending = [None; 2];
        }
    }

    /// Spec T-*: start the rig's antenna tuner with the tune power of the profile.
    fn start_tune(&mut self, rig: &RigState) {
        if self.refuse() {
            return;
        }
        if let Err(other) = self.tune_lock.acquire(GUI) {
            self.error = Some(self.i18n.tf("tune-locked", &[("who", &other)]));
            return;
        }
        let (run, commands) = TuneRun::start(&self.settings.active_profile().tune, rig);
        for c in commands {
            self.cmd(c);
        }
        self.tune = Some(run);
    }

    /// Watch a running tune (done when the rig is back on receive, or timeout).
    fn track_tune(&mut self, rig: &RigState) {
        let Some(run) = &mut self.tune else { return };
        match run.track(rig) {
            TuneProgress::Running => {}
            TuneProgress::Done => self.finish_tune(false),
            TuneProgress::TimedOut => {
                self.error = Some(self.i18n.t("tune-timed-out").into());
                self.finish_tune(true);
            }
        }
    }

    /// End tuning; `stop_tx` switches the rig to receive.
    fn finish_tune(&mut self, stop_tx: bool) {
        let Some(run) = self.tune.take() else { return };
        for c in run.finish(stop_tx) {
            self.cmd(c);
        }
        self.tune_lock.release();
    }

    /// Spec BW-3: save the band we leave, then recall the target band.
    fn select_band(&mut self, idx: usize, rig: &RigState) {
        if self.refuse() {
            return;
        }
        // Spec BW-2/BW-3: save the band being left, but only from VFO A.
        if let (Some(f), Some(m), true) = (rig.freq, rig.mode.as_ref(), rig.on_vfo_a()) {
            if bands::remember(&mut self.settings.active_profile_mut().bands, f, m) {
                self.bands_dirty = Some(Instant::now());
            }
        }
        let (f, m) = self.settings.active_profile().bands[idx].recall();
        self.set_freq(f);
        self.send(RigCommand::SetMode(m));
    }

    fn meters(&self, ui: &mut Ui, rig: &RigState) {
        let w = ui.available_width();
        let max_w = rig.max_power_w.unwrap_or(100.0);
        let tx = rig.ptt;
        let caps = &rig.caps;

        let s = rig.strength.filter(|_| !tx);
        widgets::meter(
            ui,
            "S",
            s.map(widgets::s_meter_fraction),
            &s.map(widgets::s_meter_text).unwrap_or_else(|| "--".into()),
            &[Zone { from: 0.0, color: theme::accent() }, Zone { from: 0.6, color: theme::RED }],
            w,
        );

        let watts = rig.power_watts.or(rig.power_meter.map(|p| p * max_w));
        widgets::meter(
            ui,
            "PO",
            watts.map(|v| (v / max_w) as f32),
            &watts.map(|v| format!("{v:.0} W")).unwrap_or_else(|| "--".into()),
            &[Zone { from: 0.0, color: theme::GREEN }],
            w,
        );
        widgets::meter(
            ui,
            "ALC",
            rig.alc.map(|v| v as f32),
            &rig.alc.map(|v| format!("{:.0} %", v * 100.0)).unwrap_or_else(|| "--".into()),
            &[
                Zone { from: 0.0, color: theme::GREEN },
                Zone { from: 0.5, color: theme::YELLOW },
                Zone { from: 0.8, color: theme::RED },
            ],
            w,
        );
        widgets::meter(
            ui,
            "SWR",
            rig.swr.map(widgets::swr_fraction),
            &rig.swr.map(|v| format!("{v:.1}")).unwrap_or_else(|| "--".into()),
            &[
                Zone { from: 0.0, color: theme::GREEN },
                Zone { from: 0.125, color: theme::YELLOW },
                Zone { from: 0.375, color: theme::RED },
            ],
            w,
        );
        if !(caps.can_read("ALC") || caps.can_read("SWR")) && rig.connected && rig.polled {
            ui.label(RichText::new(self.i18n.t("meters-unsupported")).small().color(theme::text_dim()));
        }
    }

    fn power_and_tx(&mut self, ui: &mut Ui, rig: &RigState, running: bool) {
        let i = self.i18n.clone();
        let max_w = rig.max_power_w.unwrap_or(100.0).round();
        let locked = self.rig_locked();
        let can_set = running && rig.caps.can_set("RFPOWER") && !locked;

        let rig_w = rig.rf_power.map(|p| (p * max_w).round());
        let mut watts = match self.pending_power {
            Some((w, t)) if t.elapsed() < PENDING_HOLD => w,
            _ => rig_w.unwrap_or(0.0),
        };

        ui.label(RichText::new(i.t("power")).color(theme::text_dim()));
        let mut changed = false;
        ui.add_enabled_ui(can_set, |ui| {
            ui.horizontal(|ui| {
                if ui.button(" − ").clicked() {
                    watts = (watts - 1.0).max(0.0);
                    changed = true;
                }
                ui.spacing_mut().slider_width = (ui.available_width() - 110.0).max(80.0);
                let r = ui.add(egui::Slider::new(&mut watts, 0.0..=max_w).step_by(1.0).show_value(false));
                if r.changed() {
                    changed = true;
                }
                if r.hovered() {
                    let n = widgets::wheel_notches(ui, &mut self.wheel_accum);
                    if n != 0 {
                        watts = (watts + n as f64).clamp(0.0, max_w);
                        changed = true;
                    }
                }
                if ui.button(" + ").clicked() {
                    watts = (watts + 1.0).min(max_w);
                    changed = true;
                }
                ui.label(
                    RichText::new(rig_w.map(|_| format!("{watts:.0} W")).unwrap_or_else(|| "-- W".into()))
                        .monospace()
                        .size(16.0),
                );
            });
        });
        if changed {
            self.pending_power = Some((watts, Instant::now()));
            self.send(RigCommand::SetLevel("RFPOWER".into(), (watts / max_w).clamp(0.0, 1.0)));
        }

        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let size = egui::vec2(110.0, 30.0);
            let tuner = self.settings.active_profile().tune.method == TuneMethod::Tuner;
            let tuning = self.tune.is_some();
            let owner = self.tune_owner();
            let tune_btn = match &owner {
                Some(TuneOwner::Own(_)) => {
                    Button::new(RichText::new(i.t("tune")).strong().color(theme::TEXT_BRIGHT)).fill(theme::TX)
                }
                Some(TuneOwner::Other(who)) => {
                    Button::new(RichText::new(format!("{} · {who}", i.t("tune"))).strong().color(theme::TEXT_BRIGHT))
                        .fill(theme::TX)
                }
                None => Button::new(RichText::new(i.t("tune")).strong()),
            };
            let r = ui.add_enabled(running && tuner && (tuning || (!rig.ptt && !locked)), tune_btn.min_size(size));
            let r = if let Some(TuneOwner::Other(who)) = &owner {
                r.on_disabled_hover_text(i.tf("tune-locked", &[("who", who)]))
            } else if tuner {
                r.on_hover_text(i.t("tune-hint"))
            } else {
                r.on_disabled_hover_text(i.t("tune-tone-later"))
            };
            if r.clicked() {
                if tuning {
                    self.finish_tune(true);
                } else {
                    self.start_tune(rig);
                }
            }
            let ptt_btn = if rig.ptt {
                Button::new(RichText::new("PTT").strong().color(theme::TEXT_BRIGHT)).fill(theme::TX)
            } else {
                Button::new(RichText::new("PTT").strong())
            };
            if ui.add_enabled(running && !locked, ptt_btn.min_size(size)).on_hover_text(i.t("ptt-hint")).clicked() {
                self.send(RigCommand::SetPtt(!rig.ptt));
            }
        });
    }

    /// Spec chapter 9: volume like pavucontrol (max. 100 %), mute and level meter.
    fn audio(&mut self, ui: &mut Ui) {
        let i = self.i18n.clone();
        let st = self.audio.state();
        let step = self.settings.active_profile().audio.step.clamp(1, 25) as f32;
        ui.horizontal(|ui| {
            ui.label(RichText::new(i.t("audio")).color(theme::text_dim()));
            if let Some(e) = &st.error {
                ui.label(RichText::new(e).small().color(theme::RED));
            }
        });
        for (dir, key) in [(Direction::Input, "audio-in"), (Direction::Output, "audio-out")] {
            let ch = st.channel(dir);
            let usable = st.connected && ch.present && ch.volume.is_some();
            let actual = ch.volume.unwrap_or(0.0) * 100.0;
            let mut pct = match self.audio_pending[dir as usize] {
                Some((v, t)) if t.elapsed() < PENDING_HOLD => v,
                _ => actual.min(100.0),
            };
            let mut changed = false;
            // Level meter above its volume control.
            ui.horizontal(|ui| {
                ui.add_space(90.0 + ui.spacing().item_spacing.x - 42.0);
                let (fraction, text) = level_display(ch.peak, usable);
                let zones = [
                    Zone { from: 0.0, color: theme::GREEN },
                    Zone { from: 0.8, color: theme::YELLOW },
                    Zone { from: 0.95, color: theme::RED },
                ];
                widgets::meter(ui, "", fraction, &text, &zones, (ui.available_width() - 4.0).max(120.0))
                    .on_hover_text(i.t("audio-level-hint"));
            });
            ui.horizontal(|ui| {
                ui.add_sized([90.0, 20.0], egui::Label::new(i.t(key)));
                ui.add_enabled_ui(usable, |ui| {
                    if ui.button(" − ").clicked() {
                        pct = (pct - step).max(0.0);
                        changed = true;
                    }
                    ui.spacing_mut().slider_width = (ui.available_width() - 200.0).max(80.0);
                    let r = ui.add(egui::Slider::new(&mut pct, 0.0..=100.0).step_by(1.0).show_value(false));
                    changed |= r.changed();
                    if r.hovered() {
                        let n = widgets::wheel_notches(ui, &mut self.wheel_accum);
                        if n != 0 {
                            pct = (pct + n as f32 * step).clamp(0.0, 100.0);
                            changed = true;
                        }
                    }
                    if ui.button(" + ").clicked() {
                        pct = (pct + step).min(100.0);
                        changed = true;
                    }
                    let shown = if changed || self.audio_pending[dir as usize].is_some() { pct } else { actual };
                    let text = if usable { format!("{shown:>3.0} %") } else { "-- %".into() };
                    ui.label(RichText::new(text).monospace().size(15.0));
                    let mute = egui::Button::new(i.t("mute")).selected(ch.muted).frame_when_inactive(true);
                    if ui.add(mute).clicked() {
                        self.audio.set_mute(dir, !ch.muted);
                    }
                });
            });
            if changed {
                self.audio_pending[dir as usize] = Some((pct, Instant::now()));
                self.audio.set_volume(dir, pct / 100.0);
            } else if self.audio_pending[dir as usize].is_some_and(|(_, t)| t.elapsed() >= PENDING_HOLD) {
                self.audio_pending[dir as usize] = None;
            }
            // Spec AU-5: warn if the stored device is missing.
            if ch.device.is_empty() {
                ui.label(RichText::new(i.t("audio-not-configured")).small().color(theme::text_dim()));
            } else if st.connected && !ch.present {
                ui.label(RichText::new(i.tf("audio-missing", &[("device", &ch.device)])).small().color(theme::ORANGE));
            }
            ui.add_space(4.0);
        }
    }

    fn status_bar(&self, ui: &mut Ui, st: &StationStatus, rig: &RigState) {
        ui.horizontal(|ui| {
            widgets::led(ui, indicator_color(st.indicator()), 4.0);
            ui.label(RichText::new(self.status_text(st)).small());
            if matches!(st, StationStatus::NoRigResponse { .. }) {
                if let Some(e) = &rig.last_error {
                    ui.label(RichText::new(e).small().color(theme::RED));
                }
            }
            if let Some(e) = &self.error {
                ui.label(RichText::new(e).small().color(theme::RED));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let p = &self.station_profile.rigctld;
                ui.label(RichText::new(format!("{}:{}", p.listen_address, p.port)).small().color(theme::text_dim()));
            });
        });
    }

    fn keyboard(&mut self, ctx: &egui::Context, rig: &RigState, running: bool) {
        if self.dialog.is_some() || ctx.egui_wants_keyboard_input() {
            return;
        }
        let step = self.settings.ui.freq_step_default as i64;
        let (up, down, esc, settings) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::Escape),
                i.modifiers.command && i.key_pressed(Key::Comma),
            )
        });
        if running && (up || down) && !self.refuse() {
            if let Some(f) = self.shown_freq(rig) {
                if up {
                    self.set_freq((f as i64 + step) as u64);
                }
                if down {
                    self.set_freq((f as i64 - step).max(1) as u64);
                }
            }
        }
        // Spec 8.1: Esc stops transmitting immediately (an own tune too,
        // a tune of another program is not touched).
        if esc && self.tune.is_some() {
            self.finish_tune(true);
        } else if esc && rig.ptt {
            self.send(RigCommand::SetPtt(false));
        }
        if settings {
            self.open_settings(ctx);
        }
    }

    fn modals(&mut self, ctx: &egui::Context) {
        let i = self.i18n.clone();
        if self.exit_dialog {
            egui::Modal::new(egui::Id::unique("exit")).show(ctx, |ui| {
                ui.heading(i.t("exit-title"));
                ui.label(i.t("exit-question"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(i.t("exit-stop")).clicked() {
                        self.shutdown(true);
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    if ui.button(i.t("exit-keep")).clicked() {
                        self.shutdown(false);
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    if ui.button(i.t("button-cancel")).clicked() {
                        self.exit_dialog = false;
                    }
                });
            });
        }
        if let Some(id) = self.switch_to {
            let old = self.settings.active_profile().name.clone();
            let new = self.settings.profile(id).map(|p| p.name.clone()).unwrap_or_default();
            egui::Modal::new(egui::Id::unique("switch")).show(ctx, |ui| {
                ui.heading(i.t("switch-title"));
                ui.label(i.tf("switch-question", &[("old", &old), ("new", &new)]));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(i.t("switch-restart")).clicked() {
                        self.switch_to = None;
                        self.switch_profile(id, true);
                    }
                    if ui.button(i.t("switch-keep")).clicked() {
                        self.switch_to = None;
                        self.switch_profile(id, false);
                    }
                    if ui.button(i.t("button-cancel")).clicked() {
                        self.switch_to = None;
                    }
                });
            });
        }
        if self.restart_prompt {
            egui::Modal::new(egui::Id::unique("restart")).show(ctx, |ui| {
                ui.heading(i.t("restart-title"));
                ui.label(i.t("restart-question"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(i.t("restart-now")).clicked() {
                        self.restart_prompt = false;
                        self.replace_station(true, true);
                    }
                    if ui.button(i.t("restart-later")).clicked() {
                        self.restart_prompt = false;
                    }
                });
            });
        }
    }

    fn log_window(&mut self, ctx: &egui::Context) {
        let i = self.i18n.clone();
        let mut open = self.show_log;
        egui::Window::new(i.t("log")).open(&mut open).default_size([640.0, 300.0]).show(ctx, |ui| {
            egui::ScrollArea::both().stick_to_bottom(true).auto_shrink([false, false]).show(ui, |ui| {
                for line in &self.log {
                    ui.label(RichText::new(line).monospace().size(12.0));
                }
            });
        });
        self.show_log = open;
    }
}

/// The window height is fitted after this many frames (layout has settled).
const FIT_FRAMES: u8 = 4;
/// Inner margin of the central panel (egui default), also used below the content.
const CENTRAL_MARGIN: f32 = 8.0;

/// Callsign of the author, shown below the program name.
const AUTHOR_CALL: &str = "HB9HBO";

fn indicator_color(i: Indicator) -> Color32 {
    match i {
        Indicator::Grey => theme::GREY,
        Indicator::Yellow => theme::YELLOW,
        Indicator::Green => theme::GREEN,
        Indicator::Red => theme::RED,
    }
}

impl eframe::App for TrxApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // Moving level meters: 20 frames per second look fluid; otherwise 10 are enough.
        let meters_moving = {
            let a = self.audio.state();
            a.connected && (a.input.peak > 0.0 || a.output.peak > 0.0)
        };
        ctx.request_repaint_after(Duration::from_millis(if meters_moving { 50 } else { 100 }));
        #[cfg(feature = "dev-screenshot")]
        {
            let tab = self.devshot.as_mut().and_then(|s| s.settings_tab.take());
            if let Some(tab) = tab {
                self.open_settings(&ctx);
                if let Some(d) = &mut self.dialog {
                    d.select_tab(&tab);
                }
            }
            if self.devshot.as_mut().is_some_and(|s| s.tick(&ctx)) {
                self.shutdown(true);
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        self.poll_log();
        self.handle_signals(&ctx);
        self.handle_close(&ctx);

        let st = self.status.borrow().clone();
        let rig = self.rig.borrow().clone();
        let running = matches!(st, StationStatus::Running { .. }) && rig.rig_responding;

        // Theme: while the settings dialog is open, its draft is shown as preview.
        match &self.dialog {
            Some(d) => theme::sync(&ctx, d.ui_preview()),
            None => theme::sync(&ctx, &self.settings.ui),
        }
        self.track_zoom(&ctx);
        self.track_audio_devices();
        self.tune_lock.poll();
        self.track_tune(&rig);
        if !self.first_run {
            self.track_bands(&rig);
            if self.bands_dirty.is_some_and(|t| t.elapsed() > BAND_SAVE_DELAY) {
                self.save_bands_now();
            }
            self.keyboard(&ctx, &rig, running);

            egui::Panel::top("top").show(ui, |ui| {
                ui.add_space(4.0);
                self.top_bar(ui, &st);
                ui.add_space(2.0);
            });
            egui::Panel::bottom("status").show(ui, |ui| self.status_bar(ui, &st, &rig));
            let mut content_bottom = 0.0;
            let central = egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.display(ui, &rig, running);
                    ui.add_space(8.0);
                    // Both groups get the height of the taller one.
                    let row = self.row_height;
                    let mut natural = [0.0f32; 2];
                    ui.columns(2, |cols| {
                        theme::group_frame().show(&mut cols[0], |ui| {
                            ui.set_width(ui.available_width());
                            self.meters(ui, &rig);
                            natural[0] = ui.min_rect().height();
                            ui.add_space((row - natural[0]).max(0.0));
                        });
                        theme::group_frame().show(&mut cols[1], |ui| {
                            ui.set_width(ui.available_width());
                            self.power_and_tx(ui, &rig, running);
                            natural[1] = ui.min_rect().height();
                            ui.add_space((row - natural[1]).max(0.0));
                        });
                    });
                    let wanted = natural[0].max(natural[1]);
                    if (wanted - self.row_height).abs() > 0.5 {
                        self.row_height = wanted;
                        ui.ctx().request_repaint();
                    }
                    ui.add_space(6.0);
                    let audio = theme::group_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.audio(ui);
                    });
                    content_bottom = audio.response.rect.bottom();
                });
            });
            self.fit_window(&ctx, central.response.rect.bottom(), content_bottom);
            self.log_window(&ctx);
            self.modals(&ctx);
        } else {
            egui::CentralPanel::default().show(ui, |_| {});
        }

        if let Some(dlg) = &mut self.dialog {
            match dlg.show(&ctx) {
                DialogResult::Open => {}
                DialogResult::Cancel => self.dialog = None,
                DialogResult::Quit => {
                    self.dialog = None;
                    self.shutdown(false);
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
                DialogResult::Save(s) => self.apply_settings(*s),
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // Window closed without going through handle_close: be safe, leave rigctld as is.
        self.shutdown(false);
    }
}
