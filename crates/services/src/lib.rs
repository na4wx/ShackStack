//! Outside services and station helpers: callsign lookup, contest and activation
//! files, spotting networks, log uploads, space weather, rotator, GPS, MQTT,
//! MIDI and hand-keyer timing.
//!
//! Nothing here runs by itself. There are no background threads or timers: every
//! network call happens inside a function the caller invoked, and every upload
//! goes through [`queue::UploadQueue`], which refuses providers that were not
//! enabled. Nothing here can key a transmitter.

pub mod activation;
pub mod battery;
pub mod cabrillo;
pub mod cluster;
pub mod cty;
pub mod gps;
pub mod hamlib;
pub mod http;
pub mod keyer;
pub mod logs;
pub mod midi;
pub mod mqtt;
pub mod pskreporter;
pub mod qsl;
pub mod queue;
pub mod rotator;
pub mod solar;
pub mod wspr;

#[cfg(test)]
mod testing;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    /// The caller's input is not acceptable; nothing was sent.
    #[error("{0}")]
    Invalid(String),
    /// Could not reach the other end, or the connection broke.
    #[error("Connection failed: {0}")]
    Io(String),
    /// The other end answered with something unreadable.
    #[error("Unexpected reply: {0}")]
    Protocol(String),
    /// The other end understood and refused.
    #[error("Refused: {0}")]
    Rejected(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e.to_string())
    }
}
