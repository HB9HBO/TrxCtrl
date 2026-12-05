//! JSON snapshots for the browser: `config` (slow: settings, bands, texts)
//! and `state` (fast: rig, meters, audio, log).

use serde_json::{Value, json};
use trxctrl_core::Mode;
use trxctrl_core::audio::ChannelState;
use trxctrl_core::config::TUNE_TIMEOUT_MAX;
use trxctrl_core::freq::format_freq;
use trxctrl_core::control::{Control, status_text};
use trxctrl_core::i18n::I18n;
use trxctrl_core::meter::{peak_level, s_meter_fraction, s_meter_text, swr_fraction};
use trxctrl_core::station::Indicator;
use trxctrl_core::tune_lock::TuneOwner;

pub fn config(ctl: &Control, i: &I18n) -> String {
    let s = ctl.settings();
    let p = ctl.profile();
    // All texts, so the settings dialog has the same labels as the GUI (spec WEB-8).
    let strings = i.all();
    let modes: Vec<&str> = Mode::MAIN.iter().chain(Mode::EXTRA.iter()).map(|m| m.label()).collect();
    let bands: Vec<Value> = p
        .bands
        .iter()
        .map(|b| {
            // Shown on hover in the band menu, like in the GUI.
            let (f, m) = b.recall();
            json!({"name": b.name, "enabled": b.enabled, "lower": b.lower, "upper": b.upper, "start": b.start_freq,
                   "recall": format!("{} {}", format_freq(f), m)})
        })
        .collect();
    let profiles: Vec<Value> = s.profiles().iter().map(|p| json!({"id": p.id, "name": p.name})).collect();
    json!({
        "callsign": s.general.callsign,
        "lang": i.code(),
        "theme": s.ui.theme.as_ini(),
        "display": s.ui.display_color.as_ini(),
        "strings": strings,
        "modes": modes,
        // The menu separates the main modes from the others.
        "modesMain": Mode::MAIN.len(),
        "bands": bands,
        "profiles": profiles,
        "profile": p.id,
        "freqStep": s.ui.freq_step_default.max(1),
        "tune": {
            "power": p.tune.power,
            "timeout": p.tune.timeout_s,
            "restore": p.tune.restore_power,
            "maxTimeout": TUNE_TIMEOUT_MAX,
        },
        "passwordSet": !s.web.password.is_empty(),
    })
    .to_string()
}

pub fn state(ctl: &Control, i: &I18n, msg: Option<&(u64, String, bool)>) -> String {
    let st = ctl.status();
    let rig = ctl.rig();
    let running = ctl.running();
    let ind = match st.indicator() {
        Indicator::Grey => "grey",
        Indicator::Yellow => "yellow",
        Indicator::Green => "green",
        Indicator::Red => "red",
    };
    let max_w = rig.max_power_w.unwrap_or(100.0);
    let s = rig.strength.filter(|_| !rig.ptt);
    let po = rig.power_watts.or(rig.power_meter.map(|p| p * max_w));
    let meter = |f: Option<f32>, t: Option<String>| json!([f, t.unwrap_or_else(|| "--".into())]);
    let band = ctl.current_band();
    let audio = ctl.audio();
    let log: Vec<&String> = ctl.log().iter().rev().take(40).rev().collect();

    json!({
        "status": status_text(&st, i),
        "ind": ind,
        "active": st.is_active(),
        "running": running,
        "freq": rig.freq,
        "band": band,
        "oob": rig.freq.is_some() && band.is_none(),
        "mode": rig.mode.as_ref().map(|m| m.label().to_string()),
        "vfo": rig.vfo,
        "ptt": rig.ptt,
        // Anyone tunes (also another program); only the tuner may stop it.
        "tuning": ctl.tune_owner().is_some(),
        "tuneBy": ctl.tune_owner().map(|o| o.name().to_string()),
        "tuneMine": ctl.tune_owner() == Some(TuneOwner::Own(crate::WEB.into())),
        // rigctld settings changed while the own rigctld runs: offer a restart.
        "restart": st.is_active() && ctl.owns_rigctld() && ctl.rigctld_settings_changed(),
        "canTune": ctl.can_tune(),
        "power": {
            "w": rig.rf_power.map(|f| f * max_w),
            "max": max_w,
            "settable": running && rig.caps.can_set("RFPOWER"),
        },
        "meters": {
            "s": meter(s.map(s_meter_fraction), s.map(s_meter_text)),
            "po": meter(po.map(|v| (v / max_w) as f32), po.map(|v| format!("{v:.0} W"))),
            "alc": meter(rig.alc.map(|v| v as f32), rig.alc.map(|v| format!("{:.0} %", v * 100.0))),
            "swr": meter(rig.swr.map(swr_fraction), rig.swr.map(|v| format!("{v:.1}"))),
        },
        "audio": {
            "error": audio.error,
            "in": channel(&audio.input, audio.connected, i),
            "out": channel(&audio.output, audio.connected, i),
        },
        "log": log,
        "msg": msg.map(|(id, text, err)| json!({"id": id, "text": text, "err": err})),
    })
    .to_string()
}

fn channel(ch: &ChannelState, connected: bool, i: &I18n) -> Value {
    let usable = connected && ch.present && ch.volume.is_some();
    let note = if ch.device.is_empty() {
        Some(i.t("audio-not-configured").to_string())
    } else if connected && !ch.present {
        Some(i.tf("audio-missing", &[("device", &ch.device)]))
    } else {
        None
    };
    let (frac, text) = peak_level(ch.peak);
    json!({
        "usable": usable,
        "note": note,
        "volume": ch.volume.filter(|_| usable),
        "muted": ch.muted,
        "level": [if usable { frac } else { 0.0 }, if usable { text } else { "--".into() }],
    })
}
