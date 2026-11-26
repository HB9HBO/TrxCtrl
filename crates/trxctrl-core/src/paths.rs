//! Platform specific locations of configuration and log files.
//!
//! | OS      | Settings                                             |
//! |---------|------------------------------------------------------|
//! | Linux   | `~/.config/TrxCtrl/Settings.ini`                     |
//! | macOS   | `~/Library/Application Support/TrxCtrl/Settings.ini` |
//! | Windows | `%APPDATA%\TrxCtrl\Settings.ini`                     |

use std::path::PathBuf;

/// Name of the application directory.
pub const APP_DIR: &str = "TrxCtrl";
/// Name of the settings file.
pub const SETTINGS_FILE: &str = "Settings.ini";

/// Directory holding the configuration.
pub fn config_dir() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(APP_DIR))
}

/// Full path of the default settings file.
pub fn settings_file() -> Option<PathBuf> {
    config_dir().map(|d| d.join(SETTINGS_FILE))
}

/// Directory for log files (Linux: `~/.local/share/TrxCtrl/logs`).
pub fn log_dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join(APP_DIR).join("logs"))
}

/// Log file that receives stdout/stderr of the rigctld started for a profile.
pub fn rigctld_log_file(profile_id: u32) -> PathBuf {
    log_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("rigctld-profile-{profile_id}.log"))
}
