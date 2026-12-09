//! The SRS wire protocol in Rust (design book, security part), replacing
//! `src/protocol/` piece by piece. Every function here gives the same bytes
//! and the same error codes as the TypeScript version, and both are checked
//! against the same conformance cases in `conformance/protocol/`.

pub mod accounts;
pub mod bearer;
#[cfg(feature = "conformance")]
pub mod conformance;
pub mod encoding;
pub mod envelope;
pub mod error;
pub mod noise;
pub mod replay;
pub mod server_keys;

pub use error::ProtocolError;
