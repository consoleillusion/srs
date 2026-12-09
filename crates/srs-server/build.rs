//! Embeds the console page's script when `bun run build:server` has bundled
//! it into `native/console-app.js`; without it, `srs console` says how to
//! build it.

use std::path::Path;

fn main() {
    let bundle = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../native/console-app.js");
    println!("cargo:rerun-if-changed={}", bundle.display());
    println!("cargo::rustc-check-cfg=cfg(console_bundle)");
    let out =
        Path::new(&std::env::var("OUT_DIR").expect("cargo sets OUT_DIR")).join("console-app.js");
    match std::fs::read(&bundle) {
        Ok(script) => {
            std::fs::write(&out, script).expect("OUT_DIR is writable");
            println!("cargo:rustc-cfg=console_bundle");
        }
        Err(_) => std::fs::write(&out, b"").expect("OUT_DIR is writable"),
    }
}
