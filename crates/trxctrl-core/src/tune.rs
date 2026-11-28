//! Tuning with the rig's internal antenna tuner (spec chapter 10, T-*),
//! shared by all frontends.
//!
//! [`TuneRun`] is a small state machine: the frontend sends the returned
//! [`RigCommand`]s to the station and calls [`TuneRun::track`] with every new
//! [`RigState`].

use std::time::{Duration, Instant};

use crate::config::{TUNE_TIMEOUT_MAX, TuneConfig};
use crate::rig::{RigCommand, RigState};

/// Time the rig gets to report TX after the tune command.
pub const START_GRACE: Duration = Duration::from_secs(3);

#[derive(Debug, Clone)]
pub struct TuneRun {
    started: Instant,
    timeout: Duration,
    /// Power setting to restore afterwards.
    saved_power: Option<f64>,
    /// The rig was seen transmitting.
    seen_tx: bool,
}

/// Result of [`TuneRun::track`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TuneProgress {
    Running,
    /// The rig went back to receive (or never showed TX): finish without
    /// switching to receive.
    Done,
    /// Timeout: finish and switch to receive.
    TimedOut,
}

impl TuneRun {
    /// Start tuning: reduce the power to the tune power of the profile and
    /// start the tuner. Returns the run and the commands to send in order.
    pub fn start(cfg: &TuneConfig, rig: &RigState) -> (TuneRun, Vec<RigCommand>) {
        let mut commands = Vec::new();
        let mut saved_power = None;
        if cfg.power > 0 && rig.caps.can_set("RFPOWER") {
            if let (Some(max), Some(current)) = (rig.max_power_w.filter(|m| *m > 0.0), rig.rf_power) {
                if cfg.restore_power {
                    saved_power = Some(current);
                }
                commands.push(RigCommand::SetLevel("RFPOWER".into(), (cfg.power as f64 / max).clamp(0.0, 1.0)));
            }
        }
        commands.push(RigCommand::VfoOp("TUNE".into()));
        let run = TuneRun {
            started: Instant::now(),
            timeout: Duration::from_secs(cfg.timeout_s.clamp(1, TUNE_TIMEOUT_MAX) as u64),
            saved_power,
            seen_tx: false,
        };
        (run, commands)
    }

    /// Watch the run: done when the rig went back to receive, or after the
    /// timeout.
    pub fn track(&mut self, rig: &RigState) -> TuneProgress {
        if rig.ptt {
            self.seen_tx = true;
        }
        let elapsed = self.started.elapsed();
        if self.seen_tx && !rig.ptt {
            TuneProgress::Done
        } else if !self.seen_tx && elapsed > START_GRACE {
            // The rig never showed TX (tuner already matched or no TX status).
            TuneProgress::Done
        } else if elapsed > self.timeout {
            TuneProgress::TimedOut
        } else {
            TuneProgress::Running
        }
    }

    /// Commands that end tuning; `stop_tx` switches the rig to receive
    /// (spec TU-3: PTT off first, then restore the power).
    pub fn finish(self, stop_tx: bool) -> Vec<RigCommand> {
        let mut commands = Vec::new();
        if stop_tx {
            commands.push(RigCommand::SetPtt(false));
        }
        if let Some(p) = self.saved_power {
            commands.push(RigCommand::SetLevel("RFPOWER".into(), p));
        }
        commands
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::Capabilities;

    fn rig() -> RigState {
        RigState {
            rf_power: Some(0.5),
            max_power_w: Some(100.0),
            caps: Capabilities { settable: ["RFPOWER".to_string()].into(), ..Default::default() },
            ..Default::default()
        }
    }

    #[test]
    fn start_and_finish() {
        let cfg = TuneConfig { power: 10, restore_power: true, ..Default::default() };
        let (mut run, cmds) = TuneRun::start(&cfg, &rig());
        assert_eq!(cmds, vec![RigCommand::SetLevel("RFPOWER".into(), 0.1), RigCommand::VfoOp("TUNE".into())]);
        let mut r = rig();
        r.ptt = true;
        assert_eq!(run.track(&r), TuneProgress::Running);
        r.ptt = false;
        assert_eq!(run.track(&r), TuneProgress::Done);
        assert_eq!(run.finish(true), vec![RigCommand::SetPtt(false), RigCommand::SetLevel("RFPOWER".into(), 0.5)]);
    }

    #[test]
    fn no_power_change_without_capability() {
        let cfg = TuneConfig { power: 10, ..Default::default() };
        let (_, cmds) = TuneRun::start(&cfg, &RigState::default());
        assert_eq!(cmds, vec![RigCommand::VfoOp("TUNE".into())]);
    }
}
