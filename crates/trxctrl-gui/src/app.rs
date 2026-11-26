//! Main window (spec chapter 8).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use egui::{Align, Button, Color32, ComboBox, Key, Layout, RichText, Ui, ViewportCommand};
use tokio::sync::{broadcast, watch};

use trxctrl_core::bands;
use trxctrl_core::config::{OnExit, UI_SCALE_MAX, UI_SCALE_MIN};
use trxctrl_core::freq::{format_freq, parse_freq};
use trxctrl_core::i18n::I18n;
use trxctrl_core::rig::RigCommand;
use trxctrl_core::station::Indicator;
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
    wheel_accum: f32,
    /// Settings changed (band memory, scaling) and not yet saved.
    bands_dirty: Option<Instant>,
    /// Zoom factor last applied to egui.
    zoom_applied: f32,
    /// Frames to wait before detecting zoom changes made with Ctrl +/-.
    zoom_settle: u8,

    exit_dialog: bool,
    shut_down: bool,
    switch_to: Option<u32>,
    restart_prompt: bool,
    error: Option<String>,
    #[cfg(feature = "dev-screenshot")]
    devshot: Option<crate::devshot::DevShot>,
}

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
            wheel_accum: 0.0,
            bands_dirty: None,
            zoom_applied: 1.0,
            zoom_settle: 0,
            exit_dialog: false,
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

    fn send(&self, cmd: RigCommand) {
        self.station.command_nowait(cmd);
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
        if self.settings.set_active(id).is_err() {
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
        let vfo_a = rig.vfo.as_deref().is_none_or(|v| v.contains('A') || v.eq_ignore_ascii_case("Main"));
        if let (Some(f), Some(m), true) = (rig.freq, rig.mode.as_ref(), vfo_a) {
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

        // Right side first: it must always stay visible, the left side shrinks.
        egui::containers::Sides::new().shrink_left().show(
            ui,
            |ui| {
                ui.label(RichText::new("TrxCtrl").strong().color(theme::ACCENT));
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
                toggle = ui.add_enabled(!busy, Button::new(label)).clicked();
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
        if chosen != active.id {
            if st.is_active() {
                self.switch_to = Some(chosen);
            } else {
                self.switch_profile(chosen, false);
            }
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
        let freq = self.shown_freq(rig);
        let band = rig
            .freq
            .and_then(|f| bands::band_index_for(&self.settings.active_profile().bands, f))
            .map(|idx| self.settings.active_profile().bands[idx].name.clone());

        widgets::display_frame().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(70.0);
                    let vfo = rig.vfo.as_deref().map(|v| v.replace("VFO", "VFO-")).unwrap_or_else(|| "VFO".into());
                    ui.label(RichText::new(vfo).color(theme::ACCENT).size(14.0));
                    ui.label(RichText::new(band.unwrap_or_else(|| "--".into())).color(theme::TEXT_DIM).size(14.0));
                    let (txt, bg) = if rig.ptt { ("TX", theme::TX) } else { ("RX", theme::METER_OFF) };
                    ui.label(RichText::new(format!(" {txt} ")).background_color(bg).color(Color32::WHITE).strong());
                });

                // Spec H-1: slightly dimmed outside the band edges set in the band settings.
                let out_of_band =
                    freq.is_some_and(|f| bands::band_index_for(&self.settings.active_profile().bands, f).is_none());
                let color = match (running, out_of_band) {
                    (false, _) => theme::DIGITS_DIM,
                    (true, true) => theme::DIGITS_OUT_OF_BAND,
                    (true, false) => theme::DIGITS,
                };
                let r = widgets::freq_display(ui, freq, theme::FREQ_SIZE, color, &mut self.wheel_accum);
                let r = if running && out_of_band {
                    widgets::FreqDisplayResponse { response: r.response.on_hover_text(i.t("out-of-band")), ..r }
                } else {
                    r
                };
                if running {
                    if let (Some(step), Some(f)) = (r.step, freq) {
                        self.set_freq((f as i64 + step).max(1) as u64);
                    }
                    if r.response.clicked() {
                        self.freq_input = Some(freq.map(format_freq).unwrap_or_default());
                    }
                }
                r.response.on_hover_text(i.t("freq-hint"));

                ui.vertical(|ui| {
                    ui.add_space(8.0);
                    ui.label(RichText::new("MHz").color(theme::TEXT_DIM));
                    let mode = rig.mode.as_ref().map(|m| m.label().to_string()).unwrap_or_else(|| "--".into());
                    ui.label(RichText::new(mode).color(theme::ACCENT).size(22.0).strong());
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
                    ui.label(RichText::new(i.t("freq-input-hint")).small().color(theme::TEXT_DIM));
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

    fn mode_buttons(&mut self, ui: &mut Ui, rig: &RigState, running: bool) {
        let i = self.i18n.clone();
        ui.horizontal(|ui| {
            ui.add_enabled_ui(running, |ui| {
                for m in Mode::MAIN {
                    let sel = rig.mode.as_ref() == Some(&m);
                    if ui
                        .add(
                            Button::new(m.label())
                                .selected(sel)
                                .frame_when_inactive(true)
                                .min_size(egui::vec2(84.0, 26.0)),
                        )
                        .clicked()
                    {
                        self.send(RigCommand::SetMode(m.clone()));
                    }
                }
                let extra_sel = rig.mode.as_ref().filter(|m| !Mode::MAIN.contains(m));
                ComboBox::from_id_salt("extra-mode")
                    .selected_text(extra_sel.map(|m| m.label().to_string()).unwrap_or_else(|| i.t("mode-more").into()))
                    .width(80.0)
                    .show_ui(ui, |ui| {
                        for m in Mode::EXTRA {
                            if ui.selectable_label(rig.mode.as_ref() == Some(&m), m.label()).clicked() {
                                self.send(RigCommand::SetMode(m.clone()));
                            }
                        }
                    });
            });
        });
    }

    fn band_buttons(&mut self, ui: &mut Ui, rig: &RigState, running: bool) {
        let i = self.i18n.clone();
        let bands_list = self.settings.active_profile().bands.clone();
        let current = rig.freq.and_then(|f| bands::band_index_for(&bands_list, f));
        let mut clicked = None;
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(running && !rig.ptt, |ui| {
                for (idx, b) in bands_list.iter().enumerate().filter(|(_, b)| b.enabled) {
                    let r = ui.add(
                        Button::new(&b.name)
                            .selected(current == Some(idx))
                            .frame_when_inactive(true)
                            .min_size(egui::vec2(52.0, 28.0)),
                    );
                    let (f, m) = b.recall();
                    let r = r.on_hover_text(format!("{} {}", format_freq(f), m));
                    if r.clicked() {
                        clicked = Some(idx);
                    }
                }
            })
            .response
            .on_disabled_hover_text(i.t("bands-locked"));
        });
        if let Some(idx) = clicked {
            // Spec BW-3: save the band we leave, then recall the target.
            if let (Some(f), Some(m)) = (rig.freq, rig.mode.as_ref()) {
                if bands::remember(&mut self.settings.active_profile_mut().bands, f, m) {
                    self.bands_dirty = Some(Instant::now());
                }
            }
            let (f, m) = self.settings.active_profile().bands[idx].recall();
            self.set_freq(f);
            self.send(RigCommand::SetMode(m));
        }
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
            &[Zone { from: 0.0, color: theme::ACCENT }, Zone { from: 0.6, color: theme::RED }],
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
            ui.label(RichText::new(self.i18n.t("meters-unsupported")).small().color(theme::TEXT_DIM));
        }
    }

    fn power_and_tx(&mut self, ui: &mut Ui, rig: &RigState, running: bool) {
        let i = self.i18n.clone();
        let max_w = rig.max_power_w.unwrap_or(100.0).round();
        let can_set = running && rig.caps.can_set("RFPOWER");

        let rig_w = rig.rf_power.map(|p| (p * max_w).round());
        let mut watts = match self.pending_power {
            Some((w, t)) if t.elapsed() < PENDING_HOLD => w,
            _ => rig_w.unwrap_or(0.0),
        };

        ui.label(RichText::new(i.t("power")).color(theme::TEXT_DIM));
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

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            let size = egui::vec2(110.0, 40.0);
            ui.add_enabled(false, Button::new(RichText::new(i.t("tune")).strong()).min_size(size))
                .on_disabled_hover_text(i.t("tune-phase3"));
            let ptt_btn = if rig.ptt {
                Button::new(RichText::new("PTT").strong().color(Color32::WHITE)).fill(theme::TX)
            } else {
                Button::new(RichText::new("PTT").strong())
            };
            if ui.add_enabled(running, ptt_btn.min_size(size)).on_hover_text(i.t("ptt-hint")).clicked() {
                self.send(RigCommand::SetPtt(!rig.ptt));
            }
        });
    }

    fn audio(&self, ui: &mut Ui) {
        let i = &self.i18n;
        ui.horizontal(|ui| {
            ui.label(RichText::new(i.t("audio")).color(theme::TEXT_DIM));
            ui.label(RichText::new(i.t("audio-phase3")).small().color(theme::TEXT_DIM));
        });
        ui.add_enabled_ui(false, |ui| {
            for key in ["audio-in", "audio-out"] {
                ui.horizontal(|ui| {
                    ui.add_sized([90.0, 20.0], egui::Label::new(i.t(key)));
                    let _ = ui.button(" − ");
                    let mut v = 50.0f32;
                    ui.spacing_mut().slider_width = (ui.available_width() - 260.0).max(80.0);
                    ui.add(egui::Slider::new(&mut v, 0.0..=100.0).show_value(false));
                    let _ = ui.button(" + ");
                    ui.label(RichText::new("-- %").monospace());
                    let _ = ui.button(i.t("mute"));
                });
            }
        });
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
                ui.label(RichText::new(format!("{}:{}", p.listen_address, p.port)).small().color(theme::TEXT_DIM));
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
        if running {
            if let Some(f) = self.shown_freq(rig) {
                if up {
                    self.set_freq((f as i64 + step) as u64);
                }
                if down {
                    self.set_freq((f as i64 - step).max(1) as u64);
                }
            }
        }
        // Spec 8.1: Esc stops transmitting immediately.
        if esc && rig.ptt {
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
        ctx.request_repaint_after(Duration::from_millis(100));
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
        self.handle_close(&ctx);

        let st = self.status.borrow().clone();
        let rig = self.rig.borrow().clone();
        let running = matches!(st, StationStatus::Running { .. }) && rig.rig_responding;

        self.track_zoom(&ctx);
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
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    self.display(ui, &rig, running);
                    ui.add_space(6.0);
                    self.mode_buttons(ui, &rig, running);
                    ui.add_space(2.0);
                    self.band_buttons(ui, &rig, running);
                    ui.add_space(6.0);
                    ui.columns(2, |cols| {
                        theme::group_frame().show(&mut cols[0], |ui| {
                            ui.set_width(ui.available_width());
                            self.meters(ui, &rig);
                        });
                        theme::group_frame().show(&mut cols[1], |ui| {
                            ui.set_width(ui.available_width());
                            self.power_and_tx(ui, &rig, running);
                        });
                    });
                    ui.add_space(6.0);
                    theme::group_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.audio(ui);
                    });
                });
            });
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
