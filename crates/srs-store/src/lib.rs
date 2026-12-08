//! SRS storage in Rust (design book, Implementation plan): the embedded Turso
//! database (`turso`, the engine `@tursodatabase/database` wraps, at the same
//! version) and a remote Turso database over Turso's HTTP protocol, as
//! `@tursodatabase/serverless` speaks it. Both run one statement at a time on
//! one connection and give rows as column names and values.

pub mod embedded;
pub mod remote;

pub use turso::Value;

/// What a statement gave back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    /// Column names, in order.
    pub columns: Vec<String>,
    /// Rows, each a value per column.
    pub rows: Vec<Vec<Value>>,
    /// Rows changed.
    pub changes: u64,
    /// The last inserted rowid.
    pub last_insert_rowid: i64,
}

/// A database error, worded by the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    pub message: String,
    /// Set when the connection itself failed, so the caller may retry.
    pub connection_lost: bool,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for StoreError {}

impl StoreError {
    /// An error from the database.
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            connection_lost: false,
        }
    }
}

/// A result whose failure is a [`StoreError`].
pub type Result<T> = std::result::Result<T, StoreError>;
