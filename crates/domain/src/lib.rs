//! Shared contracts: typed commands, events, errors and the module interface.
//! Must not depend on UI, SQL or device libraries.

pub mod accessory;
pub mod alerts;
pub mod assist;
pub mod bands;
pub mod frequency;
pub mod geo;
pub mod macros;
pub mod module;
pub mod net;
pub mod operating;
pub mod protocol;
pub mod records;
pub mod transcript;

/// Version of the client/engine protocol.
pub const PROTOCOL_VERSION: u32 = 1;
/// Version of the module host API, matched against each manifest's requirement.
pub const HOST_API_VERSION: &str = "0.1.0";
