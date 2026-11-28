//! Terminal user interface of TrxCtrl (spec chapter 11), based on ratatui.
//!
//! All work is done by [`trxctrl_core::control::Control`]; this crate only
//! draws its state and maps keys to its methods.

mod settings;
mod theme;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::{DefaultTerminal, Frame};

use trxctrl_core::audio::{AudioState, ChannelState, Direction};
use trxctrl_core::config::OnExit;
use trxctrl_core::control::{Control, Notice, status_text};
use trxctrl_core::freq::parse_freq;
use trxctrl_core::i18n::I18n;
use trxctrl_core::meter::{peak_level, s_meter_fraction, s_meter_text, swr_fraction};
use trxctrl_core::station::Indicator;
use trxctrl_core::tune_lock::TuneOwner;
use trxctrl_core::{Mode, RigState, Settings, StationStatus};

use settings::{FormResult, SettingsForm};
use theme::Palette;
use trxctrl_web::{WebOptions, WebServer};

/// Optimistic values are shown this long before the rig's value takes over.
const PENDING_HOLD: Duration = Duration::from_millis(1500);
const TICK: Duration = Duration::from_millis(50);
/// Highest frequency digit (10^8 = 100 MHz).
const MAX_DIGIT: u32 = 8;
const MESSAGE_TIME: Duration = Duration::from_secs(6);

/// Name of this frontend in the tune lock.
const TUI: &str = "TUI";

/// Start the TUI. `settings` is `None` on first start (spec S-1, S-4).
/// `web`: also start the web interface with these options (otherwise only
/// if enabled in the settings).
pub fn run(
    path: PathBuf,
    settings: Option<Settings>,
    profile: Option<String>,
    web: Option<WebOptions>,
) -> Result<(), String> {
    let mut terminal = ratatui::init();
    // Before the first event poll, so the terminal's answer is not read as keys.
    let pal = Palette::detect();
    let result = run_inner(&mut terminal, pal, path, settings, profile, web);
    ratatui::restore();
    result
}

fn run_inner(
    terminal: &mut DefaultTerminal,
    pal: Palette,
    path: PathBuf,
    settings: Option<Settings>,
    profile: Option<String>,
    web: Option<WebOptions>,
) -> Result<(), String> {
    let settings = match settings {
        Some(s) => s,
        None => match first_setup(terminal, pal)? {
            Some(s) => {
                s.save(&path).map_err(|e| e.to_string())?;
                s
            }
            None => return Ok(()),
        },
    };
    let control = Control::new(path, settings, profile.as_deref())?;
    let signals = watch_signals(&control);
    let mut app = App::new(control, signals, pal);
    let web = web.or(app.ctl.settings().web.enabled.then(WebOptions::default));
    if let Some(opts) = web {
        match WebServer::start(&app.ctl, opts) {
            Ok(w) => {
                app.info(format!("Web: http://{}/", w.address()));
                app.web = Some(w);
            }
            Err(e) => app.error(e),
        }
    }
    app.run(terminal)
}

/// First start: only the settings form; `None` = cancelled.
fn first_setup(terminal: &mut DefaultTerminal, pal: Palette) -> Result<Option<Settings>, String> {
    let defaults = Settings::default();
    let mut i = I18n::new(&defaults.general.language);
    let mut form = SettingsForm::new(&defaults, true);
    loop {
        if form.language() != i.code() {
            i = I18n::new(form.language());
        }
        terminal.draw(|f| form.draw(f, &i, pal.accent)).map_err(|e| e.to_string())?;
        if let Some(k) = read_key(Duration::from_millis(200))? {
            if is_ctrl_c(&k) {
                return Ok(None);
            }
            match form.key(&i, k) {
                FormResult::Open => {}
                FormResult::Cancel => return Ok(None),
                FormResult::Save(s) => return Ok(Some(*s)),
            }
        }
    }
}

fn read_key(timeout: Duration) -> Result<Option<KeyEvent>, String> {
    // crossterm reads forever once the terminal has hung up (read() == 0 in
    // a loop), so never hand it a dead terminal: wait for input ourselves.
    wait_input(Duration::ZERO)?; // only the hang-up check
    let poll_now = || event::poll(Duration::ZERO).map_err(|e| e.to_string());
    let mut ready = poll_now()?; // queued or already available
    if !ready && wait_input(timeout)? {
        ready = poll_now()?;
    }
    if !ready {
        return Ok(None);
    }
    match event::read().map_err(|e| e.to_string())? {
        Event::Key(k) if k.kind != KeyEventKind::Release => Ok(Some(k)),
        _ => Ok(None),
    }
}

/// Wait up to `timeout` for input on the terminal; error once it hung up.
#[cfg(unix)]
fn wait_input(timeout: Duration) -> Result<bool, String> {
    let mut fd = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    // SAFETY: one valid pollfd.
    let n = unsafe { libc::poll(&mut fd, 1, timeout.as_millis() as libc::c_int) };
    if n < 0 {
        let e = std::io::Error::last_os_error();
        return if e.kind() == std::io::ErrorKind::Interrupted { Ok(false) } else { Err(e.to_string()) };
    }
    if fd.revents & (libc::POLLHUP | libc::POLLERR | libc::POLLNVAL) != 0 {
        return Err("terminal closed".into());
    }
    Ok(n > 0)
}

#[cfg(not(unix))]
fn wait_input(timeout: Duration) -> Result<bool, String> {
    event::poll(timeout).map_err(|e| e.to_string())
}

fn is_ctrl_c(k: &KeyEvent) -> bool {
    k.code == KeyCode::Char('c') && k.modifiers.contains(KeyModifiers::CONTROL)
}

/// SIGTERM / SIGHUP (and SIGINT outside raw mode): count them; handled like Q.
fn watch_signals(control: &Control) -> Arc<AtomicU32> {
    let count = Arc::new(AtomicU32::new(0));
    let c = count.clone();
    control.runtime().spawn(async move {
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
            }
        }
        #[cfg(not(unix))]
        while tokio::signal::ctrl_c().await.is_ok() {
            c.fetch_add(1, Ordering::SeqCst);
        }
    });
    count
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Freq,
    Power,
    AudioIn,
    AudioOut,
}

impl Focus {
    const ALL: [Focus; 4] = [Focus::Freq, Focus::Power, Focus::AudioIn, Focus::AudioOut];

    fn next(self, back: bool) -> Focus {
        let n = Focus::ALL.len();
        let pos = Focus::ALL.iter().position(|f| *f == self).unwrap_or(0);
        Focus::ALL[if back { (pos + n - 1) % n } else { (pos + 1) % n }]
    }
}

enum Popup {
    Band(ListState),
    Mode(ListState),
    Profile(ListState),
    FreqInput(String),
    PowerInput(String),
    ConfirmQuit,
    ConfirmSwitch(u32),
    ConfirmRestart,
    Settings(Box<SettingsForm>),
}

struct App {
    ctl: Control,
    i18n: I18n,
    focus: Focus,
    /// Frequency digit changed by ←/→ (0 = 1 Hz).
    digit: u32,
    popup: Option<Popup>,
    show_log: bool,
    message: Option<(String, Instant, bool)>,
    pending_freq: Option<(u64, Instant)>,
    pending_power: Option<(f64, Instant)>,
    pending_volume: [Option<(f32, Instant)>; 2],
    signals: Arc<AtomicU32>,
    signals_seen: u32,
    web: Option<WebServer>,
    quit: bool,
    pal: Palette,
}

impl App {
    fn new(ctl: Control, signals: Arc<AtomicU32>, pal: Palette) -> App {
        let step = ctl.settings().ui.freq_step_default.max(1);
        let digit = (step as f64).log10().round().clamp(0.0, MAX_DIGIT as f64) as u32;
        App {
            i18n: I18n::new(&ctl.settings().general.language),
            ctl,
            pal,
            focus: Focus::Freq,
            digit,
            popup: None,
            show_log: false,
            message: None,
            pending_freq: None,
            pending_power: None,
            pending_volume: [None; 2],
            signals,
            signals_seen: 0,
            web: None,
            quit: false,
        }
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> Result<(), String> {
        while !self.quit {
            self.ctl.tick();
            for n in self.ctl.take_notices() {
                if let Some(w) = &mut self.web {
                    w.notice(&n);
                }
                match n {
                    Notice::TuneTimedOut => self.error(self.i18n.t("tune-timed-out").to_string()),
                    Notice::SaveFailed(e) => self.error(e),
                    Notice::TuneLocked(who) => self.error(self.i18n.tf("tune-locked", &[("who", &who)])),
                }
            }
            if let Some(w) = &mut self.web {
                w.tick(&mut self.ctl);
            }
            // The language may have been changed in the browser.
            if self.ctl.settings().general.language != self.i18n.code() {
                self.i18n = I18n::new(&self.ctl.settings().general.language);
            }
            self.handle_signals();
            if self.quit {
                break;
            }
            let step = terminal.draw(|f| self.draw(f)).map_err(|e| e.to_string()).and_then(|_| read_key(TICK));
            match step {
                Ok(Some(k)) => self.key(k),
                Ok(None) => {}
                Err(e) => {
                    self.terminal_lost();
                    return Err(e);
                }
            }
        }
        Ok(())
    }

    /// The terminal is gone (window closed, SSH dropped): nobody can be
    /// asked any more, so only "stop" stops an own rigctld.
    fn terminal_lost(&mut self) {
        let stop = self.ctl.owns_rigctld() && self.ctl.settings().general.on_exit == OnExit::Stop;
        self.finish(stop);
    }

    fn info(&mut self, text: String) {
        self.message = Some((text, Instant::now(), false));
    }

    fn error(&mut self, text: String) {
        self.message = Some((text, Instant::now(), true));
    }

    fn handle_signals(&mut self) {
        let n = self.signals.load(Ordering::SeqCst);
        if n == self.signals_seen {
            return;
        }
        let first = self.signals_seen == 0;
        self.signals_seen = n;
        if first && n == 1 {
            self.request_quit();
        } else {
            self.ctl.shutdown(false);
            self.quit = true;
        }
    }

    /// Spec D-6: on exit, handle an own rigctld as configured.
    fn request_quit(&mut self) {
        if !self.ctl.owns_rigctld() {
            self.ctl.shutdown(false);
            self.quit = true;
            return;
        }
        match self.ctl.settings().general.on_exit {
            OnExit::Stop => self.finish(true),
            OnExit::Keep => self.finish(false),
            OnExit::Ask => self.popup = Some(Popup::ConfirmQuit),
        }
    }

    fn finish(&mut self, stop_rigctld: bool) {
        self.ctl.shutdown(stop_rigctld);
        self.quit = true;
    }

    // ------------------------------------------------------------------
    // Values with optimistic display

    fn shown_freq(&self, rig: &RigState) -> Option<u64> {
        match self.pending_freq {
            Some((f, t)) if t.elapsed() < PENDING_HOLD && rig.freq != Some(f) => Some(f),
            _ => rig.freq,
        }
    }

    fn max_power(rig: &RigState) -> f64 {
        rig.max_power_w.unwrap_or(100.0).round()
    }

    fn shown_power(&self, rig: &RigState) -> Option<f64> {
        match self.pending_power {
            Some((w, t)) if t.elapsed() < PENDING_HOLD => Some(w),
            _ => rig.rf_power.map(|p| (p * Self::max_power(rig)).round()),
        }
    }

    fn shown_volume(&self, dir: Direction, ch: &ChannelState) -> Option<f32> {
        match self.pending_volume[dir as usize] {
            Some((v, t)) if t.elapsed() < PENDING_HOLD => Some(v),
            _ => ch.volume,
        }
    }

    fn set_freq(&mut self, hz: u64) {
        self.pending_freq = Some((hz, Instant::now()));
        self.ctl.set_freq(hz);
    }

    // ------------------------------------------------------------------
    // Keys

    fn key(&mut self, k: KeyEvent) {
        if self.popup.is_some() {
            self.popup_key(k);
            return;
        }
        if is_ctrl_c(&k) {
            self.request_quit();
            return;
        }
        let rig = self.ctl.rig();
        let running = self.ctl.running();
        match k.code {
            KeyCode::Esc => self.ctl.abort_tx_by(TUI),
            KeyCode::Tab => self.focus = self.focus.next(false),
            KeyCode::BackTab => self.focus = self.focus.next(true),
            // Frequency: ↑/↓ change the selected digit, ←/→ move the cursor.
            KeyCode::Left if self.focus == Focus::Freq => self.digit = (self.digit + 1).min(MAX_DIGIT),
            KeyCode::Right if self.focus == Focus::Freq => self.digit = self.digit.saturating_sub(1),
            KeyCode::Up if self.focus == Focus::Freq => self.change(&rig, 1),
            KeyCode::Down if self.focus == Focus::Freq => self.change(&rig, -1),
            KeyCode::Left => self.change(&rig, -1),
            KeyCode::Right => self.change(&rig, 1),
            KeyCode::Up => self.coarse(true),
            KeyCode::Down => self.coarse(false),
            KeyCode::Char(c) => match c.to_ascii_lowercase() {
                'q' => self.request_quit(),
                'r' => self.ctl.toggle_rigctld(),
                't' if running => {
                    if self.ctl.can_tune() {
                        self.ctl.toggle_tune(TUI);
                    } else {
                        self.error(self.i18n.t("tune-tone-later").to_string());
                    }
                }
                'p' if running => self.ctl.set_ptt(!rig.ptt),
                'v' if running => self.ctl.toggle_vfo(),
                'm' if running && !rig.ptt => {
                    let pos = mode_list().iter().position(|m| Some(m) == rig.mode.as_ref()).unwrap_or(0);
                    self.popup = Some(Popup::Mode(list_state(pos)));
                }
                'b' => {
                    if running && !rig.ptt {
                        let pos = self.band_indices().iter().position(|b| Some(*b) == self.ctl.current_band());
                        self.popup = Some(Popup::Band(list_state(pos.unwrap_or(0))));
                    } else {
                        self.error(self.i18n.t("bands-locked").to_string());
                    }
                }
                'f' if running => self.popup = Some(Popup::FreqInput(String::new())),
                'w' if running && rig.caps.can_set("RFPOWER") => self.popup = Some(Popup::PowerInput(String::new())),
                'o' => {
                    let id = self.ctl.profile().id;
                    let pos = self.ctl.settings().profiles().iter().position(|p| p.id == id).unwrap_or(0);
                    self.popup = Some(Popup::Profile(list_state(pos)));
                }
                'u' => self.toggle_mute(),
                'l' => self.show_log = !self.show_log,
                's' => self.popup = Some(Popup::Settings(Box::new(SettingsForm::new(self.ctl.settings(), false)))),
                _ => {}
            },
            _ => {}
        }
    }

    /// Change the value of the focused element (spec TUI-2): frequency by the
    /// selected digit, power by 1 W, audio by the fine step.
    fn change(&mut self, rig: &RigState, delta: i64) {
        match self.focus {
            Focus::Freq => {
                if !self.ctl.running() {
                    return;
                }
                if let Some(f) = self.shown_freq(rig) {
                    let step = 10i64.pow(self.digit);
                    let new = (f as i64 + delta * step).max(0) as u64;
                    self.set_freq(new);
                }
            }
            Focus::Power => {
                if !self.ctl.running() || !rig.caps.can_set("RFPOWER") {
                    return;
                }
                let max = Self::max_power(rig);
                if let Some(w) = self.shown_power(rig) {
                    let new = (w + delta as f64).clamp(0.0, max);
                    self.pending_power = Some((new, Instant::now()));
                    self.ctl.set_power_watts(new);
                }
            }
            Focus::AudioIn | Focus::AudioOut => {
                let dir = if self.focus == Focus::AudioIn { Direction::Input } else { Direction::Output };
                let st = self.ctl.audio();
                let step = self.ctl.profile().audio.step.clamp(1, 25) as f32 / 100.0;
                if let Some(v) = self.shown_volume(dir, st.channel(dir)) {
                    // Spec AU-6: never above 100 %.
                    let new = ((v + delta as f32 * step) * 100.0).round() / 100.0;
                    let new = new.clamp(0.0, 1.0);
                    self.pending_volume[dir as usize] = Some((new, Instant::now()));
                    self.ctl.set_volume(dir, new);
                }
            }
        }
    }

    /// ↑/↓ on power and audio: coarse steps (×10).
    fn coarse(&mut self, up: bool) {
        let rig = self.ctl.rig();
        for _ in 0..10 {
            self.change(&rig, if up { 1 } else { -1 });
        }
    }

    fn toggle_mute(&mut self) {
        let dir = match self.focus {
            Focus::AudioIn => Direction::Input,
            Focus::AudioOut => Direction::Output,
            _ => return,
        };
        let muted = self.ctl.audio().channel(dir).muted;
        self.ctl.set_mute(dir, !muted);
    }

    fn band_indices(&self) -> Vec<usize> {
        self.ctl.profile().bands.iter().enumerate().filter(|(_, b)| b.enabled).map(|(n, _)| n).collect()
    }

    fn popup_key(&mut self, k: KeyEvent) {
        let Some(popup) = self.popup.take() else { return };
        let i = self.i18n.clone();
        let keep = |p| Some(p);
        self.popup = match popup {
            Popup::Band(mut st) => {
                let bands = self.band_indices();
                match list_key(&mut st, bands.len(), &k) {
                    ListKey::Chosen(n) => {
                        self.ctl.select_band(bands[n]);
                        None
                    }
                    ListKey::Closed => None,
                    ListKey::Open => keep(Popup::Band(st)),
                }
            }
            Popup::Mode(mut st) => {
                let modes = mode_list();
                match list_key(&mut st, modes.len(), &k) {
                    ListKey::Chosen(n) => {
                        self.ctl.set_mode(modes[n].clone());
                        None
                    }
                    ListKey::Closed => None,
                    ListKey::Open => keep(Popup::Mode(st)),
                }
            }
            Popup::Profile(mut st) => {
                let ids: Vec<u32> = self.ctl.settings().profiles().iter().map(|p| p.id).collect();
                match list_key(&mut st, ids.len(), &k) {
                    ListKey::Chosen(n) => {
                        let id = ids[n];
                        if id == self.ctl.profile().id {
                            None
                        } else if self.ctl.owns_rigctld() {
                            keep(Popup::ConfirmSwitch(id))
                        } else {
                            self.switch_profile(id, false);
                            None
                        }
                    }
                    ListKey::Closed => None,
                    ListKey::Open => keep(Popup::Profile(st)),
                }
            }
            Popup::FreqInput(mut buf) => match text_key(&mut buf, &k) {
                TextKey::Done => {
                    match parse_freq(&buf) {
                        Some(hz) => self.set_freq(hz),
                        None => self.error(i.t("freq-invalid").to_string()),
                    }
                    None
                }
                TextKey::Closed => None,
                TextKey::Open => keep(Popup::FreqInput(buf)),
            },
            Popup::PowerInput(mut buf) => match text_key(&mut buf, &k) {
                TextKey::Done => {
                    let rig = self.ctl.rig();
                    if let Ok(w) = buf.trim().trim_end_matches(['W', 'w']).trim().parse::<f64>() {
                        let w = w.clamp(0.0, Self::max_power(&rig));
                        self.pending_power = Some((w, Instant::now()));
                        self.ctl.set_power_watts(w);
                    }
                    None
                }
                TextKey::Closed => None,
                TextKey::Open => keep(Popup::PowerInput(buf)),
            },
            Popup::ConfirmQuit => match k.code {
                KeyCode::Char('s') | KeyCode::Char('S') => {
                    self.finish(true);
                    None
                }
                KeyCode::Char('k') | KeyCode::Char('K') => {
                    self.finish(false);
                    None
                }
                KeyCode::Esc => None,
                _ if is_ctrl_c(&k) => {
                    self.finish(false);
                    None
                }
                _ => keep(Popup::ConfirmQuit),
            },
            Popup::ConfirmSwitch(id) => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('j') | KeyCode::Char('J') => {
                    self.switch_profile(id, true);
                    None
                }
                KeyCode::Char('n') | KeyCode::Char('N') => {
                    self.switch_profile(id, false);
                    None
                }
                KeyCode::Esc => None,
                _ => keep(Popup::ConfirmSwitch(id)),
            },
            Popup::ConfirmRestart => match k.code {
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Char('j') | KeyCode::Char('J') => {
                    self.ctl.restart_rigctld();
                    None
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => None,
                _ => keep(Popup::ConfirmRestart),
            },
            Popup::Settings(mut form) => match form.key(&i, k) {
                FormResult::Open => keep(Popup::Settings(form)),
                FormResult::Cancel => None,
                FormResult::Save(s) => {
                    let lang_changed = s.general.language != self.ctl.settings().general.language;
                    let old_web = &self.ctl.settings().web;
                    let web_changed = (s.web.enabled, s.web.local_only, s.web.port)
                        != (old_web.enabled, old_web.local_only, old_web.port);
                    self.ctl.apply_settings(*s);
                    if lang_changed {
                        self.i18n = I18n::new(&self.ctl.settings().general.language);
                    }
                    let mut text = self.i18n.t("tui-saved").to_string();
                    if web_changed {
                        text = format!("{text} – {}", self.i18n.t("web-restart-hint"));
                    }
                    self.info(text);
                    if self.ctl.rigctld_settings_changed() && self.ctl.owns_rigctld() {
                        keep(Popup::ConfirmRestart)
                    } else {
                        None
                    }
                }
            },
        };
    }

    fn switch_profile(&mut self, id: u32, stop_old: bool) {
        self.ctl.switch_profile(id, stop_old);
        self.pending_freq = None;
        self.pending_power = None;
        self.pending_volume = [None; 2];
    }

    // ------------------------------------------------------------------
    // Drawing

    fn accent(&self) -> Color {
        self.pal.accent
    }

    fn draw(&mut self, f: &mut Frame) {
        let rig = self.ctl.rig();
        let st = self.ctl.status();
        let audio = self.ctl.audio();
        let area = f.area();

        let log_h = if self.show_log { (area.height / 3).max(6) } else { 3 };
        let [header, display, middle, audio_area, log_area, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(4),
            Constraint::Length(6),
            Constraint::Length(6),
            Constraint::Min(log_h),
            Constraint::Length(footer_height(area.width, &self.i18n)),
        ])
        .areas(area);

        self.draw_header(f, header, &st);
        self.draw_display(f, display, &rig);
        let [meters, power] =
            Layout::horizontal([Constraint::Percentage(55), Constraint::Percentage(45)]).areas(middle);
        self.draw_meters(f, meters, &rig);
        self.draw_power(f, power, &rig);
        self.draw_audio(f, audio_area, &audio);
        self.draw_log(f, log_area);
        self.draw_footer(f, footer);
        self.draw_popup(f, &rig);
    }

    fn draw_header(&self, f: &mut Frame, area: Rect, st: &StationStatus) {
        let accent = self.accent();
        let call = &self.ctl.settings().general.callsign;
        let mut left = vec![Span::styled(" TrxCtrl", Style::new().fg(accent).bold())];
        if !call.is_empty() {
            left.push(Span::raw(" ─ "));
            left.push(Span::styled(call.clone(), Style::new().bold()));
        }
        left.push(Span::raw(" ─ "));
        left.push(Span::raw(self.ctl.profile().name.clone()));
        let led = match st.indicator() {
            Indicator::Grey => Color::DarkGray,
            Indicator::Yellow => self.pal.warn,
            Indicator::Green => self.pal.ok,
            Indicator::Red => self.pal.bad,
        };
        let right = Line::from(vec![
            Span::raw("rigctld "),
            Span::styled("●", Style::new().fg(led)),
            Span::raw(format!(" {} ", status_text(st, &self.i18n))),
        ])
        .right_aligned();
        f.render_widget(Line::from(left), area);
        f.render_widget(right, area);
    }

    fn draw_display(&self, f: &mut Frame, area: Rect, rig: &RigState) {
        let accent = self.accent();
        let focused = self.focus == Focus::Freq;
        let block = self.block("", focused);
        let inner = block.inner(area);
        f.render_widget(block, area);

        let freq = self.shown_freq(rig);
        let band = freq.and_then(|hz| {
            let bands = &self.ctl.profile().bands;
            trxctrl_core::bands::band_index_for(bands, hz).map(|n| bands[n].name.clone())
        });
        let oob = freq.is_some() && band.is_none();
        let digit_color = if oob { self.pal.muted } else { accent };

        let mut spans = vec![Span::raw(" ")];
        let vfo = rig.vfo.clone().unwrap_or_else(|| "VFO".into());
        spans.push(Span::styled(format!("{vfo:<6}"), Style::new().fg(self.pal.vfo)));
        let (txt, style) = if rig.ptt {
            (" TX ", Style::new().bg(Color::Red).fg(Color::White).bold())
        } else {
            (" RX ", Style::new().bg(Color::DarkGray).fg(Color::White))
        };
        spans.push(Span::styled(txt, style));
        spans.push(Span::raw("   "));
        spans.extend(freq_spans(freq, self.digit, focused, digit_color));
        spans.push(Span::styled(" MHz   ", Style::new().dim()));
        match &band {
            Some(b) => spans.push(Span::styled(format!("{b:<6}"), Style::new().bold())),
            None if freq.is_some() => spans.push(Span::styled("OOB   ", Style::new().fg(self.pal.oob).bold())),
            None => spans.push(Span::raw("--    ")),
        }
        let mode = rig.mode.as_ref().map(|m| m.label().to_string()).unwrap_or_else(|| "--".into());
        spans.push(Span::styled(mode, Style::new().fg(accent).bold()));
        match self.ctl.tune_owner() {
            Some(TuneOwner::Own(_)) => spans.push(Span::styled("   TUNE", Style::new().fg(self.pal.bad).bold())),
            Some(TuneOwner::Other(who)) => {
                spans.push(Span::styled(format!("   TUNE · {who}"), Style::new().fg(self.pal.bad).bold()))
            }
            None => {}
        }

        let step = 10u64.pow(self.digit);
        let step_text = if step >= 1_000_000 {
            format!("{} MHz", step / 1_000_000)
        } else if step >= 1000 {
            format!("{} kHz", step / 1000)
        } else {
            format!("{step} Hz")
        };
        let lines = vec![
            Line::from(spans),
            Line::from(Span::styled(format!(" {} {step_text}", self.i18n.t("tui-step")), Style::new().dim())),
        ];
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn block(&self, title: &str, focused: bool) -> Block<'static> {
        let mut b = Block::bordered();
        if !title.is_empty() {
            b = b.title(format!(" {title} "));
        }
        if focused { b.border_style(Style::new().fg(self.pal.focus)) } else { b.border_style(Style::new().dark_gray()) }
    }

    fn draw_meters(&self, f: &mut Frame, area: Rect, rig: &RigState) {
        let block = self.block("", false);
        let inner = block.inner(area);
        f.render_widget(block, area);
        let w = inner.width.saturating_sub(12) as usize;
        let max_w = rig.max_power_w.unwrap_or(100.0);
        let s = rig.strength.filter(|_| !rig.ptt);
        let watts = rig.power_watts.or(rig.power_meter.map(|p| p * max_w));
        let lines = vec![
            meter_line(
                "S",
                s.map(s_meter_fraction),
                &s.map(s_meter_text).unwrap_or_else(|| "--".into()),
                &[(0.0, self.pal.bar), (0.6, Color::Red)],
                w,
            ),
            meter_line(
                "PO",
                watts.map(|v| (v / max_w) as f32),
                &watts.map(|v| format!("{v:.0} W")).unwrap_or_else(|| "--".into()),
                &[(0.0, self.pal.ok)],
                w,
            ),
            meter_line(
                "ALC",
                rig.alc.map(|v| v as f32),
                &rig.alc.map(|v| format!("{:.0} %", v * 100.0)).unwrap_or_else(|| "--".into()),
                &[(0.0, self.pal.ok), (0.5, self.pal.warn), (0.8, Color::Red)],
                w,
            ),
            meter_line(
                "SWR",
                rig.swr.map(swr_fraction),
                &rig.swr.map(|v| format!("{v:.1}")).unwrap_or_else(|| "--".into()),
                &[(0.0, self.pal.ok), (0.125, self.pal.warn), (0.375, Color::Red)],
                w,
            ),
        ];
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_power(&self, f: &mut Frame, area: Rect, rig: &RigState) {
        let focused = self.focus == Focus::Power;
        let block = self.block(self.i18n.t("power"), focused);
        let inner = block.inner(area);
        f.render_widget(block, area);
        let max = Self::max_power(rig);
        let watts = self.shown_power(rig);
        let can_set = self.ctl.running() && rig.caps.can_set("RFPOWER");
        let w = inner.width.saturating_sub(10) as usize;
        let mut bar = bar_spans(watts.map(|v| (v / max) as f32), &[(0.0, self.pal.bar)], w);
        bar.insert(0, Span::raw(" "));
        bar.push(Span::styled(
            watts.map(|v| format!(" {v:>4.0} W")).unwrap_or_else(|| "   -- W".into()),
            if focused { Style::new().bold() } else { Style::new() },
        ));
        let bar_line = if can_set { Line::from(bar) } else { Line::from(bar).dim() };

        let tune_style = if self.ctl.tune_owner().is_some() {
            Style::new().bg(Color::Red).fg(Color::White).bold()
        } else {
            Style::new().reversed()
        };
        let ptt_style =
            if rig.ptt { Style::new().bg(Color::Red).fg(Color::White).bold() } else { Style::new().reversed() };
        let buttons = Line::from(vec![
            Span::raw(" "),
            Span::styled(" T  TUNE ", tune_style),
            Span::raw("  "),
            Span::styled(" P  PTT ", ptt_style),
        ]);
        f.render_widget(Paragraph::new(vec![bar_line, Line::default(), buttons]), inner);
    }

    fn draw_audio(&self, f: &mut Frame, area: Rect, audio: &AudioState) {
        let focused = matches!(self.focus, Focus::AudioIn | Focus::AudioOut);
        let block = self.block(self.i18n.t("audio"), focused);
        let inner = block.inner(area);
        f.render_widget(block, area);
        let mut lines = Vec::new();
        if let Some(e) = &audio.error {
            lines.push(Line::from(e.clone()).fg(Color::Red));
        }
        let w = inner.width.saturating_sub(30) as usize;
        for (dir, focus, key) in
            [(Direction::Input, Focus::AudioIn, "audio-in"), (Direction::Output, Focus::AudioOut, "audio-out")]
        {
            let ch = audio.channel(dir);
            let sel = self.focus == focus;
            let label = format!("{}{:<9}", if sel { "▶" } else { " " }, self.i18n.t(key));
            let label_style = if sel { Style::new().fg(self.accent()).bold() } else { Style::new() };
            if ch.device.is_empty() || !ch.present {
                let text = if ch.device.is_empty() {
                    self.i18n.t("audio-not-configured").to_string()
                } else {
                    self.i18n.tf("audio-missing", &[("device", &ch.device)])
                };
                lines.push(Line::from(vec![Span::styled(label, label_style), Span::raw(text).dim()]));
                lines.push(Line::default());
                continue;
            }
            // Level above its volume control, like in the GUI.
            let (frac, text) = peak_level(ch.peak);
            let mut m = vec![Span::styled(label, label_style)];
            m.extend(bar_spans(Some(frac), &[(0.0, self.pal.ok), (0.8, self.pal.warn), (0.95, Color::Red)], w));
            m.push(Span::styled(format!(" {text:>7}"), Style::new().dim()));
            lines.push(Line::from(m));
            let vol = self.shown_volume(dir, ch);
            let mut l = vec![Span::raw(" ".repeat(10))];
            l.extend(bar_spans(vol, &[(0.0, self.pal.bar)], w));
            l.push(Span::raw(vol.map(|v| format!(" {:>3.0} %", v * 100.0)).unwrap_or_else(|| "  -- %".into())));
            if ch.muted {
                l.push(Span::styled(format!("  {}", self.i18n.t("mute")), Style::new().fg(Color::Red).bold()));
            }
            lines.push(Line::from(l));
        }
        f.render_widget(Paragraph::new(lines), inner);
    }

    fn draw_log(&mut self, f: &mut Frame, area: Rect) {
        let block = self.block(self.i18n.t("log"), false);
        let inner = block.inner(area);
        f.render_widget(block, area);
        let mut lines: Vec<Line> = Vec::new();
        let h = inner.height as usize;
        if let Some((text, t, err)) = &self.message {
            if t.elapsed() < MESSAGE_TIME {
                let style = if *err { Style::new().fg(Color::Red).bold() } else { Style::new().fg(self.pal.ok) };
                lines.push(Line::from(Span::styled(text.clone(), style)));
            }
        }
        let rest = h.saturating_sub(lines.len());
        let log = self.ctl.log();
        let start = log.len().saturating_sub(rest);
        lines.extend(log.iter().skip(start).map(|l| Line::from(l.clone()).dim()));
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
    }

    fn draw_footer(&self, f: &mut Frame, area: Rect) {
        let i = &self.i18n;
        let mut spans = Vec::new();
        for (k, key) in FOOTER_KEYS {
            spans.push(Span::styled(format!(" {k} "), Style::new().reversed()));
            spans.push(Span::raw(format!(" {} ", i.t(key))));
        }
        let lines = vec![Line::from(spans), Line::from(i.t("tui-nav").to_string()).dim()];
        f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), area);
    }

    fn draw_popup(&mut self, f: &mut Frame, rig: &RigState) {
        let accent = self.accent();
        let i = self.i18n.clone();
        let Some(popup) = &mut self.popup else { return };
        match popup {
            Popup::Band(st) => {
                let bands = &self.ctl.profile().bands;
                let current = self.ctl.current_band();
                let items: Vec<ListItem> = bands
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.enabled)
                    .map(|(n, b)| {
                        let mark = if Some(n) == current { "● " } else { "  " };
                        ListItem::new(format!("{mark}{}", b.name))
                    })
                    .collect();
                list_popup(f, i.t("tui-key-band"), items, st, 24, accent, &i);
            }
            Popup::Mode(st) => {
                let items: Vec<ListItem> = mode_list()
                    .iter()
                    .map(|m| {
                        let mark = if Some(m) == rig.mode.as_ref() { "● " } else { "  " };
                        ListItem::new(format!("{mark}{}", m.label()))
                    })
                    .collect();
                list_popup(f, i.t("tui-key-mode"), items, st, 24, accent, &i);
            }
            Popup::Profile(st) => {
                let active = self.ctl.profile().id;
                let items: Vec<ListItem> = self
                    .ctl
                    .settings()
                    .profiles()
                    .iter()
                    .map(|p| {
                        let mark = if p.id == active { "● " } else { "  " };
                        ListItem::new(format!("{mark}{}", p.name))
                    })
                    .collect();
                list_popup(f, i.t("profile"), items, st, 36, accent, &i);
            }
            Popup::FreqInput(buf) => {
                input_popup(f, i.t("freq-input"), buf, i.t("freq-input-hint"), accent);
            }
            Popup::PowerInput(buf) => {
                input_popup(f, i.t("tui-power-input"), buf, "Enter / Esc", accent);
            }
            Popup::ConfirmQuit => {
                message_popup(f, i.t("exit-title"), i.t("exit-question"), i.t("tui-exit-keys"), accent);
            }
            Popup::ConfirmSwitch(id) => {
                let new = self.ctl.settings().profiles().iter().find(|p| p.id == *id).map(|p| p.name.clone());
                let q = i.tf(
                    "switch-question",
                    &[("old", &self.ctl.profile().name), ("new", new.as_deref().unwrap_or_default())],
                );
                message_popup(f, i.t("switch-title"), &q, i.t("tui-switch-keys"), accent);
            }
            Popup::ConfirmRestart => {
                message_popup(f, i.t("restart-title"), i.t("restart-question"), i.t("tui-restart-keys"), accent);
            }
            Popup::Settings(form) => form.draw(f, &i, accent),
        }
    }
}

const FOOTER_KEYS: [(&str, &str); 13] = [
    ("R", "tui-key-rigctld"),
    ("T", "tui-key-tune"),
    ("P", "tui-key-ptt"),
    ("M", "tui-key-mode"),
    ("B", "tui-key-band"),
    ("F", "tui-key-freq"),
    ("W", "tui-key-power"),
    ("V", "tui-key-vfo"),
    ("U", "tui-key-mute"),
    ("O", "tui-key-profile"),
    ("L", "tui-key-log"),
    ("S", "tui-key-settings"),
    ("Q", "tui-key-quit"),
];

/// Lines needed for the key help at this terminal width.
fn footer_height(width: u16, i: &I18n) -> u16 {
    let keys: usize = FOOTER_KEYS.iter().map(|(_, key)| i.t(key).chars().count() + 5).sum();
    let nav = i.t("tui-nav").chars().count();
    let w = width.max(1) as usize;
    (keys.div_ceil(w) + nav.div_ceil(w)) as u16
}

fn mode_list() -> Vec<Mode> {
    Mode::MAIN.iter().chain(Mode::EXTRA.iter()).cloned().collect()
}

fn list_state(pos: usize) -> ListState {
    let mut st = ListState::default();
    st.select(Some(pos));
    st
}

enum ListKey {
    Open,
    Closed,
    Chosen(usize),
}

fn list_key(st: &mut ListState, len: usize, k: &KeyEvent) -> ListKey {
    if len == 0 {
        return ListKey::Closed;
    }
    let pos = st.selected().unwrap_or(0).min(len - 1);
    match k.code {
        KeyCode::Esc => return ListKey::Closed,
        KeyCode::Enter => return ListKey::Chosen(pos),
        KeyCode::Up => st.select(Some(if pos == 0 { len - 1 } else { pos - 1 })),
        KeyCode::Down | KeyCode::Tab => st.select(Some((pos + 1) % len)),
        KeyCode::Home => st.select(Some(0)),
        KeyCode::End => st.select(Some(len - 1)),
        _ => {}
    }
    ListKey::Open
}

enum TextKey {
    Open,
    Closed,
    Done,
}

fn text_key(buf: &mut String, k: &KeyEvent) -> TextKey {
    match k.code {
        KeyCode::Esc => return TextKey::Closed,
        KeyCode::Enter => return TextKey::Done,
        KeyCode::Backspace => {
            buf.pop();
        }
        KeyCode::Char(c) if !k.modifiers.contains(KeyModifiers::CONTROL) => buf.push(c),
        _ => {}
    }
    TextKey::Open
}

/// Frequency with all 9 digits; leading zeros dim, the digit changed by ↑/↓
/// underlined when the display has the focus.
fn freq_spans(freq: Option<u64>, digit: u32, focused: bool, color: Color) -> Vec<Span<'static>> {
    let Some(hz) = freq else {
        return vec![Span::styled("---.---.---", Style::new().dim())];
    };
    let text = format!("{hz:09}");
    let first_sig = text.find(|c| c != '0').unwrap_or(text.len() - 1);
    let mut spans = Vec::new();
    for (pos, c) in text.chars().enumerate() {
        if pos > 0 && (9 - pos) % 3 == 0 {
            let dim = pos <= first_sig;
            spans.push(Span::styled(".", if dim { Style::new().dark_gray() } else { Style::new().fg(color) }));
        }
        let d = 8 - pos as u32;
        let mut style = if pos < first_sig { Style::new().dark_gray() } else { Style::new().fg(color).bold() };
        if focused && d == digit {
            style = style.add_modifier(Modifier::UNDERLINED | Modifier::REVERSED);
        }
        spans.push(Span::styled(c.to_string(), style));
    }
    spans
}

/// Segmented bar; `zones` = (from fraction, colour).
fn bar_spans(frac: Option<f32>, zones: &[(f32, Color)], width: usize) -> Vec<Span<'static>> {
    let width = width.max(4);
    let filled = frac.map(|f| (f.clamp(0.0, 1.0) * width as f32).round() as usize).unwrap_or(0);
    let mut spans = Vec::with_capacity(width);
    for n in 0..width {
        let pos = n as f32 / width as f32;
        if n < filled {
            let color = zones.iter().rev().find(|(from, _)| pos >= *from).map(|(_, c)| *c).unwrap_or(Color::Green);
            spans.push(Span::styled("▄", Style::new().fg(color)));
        } else {
            spans.push(Span::styled("·", Style::new().dark_gray()));
        }
    }
    spans
}

fn meter_line(label: &str, frac: Option<f32>, text: &str, zones: &[(f32, Color)], width: usize) -> Line<'static> {
    let mut spans = vec![Span::styled(format!(" {label:<4}"), Style::new().dim())];
    spans.extend(bar_spans(frac, zones, width));
    spans.push(Span::raw(format!(" {text:>6}")));
    Line::from(spans)
}

fn centered(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width);
    let h = h.min(area.height);
    Rect { x: area.x + (area.width - w) / 2, y: area.y + (area.height - h) / 2, width: w, height: h }
}

fn list_popup(
    f: &mut Frame,
    title: &str,
    items: Vec<ListItem<'static>>,
    st: &mut ListState,
    width: u16,
    accent: Color,
    i: &I18n,
) {
    let h = items.len() as u16 + 2;
    let rect = centered(f.area(), width.max(i.t("tui-select-help").chars().count() as u16 + 4), h);
    f.render_widget(Clear, rect);
    let block = Block::bordered()
        .border_style(Style::new().fg(accent))
        .title(format!(" {title} "))
        .title_bottom(Line::from(i.t("tui-select-help").to_string()).dim());
    let list = List::new(items).block(block).highlight_style(Style::new().reversed());
    f.render_stateful_widget(list, rect, st);
}

fn input_popup(f: &mut Frame, prompt: &str, buf: &str, hint: &str, accent: Color) {
    let rect = centered(f.area(), 60, 5);
    f.render_widget(Clear, rect);
    let block = Block::bordered().border_style(Style::new().fg(accent));
    let lines = vec![
        Line::from(vec![Span::raw(format!("{prompt} ")), Span::styled(format!("{buf}▏"), Style::new().bold())]),
        Line::default(),
        Line::from(hint.to_string()).dim(),
    ];
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: true }), rect);
}

fn message_popup(f: &mut Frame, title: &str, text: &str, keys: &str, accent: Color) {
    let rect = centered(f.area(), 70, 7);
    f.render_widget(Clear, rect);
    let block = Block::bordered().border_style(Style::new().fg(accent)).title(format!(" {title} "));
    let lines = vec![Line::from(text.to_string()), Line::default(), Line::from(keys.to_string()).bold()];
    f.render_widget(Paragraph::new(lines).block(block).wrap(Wrap { trim: true }), rect);
}
