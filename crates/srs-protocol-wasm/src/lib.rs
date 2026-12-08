//! The SRS wire protocol as WebAssembly (design book, Implementation plan),
//! built with `wasm-bindgen` by `bun run build:wasm`.
//!
//! This first build exposes the protocol conformance cases, so
//! `spec/protocol-wasm.test.ts` can check the WebAssembly build against every
//! case in `conformance/protocol/`. The client API is added when the browser
//! client moves to it.

use wasm_bindgen::prelude::wasm_bindgen;

/// The version of this module, from its Cargo.toml.
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Run one conformance case, given as the JSON text of its file. Returns an
/// empty string when it passes, or why it failed.
#[wasm_bindgen(js_name = runCase)]
pub fn run_case(text: &str) -> String {
    srs_protocol::conformance::run_case(text).unwrap_or_default()
}
