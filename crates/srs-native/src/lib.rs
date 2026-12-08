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
    let size = fields.iter().map(|field| 4 + field.len()).sum();
    let mut out = Vec::with_capacity(size);
    for field in &fields {
        let length = u32::try_from(field.len()).map_err(|_| {
            napi::Error::from_reason("out-of-range: a field does not fit in 32 bits")
        })?;
        out.extend_from_slice(&length.to_be_bytes());
        out.extend_from_slice(field);
    }
    Ok(out.into())
}
