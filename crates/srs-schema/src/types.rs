//! The engine's data, with the same JSON shape as `src/db/schema-types.ts`.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// A JSON object, in key order.
pub type Object = Map<String, Value>;

/// A schema as loaded from a file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedSchema {
    pub schema: Object,
    pub source: String,
    pub import_path: String,
}

/// A column's SQL definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnSql {
    #[serde(rename = "type")]
    pub sql_type: String,
    pub not_null: bool,
    pub unique: bool,
    pub primary_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

/// A column.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ColumnDef {
    pub key: String,
    pub column_name: String,
    pub schema: Object,
    pub sql: ColumnSql,
    pub required: bool,
    pub injected: bool,
    pub exposed: bool,
}

/// A foreign key.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKeyDef {
    pub columns: Vec<String>,
    pub foreign_table: String,
    pub foreign_columns: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_delete: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_update: Option<String>,
}

/// A table's access rules after defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessConfig {
    pub read: String,
    pub create: String,
    pub visibility: Vec<String>,
    pub default_visibility: String,
    pub shareable: bool,
    pub signed: Vec<String>,
    pub roles: IndexMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inherit: Option<String>,
    pub audited: Vec<String>,
}

/// A built table, or an authored view.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableDef {
    pub key: String,
    pub table_name: String,
    pub id_column: String,
    pub create_sql: String,
    pub index_sql: Vec<String>,
    pub schema: Object,
    pub columns: Vec<ColumnDef>,
    pub is_system: bool,
    pub derived: bool,
    pub exposed: bool,
    pub access: AccessConfig,
    pub relations: Object,
    pub foreign_keys: Vec<ForeignKeyDef>,
    pub unique_constraints: Vec<Vec<String>>,
    pub indexes: Vec<String>,
    pub trigger: String,
    pub guard_triggers: IndexMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_table: Option<String>,
}

/// A view.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewDef {
    pub name: String,
    pub sql: String,
    pub drop_sql: String,
}

/// Everything built from the schemas.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuiltSchema {
    pub tables: IndexMap<String, TableDef>,
    pub ordered_tables: Vec<TableDef>,
    pub authored_views: IndexMap<String, TableDef>,
    pub triggers: IndexMap<String, String>,
    pub views: IndexMap<String, ViewDef>,
}

/// An error with the TypeScript engine's message.
pub type Result<T> = std::result::Result<T, String>;

/// `storedAsJson` in `src/db/schema-types.ts`.
pub fn stored_as_json(property: &Object) -> bool {
    match property.get("type") {
        None => true,
        Some(Value::Array(types)) => types.iter().any(|x| x == "object" || x == "array"),
        Some(other) => other == "object" || other == "array",
    }
}

/// The string in a value, if it is one.
pub fn text<'a>(object: &'a Object, key: &str) -> Option<&'a str> {
    object.get(key).and_then(Value::as_str)
}

/// The object in a value, if it is one.
pub fn child<'a>(object: &'a Object, key: &str) -> Option<&'a Object> {
    object.get(key).and_then(Value::as_object)
}

/// The schema's title.
pub fn title(schema: &Object) -> String {
    text(schema, "title").unwrap_or_default().to_owned()
}

/// `value === true`.
pub fn is_true(object: &Object, key: &str) -> bool {
    object.get(key) == Some(&Value::Bool(true))
}

/// `value === false`.
pub fn is_false(object: &Object, key: &str) -> bool {
    object.get(key) == Some(&Value::Bool(false))
}

/// A JavaScript `typeof` name for a value.
pub fn type_of(value: &Value) -> &'static str {
    match value {
        Value::Null | Value::Array(_) | Value::Object(_) => "object",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
    }
}
