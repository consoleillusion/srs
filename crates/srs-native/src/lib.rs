//! The native module Bun loads while Rust replaces SRS piece by piece
//! (design book, Implementation plan). This first version proves the bridge:
//! it loads, reports its version, and moves bytes both ways.

use napi::bindgen_prelude::Buffer;
use napi_derive::napi;

/// The version of this module, from its Cargo.toml.
#[napi]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// Join fields, each prefixed with its length as 4 big-endian bytes, as
/// `lengthPrefixed` in `src/protocol/encoding.ts` does.
#[napi]
pub fn length_prefixed(fields: Vec<Buffer>) -> napi::Result<Buffer> {
    srs_protocol::encoding::length_prefixed(&fields)
        .map(Buffer::from)
        .map_err(|error| napi::Error::from_reason(error.to_string()))
}
