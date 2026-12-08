//! Runs the query and access conformance cases in `conformance/query/` and
//! `conformance/access/` against the Rust engine. The access cases run on an
//! in-memory SQLite database built from the case's schemas. Every case must
//! pass.

use std::fs;
use std::path::{Path, PathBuf};

use rusqlite::{functions::FunctionFlags, params_from_iter, types::Value as Sql, Connection};
use serde_json::{json, Value};
use srs_query::conformance::{access_check, build, query_list, stored, Outcome};
use srs_query::params::Param;
use srs_schema::migration::ObjectState;
use srs_schema::{database_objects, plan_migration};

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

fn sql(param: &Param) -> Sql {
    match param {
        Param::Null => Sql::Null,
        Param::Integer(i) => Sql::Integer(*i),
        Param::Real(f) => Sql::Real(*f),
        Param::Text(s) => Sql::Text(s.clone()),
        Param::Bytes(b) => Sql::Blob(b.clone()),
    }
}

fn uuid7() -> Vec<u8> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let mut bytes: Vec<u8> = (0..16)
        .map(|i| (millis.wrapping_mul(2654435761).wrapping_add(i * 7919) >> 8) as u8)
        .collect();
    bytes[..6].copy_from_slice(&millis.to_be_bytes()[2..]);
    bytes[6] = (bytes[6] & 0x0f) | 0x70;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn access_decide(input: &Value) -> Outcome {
    let built = build(input["schemas"].as_array().unwrap())?;
    let db = Connection::open_in_memory().unwrap();
    db.create_scalar_function("uuid7", 0, FunctionFlags::SQLITE_UTF8, |_| Ok(uuid7()))
        .unwrap();
    for statement in plan_migration(&database_objects(&built), &ObjectState::new()).unwrap() {
        db.execute_batch(&statement)
            .map_err(|e| ("error".to_owned(), format!("{statement}: {e}")))?;
    }
    for row in input["rows"].as_array().unwrap() {
        let table = row["table"].as_str().unwrap();
        let key = built
            .ordered_tables
            .iter()
            .find(|x| x.table_name == table)
            .map(|x| x.id_column.clone())
            .unwrap_or("id".into());
        let mut columns: Vec<String> = Vec::new();
        let mut values: Vec<Sql> = Vec::new();
        let given = row["values"].as_object().unwrap();
        if key == "id" && !given.contains_key("id") {
            columns.push("id".into());
            values.push(Sql::Blob(uuid7()));
        }
        for (column, value) in given {
            columns.push(column.clone());
            values.push(sql(&stored(&built, table, column, value)));
        }
        let statement = format!(
            "INSERT INTO `{table}` ({}) VALUES ({})",
            columns
                .iter()
                .map(|c| format!("`{c}`"))
                .collect::<Vec<_>>()
                .join(", "),
            columns.iter().map(|_| "?").collect::<Vec<_>>().join(", ")
        );
        db.execute(&statement, params_from_iter(values))
            .map_err(|e| ("error".to_owned(), format!("{statement}: {e}")))?;
    }
    let mut decisions = Vec::new();
    for check in input["checks"].as_array().unwrap() {
        let (statement, params) = access_check(&built, check)?;
        let found = db
            .prepare(&statement)
            .and_then(|mut s| s.exists(params_from_iter(params.iter().map(sql))))
            .map_err(|e| ("error".to_owned(), format!("{statement}: {e}")))?;
        decisions.push(if found { "allow" } else { "deny" });
    }
    Ok(json!(decisions))
}

#[test]
fn query_and_access_suites() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let mut files = Vec::new();
    cases(&root.join("query"), &mut files);
    cases(&root.join("access"), &mut files);
    let mut failures = Vec::new();
    for file in &files {
        let case: Value = serde_json::from_str(&fs::read_to_string(file).unwrap()).unwrap();
        let name = file.strip_prefix(&root).unwrap().display().to_string();
        let outcome = match case["operation"].as_str().unwrap() {
            "query.list" => query_list(&case["input"]),
            "access.decide" => access_decide(&case["input"]),
            other => panic!("{name}: unexpected operation {other}"),
        };
        let why = match (outcome, case.get("error").and_then(Value::as_str)) {
            (Ok(actual), None) if actual == case["output"] => continue,
            (Ok(actual), None) => {
                let expected = &case["output"];
                match (actual.as_array(), expected.as_array()) {
                    (Some(a), Some(e)) => a
                        .iter()
                        .zip(e)
                        .enumerate()
                        .find(|(_, (x, y))| x != y)
                        .map(|(i, (x, y))| format!("item {i}:\n  got      {x}\n  expected {y}"))
                        .unwrap_or(format!("got {} items, expected {}", a.len(), e.len())),
                    _ => format!("got {actual}, expected {expected}"),
                }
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
        "{} of {} query and access cases pass",
        files.len() - failures.len(),
        files.len()
    );
    assert!(
        failures.is_empty(),
        "failing cases:\n{}",
        failures.join("\n\n")
    );
}
