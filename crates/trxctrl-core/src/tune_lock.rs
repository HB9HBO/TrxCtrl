//! Tune lock across programs: while one frontend (GUI, TUI or web, also in
//! another TrxCtrl process) is tuning, the others must not touch the rig.
//!
//! The lock is an OS file lock on a small file per rigctld (address + port)
//! in the runtime directory. It disappears with the process, also after a
//! crash. The file holds the name of the tuning frontend.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, Write};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::RigctldConfig;

/// How often another program's lock is looked at.
const POLL: Duration = Duration::from_millis(250);

/// Lock file for the rigctld of `cfg`.
fn lock_path(cfg: &RigctldConfig) -> PathBuf {
    let host = cfg.listen_address.trim();
    let host = match host.parse::<std::net::IpAddr>() {
        Ok(ip) if ip.is_loopback() || ip.is_unspecified() => "local".to_string(),
        _ if host.is_empty() || host.eq_ignore_ascii_case("localhost") => "local".to_string(),
        _ => host.replace(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '-', "_"),
    };
    let dir = dirs::runtime_dir().unwrap_or_else(std::env::temp_dir).join(crate::paths::APP_DIR);
    dir.join(format!("tune-{host}-{}.lock", cfg.port))
}

fn open(path: &PathBuf) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

/// Who tunes, as seen by one frontend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TuneOwner {
    /// This program; the name of the frontend that started it.
    Own(String),
    /// Another program; the name it wrote into the lock file.
    Other(String),
}

impl TuneOwner {
    pub fn name(&self) -> &str {
        match self {
            TuneOwner::Own(n) | TuneOwner::Other(n) => n,
        }
    }
}

/// Lock state of one rigctld for one program.
#[derive(Debug, Default)]
pub struct TuneLock {
    path: Option<PathBuf>,
    /// Held while this program tunes; closing the file frees the lock.
    held: Option<(File, String)>,
    /// Another program tunes (name), last looked at `checked`.
    other: Option<String>,
    checked: Option<Instant>,
}

impl TuneLock {
    pub fn new(cfg: &RigctldConfig) -> TuneLock {
        TuneLock { path: Some(lock_path(cfg)), ..Default::default() }
    }

    /// Take the lock for frontend `who`. Err: another program tunes (its name).
    pub fn acquire(&mut self, who: &str) -> Result<(), String> {
        if let Some((_, owner)) = &self.held {
            return if owner == who { Ok(()) } else { Err(owner.clone()) };
        }
        let Some(path) = &self.path else { return Ok(()) };
        let Ok(mut f) = open(path) else {
            // No lock possible (e.g. read-only directory): do not block tuning.
            self.held = None;
            return Ok(());
        };
        match try_lock(&f, true) {
            Lock::Got => {
                let _ = f.set_len(0);
                let _ = f.rewind();
                let _ = f.write_all(who.as_bytes());
                let _ = f.flush();
                self.held = Some((f, who.to_string()));
                self.other = None;
                Ok(())
            }
            Lock::Busy => {
                let name = read_name(&mut f);
                self.other = Some(name.clone());
                self.checked = Some(Instant::now());
                Err(name)
            }
            Lock::Unsupported => Ok(()),
        }
    }

    /// Give the lock free (end of tuning). The file stays, empty.
    pub fn release(&mut self) {
        if let Some((f, _)) = self.held.take() {
            let _ = f.set_len(0);
            unlock(&f);
        }
    }

    /// Look whether another program tunes; cheap, call often.
    pub fn poll(&mut self) {
        if self.held.is_some() {
            self.other = None;
            return;
        }
        if self.checked.is_some_and(|t| t.elapsed() < POLL) {
            return;
        }
        self.checked = Some(Instant::now());
        self.other = self.path.as_ref().and_then(|p| {
            let mut f = File::open(p).ok()?;
            match try_lock(&f, false) {
                Lock::Got => {
                    unlock(&f);
                    None
                }
                Lock::Busy => Some(read_name(&mut f)),
                Lock::Unsupported => None,
            }
        });
    }

    /// Who tunes, if anyone.
    pub fn owner(&self) -> Option<TuneOwner> {
        match (&self.held, &self.other) {
            (Some((_, who)), _) => Some(TuneOwner::Own(who.clone())),
            (None, Some(other)) => Some(TuneOwner::Other(other.clone())),
            _ => None,
        }
    }

    /// Another program tunes: the rig must not be touched from here.
    pub fn other(&self) -> Option<&str> {
        self.other.as_deref()
    }
}

enum Lock {
    Got,
    Busy,
    /// No file locks here: tuning is not blocked across programs.
    Unsupported,
}

/// Non-blocking flock; separate opens conflict, also within one process.
#[cfg(unix)]
fn try_lock(f: &File, exclusive: bool) -> Lock {
    use std::os::fd::AsRawFd;
    let op = if exclusive { libc::LOCK_EX } else { libc::LOCK_SH } | libc::LOCK_NB;
    // SAFETY: flock on a valid open file descriptor.
    if unsafe { libc::flock(f.as_raw_fd(), op) } == 0 {
        Lock::Got
    } else if std::io::Error::last_os_error().raw_os_error() == Some(libc::EWOULDBLOCK) {
        Lock::Busy
    } else {
        Lock::Unsupported
    }
}

#[cfg(unix)]
fn unlock(f: &File) {
    use std::os::fd::AsRawFd;
    // SAFETY: flock on a valid open file descriptor.
    unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN) };
}

#[cfg(not(unix))]
fn try_lock(_: &File, _: bool) -> Lock {
    Lock::Unsupported
}

#[cfg(not(unix))]
fn unlock(_: &File) {}

fn read_name(f: &mut File) -> String {
    let mut s = String::new();
    let _ = f.rewind();
    let _ = f.take(64).read_to_string(&mut s);
    let s = s.trim();
    if s.is_empty() { "?".into() } else { s.to_string() }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn cfg(port: u16) -> RigctldConfig {
        RigctldConfig { port, ..Default::default() }
    }

    #[test]
    fn second_program_sees_the_lock() {
        // Two TuneLocks open the file separately, like two processes.
        let c = cfg(54_321);
        let mut gui = TuneLock::new(&c);
        let mut web = TuneLock::new(&c);
        gui.acquire("GUI").unwrap();
        assert_eq!(gui.owner(), Some(TuneOwner::Own("GUI".into())));
        assert_eq!(web.acquire("Web"), Err("GUI".into()));
        web.checked = None;
        web.poll();
        assert_eq!(web.other(), Some("GUI"));
        assert_eq!(web.owner(), Some(TuneOwner::Other("GUI".into())));

        gui.release();
        web.checked = None;
        web.poll();
        assert_eq!(web.owner(), None);
        web.acquire("Web").unwrap();
        assert_eq!(gui.acquire("GUI"), Err("Web".into()));
    }

    #[test]
    fn same_program_other_frontend() {
        let mut l = TuneLock::new(&cfg(54_322));
        l.acquire("TUI").unwrap();
        assert_eq!(l.acquire("Web"), Err("TUI".into()));
        assert!(l.acquire("TUI").is_ok());
    }

    #[test]
    fn address_variants_share_one_lock() {
        let a = RigctldConfig { listen_address: "127.0.0.1".into(), port: 4532, ..Default::default() };
        let b = RigctldConfig { listen_address: "0.0.0.0".into(), port: 4532, ..Default::default() };
        assert_eq!(lock_path(&a), lock_path(&b));
        assert_ne!(lock_path(&a), lock_path(&cfg(4533)));
    }
}
