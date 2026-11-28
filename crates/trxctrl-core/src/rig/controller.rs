//! Background task that owns the connection to rigctld, polls the rig and
//! executes commands from the user interface.
//!
//! - Commands have priority over polling (spec K-5).
//! - Bursts of frequency changes (mouse wheel) are coalesced.
//! - The connection is re-established automatically (spec K-6).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::MissedTickBehavior;

use super::RigError;
use super::client::RigConnection;
use crate::mode::Mode;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const RECONNECT_DELAY: Duration = Duration::from_secs(1);
/// In receive mode, slow values are read every n-th poll cycle.
const SLOW_POLL_EVERY: u64 = 4;

/// Levels the rig supports.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Capabilities {
    pub readable: HashSet<String>,
    pub settable: HashSet<String>,
}

impl Capabilities {
    pub fn can_read(&self, level: &str) -> bool {
        self.readable.contains(level)
    }

    pub fn can_set(&self, level: &str) -> bool {
        self.settable.contains(level)
    }
}

/// Current state of the transceiver as seen by TrxCtrl.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RigState {
    /// TCP connection to rigctld established.
    pub connected: bool,
    /// At least one poll cycle completed since connecting.
    pub polled: bool,
    /// The transceiver answers (last frequency query succeeded).
    pub rig_responding: bool,
    pub freq: Option<u64>,
    pub mode: Option<Mode>,
    pub passband: Option<i64>,
    pub vfo: Option<String>,
    pub ptt: bool,
    /// Power setting 0.0–1.0 (Hamlib `RFPOWER`).
    pub rf_power: Option<f64>,
    /// Maximum output power in watts for the current band and mode
    /// (Hamlib `power2mW 1.0`), used to show the power setting in watts.
    pub max_power_w: Option<f64>,
    /// S-meter in dB relative to S9 (Hamlib `STRENGTH`).
    pub strength: Option<f64>,
    /// ALC 0.0–1.0, only while transmitting.
    pub alc: Option<f64>,
    /// SWR, only while transmitting.
    pub swr: Option<f64>,
    /// Output power in watts, only while transmitting.
    pub power_watts: Option<f64>,
    /// Output power 0.0–1.0, only while transmitting.
    pub power_meter: Option<f64>,
    pub caps: Capabilities,
    pub last_error: Option<String>,
}

pub fn vfo_is_b(v: &str) -> bool {
    let u = v.to_ascii_uppercase();
    u.ends_with('B') || u == "SUB"
}

/// The VFO to switch to, in the naming the rig uses.
/// The VFO to switch to, in the naming the rig uses.
pub fn other_vfo(v: &str) -> &'static str {
    match v.to_ascii_uppercase().as_str() {
        "MAIN" => "Sub",
        "SUB" => "Main",
        _ if vfo_is_b(v) => "VFOA",
        _ => "VFOB",
    }
}

impl RigState {
    /// VFO A (or the main VFO) is active; also when the rig does not report
    /// its VFO. Only VFO A is stored in the band memory (spec BW-2).
    pub fn on_vfo_a(&self) -> bool {
        self.vfo.as_deref().is_none_or(|v| v.contains('A') || v.eq_ignore_ascii_case("Main"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RigCommand {
    SetFreq(u64),
    SetMode(Mode),
    SetPtt(bool),
    SetLevel(String, f64),
    /// Select a VFO by its Hamlib name.
    SetVfo(String),
    /// VFO operation, e.g. `TUNE` (start the rig's antenna tuner).
    VfoOp(String),
}

/// A command with an optional reply channel.
#[derive(Debug)]
pub struct RigRequest {
    pub command: RigCommand,
    pub reply: Option<oneshot::Sender<Result<(), RigError>>>,
}

impl RigRequest {
    pub fn new(command: RigCommand) -> (RigRequest, oneshot::Receiver<Result<(), RigError>>) {
        let (tx, rx) = oneshot::channel();
        (RigRequest { command, reply: Some(tx) }, rx)
    }

    pub fn fire_and_forget(command: RigCommand) -> RigRequest {
        RigRequest { command, reply: None }
    }

    fn respond(self, r: Result<(), RigError>) {
        if let Some(tx) = self.reply {
            let _ = tx.send(r);
        }
    }

    /// `next` makes this request obsolete (both without reply, same target).
    fn superseded_by(&self, next: &RigRequest) -> bool {
        if self.reply.is_some() || next.reply.is_some() {
            return false;
        }
        match (&self.command, &next.command) {
            (RigCommand::SetFreq(_), RigCommand::SetFreq(_)) => true,
            (RigCommand::SetMode(_), RigCommand::SetMode(_)) => true,
            (RigCommand::SetLevel(a, _), RigCommand::SetLevel(b, _)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ControllerConfig {
    pub host: String,
    pub port: u16,
    pub poll_interval: Duration,
}

/// Run until all senders of `rx` are dropped.
pub async fn run(cfg: ControllerConfig, mut rx: mpsc::Receiver<RigRequest>, state: Arc<watch::Sender<RigState>>) {
    loop {
        let mut conn = loop {
            match RigConnection::connect(&cfg.host, cfg.port, CONNECT_TIMEOUT).await {
                Ok(c) => break c,
                Err(e) => {
                    state.send_modify(|s| {
                        s.connected = false;
                        s.last_error = Some(e.to_string());
                    });
                    if !wait_or_reject(&mut rx, RECONNECT_DELAY).await {
                        return;
                    }
                }
            }
        };
        tracing::debug!(host = %cfg.host, port = cfg.port, "connected to rigctld");
        state.send_replace(RigState { connected: true, ..RigState::default() });

        let err = match session(&cfg, &mut conn, &mut rx, &state).await {
            None => return, // all senders gone
            Some(e) => e,
        };
        tracing::warn!(error = %err, "connection to rigctld lost");
        state.send_modify(|s| {
            s.connected = false;
            s.rig_responding = false;
            s.last_error = Some(err.to_string());
        });
        if !wait_or_reject(&mut rx, RECONNECT_DELAY).await {
            return;
        }
    }
}

/// Wait `delay`, rejecting commands meanwhile. `false` if the channel closed.
async fn wait_or_reject(rx: &mut mpsc::Receiver<RigRequest>, delay: Duration) -> bool {
    let sleep = tokio::time::sleep(delay);
    tokio::pin!(sleep);
    loop {
        tokio::select! {
            _ = &mut sleep => return true,
            m = rx.recv() => match m {
                None => return false,
                Some(req) => req.respond(Err(RigError::Disconnected)),
            },
        }
    }
}

/// Serve one connection. Returns the fatal error, or `None` if the channel closed.
async fn session(
    cfg: &ControllerConfig,
    conn: &mut RigConnection,
    rx: &mut mpsc::Receiver<RigRequest>,
    state: &watch::Sender<RigState>,
) -> Option<RigError> {
    let caps = match read_caps(conn).await {
        Ok(c) => c,
        Err(e) => return Some(e),
    };
    state.send_modify(|s| s.caps = caps.clone());

    let mut tick = tokio::time::interval(cfg.poll_interval);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut cycle: u64 = 0;
    let mut power_key: Option<(u64, Mode)> = None;
    loop {
        let result = tokio::select! {
            biased;
            m = rx.recv() => match m {
                None => return None,
                Some(req) => handle(conn, rx, state, req).await,
            },
            _ = tick.tick() => {
                cycle += 1;
                poll(conn, state, &caps, cycle, &mut power_key).await
            }
        };
        if let Err(e) = result {
            return Some(e);
        }
    }
}

async fn read_caps(conn: &mut RigConnection) -> Result<Capabilities, RigError> {
    let readable = soft(conn.readable_levels().await)?.unwrap_or_default();
    let settable = soft(conn.settable_levels().await)?.unwrap_or_default();
    Ok(Capabilities { readable: readable.into_iter().collect(), settable: settable.into_iter().collect() })
}

/// Turn non-fatal errors into `None`.
fn soft<T>(r: Result<T, RigError>) -> Result<Option<T>, RigError> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.is_fatal() => Err(e),
        Err(_) => Ok(None),
    }
}

/// Execute a request and any queued requests, coalescing obsolete ones.
async fn handle(
    conn: &mut RigConnection,
    rx: &mut mpsc::Receiver<RigRequest>,
    state: &watch::Sender<RigState>,
    first: RigRequest,
) -> Result<(), RigError> {
    let mut cur = first;
    loop {
        let mut next = None;
        while let Ok(n) = rx.try_recv() {
            if cur.superseded_by(&n) {
                cur = n;
            } else {
                next = Some(n);
                break;
            }
        }
        execute(conn, state, cur).await?;
        match next {
            Some(n) => cur = n,
            None => return Ok(()),
        }
    }
}

async fn execute(conn: &mut RigConnection, state: &watch::Sender<RigState>, req: RigRequest) -> Result<(), RigError> {
    let result = match &req.command {
        RigCommand::SetFreq(hz) => conn.set_freq(*hz).await,
        RigCommand::SetMode(m) => conn.set_mode(m).await,
        RigCommand::SetPtt(on) => conn.set_ptt(*on).await,
        RigCommand::SetLevel(name, v) => conn.set_level(name, *v).await,
        RigCommand::SetVfo(v) => conn.set_vfo(v).await,
        RigCommand::VfoOp(op) => conn.vfo_op(op).await,
    };
    match result {
        Ok(()) => {
            // Read back so the display shows what the rig really did.
            // The reply is sent afterwards, so callers see the new state.
            let cmd = req.command.clone();
            match cmd {
                RigCommand::SetFreq(_) => {
                    if let Some(f) = soft(conn.get_freq().await)? {
                        state.send_modify(|s| s.freq = Some(f));
                    }
                }
                RigCommand::SetMode(_) => {
                    if let Some((m, pb)) = soft(conn.get_mode().await)? {
                        state.send_modify(|s| {
                            s.mode = Some(m);
                            s.passband = Some(pb);
                        });
                    }
                }
                RigCommand::SetPtt(_) => {
                    if let Some(p) = soft(conn.get_ptt().await)? {
                        state.send_modify(|s| s.ptt = p);
                    }
                }
                RigCommand::SetVfo(_) => {
                    let vfo = soft(conn.get_vfo().await)?;
                    let freq = soft(conn.get_freq().await)?;
                    let mode = soft(conn.get_mode().await)?;
                    state.send_modify(|s| {
                        if vfo.is_some() {
                            s.vfo = vfo;
                        }
                        if freq.is_some() {
                            s.freq = freq;
                        }
                        if let Some((m, pb)) = mode {
                            s.mode = Some(m);
                            s.passband = Some(pb);
                        }
                    });
                }
                RigCommand::VfoOp(_) => {
                    if let Some(p) = soft(conn.get_ptt().await)? {
                        state.send_modify(|s| s.ptt = p);
                    }
                }
                RigCommand::SetLevel(name, _) => {
                    if name == "RFPOWER" {
                        if let Some(v) = soft(conn.get_level("RFPOWER").await)? {
                            state.send_modify(|s| s.rf_power = Some(v));
                        }
                    }
                }
            }
            req.respond(Ok(()));
            Ok(())
        }
        Err(e) => {
            let fatal = e.is_fatal();
            state.send_modify(|s| s.last_error = Some(e.to_string()));
            req.respond(Err(e.clone()));
            if fatal { Err(e) } else { Ok(()) }
        }
    }
}

async fn poll(
    conn: &mut RigConnection,
    state: &watch::Sender<RigState>,
    caps: &Capabilities,
    cycle: u64,
    power_key: &mut Option<(u64, Mode)>,
) -> Result<(), RigError> {
    let freq = match conn.get_freq().await {
        Ok(f) => f,
        Err(e) if !e.is_fatal() => {
            state.send_modify(|s| {
                s.polled = true;
                s.rig_responding = false;
                s.last_error = Some(e.to_string());
            });
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    let mode = soft(conn.get_mode().await)?;
    let ptt = soft(conn.get_ptt().await)?.unwrap_or(false);

    let slow = !ptt && (cycle == 1 || cycle % SLOW_POLL_EVERY == 0);
    let level = |name: &'static str| caps.can_read(name).then_some(name);

    let mut rf_power = None;
    let mut strength = None;
    let mut vfo = None;
    if slow || cycle == 1 {
        if let Some(n) = level("RFPOWER") {
            rf_power = soft(conn.get_level(n).await)?;
        }
        vfo = soft(conn.get_vfo().await)?;
    }
    if !ptt {
        if let Some(n) = level("STRENGTH") {
            strength = soft(conn.get_level(n).await)?;
        }
    }

    // Maximum power depends on band and mode; recompute when they change.
    let mut max_power = None;
    if let Some((m, _)) = &mode {
        let key = (freq / 1_000_000, m.clone());
        if caps.can_read("RFPOWER") && power_key.as_ref() != Some(&key) {
            if let Some(mw) = soft(conn.power_to_mw(1.0, freq, m).await)? {
                max_power = Some(mw / 1000.0);
            }
            *power_key = Some(key);
        }
    }

    let (mut alc, mut swr, mut watts, mut meter) = (None, None, None, None);
    if ptt {
        if let Some(n) = level("ALC") {
            alc = soft(conn.get_level(n).await)?;
        }
        if let Some(n) = level("SWR") {
            swr = soft(conn.get_level(n).await)?;
        }
        if let Some(n) = level("RFPOWER_METER_WATTS") {
            watts = soft(conn.get_level(n).await)?;
        }
        if let Some(n) = level("RFPOWER_METER") {
            meter = soft(conn.get_level(n).await)?;
        }
    }

    state.send_modify(|s| {
        s.polled = true;
        s.rig_responding = true;
        s.freq = Some(freq);
        if let Some((m, pb)) = mode {
            s.mode = Some(m);
            s.passband = Some(pb);
        }
        s.ptt = ptt;
        if rf_power.is_some() {
            s.rf_power = rf_power;
        }
        if vfo.is_some() {
            s.vfo = vfo;
        }
        if max_power.is_some() {
            s.max_power_w = max_power.filter(|w| *w > 0.0);
        }
        s.strength = if ptt { None } else { strength.or(s.strength) };
        s.alc = alc;
        s.swr = swr;
        s.power_watts = watts;
        s.power_meter = meter;
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalescing_rules() {
        let f = |hz| RigRequest::fire_and_forget(RigCommand::SetFreq(hz));
        assert!(f(1).superseded_by(&f(2)));
        let (with_reply, _rx) = RigRequest::new(RigCommand::SetFreq(3));
        assert!(!f(1).superseded_by(&with_reply));
        assert!(!f(1).superseded_by(&RigRequest::fire_and_forget(RigCommand::SetPtt(false))));
        let l = |n: &str| RigRequest::fire_and_forget(RigCommand::SetLevel(n.into(), 0.5));
        assert!(l("RFPOWER").superseded_by(&l("RFPOWER")));
        assert!(!l("RFPOWER").superseded_by(&l("AF")));
    }
}
