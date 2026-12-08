//! `deriveSchemas` in `src/db/derive-schemas.ts` and `src/db/derive/`:
//! share tables for shareable schemas, foreign key properties for to-one
//! relations, and join tables for to-many relations without an inverse.

use std::collections::HashMap;

use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Map, Value};

use crate::access::normalize_access;
use crate::js::{locale_compare, snake_case};
use crate::types::{child, text, title, type_of, LoadedSchema, Object, Result};

/// The source of schemas SRS derives itself.
pub const DERIVED_SOURCE: &str = "[derived]";
/// The default key column.
pub const DEFAULT_ID: &str = "id";
const DEFAULT_UPDATED_AT: &str = "updated_at";

fn properties(schema: &Object) -> Vec<(String, Value)> {
    child(schema, "properties")
        .map(|p| p.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// `keyColumnOf`: the key column of a schema.
pub fn key_column_of(schema: &Object) -> Result<String> {
    let name = title(schema);
    let marked: Vec<(String, Value)> = properties(schema)
        .into_iter()
        .filter(|(_, p)| p.get("x-primary") == Some(&Value::Bool(true)))
        .collect();
    if marked.len() > 1 {
        let keys: Vec<&str> = marked.iter().map(|(k, _)| k.as_str()).collect();
        return Err(format!(
            "{name}: only one property can be x-primary, found {}",
            keys.join(", ")
        ));
    }
    let Some((key, property)) = marked.into_iter().next() else {
        return Ok(DEFAULT_ID.into());
    };
    let kind = match property.get("type") {
        Some(Value::Array(types)) => types.iter().find(|x| *x != "null").cloned(),
        other => other.cloned(),
    };
    let kind = kind.as_ref().and_then(Value::as_str);
    if kind != Some("integer") && kind != Some("string") {
        return Err(format!(
            "{name}: x-primary property \"{key}\" must be an integer or a string"
        ));
    }
    if let Some(format) = property.get("format") {
        if kind == Some("string") && format != "uuid" {
            return Err(format!(
                "{name}: x-primary property \"{key}\" cannot have format \"{}\"",
                crate::js::to_js_string(format)
            ));
        }
    }
    Ok(snake_case(&key))
}

/// `tableNameOf`.
pub fn table_name_of(schema: &Object) -> String {
    snake_case(&title(schema))
}

fn title_from_table_name(table: &str) -> String {
    table
        .split('_')
        .filter(|x| !x.is_empty())
        .map(|x| {
            let mut chars = x.chars();
            chars
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_default()
                + chars.as_str()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `findProperty`: the property whose snake-cased key is the column.
pub fn find_property(schema: &Object, column: &str) -> Option<(String, Value)> {
    let normalized = snake_case(column);
    properties(schema)
        .into_iter()
        .find(|(key, _)| snake_case(key) == normalized)
}

fn resolve_target_property(target: &Object, table: &str, column: &str) -> Result<Value> {
    let normalized = snake_case(column);
    if let Some((_, property)) = find_property(target, &normalized) {
        return Ok(property);
    }
    if normalized == DEFAULT_ID {
        return Ok(json!({"type": "string", "format": "uuid"}));
    }
    if normalized == DEFAULT_UPDATED_AT {
        return Ok(json!({"type": "string", "format": "date-time"}));
    }
    Err(format!(
        "{}: relation target column \"{table}.{normalized}\" does not exist",
        title(target)
    ))
}

fn foreign_key_property(table: &str, column: &str, target: &Value) -> Value {
    let mut property = Map::new();
    property.insert(
        "description".into(),
        Value::String(format!("Foreign key to {table}.{column}")),
    );
    let kind = target
        .get("type")
        .filter(|x| !x.is_null())
        .cloned()
        .unwrap_or(Value::String("string".into()));
    property.insert("type".into(), kind);
    if let Some(format) = target.get("format").filter(|x| crate::js::truthy(x)) {
        property.insert("format".into(), format.clone());
    }
    if let Some(values) = target.get("enum").filter(|x| crate::js::truthy(x)) {
        property.insert("enum".into(), values.clone());
    }
    Value::Object(property)
}

/// `validateRelation` in `src/db/derive/helpers.ts`.
fn validate_relation(source: &str, label: &str, relation: &Value) -> Result<()> {
    let fail = |message: &str| format!("{source}: relation \"{label}\" {message}");
    let Some(relation) = relation.as_object() else {
        return Err(fail("must be an object"));
    };
    if !text(relation, "table").is_some_and(|x| !x.is_empty()) {
        return Err(fail("needs a table"));
    }
    if !matches!(text(relation, "cardinality"), Some("one" | "many")) {
        return Err(fail("cardinality must be \"one\" or \"many\""));
    }
    for (field, kind) in [
        ("column", "string"),
        ("foreignKey", "string"),
        ("through", "string"),
        ("required", "boolean"),
        ("x-exposed", "boolean"),
    ] {
        if let Some(value) = relation.get(field) {
            if type_of(value) != kind {
                return Err(fail(&format!("{field} must be a {kind}")));
            }
        }
    }
    Ok(())
}

fn has_inverse_one(target: &Object, source_table: &str) -> bool {
    child(target, "x-relations").is_some_and(|relations| {
        relations.values().any(|x| {
            x.get("cardinality") == Some(&json!("one"))
                && x.get("table") == Some(&json!(source_table))
        })
    })
}

/// `normalizePropertyTypes`: a nullable union becomes its one non-null type.
pub fn normalize_property_types(title: &str, property: &mut Value, label: &str) -> Result<()> {
    let Some(object) = property.as_object_mut() else {
        return Ok(());
    };
    if let Some(Value::Array(types)) = object.get("type") {
        let non_null: Vec<Value> = types.iter().filter(|x| *x != "null").cloned().collect();
        if non_null.is_empty() {
            return Err(format!(
                "{title}: property \"{label}\" type must not be \"null\" only"
            ));
        }
        if non_null.len() > 1 {
            let names: Vec<String> = non_null.iter().map(crate::js::to_js_string).collect();
            return Err(format!(
                "{title}: property \"{label}\" type must be a single type, not {}",
                names.join(" or ")
            ));
        }
        object.insert("type".into(), non_null[0].clone());
    }
    if let Some(items) = object.get_mut("items") {
        if crate::js::truthy(items) {
            normalize_property_types(title, items, &format!("{label}[]"))?;
        }
    }
    if let Some(Value::Object(children)) = object.get_mut("properties") {
        for (key, child) in children.iter_mut() {
            normalize_property_types(title, child, &format!("{label}.{key}"))?;
        }
    }
    Ok(())
}

fn derived(schema: Value) -> LoadedSchema {
    let Value::Object(schema) = schema else {
        unreachable!()
    };
    LoadedSchema {
        schema,
        source: DERIVED_SOURCE.into(),
        import_path: DERIVED_SOURCE.into(),
    }
}

fn derive_share_table(source: &Object) -> Result<LoadedSchema> {
    let table = table_name_of(source);
    if table == "user" || table == "user_group" {
        return Err(format!(
            "{}: system tables cannot be shareable",
            title(source)
        ));
    }
    let access = normalize_access(source)?;
    let writes = |list: &[String]| -> Vec<String> {
        list.iter().filter(|x| *x != "read").cloned().collect()
    };
    let key = key_column_of(source)?;
    let target = |name: &str, required: bool| -> Value {
        let mut relation = Map::new();
        relation.insert("table".into(), json!(name));
        relation.insert(
            "column".into(),
            json!(if name == table {
                key.as_str()
            } else {
                DEFAULT_ID
            }),
        );
        relation.insert("cardinality".into(), json!("one"));
        relation.insert("foreignKey".into(), json!(format!("{name}_id")));
        relation.insert("onDelete".into(), json!("cascade"));
        if required {
            relation.insert("required".into(), json!(true));
        } else {
            relation.insert("x-link-any".into(), json!(true));
        }
        Value::Object(relation)
    };
    let mut relations = Map::new();
    relations.insert(table.clone(), target(&table, true));
    relations.insert("user".into(), target("user", false));
    relations.insert("user_group".into(), target("user_group", false));
    Ok(derived(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": format!("{} Share", title(source)),
        "type": "object",
        "additionalProperties": false,
        "description": format!("Read/write grants on {table} rows for users or groups"),
        "properties": {
            "can_read": {"type": "boolean", "default": true},
            "can_write": {"type": "boolean", "default": false}
        },
        "x-relations": relations,
        "x-unique-constraints": [[format!("{table}_id"), "user_id"], [format!("{table}_id"), "user_group_id"]],
        "x-checks": ["(`user_id` IS NULL) <> (`user_group_id` IS NULL)", "`can_read` OR `can_write`"],
        "x-access": {
            "visibility": ["private"],
            "signed": writes(&access.signed),
            "audited": writes(&access.audited)
        }
    })))
}

fn derive_join_table(
    pair: &(String, String),
    through: &str,
    schemas: &HashMap<String, Object>,
) -> Result<LoadedSchema> {
    let (left, right) = pair;
    let right_name = if left == right {
        format!("related_{right}")
    } else {
        right.clone()
    };
    let left_schema = &schemas[left];
    let right_schema = &schemas[right];
    let left_column = format!("{left}_id");
    let right_column = format!("{right_name}_id");
    let left_key = key_column_of(left_schema)?;
    let right_key = key_column_of(right_schema)?;
    let left_target = resolve_target_property(left_schema, left, &left_key)?;
    let right_target = resolve_target_property(right_schema, right, &right_key)?;
    let mut properties = Map::new();
    properties.insert(
        left_column.clone(),
        foreign_key_property(left, &left_key, &left_target),
    );
    properties.insert(
        right_column.clone(),
        foreign_key_property(right, &right_key, &right_target),
    );
    let mut relations = Map::new();
    relations.insert(left.clone(), json!({"table": left, "column": left_key, "cardinality": "one", "foreignKey": left_column, "required": true}));
    relations.insert(right_name.clone(), json!({"table": right, "column": right_key, "cardinality": "one", "foreignKey": right_column, "required": true}));
    Ok(derived(json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "title": title_from_table_name(through),
        "type": "object",
        "additionalProperties": false,
        "description": format!("Join table between {left} and {right}"),
        "properties": properties,
        "required": [left_column, right_column],
        "x-relations": relations,
        "x-unique-constraints": [[left_column, right_column]]
    })))
}

/// A join table to derive: the table pair, the first label, and any names given with `through`.
type Candidate = ((String, String), String, IndexSet<String>);

struct Joined {
    entry: usize,
    label: String,
    pair: (String, String),
    key: String,
}

/// Derive share tables, foreign keys and join tables.
pub fn derive_schemas(base: &[LoadedSchema]) -> Result<Vec<LoadedSchema>> {
    let mut copies: Vec<LoadedSchema> = base.to_vec();
    for entry in copies.iter_mut() {
        let name = title(&entry.schema);
        if let Some(Value::Object(properties)) = entry.schema.get_mut("properties") {
            for (key, property) in properties.iter_mut() {
                normalize_property_types(&name, property, key)?;
            }
        }
    }

    let mut cloned = copies.clone();
    for entry in &copies {
        if normalize_access(&entry.schema)?.shareable {
            cloned.push(derive_share_table(&entry.schema)?);
        }
    }

    let mut by_name: IndexMap<String, usize> = IndexMap::new();
    for (index, entry) in cloned.iter().enumerate() {
        let table = table_name_of(&entry.schema);
        if by_name.contains_key(&table) {
            return Err(format!("Duplicate table name \"{table}\""));
        }
        by_name.insert(table, index);
    }

    for index in 0..cloned.len() {
        let name = title(&cloned[index].schema);
        let labels: Vec<String> = child(&cloned[index].schema, "x-relations")
            .map(|r| r.keys().cloned().collect())
            .unwrap_or_default();
        for label in labels {
            let relation = cloned[index].schema["x-relations"][&label].clone();
            validate_relation(&name, &label, &relation)?;
            let mut relation = relation.as_object().unwrap().clone();
            let table = snake_case(text(&relation, "table").unwrap());
            relation.insert("table".into(), json!(table));
            let Some(&target_index) = by_name.get(&table) else {
                return Err(format!(
                    "{name}: relation \"{label}\" targets unknown table \"{table}\""
                ));
            };
            let target_schema = cloned[target_index].schema.clone();
            let column = match text(&relation, "column") {
                Some(column) => snake_case(column),
                None => snake_case(&key_column_of(&target_schema)?),
            };
            relation.insert("column".into(), json!(column));
            let target_property = resolve_target_property(&target_schema, &table, &column)?;
            let schema = &mut cloned[index].schema;
            if text(&relation, "cardinality") == Some("one") {
                let foreign_key = snake_case(
                    &text(&relation, "foreignKey")
                        .map(str::to_owned)
                        .unwrap_or(format!("{table}_{column}")),
                );
                relation.insert("foreignKey".into(), json!(foreign_key));
                let existing = find_property(schema, &foreign_key);
                if existing.is_none() {
                    let mut properties = child(schema, "properties").cloned().unwrap_or_default();
                    properties.insert(
                        foreign_key.clone(),
                        foreign_key_property(&table, &column, &target_property),
                    );
                    schema.insert("properties".into(), Value::Object(properties));
                }
                if relation.get("required").is_some_and(crate::js::truthy) {
                    let mut required: IndexSet<Value> = match schema.get("required") {
                        Some(Value::Array(items)) => items.iter().cloned().collect(),
                        _ => IndexSet::new(),
                    };
                    required.insert(json!(existing.map(|(key, _)| key).unwrap_or(foreign_key)));
                    schema.insert(
                        "required".into(),
                        Value::Array(required.into_iter().collect()),
                    );
                }
            } else if let Some(through) = relation.get("through").filter(|x| crate::js::truthy(x)) {
                let through = snake_case(through.as_str().unwrap_or_default());
                relation.insert("through".into(), json!(through));
            }
            schema["x-relations"][&label] = Value::Object(relation);
        }
    }

    let schemas: HashMap<String, Object> = by_name
        .iter()
        .map(|(name, &index)| (name.clone(), cloned[index].schema.clone()))
        .collect();

    let mut joined = Vec::new();
    for (index, entry) in cloned.iter().enumerate() {
        let source_table = table_name_of(&entry.schema);
        for (label, relation) in child(&entry.schema, "x-relations")
            .cloned()
            .unwrap_or_default()
        {
            let table = text(relation.as_object().unwrap(), "table")
                .unwrap()
                .to_owned();
            if relation.get("cardinality") != Some(&json!("many"))
                || has_inverse_one(&schemas[&table], &source_table)
            {
                continue;
            }
            let mut pair = [source_table.clone(), table];
            pair.sort();
            let [first, second] = pair;
            let key = if first == second {
                format!("{first}::{second}::{label}")
            } else {
                format!("{first}::{second}")
            };
            joined.push(Joined {
                entry: index,
                label,
                pair: (first, second),
                key,
            });
        }
    }

    let mut candidates: IndexMap<String, Candidate> = IndexMap::new();
    for item in &joined {
        let candidate = candidates
            .entry(item.key.clone())
            .or_insert_with(|| (item.pair.clone(), item.label.clone(), IndexSet::new()));
        if let Some(through) = cloned[item.entry].schema["x-relations"][&item.label]
            .get("through")
            .and_then(Value::as_str)
        {
            if !through.is_empty() {
                candidate.2.insert(through.to_owned());
            }
        }
    }

    let mut sorted: Vec<_> = candidates.into_iter().collect();
    sorted.sort_by(|(a, _), (b, _)| locale_compare(a, b));
    let mut used: std::collections::HashSet<String> = by_name.keys().cloned().collect();
    let mut join_tables = Vec::new();
    for (key, (pair, label, explicit)) in sorted {
        if explicit.len() > 1 {
            return Err(format!(
                "Conflicting join table names for {} and {}: {}",
                pair.0,
                pair.1,
                explicit.iter().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        let through = explicit.first().cloned().unwrap_or_else(|| {
            if pair.0 == pair.1 {
                format!("{}_{}", pair.0, snake_case(&label))
            } else {
                format!("{}_{}", pair.0, pair.1)
            }
        });
        if used.contains(&through) {
            return Err(format!("Join table name \"{through}\" is already in use"));
        }
        used.insert(through.clone());
        for item in joined.iter().filter(|x| x.key == key) {
            cloned[item.entry].schema["x-relations"][&item.label]["through"] = json!(through);
        }
        join_tables.push(derive_join_table(&pair, &through, &schemas)?);
    }

    cloned.extend(join_tables);
    Ok(cloned)
}
