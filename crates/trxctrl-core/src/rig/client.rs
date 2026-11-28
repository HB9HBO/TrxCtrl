//! A single TCP connection to rigctld.

use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

use super::RigError;
use super::protocol::{Response, parse_response, parse_rprt};
use crate::mode::Mode;

/// Timeout for a single command. Must be larger than Hamlib's own
/// timeout towards the rig, so slow rigs still answer with `RPRT -5`.
pub const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(5);

pub struct RigConnection {
    reader: BufReader<OwnedReadHalf>,
    writer: OwnedWriteHalf,
    timeout: Duration,
    broken: bool,
}

impl RigConnection {
    pub async fn connect(host: &str, port: u16, timeout: Duration) -> Result<RigConnection, RigError> {
        let stream =
            tokio::time::timeout(timeout, TcpStream::connect((host, port))).await.map_err(|_| RigError::Timeout)??;
        stream.set_nodelay(true)?;
        let (r, w) = stream.into_split();
        Ok(RigConnection { reader: BufReader::new(r), writer: w, timeout: DEFAULT_COMMAND_TIMEOUT, broken: false })
    }

    pub fn set_timeout(&mut self, timeout: Duration) {
        self.timeout = timeout;
    }

    /// Send a command (without the `+` prefix) and read the response.
    pub async fn command(&mut self, cmd: &str) -> Result<Response, RigError> {
        if self.broken {
            return Err(RigError::Disconnected);
        }
        let reader = &mut self.reader;
        let writer = &mut self.writer;
        let io = async move {
            writer.write_all(format!("+{cmd}\n").as_bytes()).await?;
            writer.flush().await?;
            let mut lines = Vec::new();
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).await? == 0 {
                    return Err(RigError::Io("connection closed by rigctld".into()));
                }
                let line = line.trim_end_matches(['\r', '\n']);
                if let Some(code) = parse_rprt(line) {
                    return Ok(parse_response(&lines, code));
                }
                lines.push(line.to_string());
                if lines.len() > 10_000 {
                    return Err(RigError::Protocol("response too long".into()));
                }
            }
        };
        let result = match tokio::time::timeout(self.timeout, io).await {
            Err(_) => Err(RigError::Timeout),
            Ok(r) => r,
        };
        match result {
            Err(e) => {
                self.broken = true;
                Err(e)
            }
            Ok(resp) if resp.code != 0 => Err(RigError::Rprt {
                command: cmd.split_whitespace().next().unwrap_or(cmd).to_string(),
                code: resp.code,
            }),
            Ok(resp) => Ok(resp),
        }
    }

    pub async fn get_freq(&mut self) -> Result<u64, RigError> {
        let r = self.command("f").await?;
        let v = r.value("Frequency").or(r.first()).ok_or_else(|| missing("frequency"))?;
        let hz: f64 = v.parse().map_err(|_| RigError::Protocol(format!("frequency '{v}'")))?;
        Ok(hz.round() as u64)
    }

    pub async fn set_freq(&mut self, hz: u64) -> Result<(), RigError> {
        self.command(&format!("F {hz}")).await.map(drop)
    }

    /// Mode and passband in Hz.
    pub async fn get_mode(&mut self) -> Result<(Mode, i64), RigError> {
        let r = self.command("m").await?;
        let mode = r.value("Mode").or(r.first()).ok_or_else(|| missing("mode"))?;
        let pb = r.value("Passband").and_then(|v| v.parse().ok()).unwrap_or(0);
        Ok((Mode::from_hamlib(mode), pb))
    }

    /// Set the mode, keeping the current passband (`-1` = no change).
    pub async fn set_mode(&mut self, mode: &Mode) -> Result<(), RigError> {
        self.command(&format!("M {} -1", mode.hamlib())).await.map(drop)
    }

    pub async fn get_ptt(&mut self) -> Result<bool, RigError> {
        let r = self.command("t").await?;
        let v = r.value("PTT").or(r.first()).ok_or_else(|| missing("PTT"))?;
        Ok(v.trim() != "0")
    }

    pub async fn set_ptt(&mut self, on: bool) -> Result<(), RigError> {
        self.command(if on { "T 1" } else { "T 0" }).await.map(drop)
    }

    pub async fn get_vfo(&mut self) -> Result<String, RigError> {
        let r = self.command("v").await?;
        Ok(r.value("VFO").or(r.first()).ok_or_else(|| missing("VFO"))?.to_string())
    }

    /// Select a VFO (`VFOA`, `VFOB`, `Main`, `Sub`, …).
    pub async fn set_vfo(&mut self, vfo: &str) -> Result<(), RigError> {
        self.command(&format!("V {vfo}")).await.map(drop)
    }

    /// Execute a VFO operation, e.g. `TUNE` starts the antenna tuner.
    pub async fn vfo_op(&mut self, op: &str) -> Result<(), RigError> {
        self.command(&format!("G {op}")).await.map(drop)
    }

    pub async fn get_level(&mut self, name: &str) -> Result<f64, RigError> {
        let r = self.command(&format!("l {name}")).await?;
        let v = r.first().ok_or_else(|| missing(name))?;
        v.parse().map_err(|_| RigError::Protocol(format!("{name} '{v}'")))
    }

    pub async fn set_level(&mut self, name: &str, value: f64) -> Result<(), RigError> {
        self.command(&format!("L {name} {value}")).await.map(drop)
    }

    /// Convert a power setting 0.0–1.0 to milliwatts for frequency and mode.
    pub async fn power_to_mw(&mut self, power: f64, freq: u64, mode: &Mode) -> Result<f64, RigError> {
        let r = self.command(&format!("\\power2mW {power} {freq} {}", mode.hamlib())).await?;
        let v = r.value("Power mW").or(r.first()).ok_or_else(|| missing("power"))?;
        v.parse().map_err(|_| RigError::Protocol(format!("power '{v}'")))
    }

    /// Names of the levels that can be read (`l ?`).
    pub async fn readable_levels(&mut self) -> Result<Vec<String>, RigError> {
        Ok(self.command("l ?").await?.tokens().map(str::to_string).collect())
    }

    /// Names of the levels that can be set (`L ?`).
    pub async fn settable_levels(&mut self) -> Result<Vec<String>, RigError> {
        Ok(self.command("L ?").await?.tokens().map(str::to_string).collect())
    }
}

fn missing(what: &str) -> RigError {
    RigError::Protocol(format!("{what} missing in answer"))
}
