//! Settings dialog (spec chapter 5) incl. first setup and profile management.

use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use trxctrl_core::audio::{self, AudioDevice, Direction};

use egui::{ComboBox, DragValue, Grid, RichText, ScrollArea, TextEdit, Ui};

use trxctrl_core::bands::{self, Band, IaruRegion};
use trxctrl_core::config::{
    ConfigIssue, DisplayColor, Handshake, LISTEN_ALL, LISTEN_LOCAL, OnExit, Parity, PttType, RigctldConfig, Settings,
    TUNE_TIMEOUT_MAX, ThemeMode, TuneMethod, UI_SCALE_MAX, UI_SCALE_MIN, is_valid_callsign,
};
use trxctrl_core::hamlib::{self, RigModel};
use trxctrl_core::i18n::{I18n, LanguageInfo};
use trxctrl_core::serial::{self, SerialPortInfo};
use trxctrl_core::{Mode, daemon};

use crate::theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    General,
    Rigctld,
    Audio,
    Tune,
    Bands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NameAction {
    New,
    Duplicate,
    Rename,
}

pub enum DialogResult {
    Open,
    Cancel,
    /// Quit the program (first setup aborted).
    Quit,
    Save(Box<Settings>),
}

/// Result of a background job.
type Slot<T> = Arc<Mutex<Option<T>>>;

pub struct SettingsDialog {
    draft: Settings,
    first_run: bool,
    tab: Tab,
    profile: u32,
    i18n: Rc<I18n>,
    languages: Vec<LanguageInfo>,
    ports: Vec<SerialPortInfo>,
    models: Slot<Result<Vec<RigModel>, String>>,
    audio_devices: Slot<Result<Vec<AudioDevice>, String>>,
    model_filter: String,
    rigctld_version: Slot<String>,
    test: Option<Slot<Result<u64, String>>>,
    test_result: Option<Result<u64, String>>,
    /// Profile id whose rigctld is currently running (connection test hint).
    active_station: Option<u32>,
    name_input: Option<(NameAction, String)>,
    confirm_delete: bool,
    settings_path: String,
    new_band_name: String,
    region: IaruRegion,
}

impl SettingsDialog {
    /// Interface settings being edited (live preview of theme and colours).
    pub fn ui_preview(&self) -> &trxctrl_core::config::UiConfig {
        &self.draft.ui
    }

    pub fn new(
        settings: &Settings,
        path: &std::path::Path,
        first_run: bool,
        active_station: Option<u32>,
        ctx: &egui::Context,
    ) -> Self {
        let mut d = SettingsDialog {
            profile: settings.active_profile().id,
            draft: settings.clone(),
            first_run,
            tab: if first_run { Tab::General } else { Tab::Rigctld },
            i18n: Rc::new(I18n::new(&settings.general.language)),
            languages: I18n::available(),
            ports: serial::list_ports(),
            models: Arc::new(Mutex::new(None)),
            audio_devices: Arc::new(Mutex::new(None)),
            model_filter: String::new(),
            rigctld_version: Arc::new(Mutex::new(None)),
            test: None,
            test_result: None,
            active_station,
            name_input: None,
            confirm_delete: false,
            settings_path: path.display().to_string(),
            new_band_name: String::new(),
            region: IaruRegion::Region1,
        };
        d.load_hamlib_info(ctx);
        d.load_audio_devices(ctx);
        d
    }

    /// Select a tab by name (developer aid).
    #[allow(dead_code)]
    pub fn select_tab(&mut self, name: &str) {
        self.tab = match name {
            "general" => Tab::General,
            "audio" => Tab::Audio,
            "tune" => Tab::Tune,
            "bands" => Tab::Bands,
            _ => Tab::Rigctld,
        };
    }

    fn rigctld_cfg(&self) -> &RigctldConfig {
        &self.draft.profile(self.profile).expect("profile exists").rigctld
    }

    /// Model list and version are read in the background (rigctld -l takes a moment).
    fn load_hamlib_info(&mut self, ctx: &egui::Context) {
        let path = self.rigctld_cfg().path.clone();
        let models = Arc::new(Mutex::new(None));
        let version = Arc::new(Mutex::new(None));
        self.models = models.clone();
        self.rigctld_version = version.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = match hamlib::find_rigctld(&path) {
                None => Err(hamlib::HamlibError::NotFound.to_string()),
                Some(exe) => {
                    if let Ok(v) = hamlib::version(&exe) {
                        *version.lock().unwrap() = Some(format!("{} ({})", v, exe.display()));
                    }
                    hamlib::list_models(&exe).map_err(|e| e.to_string())
                }
            };
            *models.lock().unwrap() = Some(result);
            ctx.request_repaint();
        });
    }

    pub fn show(&mut self, ctx: &egui::Context) -> DialogResult {
        // Language change applies immediately (spec L-3).
        if self.i18n.code() != self.draft.general.language {
            self.i18n = Rc::new(I18n::new(&self.draft.general.language));
        }
        let i = self.i18n.clone();
        let mut result = DialogResult::Open;

        let screen = ctx.content_rect();
        let size =
            egui::vec2((screen.width() - 40.0).clamp(400.0, 820.0), (screen.height() - 40.0).clamp(300.0, 640.0));

        egui::Modal::new(egui::Id::unique("settings")).show(ctx, |ui| {
            ui.set_width(size.x);
            ui.set_max_width(size.x);
            ui.set_height(size.y);
            ui.horizontal(|ui| {
                ui.heading(if self.first_run { i.t("settings-first-run") } else { i.t("settings-title") });
            });
            if self.first_run {
                ui.label(RichText::new(i.t("settings-first-run-hint")).color(theme::text_dim()));
            }
            ui.add_space(4.0);
            self.profile_bar(ui, &i);
            ui.add_space(4.0);

            ui.horizontal(|ui| {
                for (tab, key) in [
                    (Tab::General, "tab-general"),
                    (Tab::Rigctld, "tab-rigctld"),
                    (Tab::Audio, "tab-audio"),
                    (Tab::Tune, "tab-tune"),
                    (Tab::Bands, "tab-bands"),
                ] {
                    ui.selectable_value(&mut self.tab, tab, i.t(key));
                }
            });
            ui.separator();

            let issues = self.draft.validate();
            let footer_h = 44.0 + issues.len().min(4) as f32 * 18.0;
            ScrollArea::both()
                .max_height((ui.available_height() - footer_h).max(100.0))
                .auto_shrink([false, false])
                .show(ui, |ui| match self.tab {
                    Tab::General => self.tab_general(ui, &i),
                    Tab::Rigctld => self.tab_rigctld(ui, &i),
                    Tab::Audio => self.tab_audio(ui, &i),
                    Tab::Tune => self.tab_tune(ui, &i),
                    Tab::Bands => self.tab_bands(ui, &i),
                });

            ui.separator();
            for issue in issues.iter().take(4) {
                ui.label(RichText::new(format!("⚠ {}", issue_text(&i, issue))).color(theme::YELLOW));
            }
            let blocking = issues.iter().any(|x| !matches!(x, ConfigIssue::DuplicatePort { .. }));
            ui.horizontal(|ui| {
                if ui.add_enabled(!blocking, egui::Button::new(i.t("button-save"))).clicked() {
                    result = DialogResult::Save(Box::new(self.draft.clone()));
                }
                if self.first_run {
                    if ui.button(i.t("button-quit")).clicked() {
                        result = DialogResult::Quit;
                    }
                } else if ui.button(i.t("button-cancel")).clicked() {
                    result = DialogResult::Cancel;
                }
            });
        });
        if !self.first_run && ctx.input(|inp| inp.key_pressed(egui::Key::Escape)) && self.name_input.is_none() {
            result = DialogResult::Cancel;
        }
        result
    }

    // -----------------------------------------------------------------------

    fn profile_bar(&mut self, ui: &mut Ui, i: &I18n) {
        ui.horizontal(|ui| {
            ui.label(i.t("profile"));
            let current = self.draft.profile(self.profile).map(|p| p.name.clone()).unwrap_or_default();
            ComboBox::from_id_salt("settings-profile").selected_text(current.clone()).width(180.0).show_ui(ui, |ui| {
                for p in self.draft.profiles() {
                    ui.selectable_value(&mut self.profile, p.id, &p.name);
                }
            });
            if ui.button(i.t("profile-new")).clicked() {
                self.name_input = Some((NameAction::New, String::new()));
            }
            if ui.button(i.t("profile-duplicate")).clicked() {
                self.name_input = Some((NameAction::Duplicate, i.tf("profile-copy-of", &[("name", &current)])));
            }
            if ui.button(i.t("profile-rename")).clicked() {
                self.name_input = Some((NameAction::Rename, current.clone()));
            }
            let can_delete = self.draft.profiles().len() > 1;
            if ui.add_enabled(can_delete, egui::Button::new(i.t("profile-delete"))).clicked() {
                self.confirm_delete = true;
            }
        });

        if let Some((action, name)) = &mut self.name_input {
            let mut done = None;
            ui.horizontal(|ui| {
                ui.label(i.t("profile-name"));
                let r = ui.add(TextEdit::singleline(name).desired_width(200.0));
                r.request_focus();
                let enter = r.lost_focus() && ui.input(|inp| inp.key_pressed(egui::Key::Enter));
                if ui.button("OK").clicked() || enter {
                    done = Some(true);
                }
                if ui.button(i.t("button-cancel")).clicked() || ui.input(|inp| inp.key_pressed(egui::Key::Escape)) {
                    done = Some(false);
                }
            });
            if let Some(ok) = done {
                let (action, name) = (*action, name.trim().to_string());
                if ok && !name.is_empty() {
                    let r = match action {
                        NameAction::New => {
                            self.draft.add_profile(&name).inspect(|&id| assign_free_port(&mut self.draft, id))
                        }
                        NameAction::Duplicate => self
                            .draft
                            .duplicate_profile(self.profile, &name)
                            .inspect(|&id| assign_free_port(&mut self.draft, id)),
                        NameAction::Rename => self.draft.rename_profile(self.profile, &name).map(|_| self.profile),
                    };
                    // On error (name taken) the input stays open.
                    if let Ok(id) = r {
                        self.profile = id;
                        self.name_input = None;
                    }
                } else {
                    self.name_input = None;
                }
            }
        }

        if self.confirm_delete {
            let name = self.draft.profile(self.profile).map(|p| p.name.clone()).unwrap_or_default();
            ui.horizontal(|ui| {
                ui.label(RichText::new(i.tf("profile-delete-confirm", &[("name", &name)])).color(theme::YELLOW));
                if ui.button(i.t("button-delete")).clicked() {
                    if self.draft.delete_profile(self.profile).is_ok() {
                        self.profile = self.draft.active_profile().id;
                    }
                    self.confirm_delete = false;
                }
                if ui.button(i.t("button-cancel")).clicked() {
                    self.confirm_delete = false;
                }
            });
        }
    }

    fn tab_general(&mut self, ui: &mut Ui, i: &I18n) {
        Grid::new("general").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            ui.label(i.t("callsign"));
            let g = &mut self.draft.general;
            let r = ui.add(TextEdit::singleline(&mut g.callsign).desired_width(140.0).char_limit(16));
            if r.changed() {
                g.callsign = g.callsign.to_ascii_uppercase();
            }
            if !g.callsign.is_empty() && !is_valid_callsign(&g.callsign) {
                ui.label(RichText::new("⚠").color(theme::YELLOW));
            }
            ui.end_row();

            ui.label(i.t("language"));
            let current = self
                .languages
                .iter()
                .find(|l| l.code == g.language)
                .map(|l| l.name.clone())
                .unwrap_or_else(|| g.language.clone());
            ComboBox::from_id_salt("language").selected_text(current).width(COMBO_W).show_ui(ui, |ui| {
                for l in &self.languages {
                    ui.selectable_value(&mut g.language, l.code.clone(), &l.name);
                }
            });
            ui.end_row();

            ui.label(i.t("ui-theme"));
            enum_choice(ui, i, "ui-theme", &mut self.draft.ui.theme, ThemeMode::ALL, |v| match v {
                ThemeMode::Dark => "theme-dark",
                ThemeMode::Light => "theme-light",
                ThemeMode::System => "theme-system",
            });
            ui.end_row();

            ui.label(i.t("display-color"));
            enum_choice(ui, i, "display-color", &mut self.draft.ui.display_color, DisplayColor::ALL, |v| match v {
                DisplayColor::Blue => "display-blue",
                DisplayColor::Amber => "display-amber",
                DisplayColor::Green => "display-green",
                DisplayColor::Red => "display-red",
            });
            ui.end_row();

            ui.label(i.t("ui-scale"));
            ui.horizontal(|ui| {
                let mut pct = (self.draft.ui.scale * 100.0).round();
                if ui
                    .add(
                        egui::Slider::new(&mut pct, UI_SCALE_MIN * 100.0..=UI_SCALE_MAX * 100.0)
                            .step_by(5.0)
                            .suffix(" %"),
                    )
                    .changed()
                {
                    self.draft.ui.scale = pct / 100.0;
                }
                ui.label(RichText::new(i.t("ui-scale-hint")).small().color(theme::text_dim()));
            });
            ui.end_row();

            let g = &mut self.draft.general;
            ui.label(i.t("on-exit"));
            ui.vertical(|ui| {
                ui.radio_value(&mut g.on_exit, OnExit::Ask, i.t("on-exit-ask"));
                ui.radio_value(&mut g.on_exit, OnExit::Stop, i.t("on-exit-stop"));
                ui.radio_value(&mut g.on_exit, OnExit::Keep, i.t("on-exit-keep"));
            });
            ui.end_row();

            ui.label(i.t("settings-file"));
            ui.label(RichText::new(&self.settings_path).color(theme::text_dim()).small());
            ui.end_row();
        });
    }

    fn tab_rigctld(&mut self, ui: &mut Ui, i: &I18n) {
        let pid = self.profile;
        let ports = self.ports.clone();
        let models_state = self.models.lock().unwrap().clone();
        let version = self.rigctld_version.lock().unwrap().clone();
        let mut reload_hamlib = false;
        let mut refresh_ports = false;

        let p = self.draft.profile_mut(pid).expect("profile exists");
        let r = &mut p.rigctld;

        Grid::new("rigctld").num_columns(2).spacing([16.0, 8.0]).show(ui, |ui| {
            ui.label(i.t("rigctld-path"));
            ui.horizontal(|ui| {
                let resp =
                    ui.add(TextEdit::singleline(&mut r.path).hint_text(i.t("rigctld-path-auto")).desired_width(WIDE_W));
                if resp.lost_focus() {
                    reload_hamlib = true;
                }
            });
            ui.end_row();
            ui.label("");
            ui.label(
                RichText::new(version.unwrap_or_else(|| i.t("rigctld-not-found").to_string()))
                    .small()
                    .color(theme::text_dim()),
            );
            ui.end_row();

            ui.label(i.t("rig-model"));
            match &models_state {
                Some(Ok(models)) => model_combo(ui, i, models, &mut r.model, &mut self.model_filter),
                Some(Err(e)) => {
                    ui.horizontal(|ui| {
                        ui.add(DragValue::new(&mut r.model).range(1..=99999));
                        ui.label(RichText::new(e).color(theme::YELLOW).small());
                    });
                }
                None => {
                    ui.horizontal(|ui| {
                        ui.add(DragValue::new(&mut r.model).range(1..=99999));
                        ui.spinner();
                    });
                }
            }
            ui.end_row();

            ui.label(i.t("rig-device"));
            ui.horizontal(|ui| {
                port_combo(ui, i, "rig-device", &ports, &mut r.rig_device);
                if ui.button(i.t("ports-refresh")).clicked() {
                    refresh_ports = true;
                }
            });
            ui.end_row();
            ui.label("");
            ui.add(TextEdit::singleline(&mut r.rig_device).desired_width(WIDE_W).font(egui::TextStyle::Small));
            ui.end_row();

            ui.label(i.t("baud-rate"));
            option_combo(ui, i, "baud", &mut r.baud_rate, &[4800, 9600, 19200, 38400, 57600, 115200]);
            ui.end_row();

            ui.label(i.t("data-bits"));
            option_combo(ui, i, "data-bits", &mut r.data_bits, &[7, 8]);
            ui.end_row();

            ui.label(i.t("stop-bits"));
            option_combo(ui, i, "stop-bits", &mut r.stop_bits, &[1, 2]);
            ui.end_row();

            ui.label(i.t("parity"));
            enum_combo(ui, i, "parity", &mut r.parity, Parity::ALL, |v| match v {
                Parity::None => "parity-none",
                Parity::Even => "parity-even",
                Parity::Odd => "parity-odd",
            });
            ui.end_row();

            ui.label(i.t("handshake"));
            enum_combo(ui, i, "handshake", &mut r.handshake, Handshake::ALL, |v| match v {
                Handshake::None => "handshake-none",
                Handshake::Hardware => "handshake-hardware",
                Handshake::Software => "handshake-software",
            });
            ui.end_row();

            ui.label(i.t("ptt-type"));
            ui.horizontal(|ui| {
                ComboBox::from_id_salt("ptt-type").selected_text(ptt_label(i, r.ptt_type)).width(COMBO_W).show_ui(
                    ui,
                    |ui| {
                        for t in PttType::ALL {
                            ui.selectable_value(&mut r.ptt_type, *t, ptt_label(i, *t));
                        }
                    },
                );
                if matches!(r.ptt_type, PttType::Dtr | PttType::Rts) {
                    ui.label(i.t("ptt-device"));
                    port_combo(ui, i, "ptt-device", &ports, &mut r.ptt_device);
                }
            });
            ui.end_row();

            ui.label(i.t("listen"));
            ui.horizontal(|ui| {
                ui.add(TextEdit::singleline(&mut r.listen_address).desired_width(120.0))
                    .on_hover_text(i.t("listen-hint"));
                ui.label(i.t("port"));
                ui.add(DragValue::new(&mut r.port).range(1024..=65535));
                let mut local = r.is_local_only();
                if ui.checkbox(&mut local, i.t("local-only")).on_hover_text(i.t("local-only-hint")).changed() {
                    r.listen_address = if local { LISTEN_LOCAL } else { LISTEN_ALL }.to_string();
                }
            });
            ui.end_row();

            ui.label(i.t("poll-interval"));
            ui.add(DragValue::new(&mut r.poll_interval_ms).range(50..=5000).suffix(" ms"));
            ui.end_row();

            ui.label(i.t("extra-conf"));
            ui.add(TextEdit::singleline(&mut r.extra_conf).hint_text("key=value,key=value").desired_width(WIDE_W));
            ui.end_row();

            ui.label(i.t("extra-args"));
            ui.add(TextEdit::singleline(&mut r.extra_args).desired_width(WIDE_W));
            ui.end_row();

            ui.label(i.t("verbosity"));
            ui.add(DragValue::new(&mut r.verbosity).range(0..=5));
            ui.end_row();

            ui.label(i.t("autostart"));
            ui.checkbox(&mut p.autostart, i.t("autostart-hint"));
            ui.end_row();
        });

        let cfg = self.draft.profile(pid).unwrap().rigctld.clone();
        ui.add_space(6.0);
        ui.label(RichText::new(i.t("command-line")).small().color(theme::text_dim()));
        let exe = hamlib::find_rigctld(&cfg.path).map(|p| p.display().to_string()).unwrap_or_else(|| "rigctld".into());
        let mut preview = daemon::command_line_preview(&exe, &cfg);
        ui.add(
            TextEdit::multiline(&mut preview)
                .font(egui::TextStyle::Monospace)
                .desired_rows(2)
                .desired_width(f32::INFINITY)
                .interactive(false),
        );

        // Connection test (spec R-10)
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let running = self.test.is_some();
            if ui.add_enabled(!running, egui::Button::new(i.t("test-connection"))).clicked() {
                let slot: Slot<Result<u64, String>> = Arc::new(Mutex::new(None));
                let s2 = slot.clone();
                let ctx = ui.ctx().clone();
                let cfg = cfg.clone();
                std::thread::spawn(move || {
                    let r = daemon::test_connection(&cfg, Duration::from_secs(10));
                    *s2.lock().unwrap() = Some(r);
                    ctx.request_repaint();
                });
                self.test = Some(slot);
                self.test_result = None;
            }
            if let Some(slot) = &self.test {
                if let Some(r) = slot.lock().unwrap().take() {
                    self.test_result = Some(r);
                }
            }
            if self.test_result.is_some() {
                self.test = None;
            }
            if self.test.is_some() {
                ui.spinner();
                ui.label(i.t("test-running"));
            }
            match &self.test_result {
                Some(Ok(hz)) => {
                    ui.label(
                        RichText::new(i.tf("test-ok", &[("freq", &trxctrl_core::freq::format_freq(*hz))]))
                            .color(theme::GREEN),
                    );
                }
                Some(Err(e)) => {
                    ui.label(RichText::new(i.tf("test-failed", &[("error", e)])).color(theme::RED));
                }
                None => {}
            }
        });
        if self.active_station == Some(pid) {
            ui.label(RichText::new(i.t("test-stop-first")).small().color(theme::text_dim()));
        }

        if refresh_ports {
            self.ports = serial::list_ports();
        }
        if reload_hamlib {
            self.load_hamlib_info(ui.ctx());
        }
    }

    /// Audio devices are read in the background (spec A-1, A-2).
    fn load_audio_devices(&mut self, ctx: &egui::Context) {
        let slot = Arc::new(Mutex::new(None));
        self.audio_devices = slot.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            *slot.lock().unwrap() = Some(audio::list_devices());
            ctx.request_repaint();
        });
    }

    fn tab_audio(&mut self, ui: &mut Ui, i: &I18n) {
        let devices = self.audio_devices.lock().unwrap().clone();
        // Spec G-9: devices on the same USB hub as the CAT port belong to the transceiver.
        let cat_hub = {
            let dev = &self.rigctld_cfg().rig_device;
            serial::find_port(&self.ports, dev).and_then(|p| p.by_path.as_deref()).and_then(audio::usb_hub)
        };
        let mut reload = false;
        let p = self.draft.profile_mut(self.profile).unwrap();
        Grid::new("audio").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            match &devices {
                None => {
                    ui.label("");
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(i.t("audio-loading"));
                    });
                    ui.end_row();
                }
                Some(Err(e)) => {
                    ui.label("");
                    ui.label(RichText::new(e).color(theme::RED));
                    ui.end_row();
                }
                Some(Ok(list)) => {
                    ui.label(i.t("audio-in-device"));
                    audio_combo(ui, i, "audio-in", list, Direction::Input, &mut p.audio.input_device, &cat_hub);
                    ui.end_row();
                    ui.label(i.t("audio-out-device"));
                    audio_combo(ui, i, "audio-out", list, Direction::Output, &mut p.audio.output_device, &cat_hub);
                    ui.end_row();

                    ui.label("");
                    ui.horizontal(|ui| {
                        reload = ui.button(i.t("ports-refresh")).clicked();
                        let matching = |dir| {
                            list.iter()
                                .find(|d| {
                                    d.direction == dir
                                        && cat_hub.is_some()
                                        && d.bus_path.as_deref().and_then(audio::usb_hub) == cat_hub
                                })
                                .map(|d| d.name.clone())
                        };
                        let (inp, out) = (matching(Direction::Input), matching(Direction::Output));
                        if ui
                            .add_enabled(inp.is_some() || out.is_some(), egui::Button::new(i.t("audio-suggest")))
                            .on_hover_text(i.t("audio-suggest-hint"))
                            .clicked()
                        {
                            if let Some(n) = inp {
                                p.audio.input_device = n;
                            }
                            if let Some(n) = out {
                                p.audio.output_device = n;
                            }
                        }
                    });
                    ui.end_row();
                }
            }

            ui.label(i.t("audio-step"));
            ui.add(DragValue::new(&mut p.audio.step).range(1..=25).suffix(" %"));
            ui.end_row();
        });
        if reload {
            self.load_audio_devices(ui.ctx());
        }
    }

    fn tab_tune(&mut self, ui: &mut Ui, i: &I18n) {
        let t = &mut self.draft.profile_mut(self.profile).unwrap().tune;
        Grid::new("tune").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            ui.label(i.t("tune-method"));
            ui.vertical(|ui| {
                ui.radio_value(&mut t.method, TuneMethod::Tone, i.t("tune-method-tone"));
                ui.radio_value(&mut t.method, TuneMethod::Tuner, i.t("tune-method-tuner"));
            });
            ui.end_row();

            ui.label(i.t("tune-power"));
            ui.add(DragValue::new(&mut t.power).range(1..=200).suffix(" W"));
            ui.end_row();

            ui.label(i.t("tune-timeout"));
            ui.add(DragValue::new(&mut t.timeout_s).range(1..=TUNE_TIMEOUT_MAX).suffix(" s"));
            ui.end_row();

            let tone = t.method == TuneMethod::Tone;
            ui.label(i.t("tune-tone-freq"));
            ui.add_enabled(tone, DragValue::new(&mut t.tone_freq).range(300..=3000).suffix(" Hz"));
            ui.end_row();

            ui.label(i.t("tune-tone-level"));
            ui.add_enabled(tone, egui::Slider::new(&mut t.tone_level, 0..=100).suffix(" %"));
            ui.end_row();

            ui.label(i.t("tune-swr-abort"));
            ui.horizontal(|ui| {
                ui.add(DragValue::new(&mut t.swr_abort).range(0.0..=10.0).speed(0.05).fixed_decimals(1));
                ui.label(RichText::new(i.t("tune-swr-abort-hint")).small().color(theme::text_dim()));
            });
            ui.end_row();

            ui.label(i.t("tune-restore"));
            ui.checkbox(&mut t.restore_power, "");
            ui.end_row();
        });
        ui.add_space(8.0);
        ui.label(RichText::new(i.t("tune-tone-later")).small().color(theme::text_dim()));
    }

    fn tab_bands(&mut self, ui: &mut Ui, i: &I18n) {
        const FREQ_W: f32 = 104.0;
        const MODE_W: f32 = 104.0;
        const LAST_W: f32 = 165.0;
        let row_h = ui.spacing().interact_size.y;
        let p = self.draft.profile_mut(self.profile).unwrap();
        let mut remove = None;
        Grid::new("bands").num_columns(8).spacing([10.0, 6.0]).striped(true).show(ui, |ui| {
            let header = |ui: &mut Ui, key: &str, w: f32| {
                ui.add_sized([w, row_h], egui::Label::new(RichText::new(i.t(key)).small().color(theme::text_dim())));
            };
            header(ui, "band-active", 40.0);
            header(ui, "band-name", 50.0);
            header(ui, "band-lower", FREQ_W);
            header(ui, "band-upper", FREQ_W);
            header(ui, "band-start", FREQ_W);
            header(ui, "band-mode", MODE_W);
            header(ui, "band-last", LAST_W);
            ui.label("");
            ui.end_row();
            for (idx, b) in p.bands.iter_mut().enumerate() {
                ui.add_sized([40.0, row_h], egui::Checkbox::without_text(&mut b.enabled));
                ui.add_sized([50.0, row_h], egui::Label::new(RichText::new(&b.name).strong()));
                khz_edit(ui, &mut b.lower, FREQ_W, row_h);
                khz_edit(ui, &mut b.upper, FREQ_W, row_h);
                khz_edit(ui, &mut b.start_freq, FREQ_W, row_h);
                mode_combo(ui, ("band-mode", idx), &mut b.start_mode, MODE_W);
                ui.allocate_ui_with_layout(
                    egui::vec2(LAST_W, row_h),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(LAST_W);
                        match b.last.as_ref().map(|m| format!("{} {}", trxctrl_core::freq::format_freq(m.freq), m.mode))
                        {
                            Some(text) => {
                                ui.label(RichText::new(text).small());
                                if ui.small_button("×").on_hover_text(i.t("band-reset")).clicked() {
                                    b.last = None;
                                }
                            }
                            None => {
                                ui.label(RichText::new("–").color(theme::text_dim()));
                            }
                        }
                    },
                );
                if ui.small_button("×").on_hover_text(i.t("band-remove")).clicked() {
                    remove = Some(idx);
                }
                ui.end_row();
            }
        });
        if let Some(idx) = remove {
            p.bands.remove(idx);
        }

        ui.add_space(8.0);
        // Add a band: the name is given once here and fixed afterwards.
        ui.horizontal(|ui| {
            ui.add(TextEdit::singleline(&mut self.new_band_name).hint_text(i.t("band-new-name")).desired_width(130.0));
            let name = self.new_band_name.trim().to_string();
            let taken = p.bands.iter().any(|b| b.name.eq_ignore_ascii_case(&name));
            if ui.add_enabled(!name.is_empty() && !taken, egui::Button::new(i.t("band-add"))).clicked() {
                let top = p.bands.iter().map(|b| b.upper).max().unwrap_or(0);
                let lower = (top / 1_000_000 + 1).max(1) * 1_000_000 + 1_000_000;
                p.bands.push(Band::new(&name, lower, lower + 1_000_000, lower));
                self.new_band_name.clear();
            }
            if ui.button(i.t("band-sort")).clicked() {
                bands::sort_bands(&mut p.bands);
            }
        });
        ui.horizontal(|ui| {
            ComboBox::from_id_salt("iaru-region")
                .selected_text(i.tf("iaru-region", &[("n", &self.region.number().to_string())]))
                .width(200.0)
                .show_ui(ui, |ui| {
                    for r in IaruRegion::ALL {
                        let text = format!(
                            "{} – {}",
                            i.tf("iaru-region", &[("n", &r.number().to_string())]),
                            i.t(&format!("iaru-region-{}", r.number()))
                        );
                        ui.selectable_value(&mut self.region, r, text);
                    }
                });
            if ui.button(i.t("band-defaults")).clicked() {
                p.bands = bands::default_bands_for(self.region);
            }
        });
    }
}

// ---------------------------------------------------------------------------
// Helpers

/// Width of the selection fields in the rigctld tab.
const COMBO_W: f32 = 220.0;
/// Width of the wide fields (paths, port, model).
const WIDE_W: f32 = 400.0;

fn issue_text(i: &I18n, issue: &ConfigIssue) -> String {
    match issue {
        ConfigIssue::InvalidCallsign(c) => i.tf("issue-callsign", &[("callsign", c)]),
        ConfigIssue::DuplicatePort { port, a, b } => {
            i.tf("issue-port", &[("port", &port.to_string()), ("a", a), ("b", b)])
        }
        ConfigIssue::TuneTimeout(p) => i.tf("issue-timeout", &[("profile", p), ("max", &TUNE_TIMEOUT_MAX.to_string())]),
        // The remaining checks are rare; the English text from the core is good enough.
        other => other.to_string(),
    }
}

fn ptt_label(i: &I18n, t: PttType) -> &str {
    match t {
        PttType::Rig => i.t("ptt-rig"),
        PttType::Dtr => "DTR",
        PttType::Rts => "RTS",
        PttType::None => i.t("ptt-none"),
    }
}

fn model_combo(ui: &mut Ui, i: &I18n, models: &[RigModel], model: &mut u32, filter: &mut String) {
    let selected = models
        .iter()
        .find(|m| m.id == *model)
        .map(|m| format!("{} {}  ({})", m.manufacturer, m.model, m.id))
        .unwrap_or_else(|| model.to_string());
    ComboBox::from_id_salt("rig-model").selected_text(selected).width(WIDE_W).height(400.0).show_ui(ui, |ui| {
        ui.add(TextEdit::singleline(filter).hint_text(i.t("model-search")).desired_width(280.0)).request_focus();
        ui.separator();
        let mut n = 0;
        for m in models.iter().filter(|m| m.matches(filter)) {
            let text = format!("{:<10} {:<22} {:>5}", m.manufacturer, m.model, m.id);
            ui.selectable_value(model, m.id, RichText::new(text).monospace());
            n += 1;
            if n >= 400 {
                ui.label("…");
                break;
            }
        }
    });
}

/// Selection of an audio device; devices on the CAT port's USB hub are highlighted.
fn audio_combo(
    ui: &mut Ui,
    i: &I18n,
    id: &str,
    list: &[AudioDevice],
    dir: Direction,
    value: &mut String,
    cat_hub: &Option<String>,
) {
    let on_cat_hub = |d: &AudioDevice| cat_hub.is_some() && d.bus_path.as_deref().and_then(audio::usb_hub) == *cat_hub;
    let selected = if value.is_empty() {
        i.t("audio-none").to_string()
    } else {
        match list.iter().find(|d| d.name == *value) {
            Some(d) => d.label(),
            None => format!("{}  ({})", value, i.t("port-not-connected")),
        }
    };
    ComboBox::from_id_salt(id).selected_text(RichText::new(selected).small()).width(WIDE_W).truncate().show_ui(
        ui,
        |ui| {
            ui.selectable_value(value, String::new(), i.t("audio-none"));
            for d in list.iter().filter(|d| d.direction == dir) {
                let mut text = RichText::new(d.label());
                if on_cat_hub(d) {
                    text = text.color(theme::accent());
                }
                let r = ui.selectable_label(*value == d.name, text);
                let r = if on_cat_hub(d) { r.on_hover_text(i.t("audio-same-hub")) } else { r.on_hover_text(&d.name) };
                if r.clicked() {
                    *value = d.name.clone();
                }
            }
        },
    );
}

fn port_combo(ui: &mut Ui, i: &I18n, id: &str, ports: &[SerialPortInfo], value: &mut String) {
    let selected = if value.is_empty() {
        i.t("port-none").to_string()
    } else {
        match serial::find_port(ports, value) {
            Some(p) => p.short_description(),
            None => format!("{}  ({})", value, i.t("port-not-connected")),
        }
    };
    ComboBox::from_id_salt(id).selected_text(RichText::new(selected).small()).width(WIDE_W).truncate().show_ui(
        ui,
        |ui| {
            if ports.is_empty() {
                ui.label(i.t("ports-none-found"));
            }
            for p in ports {
                let is_sel = p.matches(value);
                let mut text = RichText::new(p.description());
                if p.hint.is_some() {
                    text = text.color(theme::accent());
                }
                if ui.selectable_label(is_sel, text).clicked() {
                    *value = p.path.clone();
                }
            }
        },
    );
}

/// Combo for an optional number; `None` = Hamlib default of the rig model.
fn option_combo<T: Copy + PartialEq + ToString>(ui: &mut Ui, i: &I18n, id: &str, value: &mut Option<T>, choices: &[T]) {
    let text = value.map(|v| v.to_string()).unwrap_or_else(|| i.t("rig-default").to_string());
    ComboBox::from_id_salt(id).selected_text(text).width(COMBO_W).show_ui(ui, |ui| {
        ui.selectable_value(value, None, i.t("rig-default"));
        for c in choices {
            ui.selectable_value(value, Some(*c), c.to_string());
        }
    });
}

/// Selection of a required enum value.
fn enum_choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    i: &I18n,
    id: &str,
    value: &mut T,
    all: &[T],
    key: fn(T) -> &'static str,
) {
    ComboBox::from_id_salt(id).selected_text(i.t(key(*value))).width(COMBO_W).show_ui(ui, |ui| {
        for v in all {
            ui.selectable_value(value, *v, i.t(key(*v)));
        }
    });
}

fn enum_combo<T: Copy + PartialEq>(
    ui: &mut Ui,
    i: &I18n,
    id: &str,
    value: &mut Option<T>,
    all: &[T],
    key: fn(T) -> &'static str,
) {
    let text = value.map(|v| i.t(key(v)).to_string()).unwrap_or_else(|| i.t("rig-default").to_string());
    ComboBox::from_id_salt(id).selected_text(text).width(COMBO_W).show_ui(ui, |ui| {
        ui.selectable_value(value, None, i.t("rig-default"));
        for v in all {
            ui.selectable_value(value, Some(*v), i.t(key(*v)));
        }
    });
}

pub fn mode_combo(ui: &mut Ui, id: impl std::hash::Hash + std::fmt::Debug, mode: &mut Mode, width: f32) {
    ComboBox::from_id_salt(id).selected_text(mode.label().to_string()).width(width).show_ui(ui, |ui| {
        for m in Mode::MAIN.iter().chain(Mode::EXTRA.iter()) {
            ui.selectable_value(mode, m.clone(), m.label());
        }
    });
}

/// Edit a frequency in kHz in a field of fixed width.
fn khz_edit(ui: &mut Ui, hz: &mut u64, width: f32, height: f32) {
    let mut khz = *hz as f64 / 1000.0;
    let dv = DragValue::new(&mut khz).range(1.0..=10_000_000.0).speed(1.0).max_decimals(1).suffix(" kHz");
    if ui.add_sized([width, height], dv).changed() {
        *hz = (khz * 1000.0).round() as u64;
    }
}

/// Give a new profile a rigctld port no other profile uses (spec PR-6).
fn assign_free_port(s: &mut Settings, id: u32) {
    let used: Vec<u16> = s.profiles().iter().filter(|p| p.id != id).map(|p| p.rigctld.port).collect();
    if let Some(p) = s.profile_mut(id) {
        while used.contains(&p.rigctld.port) {
            p.rigctld.port += 1;
        }
    }
}
