//! Protocol failures with stable codes, as in `src/protocol/errors.ts`.

use std::fmt;

/// A protocol failure. The code is part of the conformance suites, so every
/// implementation reports the same failure the same way.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtocolError {
    /// Stable code, such as `invalid-length`.
    pub code: &'static str,
    /// Detail for logs and tests.
    pub message: String,
}

impl ProtocolError {
    /// A failure with a code and a detail.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ProtocolError {}

/// A result whose failure is a [`ProtocolError`].
pub type Result<T> = std::result::Result<T, ProtocolError>;
