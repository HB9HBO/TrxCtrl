//! Integration test against a real rigctld with the Hamlib dummy rig (`-m 1`).
//! Skipped if rigctld is not installed.

use std::time::Duration;

use trxctrl_core::config::Profile;
use trxctrl_core::daemon;
use trxctrl_core::hamlib;
use trxctrl_core::{Mode, StationHandle, StationStatus};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

async fn wait_for<F: Fn(&StationStatus) -> bool>(h: &StationHandle, f: F) -> StationStatus {
    let mut rx = h.status();
    let ok = tokio::time::timeout(Duration::from_secs(15), rx.wait_for(|s| f(s))).await.is_ok();
    let s = rx.borrow().clone();
    assert!(ok, "timeout, last status: {s:?}");
    s
}

/// Kills the test's rigctld even if an assertion fails.
struct Cleanup(u16);

impl Drop for Cleanup {
    fn drop(&mut self) {
        kill_rigctld_on_port(self.0);
    }
}

fn dummy_profile(id: u32) -> Profile {
    let mut p = Profile::new(id, "Dummy");
    p.rigctld.model = 1;
    p.rigctld.port = free_port();
    p.rigctld.poll_interval_ms = 100;
    p
}

#[tokio::test]
async fn start_control_and_stop() {
    if hamlib::find_rigctld("").is_none() {
        eprintln!("rigctld not installed, skipping");
        return;
    }
    let profile = dummy_profile(9001);
    let port = profile.rigctld.port;
    let _cleanup = Cleanup(port);
    let h = StationHandle::spawn(profile);

    h.start().await;
    let s = wait_for(&h, |s| matches!(s, StationStatus::Running { .. } | StationStatus::Error(_))).await;
    assert_eq!(s, StationStatus::Running { external: false });

    h.set_freq(14_074_000).await.unwrap();
    h.set_mode(Mode::PktUsb).await.unwrap();
    let rig = h.rig_state();
    let st = rig.borrow().clone();
    assert_eq!(st.freq, Some(14_074_000));
    assert_eq!(st.mode, Some(Mode::PktUsb));
    assert!(st.caps.can_read("SWR"));

    // Mouse wheel burst: only the result matters.
    for i in 0..50 {
        h.command_nowait(trxctrl_core::rig::RigCommand::SetFreq(7_074_000 + i * 10));
    }
    let mut rig2 = h.rig_state();
    tokio::time::timeout(Duration::from_secs(5), rig2.wait_for(|s| s.freq == Some(7_074_490)))
        .await
        .expect("frequency after burst")
        .unwrap();

    // VFO switch and tuner start (as used by the GUI).
    h.command_nowait(trxctrl_core::rig::RigCommand::SetVfo("VFOB".into()));
    tokio::time::timeout(Duration::from_secs(5), rig2.wait_for(|s| s.vfo.as_deref() == Some("VFOB")))
        .await
        .expect("VFO B selected")
        .unwrap();
    h.command_nowait(trxctrl_core::rig::RigCommand::SetVfo("VFOA".into()));
    tokio::time::timeout(Duration::from_secs(5), rig2.wait_for(|s| s.vfo.as_deref() == Some("VFOA")))
        .await
        .expect("VFO A selected")
        .unwrap();
    h.command_nowait(trxctrl_core::rig::RigCommand::VfoOp("TUNE".into()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(rig2.borrow().last_error, None);

    // PTT and safety: shutdown switches PTT off.
    h.set_ptt(true).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), rig2.wait_for(|s| s.ptt)).await.unwrap().unwrap();

    h.shutdown(true).await;
    assert_eq!(*h.status().borrow(), StationStatus::Stopped);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!daemon::port_open("127.0.0.1", port, Duration::from_millis(300)).await);
}

#[tokio::test]
async fn attach_to_running_rigctld_and_leave_it_running() {
    if hamlib::find_rigctld("").is_none() {
        eprintln!("rigctld not installed, skipping");
        return;
    }
    let profile = dummy_profile(9002);
    let port = profile.rigctld.port;
    let _cleanup = Cleanup(port);

    // First station starts rigctld and leaves it running on exit.
    let a = StationHandle::spawn(profile.clone());
    a.start().await;
    wait_for(&a, |s| matches!(s, StationStatus::Running { .. })).await;
    a.shutdown(false).await;
    assert!(daemon::probe("127.0.0.1", port, Duration::from_secs(1)).await);

    // Second station attaches as external and must not stop it.
    let b = StationHandle::spawn(profile.clone());
    b.start().await;
    let s = wait_for(&b, |s| matches!(s, StationStatus::Running { .. } | StationStatus::Error(_))).await;
    assert_eq!(s, StationStatus::Running { external: true });
    b.stop().await;
    wait_for(&b, |s| *s == StationStatus::Stopped).await;
    assert!(daemon::probe("127.0.0.1", port, Duration::from_secs(1)).await);
}

/// Test cleanup: kill the rigctld started by this test (matched by its unique port).
fn kill_rigctld_on_port(port: u16) {
    let pattern = format!("rigctld .*-t {port}( |$)");
    let out = std::process::Command::new("pgrep").args(["-f", &pattern]).output();
    if let Ok(out) = out {
        for pid in String::from_utf8_lossy(&out.stdout).split_whitespace() {
            let _ = std::process::Command::new("kill").arg(pid).status();
        }
    }
}
