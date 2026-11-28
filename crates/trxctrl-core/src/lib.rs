//! Core of TrxCtrl.
//!
//! Everything that is shared between the GUI and the TUI frontend lives here:
//! configuration with device profiles, band plan, serial port discovery,
//! management of the `rigctld` process and the rig control client.
//!
//! Platform specific code is kept in small, clearly separated modules
//! (see [`serial`] and [`daemon`]).

pub mod audio;
pub mod bands;
pub mod config;
pub mod control;
pub mod daemon;
pub mod freq;
pub mod hamlib;
pub mod i18n;
pub mod meter;
pub mod mode;
pub mod paths;
pub mod rig;
pub mod serial;
pub mod station;
pub mod tune;
pub mod tune_lock;

pub use bands::Band;
pub use config::{Profile, Settings};
pub use mode::Mode;
pub use rig::{RigError, RigState};
pub use station::{StationHandle, StationStatus};
