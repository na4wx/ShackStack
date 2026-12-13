//! The Winlink B2F message protocol, independent of what carries it.
//!
//! [`Exchange`] is a state machine: feed it the bytes received from a gateway
//! and send the bytes it returns, over TCP ([`telnet`]), an ARDOP connection or
//! anything else that delivers a reliable byte stream. It does no I/O itself and
//! holds no credentials; the password is supplied by the caller and only ever
//! leaves as the secure-login response to a challenge.

pub mod exchange;
pub mod lzhuf;
mod md5;
pub mod message;
pub mod secure;
pub mod telnet;

pub use exchange::{Config, Event, Exchange};
pub use message::{Attachment, Message};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Winlink protocol: {0}")]
    Protocol(String),
    #[error("The gateway reported: {0}")]
    Remote(String),
    #[error("Compressed data is damaged: {0}")]
    Compression(&'static str),
    #[error("Message: {0}")]
    Message(String),
    #[error("The gateway asked for a password and none was given.")]
    PasswordRequired,
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Largest message, uncompressed, that will be composed or accepted.
pub const MAX_MESSAGE: usize = 2 * 1024 * 1024;
