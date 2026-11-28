//! Built-in web interface (spec chapter 12).
//!
//! The station is only ever touched by the thread that owns the [`Control`]
//! (headless loop, TUI or GUI): it calls [`WebServer::tick`] regularly, which
//! executes the commands of the browsers and publishes snapshots of the
//! state. The HTTP/WebSocket server itself runs on the control's tokio
//! runtime and only forwards messages.

mod segment;
mod server;
mod settings;
mod snapshot;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use trxctrl_core::Settings;
use trxctrl_core::audio::Direction;
use trxctrl_core::config::OnExit;
use trxctrl_core::control::{Control, Notice};
use trxctrl_core::i18n::I18n;
use trxctrl_core::mode::Mode;

use server::Shared;

/// Snapshots of the fast changing state at most this often.
const STATE_INTERVAL: Duration = Duration::from_millis(100);
/// The slowly changing part (settings, bands, texts) is compared this often.
const CONFIG_INTERVAL: Duration = Duration::from_millis(500);
/// Time the rig gets to report PTT on after a browser switched it on.
const TX_CONFIRM: Duration = Duration::from_secs(3);

/// Commands of a browser, already checked for authorisation.
#[derive(Debug)]
pub(crate) enum Command {
    Freq(u64),
    Step(i64),
    Mode(String),
    Band(usize),
    Vfo,
    Power(f64),
    Ptt(bool),
    Tune,
    /// Tune pressed without login: may only stop a running tune.
    TuneStop,
    Abort,
    Rigctld,
    Profile(u32),
    Volume(Direction, f32),
    Mute(Direction, bool),
    SaveSettings(Box<Settings>),
    RestartRigctld,
    /// The browser closed the connection or stopped answering.
    Disconnected,
}

/// Name of this frontend in the tune lock.
pub const WEB: &str = "Web";

/// Command line options for this start only; they are not saved.
#[derive(Debug, Clone, Copy, Default)]
pub struct WebOptions {
    pub port: Option<u16>,
    /// Reachable from the network even if the settings say "local only".
    pub all: bool,
}

pub(crate) struct Incoming {
    pub client: u64,
    pub cmd: Command,
}

pub struct WebServer {
    shared: Arc<Shared>,
    rx: mpsc::Receiver<Incoming>,
    addr: SocketAddr,
    last_state: Option<Instant>,
    last_config: Option<Instant>,
    /// Client that switched the transmitter on, and when (spec WEB-6 / Q-1).
    tx_owner: Option<(u64, Instant)>,
    message: Option<(u64, String, bool)>,
    message_seq: u64,
    i18n: I18n,
}

impl WebServer {
    /// Bind to the address and port from the settings (or `opts`) and start serving.
    pub fn start(ctl: &Control, opts: WebOptions) -> Result<WebServer, String> {
        let cfg = &ctl.settings().web;
        let host = if opts.all { trxctrl_core::config::LISTEN_ALL } else { cfg.listen_address() };
        let addr: SocketAddr =
            format!("{host}:{}", opts.port.unwrap_or(cfg.port)).parse().map_err(|e| format!("web address: {e}"))?;
        let listener = std::net::TcpListener::bind(addr).map_err(|e| format!("web server on {addr}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::new(
            tx,
            cfg.password.clone(),
            cfg.trust_segment,
            ctl.settings_path().display().to_string(),
        ));
        let s = shared.clone();
        ctl.runtime().spawn(async move {
            if let Err(e) = server::serve(listener, s).await {
                tracing::error!("web server stopped: {e}");
            }
        });
        tracing::info!("web interface on http://{addr}/");
        Ok(WebServer {
            shared,
            rx,
            addr,
            last_state: None,
            last_config: None,
            tx_owner: None,
            message: None,
            message_seq: 0,
            i18n: I18n::new(&ctl.settings().general.language),
        })
    }

    pub fn address(&self) -> SocketAddr {
        self.addr
    }

    /// A message for all browsers (e.g. tune timed out).
    pub fn notify(&mut self, text: impl Into<String>, error: bool) {
        self.message_seq += 1;
        self.message = Some((self.message_seq, text.into(), error));
    }

    /// Translate core notices; the frontend that owns the control calls this.
    pub fn notice(&mut self, n: &Notice) {
        match n {
            Notice::TuneTimedOut => {
                let t = self.i18n.t("tune-timed-out").to_string();
                self.notify(t, true);
            }
            Notice::SaveFailed(e) => self.notify(e.clone(), true),
            Notice::TuneLocked(who) => {
                let t = self.i18n.tf("tune-locked", &[("who", who)]);
                self.notify(t, true);
            }
        }
    }

    /// Execute pending browser commands and publish the state. Call often
    /// (every 50–100 ms) from the thread that owns the control.
    pub fn tick(&mut self, ctl: &mut Control) {
        let mut changed = false;
        while let Ok(inc) = self.rx.try_recv() {
            self.execute(ctl, inc);
            changed = true;
        }
        // Forget the owner once the rig is back on receive; give the rig
        // time to report PTT on first.
        let rig = ctl.rig();
        if !rig.ptt && !ctl.is_tuning() && self.tx_owner.is_some_and(|(_, t)| t.elapsed() > TX_CONFIRM) {
            self.tx_owner = None;
        }
        if ctl.settings().general.language != self.i18n.code() {
            self.i18n = I18n::new(&ctl.settings().general.language);
        }
        let web = &ctl.settings().web;
        self.shared.set_auth(&web.password, web.trust_segment);

        let now = Instant::now();
        if changed || self.last_config.is_none_or(|t| now - t >= CONFIG_INTERVAL) {
            self.last_config = Some(now);
            self.shared.publish_config(snapshot::config(ctl, &self.i18n));
            self.shared.publish_settings(serde_json::to_string(ctl.settings()).unwrap_or_default());
        }
        if changed || self.last_state.is_none_or(|t| now - t >= STATE_INTERVAL) {
            self.last_state = Some(now);
            self.shared.publish_state(snapshot::state(ctl, &self.i18n, self.message.as_ref()));
        }
    }

    fn execute(&mut self, ctl: &mut Control, inc: Incoming) {
        let rig = ctl.rig();
        let running = ctl.running();
        match inc.cmd {
            Command::Freq(hz) if running => ctl.set_freq(hz),
            Command::Step(delta) if running => {
                if let Some(f) = rig.freq {
                    ctl.set_freq((f as i64 + delta).max(0) as u64);
                }
            }
            Command::Mode(label) if running && !rig.ptt => {
                if let Some(m) = mode_by_label(&label) {
                    ctl.set_mode(m);
                }
            }
            Command::Band(idx) if running && !rig.ptt => ctl.select_band(idx),
            Command::Vfo if running => ctl.toggle_vfo(),
            Command::Power(w) if running && rig.caps.can_set("RFPOWER") => {
                let max = rig.max_power_w.unwrap_or(100.0);
                ctl.set_power_watts(w.clamp(0.0, max));
            }
            Command::Ptt(on) if running => {
                ctl.set_ptt(on);
                if on {
                    self.tx_owner = Some((inc.client, Instant::now()));
                }
            }
            Command::Tune if running => {
                if ctl.can_tune() || ctl.is_tuning() {
                    ctl.toggle_tune(WEB);
                    if ctl.is_tuning() {
                        self.tx_owner = Some((inc.client, Instant::now()));
                    }
                } else {
                    let t = self.i18n.t("tune-tone-later").to_string();
                    self.notify(t, true);
                }
            }
            Command::TuneStop if ctl.is_tuning() => ctl.toggle_tune(WEB),
            Command::Abort => ctl.abort_tx_by(WEB),
            Command::Rigctld => ctl.toggle_rigctld(),
            Command::Profile(id) => {
                let stop_old = ctl.owns_rigctld();
                ctl.switch_profile(id, stop_old);
            }
            Command::Volume(dir, v) => ctl.set_volume(dir, v.clamp(0.0, 1.0)),
            Command::Mute(dir, on) => ctl.set_mute(dir, on),
            Command::SaveSettings(new) => self.save_settings(ctl, *new),
            Command::RestartRigctld => ctl.restart_rigctld(),
            // Also while PTT is not yet confirmed by the rig.
            Command::Disconnected if self.tx_owner.is_some_and(|(c, _)| c == inc.client) => {
                tracing::warn!("web client {} gone while transmitting: back to receive", inc.client);
                ctl.abort_tx_by(WEB);
                self.tx_owner = None;
            }
            _ => {}
        }
    }
}

impl WebServer {
    /// Settings from the browser dialog, checked like in the GUI dialog.
    fn save_settings(&mut self, ctl: &mut Control, new: Settings) {
        let mut new = match ctl.settings().adopt(new) {
            Ok(s) => s,
            Err(e) => return self.notify(e, true),
        };
        let i = I18n::new(&new.general.language);
        if let Some(issue) = new.validate().iter().find(|x| x.is_blocking()) {
            return self.notify(issue.text(&i), true);
        }
        // The dialog edits profiles; switching the active one is done in the
        // main view, like in the GUI.
        if new.profile(ctl.profile().id).is_some() {
            new.general.active_profile = ctl.profile().id;
        }
        // Window geometry belongs to the GUI and may have changed meanwhile.
        new.ui.window_geometry = ctl.settings().ui.window_geometry.clone();
        ctl.apply_settings(new);
        self.i18n = I18n::new(&ctl.settings().general.language);
        let t = self.i18n.t("tui-saved").to_string();
        self.notify(t, false);
    }
}

fn mode_by_label(label: &str) -> Option<Mode> {
    Mode::MAIN.iter().chain(Mode::EXTRA.iter()).find(|m| m.label() == label).cloned()
}

/// `trxctrl --web` without GUI/TUI: run until SIGINT/SIGTERM.
pub fn run_headless(
    path: PathBuf,
    settings: Option<Settings>,
    profile: Option<String>,
    opts: WebOptions,
) -> Result<(), String> {
    let settings = settings.ok_or_else(|| {
        format!("no settings in {} – run trxctrl once with GUI or TUI for the first setup", path.display())
    })?;
    let mut ctl = Control::new(path, settings, profile.as_deref())?;
    let mut web = WebServer::start(&ctl, opts)?;
    eprintln!("TrxCtrl web interface: http://{}/  (Ctrl+C to quit)", web.address());

    let signals = Arc::new(AtomicU32::new(0));
    let s = signals.clone();
    ctl.runtime().spawn(async move {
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
                s.fetch_add(1, Ordering::SeqCst);
            }
        }
        #[cfg(not(unix))]
        loop {
            if tokio::signal::ctrl_c().await.is_err() {
                return;
            }
            s.fetch_add(1, Ordering::SeqCst);
        }
    });

    while signals.load(Ordering::SeqCst) == 0 {
        ctl.tick();
        for n in ctl.take_notices() {
            web.notice(&n);
        }
        web.tick(&mut ctl);
        std::thread::sleep(Duration::from_millis(50));
    }
    // Nobody can be asked here: only "stop" stops an own rigctld.
    let stop = ctl.owns_rigctld() && ctl.settings().general.on_exit == OnExit::Stop;
    ctl.shutdown(stop);
    Ok(())
}
