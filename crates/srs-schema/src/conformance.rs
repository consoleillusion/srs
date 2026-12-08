//! The schema conformance operations (`schema.build`, `schema.migrate`), as
//! `spec/conformance/engine-operations.ts` defines them for TypeScript, so
//! the Rust engine is checked against the same cases.

use std::collections::HashSet;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;
use serde_json::{json, Value};

use crate::build::build_schema;
use crate::load::{load_schemas, load_values, sort_loaded, LoadOptions};
use crate::migration::{database_objects, plan_migration, state_of};
use crate::types::{BuiltSchema, LoadedSchema};

/// A case's outcome: its output, or a failure code and message.
pub type Outcome = Result<Value, (String, String)>;

fn build_errors() -> &'static [(Regex, &'static str)] {
    static ERRORS: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new();
    ERRORS.get_or_init(|| {
        [
            (r"only one property can be x-primary", "several-keys"),
            (
                r#"x-primary property "[^"]+" must be an integer or a string"#,
                "bad-key-type",
            ),
            (
                r#"x-primary property "[^"]+" cannot have format"#,
                "bad-key-format",
            ),
            (r#"cannot also be a column "id""#, "key-and-id"),
            (r"targets unknown table", "unknown-relation-table"),
            (r"duplicate column", "duplicate-column"),
            (r"Duplicate table name", "duplicate-table"),
            (r"cannot use x-link-any", "link-any-without-join"),
            (r"x-access inherit", "bad-inherit"),
            (
                r#"foreign key column "[^"]+" does not exist"#,
                "missing-foreign-key-column",
            ),
            (
                r"needs a join table or an inverse one relation|needs a join table",
                "many-without-join",
            ),
            (
                r"unknown SRS keyword|unsupported keyword|: must ",
                "invalid-schema",
            ),
        ]
        .into_iter()
        .map(|(pattern, code)| (Regex::new(pattern).unwrap(), code))
        .collect()
    })
}

/// The failure code a build error message maps to, as the TypeScript runner maps it.
pub fn error_code(message: &str) -> Option<&'static str> {
    build_errors()
        .iter()
        .find(|(pattern, _)| pattern.is_match(message))
        .map(|(_, code)| *code)
}

fn system_root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/schema/system")
}

/// Load the system schemas and inline ones, as `load` does in TypeScript.
pub fn load_inline(schemas: &[Value]) -> Result<Vec<LoadedSchema>, String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut loaded = load_schemas(&LoadOptions {
        targets: vec![],
        system_root: system_root(),
        package_root: root.clone(),
        cwd: root,
    })?;
    let values = schemas
        .iter()
        .enumerate()
        .map(|(i, v)| {
            (
                format!("inline/{i:02}.json"),
                format!("inline/{i:02}.json"),
                v.clone(),
            )
        })
        .collect();
    loaded.extend(load_values(values)?);
    sort_loaded(&mut loaded);
    Ok(loaded)
}

fn build(schemas: &[Value]) -> Result<BuiltSchema, (String, String)> {
    load_inline(schemas)
        .and_then(|loaded| build_schema(&loaded))
        .map_err(|message| {
            let code = error_code(&message).unwrap_or("error").to_owned();
            (code, message)
        })
}

fn objects_of(built: &BuiltSchema, system: &HashSet<String>, only: &str) -> Value {
    let owner = |key: &str| {
        let name = &key[key.find(':').map_or(0, |i| i + 1)..];
        system.iter().any(|table| {
            name == table
                || name == format!("{table}_view")
                || name == format!("{table}_updated")
                || name.starts_with(&format!("{table}_no_"))
        })
    };
    Value::Array(
        database_objects(built)
            .into_iter()
            .filter(|x| owner(&x.key) == (only == "system"))
            .map(|x| json!({"key": x.key, "statements": x.statements}))
            .collect(),
    )
}

fn schemas_of(input: &Value, key: &str) -> Vec<Value> {
    input[key].as_array().cloned().unwrap_or_default()
}

/// Run a schema operation, or `None` when the operation is not a schema one.
pub fn run(operation: &str, input: &Value) -> Option<Outcome> {
    Some(match operation {
        "schema.build" => (|| {
            let system: HashSet<String> = build(&[])?
                .ordered_tables
                .iter()
                .map(|x| x.table_name.clone())
                .collect();
            let built = build(&schemas_of(input, "schemas"))?;
            Ok(objects_of(
                &built,
                &system,
                input["only"].as_str().unwrap_or("user"),
            ))
        })(),
        "schema.migrate" => (|| {
            let before = database_objects(&build(&schemas_of(input, "before"))?);
            let after = database_objects(&build(&schemas_of(input, "after"))?);
            let plan =
                plan_migration(&after, &state_of(&before)).map_err(|m| ("error".to_owned(), m))?;
            Ok(json!(plan))
        })(),
        _ => return None,
    })
}
