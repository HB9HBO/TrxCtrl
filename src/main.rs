//! TrxCtrl – control panel for rigctld and transceiver audio.
//!
//! Without a subcommand the GUI starts (spec S-2), or the TUI when there is
//! no display. `--web` starts the web interface (alone or with `--tui`).
//! Built without the feature "gui" (headless package), the TUI takes the
//! place of the GUI.
//! The subcommands are a command line interface on top of `trxctrl-core`.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use clap::{Args, Parser, Subcommand};

use trxctrl_core::config::{Handshake, OnExit, Parity, PttType, Settings};
use trxctrl_core::freq::{format_freq, parse_freq};
use trxctrl_core::rig::RigConnection;
use trxctrl_core::station::Indicator;
use trxctrl_core::{Mode, Profile, StationHandle, StationStatus, bands, daemon, hamlib, serial};

#[derive(Parser)]
#[command(name = "trxctrl", version, about = "Control panel for rigctld (Hamlib) and transceiver audio")]
struct Cli {
    /// Alternative settings file
    #[arg(long, global = true, value_name = "PATH")]
    config: Option<PathBuf>,
    /// Profile to use (name or id); default: last active profile
    #[arg(long, short, global = true, value_name = "NAME")]
    profile: Option<String>,
    /// Force the graphical interface
    #[arg(long, conflicts_with = "tui")]
    gui: bool,
    /// Force the terminal interface
    #[arg(long)]
    tui: bool,
    /// Start the web interface; alone it runs without GUI/TUI until Ctrl+C
    #[arg(long, conflicts_with = "gui")]
    web: bool,
    /// Port of the web interface for this start (implies --web)
    #[arg(long, value_name = "PORT", conflicts_with = "gui")]
    web_port: Option<u16>,
    /// Web interface reachable from the network for this start (implies --web)
    #[arg(long, conflicts_with = "gui")]
    web_all: bool,
    #[command(subcommand)]
    cmd: Option<Cmd>,
}

#[derive(Subcommand)]
enum Cmd {
    /// List serial ports with USB details
    Ports,
    /// List rig models supported by the installed Hamlib
    Models {
        /// Filter, e.g. "yaesu ftdx"
        filter: Vec<String>,
    },
    /// Show or change global settings
    Config {
        #[command(subcommand)]
        cmd: Option<ConfigCmd>,
    },
    /// Manage device profiles
    Profile {
        #[command(subcommand)]
        cmd: ProfileCmd,
    },
    /// Print the rigctld command line of the profile
    Cmdline,
    /// Start rigctld (or attach to a running one) and show the rig status live
    Run,
    /// Show the rig status once (rigctld must be running)
    Status,
    /// Set the frequency, e.g. 14074000, 14.074, 7074k
    Freq { value: String },
    /// Set the mode: USB, LSB, USB-Data, LSB-Data, CW, AM, FM, …
    Mode { value: String },
    /// Switch to a band using its last setting, e.g. 20m
    Band { name: String },
}

#[derive(Subcommand)]
enum ConfigCmd {
    /// Show the settings
    Show,
    /// Change global settings
    Set {
        #[arg(long)]
        callsign: Option<String>,
        /// en | de
        #[arg(long)]
        language: Option<String>,
        /// stop | keep | ask
        #[arg(long)]
        on_exit: Option<String>,
        /// Start the web interface together with GUI/TUI
        #[arg(long)]
        web: Option<bool>,
        /// Web interface only reachable from this computer
        #[arg(long)]
        web_local_only: Option<bool>,
        /// Port of the web interface
        #[arg(long)]
        web_port: Option<u16>,
        /// Password for transmitting and settings from the network; "" = none
        #[arg(long)]
        web_password: Option<String>,
        /// Without a password: the own network segment may transmit and change settings
        #[arg(long)]
        web_trust_lan: Option<bool>,
    },
}

#[derive(Subcommand)]
enum ProfileCmd {
    /// List profiles
    List,
    /// Show the selected profile
    Show,
    /// Add a profile
    Add {
        name: String,
        #[command(flatten)]
        opts: RigOpts,
    },
    /// Change the selected profile (--profile or active)
    Set {
        #[command(flatten)]
        opts: RigOpts,
    },
    /// Make a profile the active one
    Use { name: String },
    /// Copy a profile
    Duplicate { name: String, new_name: String },
    /// Rename a profile
    Rename { name: String, new_name: String },
    /// Delete a profile
    Delete { name: String },
}

#[derive(Args, Default)]
struct RigOpts {
    /// Hamlib rig model number (see `trxctrl models`)
    #[arg(long)]
    model: Option<u32>,
    /// Serial device; a port name like ttyUSB2 is replaced by its stable path
    #[arg(long)]
    device: Option<String>,
    /// Baud rate; 0 = Hamlib default of the model
    #[arg(long)]
    baud: Option<u32>,
    /// Data bits; 0 = default
    #[arg(long)]
    data_bits: Option<u8>,
    /// Stop bits; 0 = default
    #[arg(long)]
    stop_bits: Option<u8>,
    /// none | even | odd | default
    #[arg(long)]
    parity: Option<String>,
    /// none | hardware | software | default
    #[arg(long)]
    handshake: Option<String>,
    /// RIG | DTR | RTS | NONE
    #[arg(long)]
    ptt: Option<String>,
    /// PTT device for DTR/RTS
    #[arg(long)]
    ptt_device: Option<String>,
    /// rigctld listen address
    #[arg(long)]
    address: Option<String>,
    /// rigctld TCP port
    #[arg(long)]
    port: Option<u16>,
    /// Path to rigctld; "" = search PATH
    #[arg(long)]
    rigctld: Option<String>,
    /// Poll interval in ms
    #[arg(long)]
    poll_ms: Option<u64>,
    /// Number of -v flags for rigctld (0–5)
    #[arg(long)]
    verbosity: Option<u8>,
    /// Additional -C parameters (key=value,…)
    #[arg(long)]
    extra_conf: Option<String>,
    /// Start rigctld automatically
    #[arg(long)]
    autostart: Option<bool>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let web = (cli.web || cli.web_port.is_some() || cli.web_all)
        .then_some(trxctrl_web::WebOptions { port: cli.web_port, all: cli.web_all });
    if cli.web_port == Some(0) {
        bail!("--web-port: 1–65535");
    }
    if cli.gui && !cfg!(feature = "gui") {
        bail!("this build of TrxCtrl has no graphical interface (headless package): use --tui or --web");
    }
    let headless_web = cli.cmd.is_none() && web.is_some() && !cli.tui;
    let tui = cli.cmd.is_none() && !headless_web && (cli.tui || (!cli.gui && !display_available()));
    init_logging(tui);
    let path = match &cli.config {
        Some(p) => p.clone(),
        None => Settings::default_path()?,
    };

    match cli.cmd {
        None => {
            let settings = Settings::load(&path)?;
            if headless_web {
                let opts = web.unwrap_or_default();
                return trxctrl_web::run_headless(path, settings, cli.profile, opts).map_err(|e| anyhow!("web: {e}"));
            }
            if tui {
                return trxctrl_tui::run(path, settings, cli.profile, web).map_err(|e| anyhow!("TUI: {e}"));
            }
            run_gui(path, settings, cli.profile)
        }
        Some(Cmd::Ports) => cmd_ports(&path),
        Some(Cmd::Models { filter }) => cmd_models(&path, &filter.join(" ")),
        Some(Cmd::Config { cmd }) => cmd_config(&path, cmd.unwrap_or(ConfigCmd::Show)),
        Some(Cmd::Profile { cmd }) => cmd_profile(&path, cli.profile.as_deref(), cmd),
        Some(Cmd::Cmdline) => {
            let s = load_required(&path)?;
            let p = select_profile(&s, cli.profile.as_deref())?;
            let exe = hamlib::find_rigctld(&p.rigctld.path)
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "rigctld".into());
            println!("{}", daemon::command_line_preview(&exe, &p.rigctld));
            Ok(())
        }
        Some(Cmd::Run) => runtime()?.block_on(cmd_run(path, cli.profile)),
        Some(Cmd::Status) => runtime()?.block_on(cmd_status(&path, cli.profile.as_deref())),
        Some(Cmd::Freq { value }) => {
            let hz = parse_freq(&value).ok_or_else(|| anyhow!("invalid frequency '{value}'"))?;
            runtime()?.block_on(oneshot(&path, cli.profile.as_deref(), |mut c| async move {
                c.set_freq(hz).await?;
                println!("{} Hz", format_freq(c.get_freq().await?));
                Ok(())
            }))
        }
        Some(Cmd::Mode { value }) => {
            let mode = Mode::parse_user(&value).ok_or_else(|| anyhow!("unknown mode '{value}'"))?;
            runtime()?.block_on(oneshot(&path, cli.profile.as_deref(), |mut c| async move {
                c.set_mode(&mode).await?;
                println!("{}", c.get_mode().await?.0);
                Ok(())
            }))
        }
        Some(Cmd::Band { name }) => runtime()?.block_on(cmd_band(&path, cli.profile.as_deref(), &name)),
    }
}

/// Diagnostics go to stderr; in the TUI to a file, so they do not
/// disturb the screen (`~/.local/share/TrxCtrl/logs/trxctrl.log`).
fn init_logging(tui: bool) {
    let filter = || tracing_subscriber::EnvFilter::try_from_env("TRXCTRL_LOG").unwrap_or_else(|_| "warn".into());
    let file = tui
        .then(|| {
            let dir = trxctrl_core::paths::log_dir()?;
            std::fs::create_dir_all(&dir).ok()?;
            std::fs::OpenOptions::new().create(true).append(true).open(dir.join("trxctrl.log")).ok()
        })
        .flatten();
    match file {
        Some(f) => tracing_subscriber::fmt()
            .with_env_filter(filter())
            .with_ansi(false)
            .with_writer(std::sync::Mutex::new(f))
            .init(),
        None if tui => tracing_subscriber::fmt().with_env_filter("off").init(),
        None => tracing_subscriber::fmt().with_env_filter(filter()).with_writer(std::io::stderr).init(),
    }
}

#[cfg(feature = "gui")]
fn run_gui(path: PathBuf, settings: Option<Settings>, profile: Option<String>) -> Result<()> {
    trxctrl_gui::run(path, settings, profile).map_err(|e| anyhow!("GUI: {e}"))
}

#[cfg(not(feature = "gui"))]
fn run_gui(_: PathBuf, _: Option<Settings>, _: Option<String>) -> Result<()> {
    unreachable!("without the GUI the TUI starts")
}

/// Spec S-2: on Linux a display needs DISPLAY or WAYLAND_DISPLAY.
/// Without the GUI built in, there is never one to use.
fn display_available() -> bool {
    if !cfg!(feature = "gui") {
        false
    } else if cfg!(target_os = "linux") {
        ["DISPLAY", "WAYLAND_DISPLAY"].iter().any(|v| std::env::var_os(v).is_some_and(|x| !x.is_empty()))
    } else {
        true
    }
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_multi_thread().enable_all().build()?)
}

fn load_required(path: &std::path::Path) -> Result<Settings> {
    Settings::load(path)?.ok_or_else(|| {
        anyhow!("no configuration at {} – create a profile first: trxctrl profile add <name> …", path.display())
    })
}

fn load_or_default(path: &std::path::Path) -> Result<Settings> {
    Ok(Settings::load(path)?.unwrap_or_default())
}

fn select_profile<'a>(s: &'a Settings, name: Option<&str>) -> Result<&'a Profile> {
    match name {
        Some(n) => s.find_profile(n).ok_or_else(|| anyhow!("unknown profile '{n}'")),
        None => Ok(s.active_profile()),
    }
}

fn save(s: &Settings, path: &std::path::Path) -> Result<()> {
    for issue in s.validate() {
        eprintln!("warning: {issue}");
    }
    s.save(path)?;
    println!("saved {}", path.display());
    Ok(())
}

// ---------------------------------------------------------------------------

fn cmd_ports(path: &std::path::Path) -> Result<()> {
    let ports = serial::list_ports();
    if ports.is_empty() {
        println!("no serial ports found");
        return Ok(());
    }
    let configured: Vec<(String, String)> = Settings::load(path)
        .ok()
        .flatten()
        .map(|s| s.profiles().iter().map(|p| (p.name.clone(), p.rigctld.rig_device.clone())).collect())
        .unwrap_or_default();
    for p in &ports {
        println!("{}", p.description());
        println!("    {}", p.path);
        for (name, dev) in &configured {
            if p.matches(dev) {
                println!("    → used by profile '{name}'");
            }
        }
    }
    Ok(())
}

fn cmd_models(path: &std::path::Path, filter: &str) -> Result<()> {
    let s = load_or_default(path)?;
    let exe = hamlib::find_rigctld(&s.active_profile().rigctld.path).ok_or(hamlib::HamlibError::NotFound)?;
    let models = hamlib::list_models(&exe)?;
    let mut n = 0;
    for m in models.iter().filter(|m| m.matches(filter)) {
        println!("{:>6}  {:<22} {:<24} {}", m.id, m.manufacturer, m.model, m.status);
        n += 1;
    }
    if n == 0 {
        println!("no model matches '{filter}'");
    }
    Ok(())
}

fn cmd_config(path: &std::path::Path, cmd: ConfigCmd) -> Result<()> {
    match cmd {
        ConfigCmd::Show => {
            println!("file: {}", path.display());
            let Some(s) = Settings::load(path)? else {
                println!("(not created yet)");
                return Ok(());
            };
            let g = &s.general;
            println!("callsign: {}", if g.callsign.is_empty() { "-" } else { &g.callsign });
            println!("language: {}", g.language);
            println!("on exit:  {}", g.on_exit);
            let w = &s.web;
            println!(
                "web:      {} on {}:{}{}, password {}",
                if w.enabled { "with GUI/TUI" } else { "only with --web" },
                w.listen_address(),
                w.port,
                if w.local_only { " (local only)" } else { "" },
                match (w.password.is_empty(), w.trust_segment) {
                    (false, _) => "set (needed from the network)",
                    (true, true) => "not set (own network segment may transmit)",
                    (true, false) => "not set (no transmitting from the network)",
                },
            );
            println!("profiles:");
            for p in s.profiles() {
                let mark = if p.id == s.active_profile().id { "*" } else { " " };
                println!("  {mark} {} (id {})", p.name, p.id);
            }
            for issue in s.validate() {
                println!("warning: {issue}");
            }
            Ok(())
        }
        ConfigCmd::Set { callsign, language, on_exit, web, web_local_only, web_port, web_password, web_trust_lan } => {
            let mut s = load_or_default(path)?;
            if let Some(c) = callsign {
                s.general.callsign = c.trim().to_ascii_uppercase();
            }
            if let Some(l) = language {
                let langs = trxctrl_core::i18n::I18n::available();
                let l = l.trim().to_ascii_lowercase();
                if !langs.iter().any(|x| x.code == l) {
                    let codes: Vec<_> = langs.iter().map(|x| x.code.as_str()).collect();
                    bail!("language: {}", codes.join(" | "));
                }
                s.general.language = l;
            }
            if let Some(o) = on_exit {
                s.general.on_exit = OnExit::from_ini(&o).ok_or_else(|| anyhow!("on-exit: stop | keep | ask"))?;
            }
            if let Some(v) = web {
                s.web.enabled = v;
            }
            if let Some(v) = web_local_only {
                s.web.local_only = v;
            }
            if let Some(v) = web_port {
                if v == 0 {
                    bail!("web-port: 1–65535");
                }
                s.web.port = v;
            }
            if let Some(v) = web_password {
                s.web.password = v.trim().to_string();
            }
            if let Some(v) = web_trust_lan {
                s.web.trust_segment = v;
            }
            save(&s, path)
        }
    }
}

fn cmd_profile(path: &std::path::Path, selected: Option<&str>, cmd: ProfileCmd) -> Result<()> {
    let id_of = |s: &Settings, name: &str| -> Result<u32> {
        Ok(s.find_profile(name).ok_or_else(|| anyhow!("unknown profile '{name}'"))?.id)
    };
    match cmd {
        ProfileCmd::List => {
            let s = load_or_default(path)?;
            for p in s.profiles() {
                let mark = if p.id == s.active_profile().id { "*" } else { " " };
                let r = &p.rigctld;
                println!(
                    "{mark} {:<16} model {:<5} {}:{}  {}",
                    p.name,
                    r.model,
                    r.listen_address,
                    r.port,
                    if r.rig_device.is_empty() { "-" } else { &r.rig_device }
                );
            }
            Ok(())
        }
        ProfileCmd::Show => {
            let s = load_or_default(path)?;
            print_profile(select_profile(&s, selected)?);
            Ok(())
        }
        ProfileCmd::Add { name, opts } => {
            let mut s = Settings::load(path)?;
            let first = s.is_none();
            let s = s.get_or_insert_with(Settings::default);
            let id = if first {
                // First start: rename the built-in default profile.
                let id = s.active_profile().id;
                s.rename_profile(id, &name)?;
                id
            } else {
                s.add_profile(&name)?
            };
            if !first {
                // Avoid a port conflict with existing profiles.
                let used: Vec<u16> = s.profiles().iter().filter(|p| p.id != id).map(|p| p.rigctld.port).collect();
                let p = s.profile_mut(id).unwrap();
                while used.contains(&p.rigctld.port) {
                    p.rigctld.port += 1;
                }
            }
            apply_opts(s.profile_mut(id).unwrap(), opts)?;
            s.set_active(id)?;
            print_profile(s.profile(id).unwrap());
            save(s, path)
        }
        ProfileCmd::Set { opts } => {
            let mut s = load_required(path)?;
            let id = select_profile(&s, selected)?.id;
            apply_opts(s.profile_mut(id).unwrap(), opts)?;
            print_profile(s.profile(id).unwrap());
            save(&s, path)
        }
        ProfileCmd::Use { name } => {
            let mut s = load_required(path)?;
            let id = id_of(&s, &name)?;
            s.set_active(id)?;
            save(&s, path)
        }
        ProfileCmd::Duplicate { name, new_name } => {
            let mut s = load_required(path)?;
            let id = id_of(&s, &name)?;
            let new = s.duplicate_profile(id, &new_name)?;
            println!("created profile '{new_name}' (id {new}); remember to change its port if both run at once");
            save(&s, path)
        }
        ProfileCmd::Rename { name, new_name } => {
            let mut s = load_required(path)?;
            let id = id_of(&s, &name)?;
            s.rename_profile(id, &new_name)?;
            save(&s, path)
        }
        ProfileCmd::Delete { name } => {
            let mut s = load_required(path)?;
            let id = id_of(&s, &name)?;
            if !confirm(&format!("Delete profile '{name}'?"))? {
                return Ok(());
            }
            s.delete_profile(id)?;
            save(&s, path)
        }
    }
}

fn apply_opts(p: &mut Profile, o: RigOpts) -> Result<()> {
    let r = &mut p.rigctld;
    let nz = |v: u32| (v != 0).then_some(v);
    if let Some(v) = o.model {
        r.model = v;
    }
    if let Some(d) = o.device {
        r.rig_device = resolve_device(&d);
    }
    if let Some(v) = o.baud {
        r.baud_rate = nz(v);
    }
    if let Some(v) = o.data_bits {
        r.data_bits = (v != 0).then_some(v);
    }
    if let Some(v) = o.stop_bits {
        r.stop_bits = (v != 0).then_some(v);
    }
    if let Some(v) = o.parity {
        r.parity = parse_optional(&v, Parity::from_ini, "parity: none | even | odd | default")?;
    }
    if let Some(v) = o.handshake {
        r.handshake = parse_optional(&v, Handshake::from_ini, "handshake: none | hardware | software | default")?;
    }
    if let Some(v) = o.ptt {
        r.ptt_type = PttType::from_ini(&v).ok_or_else(|| anyhow!("ptt: RIG | DTR | RTS | NONE"))?;
    }
    if let Some(d) = o.ptt_device {
        r.ptt_device = if d.is_empty() { d } else { resolve_device(&d) };
    }
    if let Some(v) = o.address {
        r.listen_address = v;
    }
    if let Some(v) = o.port {
        r.port = v;
    }
    if let Some(v) = o.rigctld {
        r.path = v;
    }
    if let Some(v) = o.poll_ms {
        r.poll_interval_ms = v.max(50);
    }
    if let Some(v) = o.verbosity {
        r.verbosity = v.min(5);
    }
    if let Some(v) = o.extra_conf {
        r.extra_conf = v;
    }
    if let Some(v) = o.autostart {
        p.autostart = v;
    }
    Ok(())
}

fn parse_optional<E>(v: &str, f: fn(&str) -> Option<E>, err: &str) -> Result<Option<E>> {
    if v.eq_ignore_ascii_case("default") || v.is_empty() {
        return Ok(None);
    }
    f(v).map(Some).ok_or_else(|| anyhow!("{err}"))
}

/// `ttyUSB2` or `/dev/ttyUSB2` → stable path of that port (spec G-2).
fn resolve_device(d: &str) -> String {
    let ports = serial::list_ports();
    let found = ports
        .iter()
        .find(|p| p.name == d || p.matches(d))
        .or_else(|| ports.iter().find(|p| p.matches(&format!("/dev/{d}"))));
    match found {
        Some(p) => {
            println!("device: {}\n        stored as {}", p.description(), p.path);
            p.path.clone()
        }
        None => {
            eprintln!("warning: port '{d}' is not connected right now, stored as given");
            d.to_string()
        }
    }
}

fn print_profile(p: &Profile) {
    let r = &p.rigctld;
    let def = |v: Option<String>| v.unwrap_or_else(|| "default".into());
    println!("profile {} (id {})", p.name, p.id);
    println!("  rigctld      {}", if r.path.is_empty() { "(search PATH)" } else { &r.path });
    println!("  model        {}", r.model);
    println!("  device       {}", if r.rig_device.is_empty() { "-" } else { &r.rig_device });
    if !r.rig_device.is_empty() {
        let ports = serial::list_ports();
        match serial::find_port(&ports, &r.rig_device) {
            Some(port) => println!("               {}", port.description()),
            None => println!("               (not connected)"),
        }
    }
    println!("  baud         {}", def(r.baud_rate.map(|v| v.to_string())));
    println!(
        "  serial       data {} stop {} parity {} handshake {}",
        def(r.data_bits.map(|v| v.to_string())),
        def(r.stop_bits.map(|v| v.to_string())),
        def(r.parity.map(|v| v.to_string())),
        def(r.handshake.map(|v| v.to_string()))
    );
    println!("  ptt          {} {}", r.ptt_type, r.ptt_device);
    println!("  listen       {}:{}", r.listen_address, r.port);
    println!("  poll         {} ms, verbosity {}", r.poll_interval_ms, r.verbosity);
    if !r.extra_conf.is_empty() {
        println!("  extra conf   {}", r.extra_conf);
    }
    println!("  autostart    {}", p.autostart);
    let enabled: Vec<&str> = p.bands.iter().filter(|b| b.enabled).map(|b| b.name.as_str()).collect();
    println!("  bands        {}", enabled.join(" "));
}

fn confirm(question: &str) -> Result<bool> {
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    print!("{question} [y/N] ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(matches!(line.trim().to_ascii_lowercase().as_str(), "y" | "yes" | "j" | "ja"))
}

// ---------------------------------------------------------------------------
// Commands talking to rigctld

async fn connect(path: &std::path::Path, profile: Option<&str>) -> Result<RigConnection> {
    let s = load_required(path)?;
    let p = select_profile(&s, profile)?;
    RigConnection::connect(&p.rigctld.connect_host(), p.rigctld.port, Duration::from_secs(2)).await.with_context(|| {
        format!(
            "rigctld of profile '{}' is not running on {}:{} (start it with `trxctrl run`)",
            p.name, p.rigctld.listen_address, p.rigctld.port
        )
    })
}

async fn oneshot<F, Fut>(path: &std::path::Path, profile: Option<&str>, f: F) -> Result<()>
where
    F: FnOnce(RigConnection) -> Fut,
    Fut: std::future::Future<Output = Result<()>>,
{
    f(connect(path, profile).await?).await
}

async fn cmd_status(path: &std::path::Path, profile: Option<&str>) -> Result<()> {
    let mut c = connect(path, profile).await?;
    let freq = c.get_freq().await?;
    let (mode, pb) = c.get_mode().await?;
    let ptt = c.get_ptt().await?;
    println!("frequency  {} Hz", format_freq(freq));
    println!("mode       {mode} ({pb} Hz)");
    println!("ptt        {}", if ptt { "TX" } else { "RX" });
    if let Ok(v) = c.get_vfo().await {
        println!("vfo        {v}");
    }
    let levels = c.readable_levels().await.unwrap_or_default();
    for (name, label) in [("RFPOWER", "power set"), ("STRENGTH", "s-meter")] {
        if levels.iter().any(|l| l == name) {
            if let Ok(v) = c.get_level(name).await {
                println!("{label:<10} {}", fmt_level(name, v));
            }
        }
    }
    Ok(())
}

async fn cmd_band(path: &std::path::Path, profile: Option<&str>, name: &str) -> Result<()> {
    let mut s = load_required(path)?;
    let pid = select_profile(&s, profile)?.id;
    let mut c = connect(path, profile).await?;

    // Remember the current setting of the band we leave (spec BW-3).
    if let (Ok(f), Ok((m, _))) = (c.get_freq().await, c.get_mode().await) {
        bands::remember(&mut s.profile_mut(pid).unwrap().bands, f, &m);
    }
    let p = s.profile(pid).unwrap();
    let band =
        p.bands.iter().find(|b| b.name.eq_ignore_ascii_case(name)).ok_or_else(|| anyhow!("unknown band '{name}'"))?;
    let (f, m) = band.recall();
    c.set_freq(f).await?;
    c.set_mode(&m).await?;
    println!("{}: {} Hz {m}", band.name, format_freq(f));
    s.save(path)?;
    Ok(())
}

fn fmt_level(name: &str, v: f64) -> String {
    match name {
        "STRENGTH" => s_meter(v),
        "SWR" => format!("{v:.1}"),
        _ => format!("{:.0} %", v * 100.0),
    }
}

/// dB relative to S9 → S-units.
fn s_meter(db: f64) -> String {
    if db >= 0.0 {
        if db < 1.0 { "S9".into() } else { format!("S9+{db:.0}") }
    } else {
        format!("S{}", ((54.0 + db) / 6.0).round().clamp(0.0, 9.0) as i32)
    }
}

// ---------------------------------------------------------------------------
// Live view

async fn cmd_run(path: PathBuf, profile_name: Option<String>) -> Result<()> {
    let settings = load_required(&path)?;
    let profile = select_profile(&settings, profile_name.as_deref())?.clone();
    let on_exit = settings.general.on_exit;
    let callsign = settings.general.callsign.clone();

    println!(
        "TrxCtrl · {} · profile {} · Ctrl+C to quit",
        if callsign.is_empty() { "-" } else { &callsign },
        profile.name
    );
    let station = StationHandle::spawn(profile.clone());
    let mut log = station.subscribe_log();
    station.start().await;

    let mut status = station.status();
    let mut rig = station.rig_state();
    let mut bands_list = profile.bands.clone();
    let mut redraw = tokio::time::interval(Duration::from_millis(200));
    let tty = std::io::stdout().is_terminal();
    let mut last_line = String::new();

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            line = log.recv() => {
                if let Ok(line) = line {
                    if tty { print!("\r\x1b[2K"); }
                    println!("{line}");
                    last_line.clear();
                }
            }
            _ = redraw.tick() => {
                let st = status.borrow_and_update().clone();
                let r = rig.borrow_and_update().clone();
                if let (Some(f), Some(m)) = (r.freq, r.mode.as_ref()) {
                    bands::remember(&mut bands_list, f, m);
                }
                let line = status_line(&st, &r, &bands_list, tty);
                if line != last_line {
                    if tty { print!("\r\x1b[2K{line}"); } else { println!("{line}"); }
                    std::io::stdout().flush()?;
                    last_line = line;
                }
            }
        }
    }
    if tty {
        println!();
    }

    // Spec D-6: what happens with rigctld.
    let st = station.status().borrow().clone();
    let own = !st.is_external() && st.is_active();
    let stop = own
        && match on_exit {
            OnExit::Stop => true,
            OnExit::Keep => false,
            OnExit::Ask => tokio::task::spawn_blocking(|| confirm("Stop rigctld?")).await??,
        };
    station.shutdown(stop).await;
    while let Ok(line) = log.try_recv() {
        println!("{line}");
    }

    // Persist band memory (spec BW-4). Reload first so changes made
    // meanwhile (other commands, editor) are not overwritten.
    if bands_list != profile.bands {
        let mut settings = load_required(&path)?;
        if let Some(p) = settings.profile_mut(profile.id) {
            for src in bands_list.iter().filter(|b| b.last.is_some()) {
                if let Some(dst) = p.bands.iter_mut().find(|b| b.name == src.name) {
                    let before = profile.bands.iter().find(|b| b.name == src.name).and_then(|b| b.last.clone());
                    if src.last != before {
                        dst.last = src.last.clone();
                    }
                }
            }
            settings.save(&path)?;
        }
    }
    Ok(())
}

fn status_line(
    st: &StationStatus,
    r: &trxctrl_core::RigState,
    bands_list: &[trxctrl_core::Band],
    color: bool,
) -> String {
    let dot = match (st.indicator(), color) {
        (Indicator::Green, true) => "\x1b[32m●\x1b[0m",
        (Indicator::Yellow, true) => "\x1b[33m●\x1b[0m",
        (Indicator::Red, true) => "\x1b[31m●\x1b[0m",
        (Indicator::Grey, true) => "\x1b[90m●\x1b[0m",
        (_, false) => "*",
    };
    if !matches!(st, StationStatus::Running { .. }) {
        return format!("{dot} {st}");
    }
    let freq = r.freq.map(format_freq).unwrap_or_else(|| "--.---.---".into());
    let mode = r.mode.as_ref().map(|m| m.label().to_string()).unwrap_or_else(|| "-".into());
    let band = r
        .freq
        .and_then(|f| bands::band_index_for(bands_list, f))
        .map(|i| bands_list[i].name.clone())
        .unwrap_or_else(|| "--".into());
    let mut line = format!("{dot} {freq:>12}  {mode:<8} {band:<5} {:<5}", r.vfo.as_deref().unwrap_or("-"));
    if r.ptt {
        line.push_str(if color { "  \x1b[41;97m TX \x1b[0m" } else { "  TX" });
        if let Some(w) = r.power_watts {
            line.push_str(&format!("  PO {w:.0} W"));
        } else if let Some(p) = r.power_meter {
            line.push_str(&format!("  PO {:.0} %", p * 100.0));
        }
        if let Some(v) = r.alc {
            line.push_str(&format!("  ALC {:.0} %", v * 100.0));
        }
        if let Some(v) = r.swr {
            line.push_str(&format!("  SWR {v:.1}"));
        }
    } else {
        line.push_str("  RX");
        if let Some(v) = r.strength {
            line.push_str(&format!("  {:<6}", s_meter(v)));
        }
        if let Some(p) = r.rf_power {
            line.push_str(&format!("  PWR {:.0} %", p * 100.0));
        }
    }
    line
}
