//! Settings form of the TUI (spec TUI-4, S-4): the fields of the first setup
//! and the tune parameters of the active profile.

use ratatui::Frame;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};

use trxctrl_core::audio::{self, AudioDevice, Direction};
use trxctrl_core::config::{LISTEN_ALL, LISTEN_LOCAL, OnExit, PttType, TUNE_TIMEOUT_MAX};
use trxctrl_core::hamlib::{self, RigModel};
use trxctrl_core::i18n::{I18n, LanguageInfo};
use trxctrl_core::serial::{self, SerialPortInfo};
use trxctrl_core::{Profile, Settings};

const BAUD_RATES: [u32; 6] = [4800, 9600, 19200, 38400, 57600, 115200];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Callsign,
    Language,
    OnExit,
    RigctldPath,
    Model,
    Device,
    Baud,
    Ptt,
    Port,
    LocalOnly,
    Autostart,
    AudioIn,
    AudioOut,
    TunePower,
    TuneTimeout,
    TuneRestore,
    WebEnabled,
    WebLocalOnly,
    WebPort,
    WebPassword,
    WebTrustSegment,
}

/// Sections with their fields, in display order.
const SECTIONS: [(&str, &[Field]); 5] = [
    ("tui-section-general", &[Field::Callsign, Field::Language, Field::OnExit]),
    (
        "tab-rigctld",
        &[
            Field::RigctldPath,
            Field::Model,
            Field::Device,
            Field::Baud,
            Field::Ptt,
            Field::Port,
            Field::LocalOnly,
            Field::Autostart,
        ],
    ),
    ("tab-audio", &[Field::AudioIn, Field::AudioOut]),
    ("tui-section-tune", &[Field::TunePower, Field::TuneTimeout, Field::TuneRestore]),
    (
        "tui-section-web",
        &[Field::WebEnabled, Field::WebLocalOnly, Field::WebPort, Field::WebPassword, Field::WebTrustSegment],
    ),
];

fn all_fields() -> Vec<Field> {
    SECTIONS.iter().flat_map(|(_, f)| f.iter().copied()).collect()
}

/// A choice list shown over the form.
struct Picker {
    field: Field,
    /// (value, text)
    items: Vec<(String, String)>,
    state: ListState,
    /// Search text (model search only).
    query: Option<String>,
}

/// Result of a key press in the form.
pub enum FormResult {
    Open,
    Cancel,
    Save(Box<Settings>),
}

pub struct SettingsForm {
    draft: Settings,
    pub first_run: bool,
    fields: Vec<Field>,
    sel: usize,
    /// Text being edited for the selected field.
    editing: Option<String>,
    picker: Option<Picker>,
    ports: Vec<SerialPortInfo>,
    audio_devices: Result<Vec<AudioDevice>, String>,
    languages: Vec<LanguageInfo>,
    models: Option<Vec<RigModel>>,
    error: Option<String>,
}

impl SettingsForm {
    pub fn new(settings: &Settings, first_run: bool) -> SettingsForm {
        let mut form = SettingsForm {
            draft: settings.clone(),
            first_run,
            fields: all_fields(),
            sel: 0,
            editing: None,
            picker: None,
            ports: serial::list_ports(),
            audio_devices: audio::list_devices(),
            languages: I18n::available(),
            models: None,
            error: None,
        };
        form.models();
        form
    }

    /// Language chosen in the form (the first setup follows it at once).
    pub fn language(&self) -> &str {
        &self.draft.general.language
    }

    fn profile(&self) -> &Profile {
        self.draft.active_profile()
    }

    fn profile_mut(&mut self) -> &mut Profile {
        self.draft.active_profile_mut()
    }

    fn models(&mut self) -> &[RigModel] {
        if self.models.is_none() {
            let list = hamlib::find_rigctld(&self.profile().rigctld.path)
                .and_then(|p| hamlib::list_models(&p).ok())
                .unwrap_or_default();
            self.models = Some(list);
        }
        self.models.as_deref().unwrap_or_default()
    }

    fn model_name(&self, id: u32) -> Option<String> {
        self.models.as_ref()?.iter().find(|m| m.id == id).map(|m| format!("{} {}", m.manufacturer, m.model))
    }

    // ------------------------------------------------------------------
    // Values

    fn label(&self, i: &I18n, f: Field) -> String {
        let key = match f {
            Field::Callsign => "callsign",
            Field::Language => "language",
            Field::OnExit => "on-exit",
            Field::RigctldPath => "rigctld-path",
            Field::Model => "rig-model",
            Field::Device => "rig-device",
            Field::Baud => "baud-rate",
            Field::Ptt => "ptt-type",
            Field::Port => "port",
            Field::LocalOnly => "local-only",
            Field::Autostart => "autostart",
            Field::AudioIn => "audio-in-device",
            Field::AudioOut => "audio-out-device",
            Field::TunePower => "tune-power",
            Field::TuneTimeout => "tune-timeout",
            Field::TuneRestore => "tune-restore",
            Field::WebEnabled => "web-enabled",
            Field::WebLocalOnly => "local-only",
            Field::WebPort => "port",
            Field::WebPassword => "web-password",
            Field::WebTrustSegment => "web-trust-segment",
        };
        i.t(key).trim_end_matches(':').to_string()
    }

    fn value(&self, i: &I18n, f: Field) -> String {
        let p = self.profile();
        let r = &p.rigctld;
        let yes_no = |b: bool| if b { i.t("tui-yes").to_string() } else { i.t("tui-no").to_string() };
        match f {
            Field::Callsign => self.draft.general.callsign.clone(),
            Field::Language => self
                .languages
                .iter()
                .find(|l| l.code == self.draft.general.language)
                .map(|l| l.name.clone())
                .unwrap_or_else(|| self.draft.general.language.clone()),
            Field::OnExit => on_exit_text(i, self.draft.general.on_exit),
            Field::RigctldPath => {
                if r.path.is_empty() {
                    match hamlib::find_rigctld("") {
                        Some(p) => format!("({}) {}", i.t("rigctld-path-auto"), p.display()),
                        None => i.t("rigctld-not-found").to_string(),
                    }
                } else {
                    r.path.clone()
                }
            }
            Field::Model => match self.model_name(r.model) {
                Some(n) => format!("{} · {}", r.model, n),
                None => r.model.to_string(),
            },
            Field::Device => {
                if r.rig_device.is_empty() {
                    i.t("port-none").to_string()
                } else {
                    match serial::find_port(&self.ports, &r.rig_device) {
                        Some(p) => p.short_description(),
                        None => format!("{} ({})", r.rig_device, i.t("port-not-connected")),
                    }
                }
            }
            Field::Baud => r.baud_rate.map(|b| b.to_string()).unwrap_or_else(|| "–".into()),
            Field::Ptt => ptt_text(i, r.ptt_type),
            Field::Port => r.port.to_string(),
            Field::LocalOnly => yes_no(r.is_local_only()),
            Field::Autostart => yes_no(p.autostart),
            Field::AudioIn => self.audio_text(i, &p.audio.input_device),
            Field::AudioOut => self.audio_text(i, &p.audio.output_device),
            Field::TunePower => format!("{} W", p.tune.power),
            Field::TuneTimeout => format!("{} s", p.tune.timeout_s),
            Field::TuneRestore => yes_no(p.tune.restore_power),
            Field::WebEnabled => yes_no(self.draft.web.enabled),
            Field::WebLocalOnly => yes_no(self.draft.web.local_only),
            Field::WebTrustSegment => yes_no(self.draft.web.trust_segment),
            Field::WebPort => self.draft.web.port.to_string(),
            Field::WebPassword => {
                if self.draft.web.password.is_empty() {
                    "–".into()
                } else {
                    "••••••".into()
                }
            }
        }
    }

    fn audio_text(&self, i: &I18n, name: &str) -> String {
        if name.is_empty() {
            return i.t("audio-none").to_string();
        }
        match &self.audio_devices {
            Ok(list) => match list.iter().find(|d| d.name == name) {
                Some(d) => d.label(),
                None => format!("{name} ({})", i.t("port-not-connected")),
            },
            Err(_) => name.to_string(),
        }
    }

    /// Text field: current raw text for editing.
    fn edit_text(&self, f: Field) -> Option<String> {
        let p = self.profile();
        match f {
            Field::Callsign => Some(self.draft.general.callsign.clone()),
            Field::RigctldPath => Some(p.rigctld.path.clone()),
            Field::Port => Some(p.rigctld.port.to_string()),
            Field::TunePower => Some(p.tune.power.to_string()),
            Field::TuneTimeout => Some(p.tune.timeout_s.to_string()),
            Field::WebPort => Some(self.draft.web.port.to_string()),
            Field::WebPassword => Some(self.draft.web.password.clone()),
            _ => None,
        }
    }

    fn apply_text(&mut self, f: Field, text: &str) -> Result<(), String> {
        let t = text.trim();
        let num = |max: u32| t.parse::<u32>().ok().filter(|v| *v <= max).ok_or_else(|| format!("0–{max}"));
        match f {
            Field::Callsign => self.draft.general.callsign = t.to_uppercase(),
            Field::RigctldPath => {
                self.profile_mut().rigctld.path = t.to_string();
                self.models = None;
            }
            Field::Port => {
                let v = num(65535)?;
                if v == 0 {
                    return Err("1–65535".into());
                }
                self.profile_mut().rigctld.port = v as u16;
            }
            Field::TunePower => self.profile_mut().tune.power = num(1000)?,
            Field::WebPort => {
                let v = num(65535)?;
                if v == 0 {
                    return Err("1–65535".into());
                }
                self.draft.web.port = v as u16;
            }
            // Leading/trailing spaces would not survive the INI file.
            Field::WebPassword => self.draft.web.password = t.to_string(),
            Field::TuneTimeout => {
                let v = num(TUNE_TIMEOUT_MAX)?;
                self.profile_mut().tune.timeout_s = v.max(1);
            }
            _ => {}
        }
        Ok(())
    }

    /// Choices of a list field: (value, text).
    fn choices(&mut self, i: &I18n, f: Field) -> Option<Vec<(String, String)>> {
        Some(match f {
            Field::Language => self.languages.iter().map(|l| (l.code.clone(), l.name.clone())).collect(),
            Field::OnExit => OnExit::ALL.iter().map(|o| (o.as_ini().into(), on_exit_text(i, *o))).collect(),
            Field::Baud => BAUD_RATES.iter().map(|b| (b.to_string(), b.to_string())).collect(),
            Field::Ptt => PttType::ALL.iter().map(|p| (p.as_ini().into(), ptt_text(i, *p))).collect(),
            Field::Device => {
                let mut v = vec![(String::new(), i.t("port-none").to_string())];
                v.extend(self.ports.iter().map(|p| (p.path.clone(), p.description())));
                v
            }
            Field::AudioIn | Field::AudioOut => {
                let dir = if f == Field::AudioIn { Direction::Input } else { Direction::Output };
                let cat_hub = serial::find_port(&self.ports, &self.profile().rigctld.rig_device)
                    .and_then(|p| p.by_path.as_deref())
                    .and_then(audio::usb_hub);
                let mut v = vec![(String::new(), i.t("audio-none").to_string())];
                if let Ok(list) = &self.audio_devices {
                    for d in list.iter().filter(|d| d.direction == dir) {
                        let same = cat_hub.is_some() && d.bus_path.as_deref().and_then(audio::usb_hub) == cat_hub;
                        let mark = if same { "★ " } else { "  " };
                        v.push((d.name.clone(), format!("{mark}{}", d.label())));
                    }
                }
                v
            }
            Field::Model => self
                .models()
                .iter()
                .map(|m| (m.id.to_string(), format!("{:>6}  {} {}", m.id, m.manufacturer, m.model)))
                .collect(),
            _ => return None,
        })
    }

    fn current_value(&self, f: Field) -> String {
        let p = self.profile();
        match f {
            Field::Language => self.draft.general.language.clone(),
            Field::OnExit => self.draft.general.on_exit.as_ini().into(),
            Field::Baud => p.rigctld.baud_rate.map(|b| b.to_string()).unwrap_or_default(),
            Field::Ptt => p.rigctld.ptt_type.as_ini().into(),
            Field::Device => p.rigctld.rig_device.clone(),
            Field::AudioIn => p.audio.input_device.clone(),
            Field::AudioOut => p.audio.output_device.clone(),
            Field::Model => p.rigctld.model.to_string(),
            _ => String::new(),
        }
    }

    fn set_choice(&mut self, f: Field, v: &str) {
        match f {
            Field::Language => self.draft.general.language = v.to_string(),
            Field::OnExit => self.draft.general.on_exit = OnExit::from_ini(v).unwrap_or_default(),
            Field::Baud => self.profile_mut().rigctld.baud_rate = v.parse().ok(),
            Field::Ptt => self.profile_mut().rigctld.ptt_type = PttType::from_ini(v).unwrap_or_default(),
            Field::Device => self.profile_mut().rigctld.rig_device = v.to_string(),
            Field::AudioIn => self.profile_mut().audio.input_device = v.to_string(),
            Field::AudioOut => self.profile_mut().audio.output_device = v.to_string(),
            Field::Model => {
                if let Ok(id) = v.parse() {
                    self.profile_mut().rigctld.model = id;
                }
            }
            _ => {}
        }
    }

    fn toggle(&mut self, f: Field) {
        let web = &mut self.draft.web;
        match f {
            Field::WebEnabled => web.enabled = !web.enabled,
            Field::WebLocalOnly => web.local_only = !web.local_only,
            Field::WebTrustSegment => web.trust_segment = !web.trust_segment,
            _ => {}
        }
        let p = self.profile_mut();
        match f {
            Field::LocalOnly => {
                let local = p.rigctld.is_local_only();
                p.rigctld.listen_address = if local { LISTEN_ALL } else { LISTEN_LOCAL }.to_string();
            }
            Field::Autostart => p.autostart = !p.autostart,
            Field::TuneRestore => p.tune.restore_power = !p.tune.restore_power,
            _ => {}
        }
    }

    /// ←/→ on a list field: previous/next choice without opening the list.
    fn step_choice(&mut self, i: &I18n, f: Field, delta: i32) {
        if f == Field::Model {
            return;
        }
        let Some(items) = self.choices(i, f) else { return };
        if items.is_empty() {
            return;
        }
        let cur = self.current_value(f);
        let pos = items.iter().position(|(v, _)| *v == cur).map(|p| p as i32).unwrap_or(-1);
        let next = (pos + delta).rem_euclid(items.len() as i32) as usize;
        let v = items[next].0.clone();
        self.set_choice(f, &v);
    }

    fn open_picker(&mut self, i: &I18n, f: Field) {
        let Some(items) = self.choices(i, f) else { return };
        let cur = self.current_value(f);
        let mut state = ListState::default();
        state.select(Some(items.iter().position(|(v, _)| *v == cur).unwrap_or(0)));
        let query = (f == Field::Model).then(String::new);
        self.picker = Some(Picker { field: f, items, state, query });
    }

    // ------------------------------------------------------------------
    // Keys

    pub fn key(&mut self, i: &I18n, k: KeyEvent) -> FormResult {
        if let Some(buf) = &mut self.editing {
            match k.code {
                KeyCode::Enter => {
                    let text = buf.clone();
                    let f = self.fields[self.sel];
                    match self.apply_text(f, &text) {
                        Ok(()) => {
                            self.editing = None;
                            self.error = None;
                        }
                        Err(e) => self.error = Some(format!("{}: {e}", self.label(i, f))),
                    }
                }
                KeyCode::Esc => {
                    self.editing = None;
                    self.error = None;
                }
                KeyCode::Backspace => {
                    buf.pop();
                }
                KeyCode::Char(c) => buf.push(c),
                _ => {}
            }
            return FormResult::Open;
        }
        if self.picker.is_some() {
            self.picker_key(k);
            return FormResult::Open;
        }
        let save =
            k.code == KeyCode::F(2) || (k.code == KeyCode::Char('s') && k.modifiers.contains(KeyModifiers::CONTROL));
        if save {
            return FormResult::Save(Box::new(self.draft.clone()));
        }
        let f = self.fields[self.sel];
        match k.code {
            KeyCode::Esc => return FormResult::Cancel,
            KeyCode::Up | KeyCode::BackTab => self.sel = self.sel.checked_sub(1).unwrap_or(self.fields.len() - 1),
            KeyCode::Down | KeyCode::Tab => self.sel = (self.sel + 1) % self.fields.len(),
            KeyCode::Left => self.change(i, f, -1),
            KeyCode::Right => self.change(i, f, 1),
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(t) = self.edit_text(f) {
                    self.editing = Some(t);
                } else if matches!(
                    f,
                    Field::LocalOnly
                        | Field::Autostart
                        | Field::TuneRestore
                        | Field::WebEnabled
                        | Field::WebLocalOnly
                        | Field::WebTrustSegment
                ) {
                    self.toggle(f);
                } else {
                    self.open_picker(i, f);
                }
            }
            _ => {}
        }
        FormResult::Open
    }

    fn change(&mut self, i: &I18n, f: Field, delta: i32) {
        match f {
            Field::LocalOnly
            | Field::Autostart
            | Field::TuneRestore
            | Field::WebEnabled
            | Field::WebLocalOnly
            | Field::WebTrustSegment => self.toggle(f),
            Field::TunePower => {
                let p = &mut self.profile_mut().tune.power;
                *p = (*p as i32 + delta).clamp(0, 1000) as u32;
            }
            Field::TuneTimeout => {
                let t = &mut self.profile_mut().tune.timeout_s;
                *t = (*t as i32 + delta).clamp(1, TUNE_TIMEOUT_MAX as i32) as u32;
            }
            _ => self.step_choice(i, f, delta),
        }
    }

    fn picker_key(&mut self, k: KeyEvent) {
        let Some(p) = &mut self.picker else { return };
        let visible: Vec<usize> = match &p.query {
            Some(q) => {
                let q = q.to_lowercase();
                p.items
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, t))| q.split_whitespace().all(|w| t.to_lowercase().contains(w)))
                    .map(|(n, _)| n)
                    .collect()
            }
            None => (0..p.items.len()).collect(),
        };
        let pos = p.state.selected().unwrap_or(0);
        match k.code {
            KeyCode::Esc => self.picker = None,
            KeyCode::Up => p.state.select(Some(pos.saturating_sub(1))),
            KeyCode::Down => p.state.select(Some((pos + 1).min(visible.len().saturating_sub(1)))),
            KeyCode::PageUp => p.state.select(Some(pos.saturating_sub(10))),
            KeyCode::PageDown => p.state.select(Some((pos + 10).min(visible.len().saturating_sub(1)))),
            KeyCode::Enter => {
                if let Some(&n) = visible.get(pos) {
                    let (f, v) = (p.field, p.items[n].0.clone());
                    self.picker = None;
                    self.set_choice(f, &v);
                }
            }
            KeyCode::Backspace => {
                if let Some(q) = &mut p.query {
                    q.pop();
                    p.state.select(Some(0));
                }
            }
            KeyCode::Char(c) => {
                if let Some(q) = &mut p.query {
                    q.push(c);
                    p.state.select(Some(0));
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------
    // Drawing

    pub fn draw(&mut self, f: &mut Frame, i: &I18n, accent: Color) {
        let area = f.area();
        let title = if self.first_run { i.t("settings-first-run") } else { i.t("settings-title") };
        let block = Block::bordered().title(Line::from(format!(" {title} ")).bold().fg(accent));
        let inner = block.inner(area);
        f.render_widget(Clear, area);
        f.render_widget(block, area);
        let [body, help] = Layout::vertical([Constraint::Min(3), Constraint::Length(2)]).areas(inner);

        // Profile line and fields
        let label_w = self.fields.iter().map(|fl| self.label(i, *fl).chars().count()).max().unwrap_or(10) + 2;
        let mut lines = vec![Line::from(vec![
            Span::styled(format!("{}: ", i.t("profile").trim_end_matches(':')), Style::new().dim()),
            Span::raw(self.profile().name.clone()),
        ])];
        let mut sel_line = 0;
        let mut idx = 0;
        for (section, fields) in SECTIONS {
            lines.push(Line::default());
            lines.push(Line::from(Span::styled(i.t(section).to_string(), Style::new().fg(accent).bold())));
            for fl in fields {
                let selected = idx == self.sel;
                let label = format!("  {:<w$}", self.label(i, *fl), w = label_w);
                let value = if selected && self.editing.is_some() {
                    format!("{}▏", self.editing.as_deref().unwrap_or_default())
                } else {
                    self.value(i, *fl)
                };
                let style = if selected { Style::new().add_modifier(Modifier::REVERSED) } else { Style::new() };
                if selected {
                    sel_line = lines.len();
                }
                lines.push(Line::from(vec![Span::styled(label, Style::new().dim()), Span::styled(value, style)]));
                idx += 1;
            }
        }
        // Keep the selected field visible.
        let h = body.height as usize;
        let scroll = sel_line.saturating_sub(h.saturating_sub(2));
        f.render_widget(Paragraph::new(lines).scroll((scroll as u16, 0)), body);

        let help_text = if self.editing.is_some() { i.t("tui-settings-edit") } else { i.t("tui-settings-help") };
        let mut help_lines = vec![Line::from(help_text.to_string()).dim()];
        if let Some(e) = &self.error {
            help_lines.insert(0, Line::from(e.clone()).fg(Color::Red));
        } else if self.first_run {
            help_lines.insert(0, Line::from(i.t("settings-first-run-hint").to_string()).dim());
        }
        f.render_widget(Paragraph::new(help_lines).wrap(Wrap { trim: true }), help);

        if let Some(p) = &mut self.picker {
            draw_picker(f, i, p, accent);
        }
    }
}

fn draw_picker(f: &mut Frame, i: &I18n, p: &mut Picker, accent: Color) {
    let area = f.area();
    let w = area.width.saturating_sub(8).min(90);
    let h = area.height.saturating_sub(4).min(20);
    let rect = Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h };
    f.render_widget(Clear, rect);
    let help = if p.query.is_some() { i.t("tui-model-search") } else { i.t("tui-select-help") };
    let title = match &p.query {
        Some(q) => format!(" {}: {q}▏ ", i.t("model-search")),
        None => String::new(),
    };
    let block = Block::bordered().title(Line::from(title).fg(accent)).title_bottom(Line::from(help.to_string()).dim());
    let items: Vec<ListItem> = p
        .items
        .iter()
        .filter(|(_, t)| match &p.query {
            Some(q) => {
                let q = q.to_lowercase();
                q.split_whitespace().all(|w| t.to_lowercase().contains(w))
            }
            None => true,
        })
        .map(|(_, t)| ListItem::new(t.clone()))
        .collect();
    let list = List::new(items).block(block).highlight_style(Style::new().add_modifier(Modifier::REVERSED));
    f.render_stateful_widget(list, rect, &mut p.state);
}

fn on_exit_text(i: &I18n, o: OnExit) -> String {
    i.t(match o {
        OnExit::Ask => "on-exit-ask",
        OnExit::Stop => "on-exit-stop",
        OnExit::Keep => "on-exit-keep",
    })
    .to_string()
}

fn ptt_text(i: &I18n, p: PttType) -> String {
    match p {
        PttType::Rig => i.t("ptt-rig").to_string(),
        PttType::None => i.t("ptt-none").to_string(),
        other => other.as_ini().to_string(),
    }
}
