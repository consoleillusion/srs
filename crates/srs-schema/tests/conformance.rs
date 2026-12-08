//! Runs the schema conformance cases in `conformance/schema/` against the
//! Rust engine, the same files `spec/conformance.test.ts` runs against
//! TypeScript. Every case must pass.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;
use srs_schema::conformance::run;

fn cases(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            cases(&path, out);
        } else if path.extension().is_some_and(|x| x == "json") {
            out.push(path);
        }
    }
}

#[test]
fn schema_suite() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/schema");
    let mut files = Vec::new();
    cases(&root, &mut files);
    let mut failures = Vec::new();
    for file in &files {
        let case: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        let outcome =
            run(case["operation"].as_str().unwrap(), &case["input"]).expect("a schema operation");
        let why = match (outcome, case.get("error").and_then(Value::as_str)) {
            (Ok(actual), None) if actual == case["output"] => continue,
            (Ok(actual), None) => {
                let expected = &case["output"];
                let mut detail = String::new();
                if let (Some(a), Some(e)) = (actual.as_array(), expected.as_array()) {
                    for (i, (x, y)) in a.iter().zip(e).enumerate() {
                        if x != y {
                            detail = format!(
                                "first difference at item {i}:\n  got      {x}\n  expected {y}"
                            );
                            break;
                        }
                    }
                    if detail.is_empty() {
                        detail = format!("got {} items, expected {}", a.len(), e.len());
                    }
                }
                detail
            }
            (Ok(_), Some(code)) => format!("expected error {code}, got a result"),
            (Err((code, _)), Some(expected)) if code == expected => continue,
            (Err((code, message)), expected) => {
                format!("error {code} ({message}), expected {expected:?}")
            }
        };
        failures.push(format!("{name}: {why}"));
    }
    println!(
        "{} of {} schema cases pass",
        files.len() - failures.len(),
        files.len()
    );
    assert!(
        failures.is_empty(),
        "failing cases:\n{}",
        failures.join("\n\n")
    );
}
