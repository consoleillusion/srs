//! Importing an existing SQLite or Turso database: one schema per table, and
//! later its rows, as `src/db/import.ts`. The source file is only read.

use indexmap::IndexMap;
use serde_json::{json, Map, Value as Json};
use srs_schema::types::TableDef;
use srs_store::embedded::Embedded;
use srs_store::Value;

use crate::db::{Db, Row};
use crate::util::{is_uuid, uuid_bytes};

/// Tables SRS keeps for itself.
pub const SYSTEM_TABLES: [&str; 9] = [
    "audit_log",
    "auth_limit",
    "key",
    "request_nonce",
    "schema",
    "user",
    "user_group",
    "user_group_membership",
    "user_role",
];
const SYSTEM_COLUMNS: [&str; 3] = ["owner", "visibility", "updated_at"];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Convert {
    None,
    Boolean,
    DateTime,
    Uuid,
    Json,
}

/// How one source column is carried over.
#[derive(Clone, Debug)]
pub struct ColumnPlan {
    pub source: String,
    pub target: String,
    pub property: Map<String, Json>,
    pub convert: Convert,
}

/// How one source table is carried over.
#[derive(Clone, Debug)]
pub struct TablePlan {
    pub source: String,
    pub target: String,
    pub schema: Map<String, Json>,
    pub columns: Vec<ColumnPlan>,
}

/// The whole import.
pub struct ImportPlan {
    pub tables: Vec<TablePlan>,
    pub notes: Vec<String>,
}

#[derive(Clone)]
struct SourceColumn {
    name: String,
    kind: String,
    notnull: bool,
    default: Option<String>,
    pk: i64,
}

struct Source {
    db: Embedded,
}

impl Source {
    async fn open(file: &str) -> Result<Self, String> {
        if !std::path::Path::new(file).exists() {
            return Err(format!("{file}: no such file"));
        }
        Ok(Self {
            db: Embedded::open_read_only(file)
                .await
                .map_err(|e| e.message)?,
        })
    }

    async fn all(&self, sql: &str) -> Result<Vec<Row>, String> {
        let outcome = self.db.query(sql, vec![]).await.map_err(|e| e.message)?;
        Ok(outcome
            .rows
            .into_iter()
            .map(|values| outcome.columns.iter().cloned().zip(values).collect())
            .collect())
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

fn hash(value: &str) -> i32 {
    // `[...value].reduce((h, c) => (h * 31 + c.charCodeAt(0)) | 0, 7)`
    value.chars().fold(7i32, |h, c| {
        let mut units = [0u16; 2];
        h.wrapping_mul(31)
            .wrapping_add(i32::from(c.encode_utf16(&mut units)[0]))
    })
}

fn safe_name(
    name: &str,
    reserved: &[&str],
    suffix: &str,
    notes: &mut Vec<String>,
    what: &str,
) -> String {
    let mut target = srs_schema::js::snake_case(name);
    if target.is_empty() {
        target = format!("{what}_{}", hash(name).unsigned_abs());
    }
    if reserved.contains(&target.as_str()) {
        notes.push(format!("{what} \"{name}\" is named like an SRS {what}; it is imported as \"{target}{suffix}\"."));
        target = format!("{target}{suffix}");
    } else if target != name {
        notes.push(format!("{what} \"{name}\" is imported as \"{target}\"."));
    }
    target
}

fn text(row: &Row, column: &str) -> String {
    match row.get(column) {
        Some(Value::Text(t)) => t.clone(),
        Some(Value::Integer(i)) => i.to_string(),
        _ => String::new(),
    }
}

fn integer(row: &Row, column: &str) -> i64 {
    match row.get(column) {
        Some(Value::Integer(i)) => *i,
        Some(Value::Real(f)) => *f as i64,
        _ => 0,
    }
}

fn property_for(
    column: &SourceColumn,
    table: &str,
    notes: &mut Vec<String>,
) -> (Map<String, Json>, Convert) {
    let kind = column.kind.to_uppercase();
    let object = |value: Json| value.as_object().cloned().unwrap();
    let length = kind
        .split_once('(')
        .and_then(|(_, rest)| rest.split_once(')'))
        .map(|(n, _)| n.trim())
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if kind == "UUID" {
        return (
            object(json!({ "type": "string", "format": "uuid" })),
            Convert::Uuid,
        );
    }
    if kind == "JSON" || kind == "JSONB" {
        notes.push(format!("{table}.{} ({}) keeps any JSON value; give it a type in the schema if its values have one shape.", column.name, column.kind));
        return (
            object(
                json!({ "description": format!("Any JSON value, imported from the {} column \"{}\".", column.kind, column.name) }),
            ),
            Convert::Json,
        );
    }
    if kind.contains("BOOL") {
        return (object(json!({ "type": "boolean" })), Convert::Boolean);
    }
    if kind.contains("DATE") || kind.contains("TIME") {
        notes.push(format!(
            "{table}.{} ({}) becomes a date-time; values are converted to SRS timestamps, and text that is not a date stops the copy.",
            column.name, column.kind
        ));
        return (
            object(json!({ "type": "string", "format": "date-time" })),
            Convert::DateTime,
        );
    }
    if kind.contains("INT") {
        return (object(json!({ "type": "integer" })), Convert::None);
    }
    if kind.contains("CHAR") || kind.contains("CLOB") || kind.contains("TEXT") {
        let mut property = object(json!({ "type": "string" }));
        if let Some(length) = length {
            property.insert(
                "maxLength".into(),
                json!(length.parse::<u64>().unwrap_or(0)),
            );
        }
        return (property, Convert::None);
    }
    if kind.is_empty() || kind.contains("BLOB") {
        notes.push(format!(
            "{table}.{} has no type or is a BLOB; it is imported as bytes (hex in JSON).",
            column.name
        ));
        return (
            object(json!({ "type": "string", "format": "byte" })),
            Convert::None,
        );
    }
    if kind.contains("REAL") || kind.contains("FLOA") || kind.contains("DOUB") {
        return (object(json!({ "type": "number" })), Convert::None);
    }
    notes.push(format!(
        "{table}.{} ({}) becomes a number; exact decimals may lose precision.",
        column.name, column.kind
    ));
    (object(json!({ "type": "number" })), Convert::None)
}

fn kind_of(property: &Map<String, Json>) -> Option<&str> {
    property.get("type").and_then(Json::as_str)
}

fn plain_string(property: &Map<String, Json>) -> bool {
    kind_of(property) == Some("string") && !property.contains_key("format")
}

fn default_of(value: Option<&str>, property: &Map<String, Json>) -> Option<Json> {
    let value = value?;
    if value.len() >= 2 && value.starts_with('\'') && value.ends_with('\'') {
        let text = value[1..value.len() - 1].replace("''", "'");
        return plain_string(property).then_some(Json::String(text));
    }
    let numeric = {
        let unsigned = value.strip_prefix('-').unwrap_or(value);
        match unsigned.split_once('.') {
            Some((a, b)) => {
                !a.is_empty()
                    && !b.is_empty()
                    && a.bytes().all(|x| x.is_ascii_digit())
                    && b.bytes().all(|x| x.is_ascii_digit())
            }
            None => !unsigned.is_empty() && unsigned.bytes().all(|x| x.is_ascii_digit()),
        }
    };
    if numeric {
        return match kind_of(property) {
            Some("boolean") => Some(Json::Bool(value != "0")),
            Some("integer" | "number") => value
                .parse::<f64>()
                .ok()
                .and_then(serde_json::Number::from_f64)
                .map(|n| {
                    let f = n.as_f64().unwrap();
                    if f.fract() == 0.0 && f.abs() < 9e15 {
                        json!(f as i64)
                    } else {
                        Json::Number(n)
                    }
                }),
            _ => None,
        };
    }
    if (value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false"))
        && kind_of(property) == Some("boolean")
    {
        return Some(Json::Bool(value.eq_ignore_ascii_case("true")));
    }
    None
}

fn on_delete(value: &str) -> Option<&'static str> {
    match value.to_uppercase().as_str() {
        "CASCADE" => Some("cascade"),
        "RESTRICT" => Some("restrict"),
        "SET NULL" => Some("set null"),
        "SET DEFAULT" => Some("set default"),
        _ => None,
    }
}

fn has_word(sql: &str, words: &[&str]) -> bool {
    let upper = sql.to_uppercase();
    let tokens: Vec<&str> = upper
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .filter(|x| !x.is_empty())
        .collect();
    tokens.windows(words.len()).any(|w| w == words)
}

fn has_check(sql: &str) -> bool {
    let upper = sql.to_uppercase();
    let bytes = upper.as_bytes();
    upper.match_indices("CHECK").any(|(at, _)| {
        let before = at == 0 || !(bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        let rest = upper[at + 5..].trim_start();
        before && rest.starts_with('(')
    })
}

/// `titleFromTableName`.
fn title_from_table_name(name: &str) -> String {
    name.split('_')
        .filter(|x| !x.is_empty())
        .map(|x| {
            let mut chars = x.chars();
            chars.next().map_or_else(String::new, |c| {
                c.to_uppercase().collect::<String>() + chars.as_str()
            })
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `planImport`.
pub async fn plan_import(file: &str) -> Result<ImportPlan, String> {
    let source = Source::open(file).await?;
    let mut notes = Vec::new();
    let names: Vec<(String, String)> = source
        .all("SELECT name, sql FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")
        .await?
        .iter()
        .map(|row| (text(row, "name"), text(row, "sql")))
        .collect();
    for other in source
        .all("SELECT type, name FROM sqlite_schema WHERE type IN ('view', 'trigger') ORDER BY name")
        .await?
    {
        notes.push(format!(
            "The {} \"{}\" is not imported.",
            text(&other, "type"),
            text(&other, "name")
        ));
    }
    let mut table_names: IndexMap<String, String> = IndexMap::new();
    for (name, _) in &names {
        let target = safe_name(name, &SYSTEM_TABLES, "_imported", &mut notes, "table");
        table_names.insert(name.clone(), target);
    }
    let mut column_info: IndexMap<String, Vec<SourceColumn>> = IndexMap::new();
    for (name, _) in &names {
        let columns = source
            .all(&format!("PRAGMA table_info({})", quote(name)))
            .await?
            .iter()
            .map(|row| SourceColumn {
                name: text(row, "name"),
                kind: text(row, "type"),
                notnull: integer(row, "notnull") != 0,
                default: match row.get("dflt_value") {
                    Some(Value::Null) | None => None,
                    Some(_) => Some(text(row, "dflt_value")),
                },
                pk: integer(row, "pk"),
            })
            .collect();
        column_info.insert(name.clone(), columns);
    }
    let table_named = |table: &str| {
        names
            .iter()
            .find(|(n, _)| same_name(n, table))
            .map(|(n, _)| n.clone())
    };
    let columns_of = |table: &str| {
        column_info
            .get(&table_named(table).unwrap_or_else(|| table.to_owned()))
            .cloned()
            .unwrap_or_default()
    };
    let key_of = |table: &str| {
        let pk: Vec<SourceColumn> = columns_of(table).into_iter().filter(|x| x.pk > 0).collect();
        (pk.len() == 1).then(|| pk[0].name.clone())
    };

    let mut tables = Vec::new();
    for (name, sql) in &names {
        let target = table_names[name].clone();
        if has_word(sql, &["WITHOUT", "ROWID"]) {
            notes.push(format!(
                "{name} is a WITHOUT ROWID table; it is imported as an ordinary table."
            ));
        }
        if has_check(sql) {
            notes.push(format!(
                "{name} has CHECK constraints; they are not imported."
            ));
        }
        let source_columns = columns_of(name);
        let pk: Vec<&SourceColumn> = source_columns.iter().filter(|x| x.pk > 0).collect();
        let mut columns: Vec<ColumnPlan> = Vec::new();
        let mut properties: Map<String, Json> = Map::new();
        let mut required: Vec<String> = Vec::new();

        for column in &source_columns {
            let is_key = pk.len() == 1 && column.pk > 0;
            let (mut property, convert) = property_for(column, name, &mut notes);
            if is_key && property.get("format").and_then(Json::as_str) == Some("uuid") {
                if column.name != "id" {
                    notes.push(format!("{name}.{} is a uuid primary key; it becomes the row id \"id\", keeping its values.", column.name));
                }
                columns.push(ColumnPlan {
                    source: column.name.clone(),
                    target: "id".into(),
                    property,
                    convert,
                });
                continue;
            }
            let mut reserved: Vec<&str> = SYSTEM_COLUMNS.to_vec();
            if !is_key {
                reserved.push("id");
            }
            let column_name = safe_name(&column.name, &reserved, "_source", &mut notes, "column");
            let fallback = default_of(column.default.as_deref(), &property);
            if let (Some(default), None) = (&column.default, &fallback) {
                notes.push(format!(
                    "{name}.{} has the default {default}, which is not imported.",
                    column.name
                ));
            }
            if let Some(fallback) = fallback {
                property.insert("default".into(), fallback);
            }
            if is_key {
                if matches!(kind_of(&property), Some("integer")) || plain_string(&property) {
                    property.insert("x-primary".into(), Json::Bool(true));
                } else {
                    notes.push(format!(
                        "{name}.{} is the primary key but is not an integer or text; rows get a new uuid id and it is kept as a unique column.",
                        column.name
                    ));
                }
            }
            if is_key && !property.contains_key("x-primary") {
                property.insert("x-unique".into(), Json::Bool(true));
            }
            if (column.notnull || (pk.len() > 1 && column.pk > 0)) && !is_key {
                required.push(column_name.clone());
            }
            properties.insert(column_name.clone(), Json::Object(property.clone()));
            columns.push(ColumnPlan {
                source: column.name.clone(),
                target: column_name,
                property,
                convert,
            });
        }
        if pk.len() > 1 {
            notes.push(format!(
                "{name} has a composite primary key ({}); rows get a new uuid id and the columns are kept unique together.",
                pk.iter().map(|x| x.name.as_str()).collect::<Vec<_>>().join(", ")
            ));
        }
        if pk.is_empty() {
            notes.push(format!(
                "{name} has no primary key; rows get a new uuid id."
            ));
        }

        let mut unique: Vec<Vec<String>> = if pk.len() > 1 {
            vec![pk
                .iter()
                .map(|x| {
                    columns
                        .iter()
                        .find(|c| c.source == x.name)
                        .unwrap()
                        .target
                        .clone()
                })
                .collect()]
        } else {
            vec![]
        };
        let indexes = source
            .all(&format!("PRAGMA index_list({})", quote(name)))
            .await?;
        for index in &indexes {
            if integer(index, "unique") == 0 || text(index, "origin") == "pk" {
                continue;
            }
            let parts: Vec<Option<String>> = source
                .all(&format!(
                    "PRAGMA index_info({})",
                    quote(&text(index, "name"))
                ))
                .await?
                .iter()
                .map(|row| match row.get("name") {
                    Some(Value::Text(t)) => Some(t.clone()),
                    _ => None,
                })
                .collect();
            if parts.iter().any(Option::is_none) {
                notes.push(format!(
                    "The unique index {} on {name} uses an expression; it is not imported.",
                    text(index, "name")
                ));
                continue;
            }
            let targets: Vec<String> = parts
                .iter()
                .map(|x| {
                    columns
                        .iter()
                        .find(|c| same_name(&c.source, x.as_ref().unwrap()))
                        .unwrap()
                        .target
                        .clone()
                })
                .collect();
            if targets.len() == 1 {
                if let Some(Json::Object(property)) = properties.get_mut(&targets[0]) {
                    property.insert("x-unique".into(), Json::Bool(true));
                }
            } else {
                unique.push(targets);
            }
        }
        for index in &indexes {
            if integer(index, "unique") == 0 && text(index, "origin") == "c" {
                notes.push(format!("The index {} on {name} is not imported; SRS indexes foreign keys and owners itself.", text(index, "name")));
            }
        }

        let mut relations: Map<String, Json> = Map::new();
        let foreign_keys = source
            .all(&format!("PRAGMA foreign_key_list({})", quote(name)))
            .await?;
        let mut ids: Vec<i64> = Vec::new();
        for key in &foreign_keys {
            let id = integer(key, "id");
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        for id in ids {
            let parts: Vec<&Row> = foreign_keys
                .iter()
                .filter(|x| integer(x, "id") == id)
                .collect();
            let first = parts[0];
            let raw_table = text(first, "table");
            let first_table = table_named(&raw_table).unwrap_or_else(|| raw_table.clone());
            let target_key = key_of(&first_table);
            let to_raw = match first.get("to") {
                Some(Value::Text(t)) => Some(t.clone()),
                _ => None,
            };
            let to = to_raw
                .as_ref()
                .and_then(|to| {
                    columns_of(&first_table)
                        .into_iter()
                        .find(|x| same_name(&x.name, to))
                        .map(|x| x.name)
                })
                .or(target_key.clone());
            let label = format!(
                "{name}.{}",
                parts
                    .iter()
                    .map(|x| text(x, "from"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            if parts.len() > 1 {
                notes.push(format!("The foreign key {label} → {first_table} has several columns; it is kept as plain columns."));
                continue;
            }
            if table_named(&first_table).is_none() {
                notes.push(format!("The foreign key {label} → {first_table} targets a missing table; it is kept as a plain column."));
                continue;
            }
            if to != target_key {
                notes.push(format!(
                    "The foreign key {label} → {first_table}.{} does not reference that table's primary key; it is kept as a plain column.",
                    to.clone().unwrap_or_else(|| "undefined".into())
                ));
                continue;
            }
            let target_table = table_names[&first_table].clone();
            let from = text(first, "from");
            let Some(from_index) = columns.iter().position(|c| same_name(&c.source, &from)) else {
                continue;
            };
            let to = to.unwrap_or_default();
            let target_column = columns_of(&first_table)
                .into_iter()
                .find(|x| x.name == to)
                .unwrap();
            let (target_property, _) = property_for(&target_column, &first_table, &mut Vec::new());
            let delete = on_delete(&text(first, "on_delete"));
            let from_target = columns[from_index].target.clone();
            if target_property.get("format").and_then(Json::as_str) == Some("uuid") {
                let mut relation = target_table.clone();
                if relations.contains_key(&relation) || properties.contains_key(&relation) {
                    relation = format!("{from_target}_{target_table}");
                }
                properties.shift_remove(&from_target);
                let not_null = required.iter().position(|x| *x == from_target);
                if let Some(at) = not_null {
                    required.remove(at);
                }
                columns[from_index].property = json!({ "type": "string", "format": "uuid" })
                    .as_object()
                    .cloned()
                    .unwrap();
                columns[from_index].convert = Convert::Uuid;
                let mut config = json!({ "table": target_table, "cardinality": "one", "foreignKey": from_target });
                if not_null.is_some() {
                    config["required"] = Json::Bool(true);
                }
                if let Some(delete) = delete {
                    config["onDelete"] = json!(delete);
                }
                relations.insert(relation, config);
                continue;
            }
            if kind_of(&target_property) != Some("integer") && !plain_string(&target_property) {
                notes.push(format!("The foreign key {label} → {first_table} targets a key SRS cannot use; it is kept as a plain column."));
                continue;
            }
            let mut relation = target_table.clone();
            if relations.contains_key(&relation) || properties.contains_key(&relation) {
                relation = format!("{from_target}_{target_table}");
            }
            let mut property = target_property.clone();
            if let Some(default) = columns[from_index].property.get("default").cloned() {
                property.insert("default".into(), default);
            }
            columns[from_index].property = property.clone();
            properties.insert(from_target.clone(), Json::Object(property));
            let mut config =
                json!({ "table": target_table, "cardinality": "one", "foreignKey": from_target });
            if let Some(delete) = delete {
                config["onDelete"] = json!(delete);
            }
            relations.insert(relation, config);
        }

        let title = title_from_table_name(&target);
        if srs_schema::js::snake_case(&title) != target {
            notes.push(format!(
                "{name}: the table name \"{target}\" may not survive as a title; check the schema."
            ));
        }
        let mut schema = Map::new();
        schema.insert(
            "$schema".into(),
            json!("https://json-schema.org/draft/2020-12/schema"),
        );
        schema.insert("title".into(), json!(title));
        schema.insert("type".into(), json!("object"));
        schema.insert("additionalProperties".into(), json!(false));
        schema.insert(
            "description".into(),
            json!(format!("Imported from the table \"{name}\". Rows are private to their owner until x-access says otherwise.")),
        );
        schema.insert("properties".into(), Json::Object(properties));
        if !required.is_empty() {
            schema.insert("required".into(), json!(required));
        }
        if !relations.is_empty() {
            schema.insert("x-relations".into(), Json::Object(relations));
        }
        if !unique.is_empty() {
            schema.insert("x-unique-constraints".into(), json!(unique));
        }
        tables.push(TablePlan {
            source: name.clone(),
            target,
            schema,
            columns,
        });
    }
    source.db.close().await;
    Ok(ImportPlan { tables, notes })
}

/// Whether text ends with `T` and a time with no zone: `THH:MM`, `THH:MM:SS` or `THH:MM:SS.f`.
fn ends_with_time(text: &str) -> bool {
    let Some((_, tail)) = text.rsplit_once('T') else {
        return false;
    };
    let (core, fraction) = match tail.split_once('.') {
        Some((core, fraction)) => (core, Some(fraction)),
        None => (tail, None),
    };
    let parts: Vec<&str> = core.split(':').collect();
    let two_digits = |p: &&str| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit());
    match fraction {
        Some(f) => {
            parts.len() == 3
                && parts.iter().all(two_digits)
                && !f.is_empty()
                && f.bytes().all(|b| b.is_ascii_digit())
        }
        None => (parts.len() == 2 || parts.len() == 3) && parts.iter().all(two_digits),
    }
}

fn convert_value(column: &ColumnPlan, value: &Value, at: &str) -> Result<Value, String> {
    if matches!(value, Value::Null) {
        return Ok(Value::Null);
    }
    match column.convert {
        Convert::Boolean => {
            let truthy = match value {
                Value::Integer(i) => *i != 0,
                Value::Real(f) => *f != 0.0 && !f.is_nan(),
                Value::Text(t) => !t.is_empty(),
                Value::Blob(_) => true,
                Value::Null => false,
            };
            return Ok(Value::Integer(i64::from(truthy)));
        }
        Convert::DateTime => {
            let number = match value {
                Value::Integer(i) => Some(*i as f64),
                Value::Real(f) => Some(*f),
                _ => None,
            };
            if let Some(n) = number {
                return Ok(Value::Integer(
                    (if n > 1e11 { n } else { n * 1000.0 }).trunc() as i64,
                ));
            }
            let raw = match value {
                Value::Text(t) => t.clone(),
                Value::Blob(b) => String::from_utf8_lossy(b).into_owned(),
                _ => String::new(),
            };
            let mut text = raw.trim().replacen(' ', "T", 1);
            if ends_with_time(&text) {
                text.push('Z');
            }
            return srs_schema::js::date_parse(&text)
                .map(Value::Integer)
                .ok_or_else(|| format!("{at}: \"{raw}\" is not a date"));
        }
        Convert::Json => {
            let Value::Text(text) = value else {
                return Err(format!(
                    "{at}: binary JSONB cannot be read; convert the column with json() first"
                ));
            };
            if serde_json::from_str::<Json>(text).is_err() {
                return Err(format!(
                    "{at}: \"{}\" is not JSON",
                    text.chars().take(40).collect::<String>()
                ));
            }
            return Ok(value.clone());
        }
        Convert::Uuid => {
            return match value {
                Value::Blob(b) if b.len() == 16 => Ok(value.clone()),
                Value::Text(t) if is_uuid(t) => Ok(Value::Blob(uuid_bytes(t).unwrap())),
                other => Err(format!(
                    "{at}: \"{}\" is not a uuid",
                    match other {
                        Value::Text(t) => t.clone(),
                        Value::Integer(i) => i.to_string(),
                        Value::Real(f) => f.to_string(),
                        _ => "[bytes]".into(),
                    }
                )),
            };
        }
        Convert::None => {}
    }
    if column.property.get("format").and_then(Json::as_str) == Some("byte") {
        if let Value::Text(t) = value {
            return Ok(Value::Blob(t.as_bytes().to_vec()));
        }
    }
    Ok(value.clone())
}

async fn insert(
    db: &Db,
    table: &str,
    values: IndexMap<String, Value>,
    key: &str,
) -> Result<(), String> {
    let mut row = values;
    if key == "id" && !row.contains_key(key) {
        let mut with_key = IndexMap::new();
        with_key.insert(
            key.to_owned(),
            Value::Blob(uuid_bytes(&crate::util::new_uuid()).unwrap()),
        );
        with_key.extend(row);
        row = with_key;
    }
    let names: Vec<String> = row.keys().map(|k| srs_schema::views::quote(k)).collect();
    let sql = format!(
        "INSERT INTO {} ({}) VALUES ({}) RETURNING {}",
        srs_schema::views::quote(table),
        names.join(", "),
        names.iter().map(|_| "?").collect::<Vec<_>>().join(", "),
        srs_schema::views::quote(key)
    );
    db.get(&sql, row.into_values().collect())
        .await
        .map(|_| ())
        .map_err(|e| e.message)
}

/// `copyRows`: the rows of every planned table, owned by `owner`, in one transaction.
pub async fn copy_rows(
    file: &str,
    plan: &ImportPlan,
    db: &Db,
    tables: &[TableDef],
    owner: &str,
) -> Result<IndexMap<String, u64>, String> {
    let by_name: IndexMap<&str, &TableDef> =
        tables.iter().map(|x| (x.table_name.as_str(), x)).collect();
    let mut order: Vec<String> = Vec::new();
    fn visit(
        name: &str,
        path: &mut Vec<String>,
        order: &mut Vec<String>,
        by_name: &IndexMap<&str, &TableDef>,
    ) {
        if order.iter().any(|x| x == name) || path.iter().any(|x| x == name) {
            return;
        }
        if let Some(table) = by_name.get(name) {
            for key in &table.foreign_keys {
                if key.foreign_table != name {
                    path.push(name.to_owned());
                    visit(&key.foreign_table, path, order, by_name);
                    path.pop();
                }
            }
        }
        order.push(name.to_owned());
    }
    for table in &plan.tables {
        visit(&table.target, &mut Vec::new(), &mut order, &by_name);
    }
    let missing: Vec<&str> = plan
        .tables
        .iter()
        .filter(|x| !by_name.contains_key(x.target.as_str()))
        .map(|x| x.target.as_str())
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "These tables are not in the schemas: {}. Run import without --data again, then init, or remove them from the source.",
            missing.join(", ")
        ));
    }
    let mut planned: Vec<&TablePlan> = plan.tables.iter().collect();
    planned.sort_by_key(|x| {
        order
            .iter()
            .position(|o| *o == x.target)
            .unwrap_or(usize::MAX)
    });
    for table in &planned {
        let existing = db
            .get(
                &format!("SELECT count(*) AS n FROM {}", quote(&table.target)),
                vec![],
            )
            .await
            .map_err(|e| e.message)?;
        if existing
            .and_then(|row| crate::db::number(&row, "n"))
            .unwrap_or(0.0)
            > 0.0
        {
            return Err(format!(
                "{} already has rows; import copies into empty tables only.",
                table.target
            ));
        }
    }
    let source = Source::open(file).await?;
    let owner_id = Value::Blob(uuid_bytes(owner).ok_or("Expected a UUID")?);
    let mut counts = IndexMap::new();
    let tx = db.begin().await.map_err(|e| e.message)?;
    let result = async {
        for table in &planned {
            let definition = by_name[table.target.as_str()];
            let columns: Vec<&ColumnPlan> = table
                .columns
                .iter()
                .filter(|x| definition.columns.iter().any(|c| c.column_name == x.target))
                .collect();
            let rows = source
                .all(&format!("SELECT * FROM {}", quote(&table.source)))
                .await?;
            let mut count = 0;
            for row in rows {
                let mut values = IndexMap::new();
                values.insert("owner".to_owned(), owner_id.clone());
                for column in &columns {
                    let value = row.get(&column.source).cloned().unwrap_or(Value::Null);
                    values.insert(
                        column.target.clone(),
                        convert_value(
                            column,
                            &value,
                            &format!("{}.{}", table.source, column.source),
                        )?,
                    );
                }
                insert(&tx, &table.target, values, &definition.id_column).await?;
                count += 1;
            }
            counts.insert(table.target.clone(), count);
            let mut audit = IndexMap::new();
            audit.insert("actor".to_owned(), owner_id.clone());
            audit.insert("action".to_owned(), Value::Text("import".into()));
            audit.insert("resource".to_owned(), Value::Text(table.target.clone()));
            audit.insert("resource_id".to_owned(), Value::Null);
            insert(&tx, "audit_log", audit, "id").await?;
        }
        Ok::<(), String>(())
    }
    .await;
    source.db.close().await;
    match result {
        Ok(()) => {
            tx.commit().await.map_err(|e| e.message)?;
            Ok(counts)
        }
        Err(error) => {
            tx.rollback().await;
            Err(error)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_and_rowid_words() {
        assert!(has_check(
            "CREATE TABLE p (price NUMERIC, CHECK (price >= 0))"
        ));
        assert!(!has_check("CREATE TABLE p (checked INTEGER)"));
        assert!(has_word(
            "CREATE TABLE t (a) WITHOUT  ROWID",
            &["WITHOUT", "ROWID"]
        ));
    }

    #[test]
    fn times_without_zones() {
        assert!(ends_with_time("2024-05-01T10:00:00"));
        assert!(ends_with_time("2024-05-01T10:00"));
        assert!(ends_with_time("2024-05-01T10:00:00.5"));
        assert!(!ends_with_time("2024-07-01T09:00:00Z"));
        assert!(!ends_with_time("2024-05-01"));
    }

    #[test]
    fn defaults() {
        let integer = json!({ "type": "integer" }).as_object().cloned().unwrap();
        let boolean = json!({ "type": "boolean" }).as_object().cloned().unwrap();
        let string = json!({ "type": "string" }).as_object().cloned().unwrap();
        assert_eq!(default_of(Some("1"), &integer), Some(json!(1)));
        assert_eq!(default_of(Some("1"), &boolean), Some(json!(true)));
        assert_eq!(default_of(Some("'it''s'"), &string), Some(json!("it's")));
        assert_eq!(default_of(Some("CURRENT_TIMESTAMP"), &string), None);
    }
}
