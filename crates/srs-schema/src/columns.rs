//! Columns and triggers, as `src/db/build/columns.ts`.

use indexmap::IndexMap;
use serde_json::Value;

use crate::js::{date_parse, snake_case, stringify, to_js_string, truthy};
use crate::types::{stored_as_json, text, ColumnSql, Object, Result};

const UUID_DEFAULT: &str = "(uuid7())";
const TIMESTAMP_DEFAULT: &str = "(cast((julianday('now') - 2440587.5)*86400000 as integer))";

/// The trigger that keeps `updated_at` current.
pub fn create_updated_trigger(table: &str, id_column: &str) -> String {
    let condition = if id_column == "id" {
        "id = OLD.id".to_owned()
    } else {
        format!("`{id_column}` = OLD.`{id_column}`")
    };
    format!(
        "CREATE TRIGGER IF NOT EXISTS `{table}_updated`\nAFTER UPDATE ON `{table}`\nFOR EACH ROW\nWHEN NEW.updated_at = OLD.updated_at\nBEGIN\n    UPDATE `{table}`\n    SET updated_at = CAST(\n      (julianday('now') - 2440587.5) * 86400000 AS INTEGER\n    )\n    WHERE {condition};\nEND;"
    )
}

/// The triggers that make a table append-only.
pub fn create_append_only_triggers(table: &str) -> IndexMap<String, String> {
    ["update", "delete"]
        .iter()
        .map(|operation| {
            (
                format!("{table}_no_{operation}"),
                format!(
                    "CREATE TRIGGER IF NOT EXISTS `{table}_no_{operation}`\nBEFORE {} ON `{table}`\nFOR EACH ROW\nBEGIN SELECT RAISE(ABORT, '{table} is append-only'); END;",
                    operation.to_uppercase()
                ),
            )
        })
        .collect()
}

/// `x-exposed`, when given, must be a boolean.
pub fn validate_exposure(title: &str, value: Option<&Value>, label: &str) -> Result<()> {
    match value {
        None | Some(Value::Bool(_)) => Ok(()),
        Some(_) => Err(format!("{title}: {label} x-exposed must be a boolean")),
    }
}

fn quoted(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn default_sql(value: &Value, property: &Object) -> Option<String> {
    if stored_as_json(property) {
        return Some(quoted(&stringify(value)));
    }
    if text(property, "format") == Some("date-time") {
        return value
            .as_str()
            .and_then(date_parse)
            .map(|millis| millis.to_string());
    }
    if text(property, "type") == Some("boolean") {
        return Some(if truthy(value) { "1" } else { "0" }.to_owned());
    }
    Some(match value {
        Value::String(s) => quoted(s),
        other => to_js_string(other),
    })
}

fn type_of(property: &Object) -> &'static str {
    match (text(property, "format"), text(property, "type")) {
        (Some("uuid" | "byte"), _) => "blob",
        (Some("date-time"), _) => "integer",
        (_, Some("integer" | "boolean")) => "integer",
        (_, Some("number")) => "real",
        _ => "text",
    }
}

/// `buildColumn`.
pub fn build_column(key: &str, property: &Object, required: bool, is_key: bool) -> ColumnSql {
    let column = snake_case(key);
    let is_updated_at = column == "updated_at";
    let fallback = if is_key && text(property, "format") == Some("uuid") {
        Some(UUID_DEFAULT.to_owned())
    } else if is_updated_at {
        Some(TIMESTAMP_DEFAULT.to_owned())
    } else {
        None
    };
    let declared = property
        .get("default")
        .and_then(|value| default_sql(value, property));
    ColumnSql {
        sql_type: type_of(property).to_owned(),
        not_null: required
            || is_updated_at
            || (is_key && text(property, "type") != Some("integer")),
        unique: property.get("x-unique") == Some(&Value::Bool(true)) && !is_key,
        primary_key: is_key,
        default: declared.or(fallback).filter(|x| !x.is_empty()),
    }
}
