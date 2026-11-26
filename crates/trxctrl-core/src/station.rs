//! A station = one profile: manages rigctld (own process or an already
//! running one) and the rig controller. Frontends talk to it through a
//! [`StationHandle`]; all work happens in a background task so the user
//! interface never blocks (spec Q-2).

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::config::Profile;
use crate::daemon::{self, RigctldProcess};
use crate::hamlib;
use crate::mode::Mode;
use crate::paths;
use crate::rig::controller::{self, ControllerConfig};
use crate::rig::{RigCommand, RigError, RigRequest, RigState};

const PROBE_TIMEOUT: Duration = Duration::from_millis(800);
const START_TIMEOUT: Duration = Duration::from_secs(15);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);
const HEALTH_INTERVAL: Duration = Duration::from_millis(300);

/// Status of rigctld and the connection (spec 6.1).
#[derive(Debug, Clone, PartialEq)]
pub enum StationStatus {
    Stopped,
    /// rigctld is being started.
    Starting,
    /// rigctld runs, connecting / waiting for the first answer.
    Connecting { external: bool },
    /// Everything works.
    Running { external: bool },
    /// rigctld runs but the transceiver does not answer.
    NoRigResponse { external: bool },
    Stopping,
    Error(String),
}

/// Colour of the status indicator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Indicator {
    Grey,
    Yellow,
    Green,
    Red,
}

impl StationStatus {
    pub fn indicator(&self) -> Indicator {
        match self {
            StationStatus::Stopped => Indicator::Grey,
            StationStatus::Starting | StationStatus::Connecting { .. } | StationStatus::Stopping => Indicator::Yellow,
            StationStatus::Running { .. } => Indicator::Green,
            StationStatus::NoRigResponse { .. } | StationStatus::Error(_) => Indicator::Red,
        }
    }

    /// rigctld is running (own or external).
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            StationStatus::Starting
                | StationStatus::Connecting { .. }
                | StationStatus::Running { .. }
                | StationStatus::NoRigResponse { .. }
        )
    }

    pub fn is_external(&self) -> bool {
        matches!(
            self,
            StationStatus::Connecting { external: true }
                | StationStatus::Running { external: true }
                | StationStatus::NoRigResponse { external: true }
        )
    }
}

impl fmt::Display for StationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ext = |e: &bool| if *e { " (external rigctld)" } else { "" };
        match self {
            StationStatus::Stopped => write!(f, "stopped"),
            StationStatus::Starting => write!(f, "starting rigctld"),
            StationStatus::Connecting { external } => write!(f, "connecting{}", ext(external)),
            StationStatus::Running { external } => write!(f, "running{}", ext(external)),
            StationStatus::NoRigResponse { external } => {
                write!(f, "transceiver does not answer{}", ext(external))
            }
            StationStatus::Stopping => write!(f, "stopping rigctld"),
            StationStatus::Error(e) => write!(f, "error: {e}"),
        }
    }
}

enum StationCommand {
    Start,
    Stop,
    Rig(RigRequest),
    Shutdown { stop_rigctld: bool, done: oneshot::Sender<()> },
}

/// Handle to a station task. Cheap to clone.
#[derive(Clone)]
pub struct StationHandle {
    tx: mpsc::Sender<StationCommand>,
    status: watch::Receiver<StationStatus>,
    rig: watch::Receiver<RigState>,
    log: broadcast::Sender<String>,
}

impl StationHandle {
    /// Spawn the station task. Must be called inside a tokio runtime.
    pub fn spawn(profile: Profile) -> StationHandle {
        let (tx, rx) = mpsc::channel(64);
        let (status_tx, status) = watch::channel(StationStatus::Stopped);
        let (rig_tx, rig) = watch::channel(RigState::default());
        let (log, _) = broadcast::channel(256);
        let station = Station {
            log_path: paths::rigctld_log_file(profile.id),
            profile,
            status: status_tx,
            rig: Arc::new(rig_tx),
            log: log.clone(),
            process: None,
            external: false,
            controller: None,
            log_task: None,
        };
        tokio::spawn(station.run(rx));
        StationHandle { tx, status, rig, log }
    }

    pub fn status(&self) -> watch::Receiver<StationStatus> {
        self.status.clone()
    }

    pub fn rig_state(&self) -> watch::Receiver<RigState> {
        self.rig.clone()
    }

    /// Lines written by rigctld and messages of the station.
    pub fn subscribe_log(&self) -> broadcast::Receiver<String> {
        self.log.subscribe()
    }

    pub async fn start(&self) {
        let _ = self.tx.send(StationCommand::Start).await;
    }

    pub async fn stop(&self) {
        let _ = self.tx.send(StationCommand::Stop).await;
    }

    /// End the station. A rigctld started by TrxCtrl is stopped if
    /// `stop_rigctld` is set, otherwise it keeps running. An external
    /// rigctld is never stopped. PTT is always switched off.
    pub async fn shutdown(&self, stop_rigctld: bool) {
        let (done, wait) = oneshot::channel();
        if self.tx.send(StationCommand::Shutdown { stop_rigctld, done }).await.is_ok() {
            let _ = wait.await;
        }
    }

    /// Send a command and wait until it was executed.
    pub async fn command(&self, cmd: RigCommand) -> Result<(), RigError> {
        let (req, reply) = RigRequest::new(cmd);
        self.tx.send(StationCommand::Rig(req)).await.map_err(|_| RigError::Disconnected)?;
        reply.await.unwrap_or(Err(RigError::Disconnected))
    }

    /// Send a command without waiting (e.g. mouse wheel). Bursts are coalesced.
    pub fn command_nowait(&self, cmd: RigCommand) {
        let _ = self.tx.try_send(StationCommand::Rig(RigRequest::fire_and_forget(cmd)));
    }

    pub async fn set_freq(&self, hz: u64) -> Result<(), RigError> {
        self.command(RigCommand::SetFreq(hz)).await
    }

    pub async fn set_mode(&self, mode: Mode) -> Result<(), RigError> {
        self.command(RigCommand::SetMode(mode)).await
    }

    pub async fn set_ptt(&self, on: bool) -> Result<(), RigError> {
        self.command(RigCommand::SetPtt(on)).await
    }

    /// Set a Hamlib level, e.g. `RFPOWER` 0.0–1.0.
    pub async fn set_level(&self, name: &str, value: f64) -> Result<(), RigError> {
        self.command(RigCommand::SetLevel(name.to_string(), value)).await
    }
}

struct Station {
    profile: Profile,
    status: watch::Sender<StationStatus>,
    rig: Arc<watch::Sender<RigState>>,
    log: broadcast::Sender<String>,
    log_path: PathBuf,
    process: Option<RigctldProcess>,
    external: bool,
    controller: Option<(mpsc::Sender<RigRequest>, JoinHandle<()>)>,
    log_task: Option<JoinHandle<()>>,
}

impl Station {
    async fn run(mut self, mut rx: mpsc::Receiver<StationCommand>) {
        let mut health = tokio::time::interval(HEALTH_INTERVAL);
        loop {
            tokio::select! {
                cmd = rx.recv() => match cmd {
                    Some(StationCommand::Start) => self.start().await,
                    Some(StationCommand::Stop) => self.stop().await,
                    Some(StationCommand::Rig(req)) => self.forward(req).await,
                    Some(StationCommand::Shutdown { stop_rigctld, done }) => {
                        self.shutdown(stop_rigctld).await;
                        let _ = done.send(());
                        return;
                    }
                    // All handles dropped without shutdown: be safe, but leave rigctld alone.
                    None => {
                        self.shutdown(false).await;
                        return;
                    }
                },
                _ = health.tick() => self.check_health(),
            }
        }
    }

    fn set_status(&self, s: StationStatus) {
        self.status.send_if_modified(|cur| {
            if *cur != s {
                tracing::info!(status = %s, profile = %self.profile.name, "station status");
                *cur = s;
                true
            } else {
                false
            }
        });
    }

    fn note(&self, msg: impl Into<String>) {
        let msg = msg.into();
        tracing::info!("{msg}");
        let _ = self.log.send(format!("[TrxCtrl] {msg}"));
    }

    async fn start(&mut self) {
        if self.status.borrow().is_active() {
            return;
        }
        self.set_status(StationStatus::Starting);
        let cfg = self.profile.rigctld.clone();

        // Spec D-2: attach to a rigctld that is already running.
        if daemon::probe(&cfg.listen_address, cfg.port, PROBE_TIMEOUT).await {
            self.note(format!("rigctld already running on {}:{}, connecting", cfg.listen_address, cfg.port));
            self.external = true;
            self.spawn_controller();
            self.set_status(StationStatus::Connecting { external: true });
            return;
        }
        if daemon::port_open(&cfg.listen_address, cfg.port, PROBE_TIMEOUT).await {
            self.fail(format!(
                "port {} is used by another program that is not rigctld",
                cfg.port
            ));
            return;
        }

        let Some(exe) = hamlib::find_rigctld(&cfg.path) else {
            self.fail(hamlib::HamlibError::NotFound.to_string());
            return;
        };
        self.note(daemon::command_line_preview(&exe.to_string_lossy(), &cfg));
        let mut proc = match RigctldProcess::spawn(&exe, &cfg, &self.log_path) {
            Ok(p) => p,
            Err(e) => {
                self.fail(format!("cannot start {}: {e}", exe.display()));
                return;
            }
        };
        self.external = false;
        self.start_log_tail();

        let deadline = tokio::time::Instant::now() + START_TIMEOUT;
        loop {
            if let Some(st) = proc.try_exited() {
                let detail = daemon::read_log_tail(&self.log_path, 1).pop().unwrap_or_default();
                self.fail(format!("rigctld exited ({st}) {detail}").trim().to_string());
                return;
            }
            if daemon::port_open(&cfg.listen_address, cfg.port, PROBE_TIMEOUT).await {
                break;
            }
            if tokio::time::Instant::now() > deadline {
                proc.kill();
                self.fail("rigctld did not open its TCP port in time".into());
                return;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        self.note(format!("rigctld started (pid {})", proc.pid()));
        self.process = Some(proc);
        self.spawn_controller();
        self.set_status(StationStatus::Connecting { external: false });
    }

    fn fail(&mut self, msg: String) {
        self.note(msg.clone());
        self.set_status(StationStatus::Error(msg));
    }

    fn spawn_controller(&mut self) {
        let cfg = ControllerConfig {
            host: self.profile.rigctld.listen_address.clone(),
            port: self.profile.rigctld.port,
            poll_interval: Duration::from_millis(self.profile.rigctld.poll_interval_ms),
        };
        let (tx, rx) = mpsc::channel(64);
        let task = tokio::spawn(controller::run(cfg, rx, self.rig.clone()));
        self.controller = Some((tx, task));
    }

    async fn stop_controller(&mut self) {
        if let Some((tx, task)) = self.controller.take() {
            drop(tx);
            if tokio::time::timeout(Duration::from_secs(2), task).await.is_err() {
                tracing::warn!("rig controller did not stop in time");
            }
        }
        self.rig.send_replace(RigState::default());
    }

    fn start_log_tail(&mut self) {
        if let Some(t) = self.log_task.take() {
            t.abort();
        }
        self.log_task = Some(tokio::spawn(tail_log(self.log_path.clone(), self.log.clone())));
    }

    async fn forward(&mut self, req: RigRequest) {
        match &self.controller {
            Some((tx, _)) => {
                if let Err(mpsc::error::SendError(req)) = tx.send(req).await {
                    req.reply.map(|r| r.send(Err(RigError::Disconnected)));
                }
            }
            None => {
                req.reply.map(|r| r.send(Err(RigError::Disconnected)));
            }
        }
    }

    /// Switch PTT off if the rig is transmitting (spec Q-1).
    async fn ensure_rx(&mut self) {
        if !self.rig.borrow().ptt {
            return;
        }
        if let Some((tx, _)) = &self.controller {
            let (req, reply) = RigRequest::new(RigCommand::SetPtt(false));
            if tx.send(req).await.is_ok() {
                let _ = tokio::time::timeout(Duration::from_secs(3), reply).await;
            }
        }
    }

    async fn stop(&mut self) {
        if !self.status.borrow().is_active() && self.process.is_none() {
            self.set_status(StationStatus::Stopped);
            return;
        }
        self.set_status(StationStatus::Stopping);
        self.ensure_rx().await;
        self.stop_controller().await;
        if let Some(mut p) = self.process.take() {
            p.stop(STOP_TIMEOUT).await;
            self.note("rigctld stopped");
        } else if self.external {
            self.note("disconnected from external rigctld (left running)");
        }
        self.external = false;
        self.finish_log_tail().await;
        self.set_status(StationStatus::Stopped);
    }

    async fn shutdown(&mut self, stop_rigctld: bool) {
        self.ensure_rx().await;
        if stop_rigctld {
            self.stop().await;
            return;
        }
        self.stop_controller().await;
        if let Some(p) = self.process.take() {
            p.detach();
            self.note("rigctld left running");
        }
        self.finish_log_tail().await;
        self.set_status(StationStatus::Stopped);
    }

    async fn finish_log_tail(&mut self) {
        if let Some(t) = self.log_task.take() {
            // Give the tail a moment to pick up the last lines.
            tokio::time::sleep(Duration::from_millis(300)).await;
            t.abort();
        }
    }

    fn check_health(&mut self) {
        if let Some(p) = self.process.as_mut() {
            if let Some(st) = p.try_exited() {
                self.process = None;
                if let Some((tx, task)) = self.controller.take() {
                    drop(tx);
                    task.abort();
                }
                self.rig.send_replace(RigState::default());
                let detail = daemon::read_log_tail(&self.log_path, 1).pop().unwrap_or_default();
                self.fail(format!("rigctld terminated unexpectedly ({st}) {detail}").trim().to_string());
                return;
            }
        }
        if self.controller.is_none() {
            return;
        }
        let external = self.external;
        let rig = self.rig.borrow().clone();
        let next = if !rig.connected || !rig.polled {
            StationStatus::Connecting { external }
        } else if !rig.rig_responding {
            StationStatus::NoRigResponse { external }
        } else {
            StationStatus::Running { external }
        };
        self.set_status(next);
    }
}

/// Follow the rigctld log file and broadcast new lines.
async fn tail_log(path: PathBuf, tx: broadcast::Sender<String>) {
    use tokio::io::{AsyncReadExt, AsyncSeekExt};
    let mut pos: u64 = 0;
    let mut partial = String::new();
    loop {
        if let Ok(mut f) = tokio::fs::File::open(&path).await {
            let len = f.metadata().await.map(|m| m.len()).unwrap_or(0);
            if len < pos {
                pos = 0; // truncated: new rigctld start
            }
            if len > pos && f.seek(std::io::SeekFrom::Start(pos)).await.is_ok() {
                let mut buf = Vec::new();
                if let Ok(n) = f.read_to_end(&mut buf).await {
                    pos += n as u64;
                    partial.push_str(&String::from_utf8_lossy(&buf));
                    while let Some(i) = partial.find('\n') {
                        let line: String = partial.drain(..=i).collect();
                        let line = line.trim_end();
                        if !line.is_empty() {
                            let _ = tx.send(line.to_string());
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}
