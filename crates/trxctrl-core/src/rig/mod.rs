//! Communication with rigctld over TCP.

pub mod client;
pub mod controller;
pub mod protocol;

pub use client::RigConnection;
pub use controller::{Capabilities, RigCommand, RigRequest, RigState, other_vfo, vfo_is_b};

/// Errors of the rig communication.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum RigError {
    #[error("connection error: {0}")]
    Io(String),
    #[error("no answer from rigctld")]
    Timeout,
    #[error("not connected to rigctld")]
    Disconnected,
    #[error("unexpected answer from rigctld: {0}")]
    Protocol(String),
    /// rigctld answered with an error code (`RPRT -n`).
    #[error("{command}: {}", protocol::rprt_message(*.code))]
    Rprt { command: String, code: i32 },
}

impl RigError {
    /// Fatal errors leave the connection in an unknown state; it has to be
    /// re-established. Hamlib error codes are not fatal.
    pub fn is_fatal(&self) -> bool {
        !matches!(self, RigError::Rprt { .. })
    }
}

impl From<std::io::Error> for RigError {
    fn from(e: std::io::Error) -> Self {
        RigError::Io(e.to_string())
    }
}
