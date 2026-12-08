//! Runs the protocol conformance cases in `conformance/protocol/` against
//! the Rust implementation, the same files `spec/conformance.test.ts` runs
//! against TypeScript. Every case must run and pass.

use std::fs;
use std::path::{Path, PathBuf};

use srs_protocol::conformance::run_case;

fn cases(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            cases(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "json") {
            out.push(path);
        }
    }
}

#[test]
fn protocol_suite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/protocol");
    let mut files = Vec::new();
    cases(&root, &mut files);
    let failures: Vec<String> = files
        .iter()
        .filter_map(|file| {
            let name = file.strip_prefix(&root).unwrap().display();
            run_case(&fs::read_to_string(file).unwrap()).map(|why| format!("{name}: {why}"))
        })
        .collect();
    println!(
        "{} of {} protocol cases pass",
        files.len() - failures.len(),
        files.len()
    );
    assert!(
        failures.is_empty(),
        "failing cases:\n{}",
        failures.join("\n")
    );
}
