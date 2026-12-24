//! ShackStack Net: a chat and file network carried in an amateur radio's audio.
//! Specified in `docs/net-protocol-spec.md`. Nothing here keys a transmitter or
//! opens a device; audio and time are passed in.

pub mod driver;
pub mod fec;
pub mod message;
pub mod modem;
pub mod node;
mod provider;
pub mod radio_path;
pub mod rules;
pub mod wire;

pub use driver::NetStation;
pub use provider::NetProvider;
