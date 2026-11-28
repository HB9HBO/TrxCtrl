//! Settings dialog in the browser: the same settings as the GUI dialog.
//! The browser edits a copy of [`Settings`]; checks, lists and the
//! connection test run here, saving runs on the thread that owns the control.

use std::time::Duration;

use serde_json::{Value, json};
use trxctrl_core::audio::{self, Direction};
use trxctrl_core::bands::{self, IaruRegion};
use trxctrl_core::config::{Profile, RigctldConfig, Settings};
use trxctrl_core::i18n::I18n;
use trxctrl_core::{daemon, hamlib, serial};

/// Texts are in the language chosen in the draft, like in the GUI dialog.
pub fn check(s: &Settings, profile: u32) -> String {
    let i = I18n::new(&s.general.language);
    let issues: Vec<Value> =
        s.validate().iter().map(|x| json!({"text": x.text(&i), "blocking": x.is_blocking()})).collect();
    let cmdline = s.profile(profile).map(|p| {
        let exe =
            hamlib::find_rigctld(&p.rigctld.path).map(|p| p.display().to_string()).unwrap_or_else(|| "rigctld".into());
        daemon::command_line_preview(&exe, &p.rigctld)
    });
    json!({"issues": issues, "cmdline": cmdline}).to_string()
}

/// Everything the dialog needs besides the settings themselves.
pub fn static_lists(path: &str) -> Value {
    let languages: Vec<Value> =
        I18n::available().into_iter().map(|l| json!({"code": l.code, "name": l.name})).collect();
    let regions: Vec<Value> =
        IaruRegion::ALL.iter().map(|r| json!({"n": r.number(), "bands": bands::default_bands_for(*r)})).collect();
    json!({
        "file": path,
        "languages": languages,
        "regions": regions,
        "profileTemplate": Profile::new(0, ""),
    })
}

pub fn ports() -> String {
    let list: Vec<Value> = serial::list_ports()
        .iter()
        .map(|p| {
            json!({
                "path": p.path,
                "label": p.description(),
                "short": p.short_description(),
                "hint": p.hint.is_some(),
                "alt": [&p.dev_path, p.by_id.as_deref().unwrap_or(""), p.by_path.as_deref().unwrap_or("")],
                "hub": p.by_path.as_deref().and_then(audio::usb_hub),
            })
        })
        .collect();
    json!({"t": "ports", "d": list}).to_string()
}

pub fn audio_devices() -> String {
    let d = match audio::list_devices() {
        Ok(list) => {
            let list: Vec<Value> = list
                .iter()
                .map(|d| {
                    json!({
                        "name": d.name,
                        "label": d.label(),
                        "dir": if d.direction == Direction::Input { "in" } else { "out" },
                        "hub": d.bus_path.as_deref().and_then(audio::usb_hub),
                    })
                })
                .collect();
            json!({"ok": list})
        }
        Err(e) => json!({"err": e}),
    };
    json!({"t": "audio_devices", "d": d}).to_string()
}

pub fn models(path: &str) -> String {
    let d = match hamlib::find_rigctld(path) {
        None => json!({"path": path, "found": false, "models": []}),
        Some(exe) => {
            let version = hamlib::version(&exe).ok();
            let models: Vec<Value> = hamlib::list_models(&exe)
                .unwrap_or_default()
                .iter()
                .map(|m| json!({"id": m.id, "mfg": m.manufacturer, "model": m.model}))
                .collect();
            json!({"path": path, "found": true, "version": version, "models": models})
        }
    };
    json!({"t": "models", "d": d}).to_string()
}

pub fn test(cfg: &RigctldConfig, lang: &str) -> String {
    let i = I18n::new(lang);
    let d = match daemon::test_connection(cfg, Duration::from_secs(10)) {
        Ok(hz) => json!({"ok": true, "text": i.tf("test-ok", &[("freq", &trxctrl_core::freq::format_freq(hz))])}),
        Err(e) => json!({"ok": false, "text": i.tf("test-failed", &[("error", &e)])}),
    };
    json!({"t": "test", "d": d}).to_string()
}
