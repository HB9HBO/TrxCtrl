//! HTTP and WebSocket server (axum). Forwards browser commands to the
//! thread that owns the control and pushes the published snapshots.

use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock, mpsc};
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{ConnectInfo, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use serde::Deserialize;
use tokio::sync::watch;
use trxctrl_core::audio::Direction;
use trxctrl_core::config::{RigctldConfig, Settings};

use crate::{Command, Incoming, segment, settings};

/// No message from the browser for this long = connection dead (it pings
/// every second). While it transmits, this ends PTT (spec WEB-6).
const CLIENT_TIMEOUT: Duration = Duration::from_secs(4);

const INDEX_HTML: &str = include_str!("../assets/index.html");
const APP_JS: &str = include_str!("../assets/app.js");
const SETTINGS_JS: &str = include_str!("../assets/settings.js");
const STYLE_CSS: &str = include_str!("../assets/style.css");

/// Who may transmit and change settings (spec WEB-6).
struct Auth {
    password: String,
    /// Without a password: the own network segment is trusted.
    trust_segment: bool,
    /// Counts password changes; logins with an older password expire.
    generation: u64,
}

pub(crate) struct Shared {
    state: watch::Sender<Arc<str>>,
    config: watch::Sender<Arc<str>>,
    /// Complete settings as JSON; only sent to logged-in browsers (password).
    settings: watch::Sender<Arc<str>>,
    /// Settings file, shown in the dialog.
    path: String,
    auth: RwLock<Auth>,
    commands: Mutex<mpsc::Sender<Incoming>>,
    next_client: AtomicU64,
}

impl Shared {
    pub fn new(commands: mpsc::Sender<Incoming>, password: String, trust_segment: bool, path: String) -> Shared {
        Shared {
            state: watch::channel(Arc::from("")).0,
            config: watch::channel(Arc::from("")).0,
            settings: watch::channel(Arc::from("")).0,
            path,
            auth: RwLock::new(Auth { password, trust_segment, generation: 0 }),
            commands: Mutex::new(commands),
            next_client: AtomicU64::new(1),
        }
    }

    pub fn publish_state(&self, json: String) {
        publish(&self.state, json);
    }

    pub fn publish_config(&self, json: String) {
        publish(&self.config, json);
    }

    pub fn publish_settings(&self, json: String) {
        publish(&self.settings, json);
    }

    pub fn set_auth(&self, password: &str, trust_segment: bool) {
        if let Ok(mut a) = self.auth.write() {
            if a.password != password {
                a.password = password.to_string();
                a.generation += 1;
            }
            a.trust_segment = trust_segment;
        }
    }

    /// Correct password: the generation the login is valid for.
    fn check_password(&self, given: &str) -> Option<u64> {
        let a = self.auth.read().ok()?;
        (!a.password.is_empty() && constant_time_eq(a.password.as_bytes(), given.as_bytes())).then_some(a.generation)
    }

    /// This computer always; with a password whoever logged in with the
    /// current one; without a password the own segment if trusted.
    fn allowed(&self, local: bool, segment: bool, login: Option<u64>) -> bool {
        if local {
            return true;
        }
        let Ok(a) = self.auth.read() else { return false };
        if a.password.is_empty() { a.trust_segment && segment } else { login == Some(a.generation) }
    }

    fn send(&self, client: u64, cmd: Command) {
        if let Ok(tx) = self.commands.lock() {
            let _ = tx.send(Incoming { client, cmd });
        }
    }
}

/// Only send changed snapshots, so idle browsers get no traffic.
fn publish(tx: &watch::Sender<Arc<str>>, json: String) {
    tx.send_if_modified(|cur| {
        if **cur == *json {
            false
        } else {
            *cur = Arc::from(json);
            true
        }
    });
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub(crate) async fn serve(listener: std::net::TcpListener, shared: Arc<Shared>) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let app = Router::new()
        .route("/", get(|| async { asset("text/html; charset=utf-8", INDEX_HTML) }))
        .route("/app.js", get(|| async { asset("text/javascript; charset=utf-8", APP_JS) }))
        .route("/settings.js", get(|| async { asset("text/javascript; charset=utf-8", SETTINGS_JS) }))
        .route("/style.css", get(|| async { asset("text/css; charset=utf-8", STYLE_CSS) }))
        .route("/ws", get(ws_upgrade))
        .with_state(shared);
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await
}

fn asset(mime: &'static str, body: &'static str) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache")], body)
}

async fn ws_upgrade(
    ws: WebSocketUpgrade,
    State(shared): State<Arc<Shared>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
) -> impl IntoResponse {
    ws.on_upgrade(move |socket| client(socket, shared, peer))
}

/// Messages from the browser.
#[derive(Deserialize)]
#[serde(tag = "c", rename_all = "snake_case")]
enum ClientMsg {
    Ping,
    Login { password: String },
    Freq { hz: u64 },
    Step { hz: i64 },
    Mode { mode: String },
    Band { idx: usize },
    Vfo,
    Power { w: f64 },
    Ptt { on: bool },
    Tune,
    Abort,
    Rigctld,
    Profile { id: u32 },
    Volume { dir: Dir, v: f32 },
    Mute { dir: Dir, on: bool },
    // Settings dialog (spec WEB-9), all need a login
    SettingsOpen,
    SettingsCheck { settings: Box<Settings>, profile: u32 },
    SettingsSave { settings: Box<Settings> },
    Ports,
    AudioDevices,
    Models { path: String },
    Test { rigctld: Box<RigctldConfig>, lang: String },
    RestartRigctld,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Dir {
    In,
    Out,
}

impl From<Dir> for Direction {
    fn from(d: Dir) -> Direction {
        match d {
            Dir::In => Direction::Input,
            Dir::Out => Direction::Output,
        }
    }
}

async fn client(mut socket: WebSocket, shared: Arc<Shared>, peer: SocketAddr) {
    let id = shared.next_client.fetch_add(1, Ordering::SeqCst);
    // Spec WEB-6: this computer may always transmit, others after login
    // (or from the own segment if allowed without a password).
    let local = peer.ip().to_canonical().is_loopback();
    let segment = !local && segment::same_segment(peer.ip());
    let mut login: Option<u64> = None;
    let mut authed = shared.allowed(local, segment, login);
    tracing::info!("web client {id} connected from {peer}{}", if segment { " (same segment)" } else { "" });

    let mut state = shared.state.subscribe();
    let mut config = shared.config.subscribe();
    let first = [
        auth_msg(authed, local),
        wrap("config", &config.borrow_and_update()),
        wrap("state", &state.borrow_and_update()),
    ];
    for m in first {
        if socket.send(Message::Text(m.into())).await.is_err() {
            return;
        }
    }

    // Answers of slow requests (model list, connection test) arrive here,
    // so the connection keeps being served meanwhile.
    let (reply_tx, mut reply_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let mut last_rx = tokio::time::Instant::now();
    let mut auth_check = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            Some(m) = reply_rx.recv() => {
                if socket.send(Message::Text(m.into())).await.is_err() { break; }
            }
            _ = tokio::time::sleep_until(last_rx + CLIENT_TIMEOUT) => {
                tracing::warn!("web client {id} timed out");
                break;
            }
            msg = socket.recv() => {
                last_rx = tokio::time::Instant::now();
                let text = match msg {
                    Some(Ok(Message::Text(t))) => t,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let Ok(msg) = serde_json::from_str::<ClientMsg>(&text) else {
                    tracing::debug!("web client {id}: bad message {text}");
                    continue;
                };
                if let ClientMsg::Login { password } = &msg {
                    login = shared.check_password(password);
                    authed = shared.allowed(local, segment, login);
                    if !authed {
                        tracing::warn!("web client {id} from {peer}: wrong password");
                    }
                    let reply = if authed { auth_msg(true, local) } else { auth_failed() };
                    if socket.send(Message::Text(reply.into())).await.is_err() {
                        break;
                    }
                    continue;
                }
                if is_dialog(&msg) {
                    if !authed {
                        let _ = reply_tx.send(r#"{"t":"need_login","d":null}"#.into());
                    } else {
                        dialog(msg, &shared, &reply_tx, id);
                    }
                    continue;
                }
                if let Some(cmd) = command(msg, authed) {
                    shared.send(id, cmd);
                }
            }
            r = state.changed() => {
                if r.is_err() { break; }
                let m = wrap("state", &state.borrow_and_update());
                if socket.send(Message::Text(m.into())).await.is_err() { break; }
            }
            _ = auth_check.tick() => {
                // Password or trust setting changed meanwhile?
                let now = shared.allowed(local, segment, login);
                if now != authed {
                    authed = now;
                    if socket.send(Message::Text(auth_msg(authed, local).into())).await.is_err() { break; }
                }
            }
            r = config.changed() => {
                if r.is_err() { break; }
                let m = wrap("config", &config.borrow_and_update());
                if socket.send(Message::Text(m.into())).await.is_err() { break; }
            }
        }
    }
    tracing::info!("web client {id} disconnected");
    shared.send(id, Command::Disconnected);
}

fn is_dialog(m: &ClientMsg) -> bool {
    matches!(
        m,
        ClientMsg::SettingsOpen
            | ClientMsg::SettingsCheck { .. }
            | ClientMsg::SettingsSave { .. }
            | ClientMsg::Ports
            | ClientMsg::AudioDevices
            | ClientMsg::Models { .. }
            | ClientMsg::Test { .. }
            | ClientMsg::RestartRigctld
    )
}

/// Requests of the settings dialog of a logged-in browser.
fn dialog(msg: ClientMsg, shared: &Shared, reply: &tokio::sync::mpsc::UnboundedSender<String>, id: u64) {
    let slow = |f: Box<dyn FnOnce() -> String + Send>| {
        let reply = reply.clone();
        tokio::task::spawn_blocking(move || {
            let _ = reply.send(f());
        });
    };
    match msg {
        ClientMsg::SettingsOpen => {
            let current = shared.settings.borrow().clone();
            let mut d = settings::static_lists(&shared.path);
            d["settings"] = serde_json::from_str(&current).unwrap_or(serde_json::Value::Null);
            let _ = reply.send(format!("{{\"t\":\"settings\",\"d\":{d}}}"));
        }
        ClientMsg::SettingsCheck { settings, profile } => {
            slow(Box::new(move || wrap("settings_check", &settings::check(&settings, profile))));
        }
        ClientMsg::SettingsSave { settings } => shared.send(id, Command::SaveSettings(settings)),
        ClientMsg::RestartRigctld => shared.send(id, Command::RestartRigctld),
        ClientMsg::Ports => slow(Box::new(settings::ports)),
        ClientMsg::AudioDevices => slow(Box::new(settings::audio_devices)),
        ClientMsg::Models { path } => slow(Box::new(move || settings::models(&path))),
        ClientMsg::Test { rigctld, lang } => slow(Box::new(move || settings::test(&rigctld, &lang))),
        _ => {}
    }
}

/// Map a browser message to a command; transmitting and settings need a
/// login (spec WEB-6). Switching the transmitter off is always allowed.
fn command(msg: ClientMsg, authed: bool) -> Option<Command> {
    Some(match msg {
        ClientMsg::Ping | ClientMsg::Login { .. } => return None,
        ClientMsg::Freq { hz } => Command::Freq(hz),
        ClientMsg::Step { hz } => Command::Step(hz),
        ClientMsg::Mode { mode } => Command::Mode(mode),
        ClientMsg::Band { idx } => Command::Band(idx),
        ClientMsg::Vfo => Command::Vfo,
        ClientMsg::Power { w } => Command::Power(w),
        ClientMsg::Ptt { on: false } => Command::Ptt(false),
        ClientMsg::Ptt { on: true } if authed => Command::Ptt(true),
        ClientMsg::Tune if authed => Command::Tune,
        ClientMsg::Tune => Command::TuneStop,
        ClientMsg::Abort => Command::Abort,
        ClientMsg::Rigctld => Command::Rigctld,
        ClientMsg::Profile { id } => Command::Profile(id),
        ClientMsg::Volume { dir, v } => Command::Volume(dir.into(), v),
        ClientMsg::Mute { dir, on } => Command::Mute(dir.into(), on),
        _ => return None,
    })
}

fn wrap(kind: &str, json: &str) -> String {
    let body = if json.is_empty() { "null" } else { json };
    format!("{{\"t\":\"{kind}\",\"d\":{body}}}")
}

fn auth_msg(ok: bool, local: bool) -> String {
    format!("{{\"t\":\"auth\",\"d\":{{\"ok\":{ok},\"local\":{local}}}}}")
}

fn auth_failed() -> String {
    "{\"t\":\"auth\",\"d\":{\"ok\":false,\"failed\":true}}".into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transmit_needs_login() {
        let ptt = |authed| command(ClientMsg::Ptt { on: true }, authed);
        assert!(matches!(ptt(true), Some(Command::Ptt(true))));
        assert!(ptt(false).is_none());
        assert!(matches!(command(ClientMsg::Ptt { on: false }, false), Some(Command::Ptt(false))));
        assert!(matches!(command(ClientMsg::Tune, false), Some(Command::TuneStop)));
        assert!(matches!(command(ClientMsg::Abort, false), Some(Command::Abort)));
        assert!(is_dialog(&ClientMsg::RestartRigctld));
    }

    #[test]
    fn parse_messages() {
        let m: ClientMsg = serde_json::from_str(r#"{"c":"volume","dir":"out","v":0.5}"#).unwrap();
        assert!(matches!(command(m, false), Some(Command::Volume(Direction::Output, v)) if v == 0.5));
        let m: ClientMsg = serde_json::from_str(r#"{"c":"step","hz":-100}"#).unwrap();
        assert!(matches!(command(m, false), Some(Command::Step(-100))));
    }

    #[test]
    fn password() {
        let (tx, _rx) = mpsc::channel();
        let s = Shared::new(tx, String::new(), false, String::new());
        assert!(s.check_password("").is_none(), "empty password never matches");
        assert!(s.allowed(true, false, None), "this computer");
        assert!(!s.allowed(false, true, None), "segment not trusted");
        s.set_auth("", true);
        assert!(s.allowed(false, true, None), "trusted segment without password");
        assert!(!s.allowed(false, false, None), "other networks");

        s.set_auth("abc", true);
        assert!(!s.allowed(false, true, None), "a password applies to the segment too");
        let login = s.check_password("abc");
        assert!(login.is_some() && s.check_password("abd").is_none());
        assert!(s.allowed(false, false, login));
        s.set_auth("neu", true);
        assert!(!s.allowed(false, false, login), "login expires with a new password");
        s.set_auth("", true);
        assert!(s.allowed(false, true, None), "password removed: segment trusted again");
    }
}
