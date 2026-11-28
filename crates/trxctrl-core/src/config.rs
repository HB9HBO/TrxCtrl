//! Settings with device profiles, stored as INI file.
//!
//! Layout (see spec chapter 4):
//!
//! ```ini
//! [General]            ; global: callsign, language, exit behaviour, active profile
//! [Profile.1]          ; profile name and autostart
//! [Profile.1.Rigctld]
//! [Profile.1.Audio]
//! [Profile.1.Tune]
//! [Profile.1.Bands]
//! [Ui]
//! [Web]              ; built-in web interface (spec chapter 12)
//! ```
//!
//! Keys that TrxCtrl does not know are preserved when saving.

use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use ini::{Ini, Properties};

use crate::bands::{self, Band, BandIssue};

// ---------------------------------------------------------------------------
// Enumerations stored as text

macro_rules! ini_enum {
    ($(#[$m:meta])* $name:ident default $def:ident { $($var:ident => $s:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name { $($var),+ }

        impl Default for $name {
            fn default() -> Self { $name::$def }
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$var),+];

            pub fn as_ini(self) -> &'static str {
                match self { $($name::$var => $s),+ }
            }

            pub fn from_ini(s: &str) -> Option<Self> {
                let s = s.trim();
                $(if s.eq_ignore_ascii_case($s) { return Some($name::$var); })+
                None
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(self.as_ini())
            }
        }

        // Stored as the same text as in the INI file (web interface).
        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(self.as_ini())
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                let s = String::deserialize(d)?;
                $name::from_ini(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid value '{s}'")))
            }
        }
    };
}

ini_enum!(
    /// What happens with a rigctld started by TrxCtrl when TrxCtrl exits.
    OnExit default Ask { Stop => "stop", Keep => "keep", Ask => "ask" }
);

ini_enum!(
    /// Serial parity.
    Parity default None { None => "none", Even => "even", Odd => "odd" }
);

ini_enum!(
    /// Serial handshake.
    Handshake default None { None => "none", Hardware => "hardware", Software => "software" }
);

ini_enum!(
    /// How PTT is keyed.
    PttType default Rig { Rig => "RIG", Dtr => "DTR", Rts => "RTS", None => "NONE" }
);

ini_enum!(
    /// Tune method.
    TuneMethod default Tuner { Tone => "tone", Tuner => "tuner" }
);

ini_enum!(
    /// Appearance of the user interface.
    ThemeMode default Dark { Dark => "dark", Light => "light", System => "system" }
);

ini_enum!(
    /// Colour of the frequency display.
    DisplayColor default Blue { Blue => "blue", Amber => "amber", Green => "green", Red => "red" }
);

impl Parity {
    /// Value for the Hamlib `serial_parity` config parameter.
    pub fn hamlib(self) -> &'static str {
        match self {
            Parity::None => "None",
            Parity::Even => "Even",
            Parity::Odd => "Odd",
        }
    }
}

impl Handshake {
    /// Value for the Hamlib `serial_handshake` config parameter.
    pub fn hamlib(self) -> &'static str {
        match self {
            Handshake::None => "None",
            Handshake::Hardware => "Hardware",
            Handshake::Software => "XONXOFF",
        }
    }
}

// ---------------------------------------------------------------------------
// Configuration structures

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct General {
    pub callsign: String,
    /// Language code, e.g. `en`, `de` (see [`crate::i18n`]).
    pub language: String,
    pub on_exit: OnExit,
    pub active_profile: u32,
}

impl Default for General {
    fn default() -> Self {
        General {
            callsign: String::new(),
            language: crate::i18n::DEFAULT_LANGUAGE.to_string(),
            on_exit: OnExit::Ask,
            active_profile: 1,
        }
    }
}

/// Parameters for starting rigctld.
///
/// Serial parameters set to `None` are not passed, so Hamlib uses the
/// default of the selected rig model.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RigctldConfig {
    /// Path to rigctld; empty = search in `PATH`.
    pub path: String,
    /// Hamlib rig model number (1 = Dummy).
    pub model: u32,
    /// Serial device; stable path preferred (`/dev/serial/by-id/…`).
    pub rig_device: String,
    pub baud_rate: Option<u32>,
    pub data_bits: Option<u8>,
    pub stop_bits: Option<u8>,
    pub parity: Option<Parity>,
    pub handshake: Option<Handshake>,
    pub ptt_type: PttType,
    /// PTT device; empty = same as `rig_device`.
    pub ptt_device: String,
    pub listen_address: String,
    pub port: u16,
    pub poll_interval_ms: u64,
    /// Additional `-C key=value,…` parameters.
    pub extra_conf: String,
    /// Additional command line arguments, separated by whitespace.
    pub extra_args: String,
    /// Number of `-v` flags.
    pub verbosity: u8,
}

/// Listen address for "local only" (spec R-6).
pub const LISTEN_LOCAL: &str = "127.0.0.1";
/// Listen address that makes rigctld reachable from other computers.
pub const LISTEN_ALL: &str = "0.0.0.0";

impl RigctldConfig {
    /// rigctld only accepts connections from this computer.
    pub fn is_local_only(&self) -> bool {
        matches!(self.listen_address.trim(), "127.0.0.1" | "localhost" | "::1")
    }

    /// Address TrxCtrl connects to. A wildcard listen address
    /// (`0.0.0.0`, `::`, empty) is reached via the loopback interface.
    pub fn connect_host(&self) -> String {
        match self.listen_address.trim() {
            "" | "0.0.0.0" => LISTEN_LOCAL.to_string(),
            "::" => "::1".to_string(),
            other => other.to_string(),
        }
    }
}

impl Default for RigctldConfig {
    fn default() -> Self {
        RigctldConfig {
            path: String::new(),
            model: 1,
            rig_device: String::new(),
            baud_rate: None,
            data_bits: None,
            stop_bits: None,
            parity: None,
            handshake: None,
            ptt_type: PttType::Rig,
            ptt_device: String::new(),
            listen_address: LISTEN_LOCAL.into(),
            port: 4532,
            poll_interval_ms: 250,
            extra_conf: String::new(),
            extra_args: String::new(),
            verbosity: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AudioConfig {
    /// Capture device (RX audio from the transceiver).
    pub input_device: String,
    /// Playback device (TX audio to the transceiver).
    pub output_device: String,
    /// Fine step of the level controls in percent.
    pub step: u8,
}

impl Default for AudioConfig {
    fn default() -> Self {
        AudioConfig { input_device: String::new(), output_device: String::new(), step: 1 }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TuneConfig {
    pub method: TuneMethod,
    /// Power in watts while tuning.
    pub power: u32,
    /// Seconds until tune is stopped automatically (1–60).
    pub timeout_s: u32,
    pub tone_freq: u32,
    /// Tone amplitude in percent.
    pub tone_level: u8,
    /// Abort when SWR exceeds this value; 0 = disabled.
    pub swr_abort: f32,
    pub restore_power: bool,
}

impl Default for TuneConfig {
    fn default() -> Self {
        TuneConfig {
            method: TuneMethod::Tuner,
            power: 10,
            timeout_s: 10,
            tone_freq: 1500,
            tone_level: 50,
            swr_abort: 3.0,
            restore_power: true,
        }
    }
}

pub const TUNE_TIMEOUT_MAX: u32 = 60;
pub const UI_SCALE_MIN: f32 = 0.5;
pub const UI_SCALE_MAX: f32 = 3.0;

/// A device profile (spec PR-1).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Profile {
    /// Stable id, used in section names.
    pub id: u32,
    pub name: String,
    pub autostart: bool,
    pub rigctld: RigctldConfig,
    pub audio: AudioConfig,
    pub tune: TuneConfig,
    pub bands: Vec<Band>,
}

impl Profile {
    pub fn new(id: u32, name: &str) -> Profile {
        Profile {
            id,
            name: name.to_string(),
            autostart: false,
            rigctld: RigctldConfig::default(),
            audio: AudioConfig::default(),
            tune: TuneConfig::default(),
            bands: bands::default_bands(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct UiConfig {
    /// Frequency step in Hz if the mouse wheel is not over a digit.
    pub freq_step_default: u64,
    pub window_geometry: String,
    /// Scaling of the whole user interface (1.0 = 100 %).
    pub scale: f32,
    pub theme: ThemeMode,
    pub display_color: DisplayColor,
}

impl Default for UiConfig {
    fn default() -> Self {
        UiConfig {
            freq_step_default: 100,
            window_geometry: String::new(),
            scale: 1.0,
            theme: ThemeMode::default(),
            display_color: DisplayColor::default(),
        }
    }
}

/// Built-in web interface (spec chapter 12).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WebConfig {
    /// Start the web server together with the GUI or TUI (WEB-1).
    pub enabled: bool,
    /// Only reachable from this computer (WEB-2).
    pub local_only: bool,
    pub port: u16,
    /// Required for transmitting and settings from other computers (WEB-6);
    /// empty = not allowed from the network, see `trust_segment`.
    pub password: String,
    /// Without a password, computers in the same network segment (e.g. the
    /// Wi-Fi of a Raspberry Pi) may transmit and change settings. A set
    /// password applies to them as well.
    #[serde(default)]
    pub trust_segment: bool,
}

pub const WEB_PORT_DEFAULT: u16 = 8073;

impl Default for WebConfig {
    fn default() -> Self {
        WebConfig {
            enabled: false,
            local_only: true,
            port: WEB_PORT_DEFAULT,
            password: String::new(),
            trust_segment: false,
        }
    }
}

impl WebConfig {
    pub fn listen_address(&self) -> &'static str {
        if self.local_only { LISTEN_LOCAL } else { LISTEN_ALL }
    }
}

/// Complete settings. Always contains at least one profile.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Settings {
    pub general: General,
    profiles: Vec<Profile>,
    pub ui: UiConfig,
    pub web: WebConfig,
    /// File as loaded, used to preserve unknown keys.
    #[serde(skip, default = "Ini::new")]
    raw: Ini,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            general: General::default(),
            profiles: vec![Profile::new(1, "Default")],
            ui: UiConfig::default(),
            web: WebConfig::default(),
            raw: Ini::new(),
        }
    }
}

impl PartialEq for Settings {
    fn eq(&self, other: &Self) -> bool {
        self.general == other.general && self.profiles == other.profiles && self.ui == other.ui && self.web == other.web
    }
}

// ---------------------------------------------------------------------------
// Errors and validation

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no configuration directory available on this system")]
    NoConfigDir,
    #[error("cannot read {path}: {msg}")]
    Read { path: PathBuf, msg: String },
    #[error("cannot write {path}: {source}")]
    Write { path: PathBuf, source: std::io::Error },
    #[error("unknown profile '{0}'")]
    UnknownProfile(String),
    #[error("the last profile cannot be deleted")]
    LastProfile,
    #[error("a profile named '{0}' already exists")]
    DuplicateName(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConfigIssue {
    InvalidCallsign(String),
    EmptyProfileName(u32),
    DuplicateProfileName(String),
    /// Two profiles use the same rigctld address and port.
    DuplicatePort {
        port: u16,
        a: String,
        b: String,
    },
    TuneTimeout(String),
    Band {
        profile: String,
        issue: BandIssue,
    },
}

impl fmt::Display for ConfigIssue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigIssue::InvalidCallsign(c) => write!(f, "invalid callsign '{c}'"),
            ConfigIssue::EmptyProfileName(id) => write!(f, "profile {id} has no name"),
            ConfigIssue::DuplicateProfileName(n) => write!(f, "profile name '{n}' used more than once"),
            ConfigIssue::DuplicatePort { port, a, b } => {
                write!(f, "profiles '{a}' and '{b}' use the same rigctld port {port}")
            }
            ConfigIssue::TuneTimeout(p) => {
                write!(f, "profile '{p}': tune timeout must be 1–{TUNE_TIMEOUT_MAX} s")
            }
            ConfigIssue::Band { profile, issue } => write!(f, "profile '{profile}': {issue}"),
        }
    }
}

impl ConfigIssue {
    /// Saving is refused; a shared port is only a problem if both profiles
    /// run at the same time.
    pub fn is_blocking(&self) -> bool {
        !matches!(self, ConfigIssue::DuplicatePort { .. })
    }

    /// Translated text for the user.
    pub fn text(&self, i: &crate::i18n::I18n) -> String {
        match self {
            ConfigIssue::InvalidCallsign(c) => i.tf("issue-callsign", &[("callsign", c)]),
            ConfigIssue::EmptyProfileName(_) => i.t("issue-profile-empty").to_string(),
            ConfigIssue::DuplicateProfileName(n) => i.tf("issue-profile-duplicate", &[("name", n)]),
            ConfigIssue::DuplicatePort { port, a, b } => {
                i.tf("issue-port", &[("port", &port.to_string()), ("a", a), ("b", b)])
            }
            ConfigIssue::TuneTimeout(p) => {
                i.tf("issue-timeout", &[("profile", p), ("max", &TUNE_TIMEOUT_MAX.to_string())])
            }
            ConfigIssue::Band { profile, issue } => {
                let text = match issue {
                    BandIssue::EmptyName => i.t("issue-band-empty").to_string(),
                    BandIssue::DuplicateName(n) => i.tf("issue-band-duplicate", &[("band", n)]),
                    BandIssue::InvalidRange(n) => i.tf("issue-band-range", &[("band", n)]),
                    BandIssue::StartOutside(n) => i.tf("issue-band-start", &[("band", n)]),
                    BandIssue::LastOutside(n) => i.tf("issue-band-last", &[("band", n)]),
                    BandIssue::Overlap(a, b) => i.tf("issue-band-overlap", &[("a", a), ("b", b)]),
                };
                format!("{profile}: {text}")
            }
        }
    }
}

/// Callsigns: letters, digits and `/`, at least one letter and one digit.
pub fn is_valid_callsign(c: &str) -> bool {
    !c.is_empty()
        && c.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '/')
        && c.chars().any(|ch| ch.is_ascii_alphabetic())
        && c.chars().any(|ch| ch.is_ascii_digit())
}

// ---------------------------------------------------------------------------
// Settings API

impl Settings {
    /// Default settings file location for this platform.
    pub fn default_path() -> Result<PathBuf, ConfigError> {
        crate::paths::settings_file().ok_or(ConfigError::NoConfigDir)
    }

    /// Load settings. Returns `Ok(None)` if the file does not exist (first start).
    pub fn load(path: &Path) -> Result<Option<Settings>, ConfigError> {
        if !path.exists() {
            return Ok(None);
        }
        let ini =
            Ini::load_from_file(path).map_err(|e| ConfigError::Read { path: path.to_owned(), msg: e.to_string() })?;
        Ok(Some(Settings::from_ini(ini)))
    }

    /// Save settings atomically (write temp file, then rename).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let werr = |source| ConfigError::Write { path: path.to_owned(), source };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(werr)?;
        }
        let ini = self.to_ini();
        let tmp = path.with_extension("ini.tmp");
        ini.write_to_file(&tmp).map_err(werr)?;
        std::fs::rename(&tmp, path).map_err(werr)?;
        Ok(())
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.profiles
    }

    pub fn profile(&self, id: u32) -> Option<&Profile> {
        self.profiles.iter().find(|p| p.id == id)
    }

    pub fn profile_mut(&mut self, id: u32) -> Option<&mut Profile> {
        self.profiles.iter_mut().find(|p| p.id == id)
    }

    /// Find a profile by name (case-insensitive) or numeric id.
    pub fn find_profile(&self, name_or_id: &str) -> Option<&Profile> {
        let key = name_or_id.trim();
        self.profiles
            .iter()
            .find(|p| p.name.eq_ignore_ascii_case(key))
            .or_else(|| key.parse::<u32>().ok().and_then(|id| self.profile(id)))
    }

    /// Settings edited elsewhere (web interface): check that the structure
    /// is usable and keep the unknown INI content of `self`.
    pub fn adopt(&self, mut new: Settings) -> Result<Settings, String> {
        if new.profiles.is_empty() {
            return Err("no profile".into());
        }
        let mut ids = HashSet::new();
        if !new.profiles.iter().all(|p| ids.insert(p.id)) {
            return Err("profile ids not unique".into());
        }
        if new.profile(new.general.active_profile).is_none() {
            new.general.active_profile = new.profiles[0].id;
        }
        new.raw = self.raw.clone();
        Ok(new)
    }

    /// The active profile; falls back to the first profile.
    pub fn active_profile(&self) -> &Profile {
        self.profile(self.general.active_profile).unwrap_or(&self.profiles[0])
    }

    pub fn active_profile_mut(&mut self) -> &mut Profile {
        let id = self.active_profile().id;
        self.profile_mut(id).expect("active profile exists")
    }

    pub fn set_active(&mut self, id: u32) -> Result<(), ConfigError> {
        if self.profile(id).is_none() {
            return Err(ConfigError::UnknownProfile(id.to_string()));
        }
        self.general.active_profile = id;
        Ok(())
    }

    fn next_id(&self) -> u32 {
        self.profiles.iter().map(|p| p.id).max().unwrap_or(0) + 1
    }

    fn check_name_free(&self, name: &str, except: Option<u32>) -> Result<(), ConfigError> {
        if self.profiles.iter().any(|p| Some(p.id) != except && p.name.eq_ignore_ascii_case(name.trim())) {
            return Err(ConfigError::DuplicateName(name.trim().to_string()));
        }
        Ok(())
    }

    /// Add a new profile with default values. Returns its id.
    pub fn add_profile(&mut self, name: &str) -> Result<u32, ConfigError> {
        self.check_name_free(name, None)?;
        let id = self.next_id();
        self.profiles.push(Profile::new(id, name.trim()));
        Ok(id)
    }

    /// Copy a profile under a new name. Returns the new id.
    pub fn duplicate_profile(&mut self, id: u32, new_name: &str) -> Result<u32, ConfigError> {
        self.check_name_free(new_name, None)?;
        let mut p = self.profile(id).ok_or_else(|| ConfigError::UnknownProfile(id.to_string()))?.clone();
        p.id = self.next_id();
        p.name = new_name.trim().to_string();
        let new_id = p.id;
        self.profiles.push(p);
        Ok(new_id)
    }

    pub fn rename_profile(&mut self, id: u32, new_name: &str) -> Result<(), ConfigError> {
        self.check_name_free(new_name, Some(id))?;
        let p = self.profile_mut(id).ok_or_else(|| ConfigError::UnknownProfile(id.to_string()))?;
        p.name = new_name.trim().to_string();
        Ok(())
    }

    /// Delete a profile. The last profile cannot be deleted.
    pub fn delete_profile(&mut self, id: u32) -> Result<(), ConfigError> {
        if self.profile(id).is_none() {
            return Err(ConfigError::UnknownProfile(id.to_string()));
        }
        if self.profiles.len() == 1 {
            return Err(ConfigError::LastProfile);
        }
        self.profiles.retain(|p| p.id != id);
        if self.general.active_profile == id {
            self.general.active_profile = self.profiles[0].id;
        }
        Ok(())
    }

    /// Consistency checks to show before saving.
    pub fn validate(&self) -> Vec<ConfigIssue> {
        let mut issues = Vec::new();
        let cs = &self.general.callsign;
        if !cs.is_empty() && !is_valid_callsign(cs) {
            issues.push(ConfigIssue::InvalidCallsign(cs.clone()));
        }
        for (i, p) in self.profiles.iter().enumerate() {
            if p.name.trim().is_empty() {
                issues.push(ConfigIssue::EmptyProfileName(p.id));
            } else if self.profiles[..i].iter().any(|o| o.name.eq_ignore_ascii_case(&p.name)) {
                issues.push(ConfigIssue::DuplicateProfileName(p.name.clone()));
            }
            if let Some(o) = self.profiles[..i]
                .iter()
                .find(|o| o.rigctld.port == p.rigctld.port && o.rigctld.listen_address == p.rigctld.listen_address)
            {
                issues.push(ConfigIssue::DuplicatePort { port: p.rigctld.port, a: o.name.clone(), b: p.name.clone() });
            }
            if p.tune.timeout_s == 0 || p.tune.timeout_s > TUNE_TIMEOUT_MAX {
                issues.push(ConfigIssue::TuneTimeout(p.name.clone()));
            }
            for issue in bands::validate(&p.bands) {
                issues.push(ConfigIssue::Band { profile: p.name.clone(), issue });
            }
        }
        issues
    }

    // -----------------------------------------------------------------------
    // INI conversion

    fn from_ini(ini: Ini) -> Settings {
        let d = General::default();
        let g = Sec(ini.section(Some("General")));
        let general = General {
            callsign: g.string("Callsign", "").to_ascii_uppercase(),
            language: g.string("Language", &d.language).to_ascii_lowercase(),
            on_exit: g.enumeration("OnExit", OnExit::from_ini, d.on_exit),
            active_profile: g.parse("ActiveProfile", d.active_profile),
        };

        let mut ids: Vec<u32> = Vec::new();
        for name in ini.sections().flatten() {
            if let Some(id) = name.strip_prefix("Profile.").and_then(|r| r.parse::<u32>().ok()) {
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
        }
        let mut profiles: Vec<Profile> = ids.into_iter().map(|id| read_profile(&ini, id)).collect();
        if profiles.is_empty() {
            profiles.push(Profile::new(1, "Default"));
        }

        let du = UiConfig::default();
        let u = Sec(ini.section(Some("Ui")));
        let ui = UiConfig {
            freq_step_default: u.parse("FreqStepDefault", du.freq_step_default),
            window_geometry: u.string("WindowGeometry", ""),
            scale: u.parse("Scale", du.scale).clamp(UI_SCALE_MIN, UI_SCALE_MAX),
            theme: u.enumeration("Theme", ThemeMode::from_ini, du.theme),
            display_color: u.enumeration("DisplayColor", DisplayColor::from_ini, du.display_color),
        };

        let dw = WebConfig::default();
        let w = Sec(ini.section(Some("Web")));
        let web = WebConfig {
            enabled: w.boolean("Enabled", dw.enabled),
            local_only: w.boolean("LocalOnly", dw.local_only),
            port: w.parse("Port", dw.port),
            password: w.string("Password", ""),
            trust_segment: w.boolean("TrustLocalNetwork", dw.trust_segment),
        };

        Settings { general, profiles, ui, web, raw: ini }
    }

    /// Build the file in a fixed order, then append keys and sections
    /// that TrxCtrl does not know (taken from the loaded file).
    fn to_ini(&self) -> Ini {
        let mut ini = Ini::new();

        let g = &self.general;
        ini.with_section(Some("General"))
            .set("Callsign", g.callsign.as_str())
            .set("Language", g.language.as_str())
            .set("OnExit", g.on_exit.as_ini())
            .set("ActiveProfile", self.active_profile().id.to_string());

        for p in &self.profiles {
            write_profile(&mut ini, p);
        }

        ini.with_section(Some("Ui"))
            .set("FreqStepDefault", self.ui.freq_step_default.to_string())
            .set("WindowGeometry", self.ui.window_geometry.as_str())
            .set("Scale", format!("{:.2}", self.ui.scale))
            .set("Theme", self.ui.theme.as_ini())
            .set("DisplayColor", self.ui.display_color.as_ini());

        ini.with_section(Some("Web"))
            .set("Enabled", self.web.enabled.to_string())
            .set("LocalOnly", self.web.local_only.to_string())
            .set("Port", self.web.port.to_string())
            .set("Password", self.web.password.as_str())
            .set("TrustLocalNetwork", self.web.trust_segment.to_string());

        // Preserve unknown content. Skipped: sections of deleted profiles and
        // band sections (bands may have been removed or renamed on purpose).
        let keep: HashSet<u32> = self.profiles.iter().map(|p| p.id).collect();
        for (sec, props) in self.raw.iter() {
            if let Some(name) = sec {
                if profile_id_of_section(name).is_some_and(|id| !keep.contains(&id)) || name.ends_with(".Bands") {
                    continue;
                }
            }
            for (k, v) in props.iter() {
                if ini.get_from(sec, k).is_none() {
                    ini.with_section(sec).set(k, v);
                }
            }
        }
        ini
    }
}

fn profile_id_of_section(name: &str) -> Option<u32> {
    let rest = name.strip_prefix("Profile.")?;
    rest.split('.').next()?.parse().ok()
}

fn opt_to_string<T: ToString>(v: Option<T>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

fn read_profile(ini: &Ini, id: u32) -> Profile {
    let base = format!("Profile.{id}");
    let sec = |s: &str| Sec(ini.section(Some(format!("{base}.{s}"))));
    let mut p = Profile::new(id, &format!("Profile {id}"));

    let s = Sec(ini.section(Some(base.as_str())));
    p.name = s.string("Name", &p.name);
    p.autostart = s.boolean("AutostartRigctld", false);

    let d = RigctldConfig::default();
    let r = sec("Rigctld");
    p.rigctld = RigctldConfig {
        path: r.string("Path", ""),
        model: r.parse("Model", d.model),
        rig_device: r.string("RigDevice", ""),
        baud_rate: r.optional("BaudRate"),
        data_bits: r.optional("DataBits"),
        stop_bits: r.optional("StopBits"),
        parity: r.optional_enum("Parity", Parity::from_ini),
        handshake: r.optional_enum("Handshake", Handshake::from_ini),
        ptt_type: r.enumeration("PttType", PttType::from_ini, d.ptt_type),
        ptt_device: r.string("PttDevice", ""),
        listen_address: r.string("ListenAddress", &d.listen_address),
        port: r.parse("Port", d.port),
        poll_interval_ms: r.parse("PollIntervalMs", d.poll_interval_ms).max(50),
        extra_conf: r.string("ExtraConf", ""),
        extra_args: r.string("ExtraArgs", ""),
        verbosity: r.parse("Verbosity", d.verbosity).min(5),
    };

    let d = AudioConfig::default();
    let a = sec("Audio");
    p.audio = AudioConfig {
        input_device: a.string("InputDevice", ""),
        output_device: a.string("OutputDevice", ""),
        step: a.parse("Step", d.step).clamp(1, 25),
    };

    let d = TuneConfig::default();
    let t = sec("Tune");
    p.tune = TuneConfig {
        method: t.enumeration("Method", TuneMethod::from_ini, d.method),
        power: t.parse("Power", d.power),
        timeout_s: t.parse("Timeout", d.timeout_s),
        tone_freq: t.parse("ToneFreq", d.tone_freq),
        tone_level: t.parse("ToneLevel", d.tone_level).min(100),
        swr_abort: t.parse("SwrAbort", d.swr_abort),
        restore_power: t.boolean("RestorePower", d.restore_power),
    };

    if let Some(bs) = ini.section(Some(format!("{base}.Bands"))) {
        let list: Vec<Band> = bs.iter().filter_map(|(k, v)| Band::from_ini_value(k, &clean(v))).collect();
        if !list.is_empty() {
            p.bands = list;
            bands::sort_bands(&mut p.bands);
        }
    }
    p
}

fn write_profile(ini: &mut Ini, p: &Profile) {
    let base = format!("Profile.{}", p.id);
    ini.with_section(Some(base.as_str())).set("Name", p.name.as_str()).set("AutostartRigctld", p.autostart.to_string());

    let r = &p.rigctld;
    ini.with_section(Some(format!("{base}.Rigctld")))
        .set("Path", r.path.as_str())
        .set("Model", r.model.to_string())
        .set("RigDevice", r.rig_device.as_str())
        .set("BaudRate", opt_to_string(r.baud_rate))
        .set("DataBits", opt_to_string(r.data_bits))
        .set("StopBits", opt_to_string(r.stop_bits))
        .set("Parity", r.parity.map(Parity::as_ini).unwrap_or(""))
        .set("Handshake", r.handshake.map(Handshake::as_ini).unwrap_or(""))
        .set("PttType", r.ptt_type.as_ini())
        .set("PttDevice", r.ptt_device.as_str())
        .set("ListenAddress", r.listen_address.as_str())
        .set("Port", r.port.to_string())
        .set("PollIntervalMs", r.poll_interval_ms.to_string())
        .set("ExtraConf", r.extra_conf.as_str())
        .set("ExtraArgs", r.extra_args.as_str())
        .set("Verbosity", r.verbosity.to_string());

    let a = &p.audio;
    ini.with_section(Some(format!("{base}.Audio")))
        .set("InputDevice", a.input_device.as_str())
        .set("OutputDevice", a.output_device.as_str())
        .set("Step", a.step.to_string());

    let t = &p.tune;
    ini.with_section(Some(format!("{base}.Tune")))
        .set("Method", t.method.as_ini())
        .set("Power", t.power.to_string())
        .set("Timeout", t.timeout_s.to_string())
        .set("ToneFreq", t.tone_freq.to_string())
        .set("ToneLevel", t.tone_level.to_string())
        .set("SwrAbort", t.swr_abort.to_string())
        .set("RestorePower", t.restore_power.to_string());

    let mut w = ini.with_section(Some(format!("{base}.Bands")));
    for b in &p.bands {
        w.set(b.name.as_str(), b.to_ini_value());
    }
}

/// Strip an inline comment (` ; …`) from a value written by hand.
fn clean(v: &str) -> String {
    let cut = v.find(" ;").or_else(|| v.find("\t;")).unwrap_or(v.len());
    v[..cut].trim().to_string()
}

/// Typed access to an optional INI section.
struct Sec<'a>(Option<&'a Properties>);

impl Sec<'_> {
    fn raw(&self, key: &str) -> Option<String> {
        self.0.and_then(|p| p.get(key)).map(clean)
    }

    fn string(&self, key: &str, default: &str) -> String {
        self.raw(key).unwrap_or_else(|| default.to_string())
    }

    fn parse<T: FromStr>(&self, key: &str, default: T) -> T {
        self.raw(key).and_then(|v| v.parse().ok()).unwrap_or(default)
    }

    fn optional<T: FromStr>(&self, key: &str) -> Option<T> {
        self.raw(key).filter(|v| !v.is_empty()).and_then(|v| v.parse().ok())
    }

    fn boolean(&self, key: &str, default: bool) -> bool {
        match self.raw(key).map(|v| v.to_ascii_lowercase()) {
            Some(v) if matches!(v.as_str(), "true" | "1" | "yes" | "on") => true,
            Some(v) if matches!(v.as_str(), "false" | "0" | "no" | "off") => false,
            _ => default,
        }
    }

    fn enumeration<E>(&self, key: &str, f: fn(&str) -> Option<E>, default: E) -> E {
        self.raw(key).and_then(|v| f(&v)).unwrap_or(default)
    }

    fn optional_enum<E>(&self, key: &str, f: fn(&str) -> Option<E>) -> Option<E> {
        self.raw(key).and_then(|v| f(&v))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bands::BandMemory;
    use crate::mode::Mode;

    fn sample() -> Settings {
        let mut s = Settings::default();
        s.general.callsign = "HB9XYZ".into();
        s.general.language = "de".into();
        s.general.on_exit = OnExit::Keep;
        s.rename_profile(1, "FTDX-10").unwrap();
        {
            let p = s.profile_mut(1).unwrap();
            p.rigctld.model = 1042;
            p.rigctld.rig_device = "/dev/serial/by-id/usb-Silicon_Labs_CP2105-if00-port0".into();
            p.rigctld.baud_rate = Some(38400);
            p.rigctld.parity = Some(Parity::None);
            p.tune.power = 15;
            p.bands[5].last = Some(BandMemory { freq: 14_076_500, mode: Mode::Usb });
        }
        let id = s.add_profile("Dummy").unwrap();
        s.profile_mut(id).unwrap().rigctld.port = 4533;
        s.web = WebConfig {
            enabled: true,
            local_only: false,
            port: 8080,
            password: "Geheim#1=x".into(),
            trust_segment: true,
        };
        s
    }

    #[test]
    fn roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub").join("Settings.ini");
        assert!(Settings::load(&path).unwrap().is_none());
        let s = sample();
        s.save(&path).unwrap();
        let loaded = Settings::load(&path).unwrap().unwrap();
        assert_eq!(loaded, s);
        assert!(loaded.validate().is_empty(), "{:?}", loaded.validate());
    }

    /// The web interface sends the settings as JSON and back.
    #[test]
    fn json_roundtrip_keeps_unknown_ini_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Settings.ini");
        sample().save(&path).unwrap();
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[Custom]\nFoo=bar\n");
        std::fs::write(&path, text).unwrap();
        let current = Settings::load(&path).unwrap().unwrap();

        let json = serde_json::to_string(&current).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        let adopted = current.adopt(back).unwrap();
        assert_eq!(adopted, current);
        adopted.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("Foo=bar"));

        let mut broken: Settings = serde_json::from_str(&json).unwrap();
        broken.profiles.clear();
        assert!(current.adopt(broken).is_err());
    }

    #[test]
    fn preserves_unknown_keys_and_drops_deleted_profiles() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Settings.ini");
        sample().save(&path).unwrap();

        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("\n[Custom]\nFoo=bar\n");
        std::fs::write(&path, text).unwrap();

        let mut s = Settings::load(&path).unwrap().unwrap();
        let dummy = s.find_profile("dummy").unwrap().id;
        s.delete_profile(dummy).unwrap();
        s.save(&path).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("Foo=bar"));
        assert!(!text.contains(&format!("[Profile.{dummy}")));
        assert_eq!(Settings::load(&path).unwrap().unwrap().profiles().len(), 1);
    }

    #[test]
    fn hand_written_file_with_comments() {
        let text = "[General]\nCallsign = hb9xyz\nLanguage = de   ; comment\n\
                    [Profile.7]\nName = Test\n[Profile.7.Rigctld]\nModel = 1042 ; FTDX-10\nBaudRate =\n";
        let s = Settings::from_ini(Ini::load_from_str(text).unwrap());
        assert_eq!(s.general.callsign, "HB9XYZ");
        assert_eq!(s.general.language, "de");
        assert_eq!(s.active_profile().id, 7);
        assert_eq!(s.active_profile().rigctld.model, 1042);
        assert_eq!(s.active_profile().rigctld.baud_rate, None);
        assert_eq!(s.active_profile().bands, bands::default_bands());
    }

    #[test]
    fn profile_management() {
        let mut s = Settings::default();
        assert!(matches!(s.delete_profile(1), Err(ConfigError::LastProfile)));
        let b = s.add_profile("Second").unwrap();
        assert!(matches!(s.add_profile("second"), Err(ConfigError::DuplicateName(_))));
        let c = s.duplicate_profile(b, "Third").unwrap();
        assert_eq!(c, 3);
        s.set_active(c).unwrap();
        s.delete_profile(c).unwrap();
        assert_eq!(s.active_profile().id, 1);
    }

    #[test]
    fn connect_host() {
        let mut r = RigctldConfig::default();
        assert!(r.is_local_only());
        assert_eq!(r.connect_host(), "127.0.0.1");
        r.listen_address = LISTEN_ALL.into();
        assert!(!r.is_local_only());
        assert_eq!(r.connect_host(), "127.0.0.1");
        r.listen_address = "192.168.1.10".into();
        assert_eq!(r.connect_host(), "192.168.1.10");
    }

    #[test]
    fn validation() {
        let mut s = Settings::default();
        s.general.callsign = "HB 9".into();
        s.add_profile("B").unwrap();
        s.profile_mut(1).unwrap().tune.timeout_s = 0;
        let issues = s.validate();
        assert!(issues.contains(&ConfigIssue::InvalidCallsign("HB 9".into())));
        assert!(issues.iter().any(|i| matches!(i, ConfigIssue::DuplicatePort { port: 4532, .. })));
        assert!(issues.contains(&ConfigIssue::TuneTimeout("Default".into())));
        assert!(is_valid_callsign("HB9/DL1ABC"));
        assert!(!is_valid_callsign("HBXYZ"));
    }
}
