//! Starting and stopping the rigctld process.
//!
//! rigctld writes its output into a log file instead of a pipe. This way it
//! keeps running without problems when TrxCtrl exits and the user chose to
//! leave rigctld running (spec D-7).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::Duration;

use crate::config::{PttType, RigctldConfig};
use crate::rig::client::RigConnection;

/// Command line arguments for rigctld (without the program name).
pub fn build_args(cfg: &RigctldConfig) -> Vec<String> {
    let mut a = rig_args(cfg);
    a.push("-T".into());
    a.push(cfg.listen_address.trim().to_string());
    a.push("-t".into());
    a.push(cfg.port.to_string());
    if cfg.verbosity > 0 {
        a.push(format!("-{}", "v".repeat(cfg.verbosity.min(5) as usize)));
    }
    a.extend(cfg.extra_args.split_whitespace().map(str::to_string));
    a
}

/// Arguments describing the rig and its serial port; shared by rigctld and rigctl.
fn rig_args(cfg: &RigctldConfig) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    let mut push = |k: &str, v: String| {
        a.push(k.to_string());
        a.push(v);
    };
    push("-m", cfg.model.to_string());
    if !cfg.rig_device.trim().is_empty() {
        push("-r", cfg.rig_device.trim().to_string());
    }
    if let Some(b) = cfg.baud_rate {
        push("-s", b.to_string());
    }
    push("-P", cfg.ptt_type.as_ini().to_string());
    if matches!(cfg.ptt_type, PttType::Dtr | PttType::Rts) && !cfg.ptt_device.trim().is_empty() {
        push("-p", cfg.ptt_device.trim().to_string());
    }

    let mut conf: Vec<String> = Vec::new();
    if let Some(v) = cfg.data_bits {
        conf.push(format!("data_bits={v}"));
    }
    if let Some(v) = cfg.stop_bits {
        conf.push(format!("stop_bits={v}"));
    }
    if let Some(v) = cfg.parity {
        conf.push(format!("serial_parity={}", v.hamlib()));
    }
    if let Some(v) = cfg.handshake {
        conf.push(format!("serial_handshake={}", v.hamlib()));
    }
    conf.extend(cfg.extra_conf.split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_string));
    if !conf.is_empty() {
        push("-C", conf.join(","));
    }
    a
}

/// Connection test (spec R-10): read the frequency once with `rigctl`
/// using the serial settings of the profile. Blocks up to `timeout`.
/// The serial port must not be in use by a running rigctld.
pub fn test_connection(cfg: &RigctldConfig, timeout: Duration) -> Result<u64, String> {
    let rigctld =
        crate::hamlib::find_rigctld(&cfg.path).ok_or_else(|| crate::hamlib::HamlibError::NotFound.to_string())?;
    let rigctl = rigctld.with_file_name(format!("rigctl{}", std::env::consts::EXE_SUFFIX));
    if !rigctl.is_file() {
        return Err(format!("rigctl not found in {}", rigctld.parent().unwrap_or(Path::new("")).display()));
    }
    let mut child = Command::new(&rigctl)
        .args(rig_args(cfg))
        .arg("f")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run {}: {e}", rigctl.display()))?;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() > deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("no answer from the transceiver (timeout)".into());
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => return Err(e.to_string()),
        }
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    if let Some(hz) = stdout.lines().find_map(|l| l.trim().parse::<f64>().ok()) {
        if out.status.success() && hz > 0.0 {
            return Ok(hz.round() as u64);
        }
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let msg = stderr.lines().chain(stdout.lines()).map(str::trim).rfind(|l| !l.is_empty());
    Err(msg.unwrap_or("no answer from the transceiver").to_string())
}

/// Command line for display (spec R-11).
pub fn command_line_preview(exe: &str, cfg: &RigctldConfig) -> String {
    std::iter::once(exe.to_string())
        .chain(build_args(cfg))
        .map(|s| if s.contains(char::is_whitespace) { format!("\"{s}\"") } else { s })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A rigctld process started by TrxCtrl.
#[derive(Debug)]
pub struct RigctldProcess {
    child: Child,
    log_path: PathBuf,
}

impl RigctldProcess {
    pub fn spawn(exe: &Path, cfg: &RigctldConfig, log_path: &Path) -> io::Result<RigctldProcess> {
        if let Some(dir) = log_path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let log = File::create(log_path)?;
        let log_err = log.try_clone()?;
        let mut cmd = Command::new(exe);
        cmd.args(build_args(cfg)).stdin(Stdio::null()).stdout(Stdio::from(log)).stderr(Stdio::from(log_err));

        // Own process group: Ctrl+C in the terminal must not kill rigctld,
        // TrxCtrl decides what happens on exit.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
        }

        tracing::info!(cmd = ?cmd, "starting rigctld");
        let child = cmd.spawn()?;
        Ok(RigctldProcess { child, log_path: log_path.to_owned() })
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn log_path(&self) -> &Path {
        &self.log_path
    }

    /// Exit status if the process has terminated.
    pub fn try_exited(&mut self) -> Option<ExitStatus> {
        self.child.try_wait().ok().flatten()
    }

    /// Ask the process to terminate (SIGTERM on Unix, hard kill elsewhere).
    pub fn terminate(&mut self) {
        #[cfg(unix)]
        {
            if self.try_exited().is_none() {
                // SAFETY: plain syscall on the pid of our own, not yet reaped child.
                unsafe {
                    libc::kill(self.child.id() as libc::pid_t, libc::SIGTERM);
                }
            }
        }
        #[cfg(not(unix))]
        {
            let _ = self.child.kill();
        }
    }

    /// Kill the process and reap it.
    pub fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }

    /// Terminate gracefully, kill after `timeout` (spec D-5).
    pub async fn stop(&mut self, timeout: Duration) -> Option<ExitStatus> {
        self.terminate();
        let deadline = tokio::time::Instant::now() + timeout;
        while tokio::time::Instant::now() < deadline {
            if let Some(st) = self.try_exited() {
                return Some(st);
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        tracing::warn!(pid = self.pid(), "rigctld did not terminate, killing it");
        self.kill();
        self.try_exited()
    }

    /// Leave the process running after TrxCtrl exits.
    pub fn detach(self) {
        tracing::info!(pid = self.pid(), "leaving rigctld running");
        drop(self.child);
    }
}

/// Is a rigctld answering on `host:port`?
pub async fn probe(host: &str, port: u16, timeout: Duration) -> bool {
    match RigConnection::connect(host, port, timeout).await {
        Ok(mut c) => matches!(c.command("f").await, Ok(_) | Err(crate::rig::RigError::Rprt { .. })),
        Err(_) => false,
    }
}

/// Is something accepting TCP connections on `host:port`?
pub async fn port_open(host: &str, port: u16, timeout: Duration) -> bool {
    matches!(tokio::time::timeout(timeout, tokio::net::TcpStream::connect((host, port))).await, Ok(Ok(_)))
}

/// The last `n` non-empty lines of a log file.
pub fn read_log_tail(path: &Path, n: usize) -> Vec<String> {
    const MAX: u64 = 64 * 1024;
    let Ok(mut f) = File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > MAX {
        let _ = f.seek(SeekFrom::Start(len - MAX));
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let text = String::from_utf8_lossy(&buf);
    let lines: Vec<String> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).map(str::to_string).collect();
    lines[lines.len().saturating_sub(n)..].to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Handshake, Parity};

    #[test]
    fn args_minimal() {
        let cfg = RigctldConfig::default();
        assert_eq!(build_args(&cfg), ["-m", "1", "-P", "RIG", "-T", "127.0.0.1", "-t", "4532", "-v"]);
    }

    #[test]
    fn args_full() {
        let cfg = RigctldConfig {
            model: 1042,
            rig_device: "/dev/ttyUSB2".into(),
            baud_rate: Some(38400),
            data_bits: Some(8),
            stop_bits: Some(2),
            parity: Some(Parity::None),
            handshake: Some(Handshake::Software),
            ptt_type: PttType::Rts,
            ptt_device: "/dev/ttyUSB3".into(),
            extra_conf: " auto_power_on=1, ".into(),
            extra_args: "--vfo".into(),
            verbosity: 3,
            ..RigctldConfig::default()
        };
        let args = build_args(&cfg);
        assert_eq!(
            args,
            [
                "-m",
                "1042",
                "-r",
                "/dev/ttyUSB2",
                "-s",
                "38400",
                "-P",
                "RTS",
                "-p",
                "/dev/ttyUSB3",
                "-C",
                "data_bits=8,stop_bits=2,serial_parity=None,serial_handshake=XONXOFF,auto_power_on=1",
                "-T",
                "127.0.0.1",
                "-t",
                "4532",
                "-vvv",
                "--vfo"
            ]
        );
        assert!(command_line_preview("rigctld", &cfg).starts_with("rigctld -m 1042 -r /dev/ttyUSB2"));
    }

    #[test]
    fn ptt_device_only_for_serial_lines() {
        let cfg = RigctldConfig { ptt_device: "/dev/ttyUSB3".into(), ..RigctldConfig::default() };
        assert!(!build_args(&cfg).contains(&"-p".to_string()));
    }

    #[test]
    fn connection_test_with_dummy() {
        if crate::hamlib::find_rigctld("").is_none() {
            return;
        }
        assert_eq!(test_connection(&RigctldConfig::default(), Duration::from_secs(5)), Ok(145_000_000));
        let bad = RigctldConfig { model: 1042, rig_device: "/dev/does-not-exist".into(), ..RigctldConfig::default() };
        assert!(test_connection(&bad, Duration::from_secs(5)).is_err());
    }

    #[test]
    fn log_tail() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("log");
        std::fs::write(&p, "a\n\nb\nc\n").unwrap();
        assert_eq!(read_log_tail(&p, 2), ["b", "c"]);
        assert!(read_log_tail(&dir.path().join("missing"), 2).is_empty());
    }
}
