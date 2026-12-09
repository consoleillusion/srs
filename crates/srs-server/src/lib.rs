//! The SRS server in Rust: the `srs` program's code, and a library an app
//! can embed ([`device::Device`]).

#[doc(hidden)]
pub mod accounts;
#[doc(hidden)]
pub mod ajv;
#[doc(hidden)]
pub mod api;
#[doc(hidden)]
pub mod app;
#[doc(hidden)]
pub mod backup;
#[doc(hidden)]
pub mod bearer;
#[doc(hidden)]
pub mod channels;
pub mod commands;
pub mod console;
#[doc(hidden)]
pub mod db;
pub mod device;
#[doc(hidden)]
pub mod error;
#[doc(hidden)]
pub mod http;
#[doc(hidden)]
pub mod import;
#[doc(hidden)]
pub mod keys;
#[doc(hidden)]
pub mod limits;
#[doc(hidden)]
pub mod metrics;
#[doc(hidden)]
pub mod opaque;
#[doc(hidden)]
pub mod publish;
#[doc(hidden)]
pub mod server;
#[doc(hidden)]
pub mod system;
#[doc(hidden)]
pub mod types_file;
#[doc(hidden)]
pub mod util;
#[doc(hidden)]
pub mod validate;
#[doc(hidden)]
pub mod verify;
#[doc(hidden)]
pub mod yaml;
