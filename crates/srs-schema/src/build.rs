//! `buildSchema` in `src/db/build-schema.ts`, with `src/db/build/plan.ts`,
//! `relations.ts` and `ddl.ts`.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Value};

use crate::access::normalize_access;
use crate::authored::build_authored_views;
use crate::columns::{
    build_column, create_append_only_triggers, create_updated_trigger, validate_exposure,
};
use crate::derive::{derive_schemas, key_column_of, DERIVED_SOURCE};
use crate::js::{locale_compare, pascal_case, snake_case};
use crate::types::{
    child, is_true, text, title, BuiltSchema, ColumnDef, ForeignKeyDef, LoadedSchema, Object,
    Result, TableDef,
};
use crate::views::build_views;

const SYSTEM_SCHEMA_DIR: &str = "src/schema/system/";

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
        ("x-link-any", "boolean"),
    ] {
        if let Some(value) = relation.get(field) {
            if crate::types::type_of(value) != kind {
                return Err(fail(&format!("{field} must be a {kind}")));
            }
        }
    }
    Ok(())
}

/// `foreignKeyColumnOf` in `src/db/build/relations.ts`: snake-cased.
pub fn foreign_key_column_of(relation: &Object) -> String {
    snake_case(&relation_foreign_key(relation))
}

/// `foreignKeyColumnOf` in `src/db/views.ts`: as written.
pub fn relation_foreign_key(relation: &Object) -> String {
    text(relation, "foreignKey")
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{}_{}",
                text(relation, "table").unwrap_or_default(),
                text(relation, "column").unwrap_or("id")
            )
        })
}

fn build_unique_constraints(
    schema: &Object,
    columns: &HashSet<String>,
) -> Result<Vec<Vec<String>>> {
    let name = title(schema);
    let Some(raw) = schema.get("x-unique-constraints") else {
        return Ok(vec![]);
    };
    let Value::Array(entries) = raw else {
        return Err(format!("{name}: x-unique-constraints must be an array"));
    };
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        let valid = entry
            .as_array()
            .is_some_and(|x| !x.is_empty() && x.iter().all(Value::is_string));
        if !valid {
            return Err(format!(
                "{name}: x-unique-constraints[{index}] must be a non-empty array of column names"
            ));
        }
        let list: Vec<String> = entry
            .as_array()
            .unwrap()
            .iter()
            .map(|x| snake_case(x.as_str().unwrap()))
            .collect();
        for column in &list {
            if !columns.contains(column) {
                return Err(format!(
                    "{name}: unique constraint references unknown column \"{column}\""
                ));
            }
        }
        if seen.insert(list.join("::")) {
            result.push(list);
        }
    }
    Ok(result)
}

/// A table before its SQL is written; `TablePlan` in TypeScript.
pub type TablePlan = TableDef;

/// The relations of a plan, which live in its schema.
fn relations_of(schema: &Object) -> Object {
    child(schema, "x-relations").cloned().unwrap_or_default()
}

fn build_table_plan(loaded: &LoadedSchema) -> Result<TablePlan> {
    let schema = &loaded.schema;
    let name = title(schema);
    let declared: Vec<(String, Value)> = child(schema, "properties")
        .map(|p| p.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let access = normalize_access(schema)?;
    let id_column = key_column_of(schema)?;

    let mut system: Vec<(String, Value)> = Vec::new();
    if id_column == "id" {
        system.push((
            "id".into(),
            json!({"type": "string", "format": "uuid", "x-primary": true}),
        ));
    }
    system.push((
        "updated_at".into(),
        json!({"type": "string", "format": "date-time"}),
    ));
    system.push((
        "owner".into(),
        json!({"type": "string", "format": "uuid", "description": "Owner user id"}),
    ));
    if !crate::types::is_false(schema, "x-exposed") {
        system.push((
            "visibility".into(),
            json!({
                "type": "string",
                "enum": access.visibility,
                "default": access.default_visibility,
                "description": "Who can read the row; only the owner can write it"
            }),
        ));
    }
    let is_system_key = |key: &str| system.iter().any(|(n, _)| snake_case(key) == *n);

    let mut ordered: Vec<(String, Value)> = Vec::new();
    if id_column != "id" {
        ordered.extend(
            declared
                .iter()
                .filter(|(k, _)| snake_case(k) == id_column)
                .cloned(),
        );
    }
    for (column, fallback) in &system {
        ordered.push(
            declared
                .iter()
                .find(|(k, _)| snake_case(k) == *column)
                .cloned()
                .unwrap_or((column.clone(), fallback.clone())),
        );
    }
    ordered.extend(
        declared
            .iter()
            .filter(|(k, _)| !is_system_key(k) && snake_case(k) != id_column)
            .cloned(),
    );
    let injected: HashSet<String> = system
        .iter()
        .map(|(n, _)| n.clone())
        .filter(|n| !declared.iter().any(|(k, _)| snake_case(k) == *n))
        .collect();

    validate_exposure(&name, schema.get("x-exposed"), "table")?;

    let required: HashSet<String> = match schema.get("required") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(snake_case)
            .collect(),
        _ => HashSet::new(),
    };
    let mut columns = Vec::new();
    for (key, property) in ordered {
        let column_name = snake_case(&key);
        let property = property.as_object().cloned().unwrap_or_default();
        validate_exposure(
            &name,
            property.get("x-exposed"),
            &format!("property \"{key}\""),
        )?;
        let is_required = required.contains(&column_name)
            || (column_name == id_column && text(&property, "type") != Some("integer"))
            || column_name == "updated_at"
            || column_name == "visibility";
        let sql = build_column(&key, &property, is_required, column_name == id_column);
        columns.push(ColumnDef {
            key,
            injected: injected.contains(&column_name),
            exposed: !crate::types::is_false(&property, "x-exposed"),
            column_name,
            schema: property,
            sql,
            required: is_required,
        });
    }

    let mut names = HashSet::new();
    for column in &columns {
        if !names.insert(column.column_name.clone()) {
            return Err(format!(
                "{name}: duplicate column \"{}\"",
                column.column_name
            ));
        }
    }
    if id_column != "id" && names.contains("id") {
        return Err(format!(
            "{name}: \"{id_column}\" is the x-primary key, so there cannot also be a column \"id\""
        ));
    }

    let relations = relations_of(schema);
    for (label, relation) in &relations {
        validate_relation(&name, label, relation)?;
        let relation = relation.as_object().unwrap();
        if text(relation, "cardinality") == Some("many")
            && !relation.get("through").is_some_and(crate::js::truthy)
            && is_true(relation, "x-link-any")
        {
            return Err(format!(
                "{name}: relation \"{label}\" cannot use x-link-any without a through table"
            ));
        }
    }
    if let Some(inherit) = &access.inherit {
        if relations.get(inherit).and_then(|r| r.get("cardinality")) != Some(&json!("one")) {
            return Err(format!(
                "{name}: x-access inherit \"{inherit}\" must name a to-one relation"
            ));
        }
    }

    let mut foreign_keys = Vec::new();
    for (label, relation) in &relations {
        let relation = relation.as_object().unwrap();
        if text(relation, "cardinality") != Some("one") {
            continue;
        }
        let column = foreign_key_column_of(relation);
        if !names.contains(&column) {
            return Err(format!(
                "{name}: relation \"{label}\" foreign key column \"{column}\" does not exist"
            ));
        }
        let action = |key: &str| {
            text(relation, key)
                .filter(|x| !x.is_empty())
                .map(str::to_owned)
        };
        foreign_keys.push(ForeignKeyDef {
            columns: vec![column],
            foreign_table: text(relation, "table").unwrap().to_owned(),
            foreign_columns: vec![text(relation, "column").unwrap_or("id").to_owned()],
            on_delete: action("onDelete"),
            on_update: action("onUpdate"),
        });
    }

    let unique_constraints = build_unique_constraints(schema, &names)?;
    let indexes: Vec<String> = foreign_keys
        .iter()
        .flat_map(|x| x.columns.clone())
        .chain(["owner".to_owned()])
        .collect::<IndexSet<_>>()
        .into_iter()
        .collect();

    let table_name = snake_case(&name);
    match schema.get("x-append-only") {
        None | Some(Value::Bool(_)) => {}
        Some(_) => return Err(format!("{name}: x-append-only must be a boolean")),
    }

    let derived = loaded.source == DERIVED_SOURCE;
    Ok(TableDef {
        key: pascal_case(&name),
        id_column: id_column.clone(),
        create_sql: String::new(),
        index_sql: vec![],
        schema: schema.clone(),
        columns,
        is_system: is_true(schema, "x-system")
            || (!derived && loaded.import_path.starts_with(SYSTEM_SCHEMA_DIR)),
        derived,
        exposed: !crate::types::is_false(schema, "x-exposed"),
        access,
        relations,
        foreign_keys,
        unique_constraints,
        indexes,
        trigger: create_updated_trigger(&table_name, &id_column),
        guard_triggers: if is_true(schema, "x-append-only") {
            create_append_only_triggers(&table_name)
        } else {
            IndexMap::new()
        },
        source_table: None,
        table_name,
    })
}

fn sort_by_dependencies(plans: &[TablePlan]) -> Result<Vec<usize>> {
    let by_name: HashMap<&str, usize> = plans
        .iter()
        .enumerate()
        .map(|(i, p)| (p.table_name.as_str(), i))
        .collect();
    let mut state: HashMap<usize, bool> = HashMap::new();
    let mut sorted = Vec::new();
    fn visit(
        i: usize,
        plans: &[TablePlan],
        by_name: &HashMap<&str, usize>,
        state: &mut HashMap<usize, bool>,
        sorted: &mut Vec<usize>,
    ) -> Result<()> {
        match state.get(&i) {
            Some(true) => return Ok(()),
            Some(false) => {
                return Err(format!(
                    "Cyclic foreign key dependency involving \"{}\" is not supported yet",
                    plans[i].table_name
                ))
            }
            None => {}
        }
        state.insert(i, false);
        for fk in &plans[i].foreign_keys {
            if fk.foreign_table == plans[i].table_name {
                continue;
            }
            let Some(&target) = by_name.get(fk.foreign_table.as_str()) else {
                return Err(format!(
                    "{}: foreign key references unknown table \"{}\"",
                    plans[i].table_name, fk.foreign_table
                ));
            };
            visit(target, plans, by_name, state, sorted)?;
        }
        state.insert(i, true);
        sorted.push(i);
        Ok(())
    }
    let mut order: Vec<usize> = (0..plans.len()).collect();
    order.sort_by(|&a, &b| locale_compare(&plans[a].table_name, &plans[b].table_name));
    for i in order {
        visit(i, plans, &by_name, &mut state, &mut sorted)?;
    }
    Ok(sorted)
}

fn quote(name: &str) -> String {
    format!("`{name}`")
}

fn column_sql(name: &str, sql: &crate::types::ColumnSql) -> String {
    let mut parts = vec![quote(name), sql.sql_type.clone()];
    if sql.primary_key {
        parts.push("PRIMARY KEY".into());
    }
    if let Some(default) = &sql.default {
        parts.push(format!("DEFAULT {default}"));
    }
    if sql.not_null {
        parts.push("NOT NULL".into());
    }
    if sql.unique {
        parts.push("UNIQUE".into());
    }
    parts.retain(|x| !x.is_empty());
    parts.join(" ")
}

fn constraints(plan: &TablePlan) -> Result<Vec<String>> {
    let table = &plan.table_name;
    let list_of = |names: &[String]| {
        names
            .iter()
            .map(|x| quote(x))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut list = Vec::new();
    for fk in &plan.foreign_keys {
        let mut line = format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {}({})",
            quote(&format!("{table}_{}_fk", fk.columns.join("_"))),
            list_of(&fk.columns),
            quote(&fk.foreign_table),
            list_of(&fk.foreign_columns)
        );
        if let Some(action) = &fk.on_delete {
            line.push_str(&format!(" ON DELETE {}", action.to_uppercase()));
        }
        if let Some(action) = &fk.on_update {
            line.push_str(&format!(" ON UPDATE {}", action.to_uppercase()));
        }
        list.push(line);
    }
    for constraint in &plan.unique_constraints {
        list.push(format!(
            "CONSTRAINT {} UNIQUE({})",
            quote(&format!("{table}_{}_unique", constraint.join("_"))),
            list_of(constraint)
        ));
    }
    if plan.columns.iter().any(|x| x.column_name == "visibility") {
        let values: Vec<String> = plan
            .access
            .visibility
            .iter()
            .map(|x| format!("'{x}'"))
            .collect();
        list.push(format!(
            "CONSTRAINT {} CHECK(`visibility` IN ({}))",
            quote(&format!("{table}_visibility_check")),
            values.join(", ")
        ));
    }
    match plan.schema.get("x-checks") {
        None | Some(Value::Null) => {}
        Some(Value::Array(checks)) if checks.iter().all(Value::is_string) => {
            for (i, check) in checks.iter().enumerate() {
                list.push(format!(
                    "CONSTRAINT {} CHECK({})",
                    quote(&format!("{table}_check_{i}")),
                    check.as_str().unwrap()
                ));
            }
        }
        Some(_) => {
            return Err(format!(
                "{}: x-checks must be a list of SQL expressions",
                title(&plan.schema)
            ))
        }
    }
    Ok(list)
}

/// `createTableSql`.
pub fn create_table_sql(plan: &TablePlan, name: &str) -> Result<String> {
    let mut lines: Vec<String> = plan
        .columns
        .iter()
        .map(|x| column_sql(&x.column_name, &x.sql))
        .collect();
    lines.extend(constraints(plan)?);
    let verb = if name == plan.table_name {
        "CREATE TABLE IF NOT EXISTS"
    } else {
        "CREATE TABLE"
    };
    Ok(format!(
        "{verb} {} (\n  {}\n)",
        quote(name),
        lines.join(",\n  ")
    ))
}

fn create_index_sql(plan: &TablePlan) -> Vec<String> {
    plan.indexes
        .iter()
        .map(|column| {
            format!(
                "CREATE INDEX IF NOT EXISTS {} ON {} ({})",
                quote(&format!("{}_{column}_index", plan.table_name)),
                quote(&plan.table_name),
                quote(column)
            )
        })
        .collect()
}

fn set_relation_exposed(plan: &mut TablePlan, label: &str, exposed: bool) {
    if let Some(Value::Object(relations)) = plan.schema.get_mut("x-relations") {
        if let Some(Value::Object(relation)) = relations.get_mut(label) {
            relation.insert("exposed".into(), Value::Bool(exposed));
        }
    }
    if let Some(Value::Object(relation)) = plan.relations.get_mut(label) {
        relation.insert("exposed".into(), Value::Bool(exposed));
    }
}

/// Build tables and views from loaded schemas.
pub fn build_schema(base: &[LoadedSchema]) -> Result<BuiltSchema> {
    for entry in base {
        match entry.schema.get("x-view") {
            None | Some(Value::Bool(_)) => {}
            Some(_) => {
                return Err(format!(
                    "{}: x-view must be a boolean",
                    title(&entry.schema)
                ))
            }
        }
    }
    let tables_in: Vec<LoadedSchema> = base
        .iter()
        .filter(|x| !is_true(&x.schema, "x-view"))
        .cloned()
        .collect();
    let view_entries: Vec<LoadedSchema> = base
        .iter()
        .filter(|x| is_true(&x.schema, "x-view"))
        .cloned()
        .collect();
    let schemas = derive_schemas(&tables_in)?;
    let mut plans = schemas
        .iter()
        .map(build_table_plan)
        .collect::<Result<Vec<_>>>()?;
    let index_of: HashMap<String, usize> = plans
        .iter()
        .enumerate()
        .map(|(i, p)| (p.table_name.clone(), i))
        .collect();

    for plan in &plans {
        if let Some(owner) = plan.columns.iter().find(|x| x.column_name == "owner") {
            if text(&owner.schema, "format") != Some("uuid") {
                return Err(format!("{}: owner must be a uuid column", plan.table_name));
            }
        }
    }

    if index_of.contains_key("user") {
        for plan in plans.iter_mut() {
            if plan
                .foreign_keys
                .iter()
                .any(|x| x.columns.iter().any(|c| c == "owner"))
            {
                continue;
            }
            plan.foreign_keys.push(ForeignKeyDef {
                columns: vec!["owner".into()],
                foreign_table: "user".into(),
                foreign_columns: vec!["id".into()],
                on_delete: Some("set null".into()),
                on_update: None,
            });
            if !plan.indexes.iter().any(|x| x == "owner") {
                plan.indexes.push("owner".into());
            }
        }
    }

    let exposed_now: HashMap<String, bool> = plans
        .iter()
        .map(|p| (p.table_name.clone(), p.exposed))
        .collect();
    for plan in plans.iter_mut() {
        let updates: Vec<(String, bool)> = plan
            .relations
            .iter()
            .map(|(label, relation)| {
                let target = text(relation.as_object().unwrap(), "table").unwrap_or_default();
                let exposed = plan.exposed
                    && relation.get("x-exposed") != Some(&Value::Bool(false))
                    && *exposed_now.get(target).unwrap_or(&true);
                (label.clone(), exposed)
            })
            .collect();
        for (label, exposed) in updates {
            set_relation_exposed(plan, &label, exposed);
        }
    }

    for i in 0..plans.len() {
        if !plans[i].derived {
            continue;
        }
        let endpoint_hidden = plans[i].foreign_keys.iter().any(|x| {
            index_of
                .get(&x.foreign_table)
                .is_some_and(|&t| !plans[t].exposed)
        });
        let relation_hidden = plans.iter().any(|other| {
            other.relations.values().any(|x| {
                x.get("through").and_then(Value::as_str) == Some(plans[i].table_name.as_str())
                    && x.get("exposed") == Some(&Value::Bool(false))
            })
        });
        if endpoint_hidden || relation_hidden {
            plans[i].exposed = false;
        }
    }

    let exposed_now: HashMap<String, bool> = plans
        .iter()
        .map(|p| (p.table_name.clone(), p.exposed))
        .collect();
    for plan in plans.iter_mut() {
        let hidden: Vec<String> = plan
            .relations
            .iter()
            .filter(|(_, r)| {
                r.get("through")
                    .and_then(Value::as_str)
                    .filter(|t| !t.is_empty())
                    .is_some_and(|t| exposed_now.get(t) == Some(&false))
            })
            .map(|(label, _)| label.clone())
            .collect();
        for label in hidden {
            set_relation_exposed(plan, &label, false);
        }
    }

    let mut keys = HashSet::new();
    let mut names = HashSet::new();
    for plan in &plans {
        if !keys.insert(plan.key.clone()) {
            return Err(format!("Duplicate table export \"{}\"", plan.key));
        }
        if !names.insert(plan.table_name.clone()) {
            return Err(format!("Duplicate table name \"{}\"", plan.table_name));
        }
    }

    let order = sort_by_dependencies(&plans)?;
    let mut built_by_order: Vec<TableDef> = Vec::new();
    for &i in &order {
        let mut table = plans[i].clone();
        table.create_sql = create_table_sql(&table, &table.table_name)?;
        table.index_sql = create_index_sql(&table);
        plans[i] = table.clone();
        built_by_order.push(table);
    }
    let tables: IndexMap<String, TableDef> =
        plans.iter().map(|p| (p.key.clone(), p.clone())).collect();
    let mut ordered = built_by_order.clone();
    ordered.sort_by(|a, b| locale_compare(&a.table_name, &b.table_name));

    let triggers: IndexMap<String, String> = ordered
        .iter()
        .map(|x| (x.table_name.clone(), x.trigger.clone()))
        .collect();
    let generated = build_views(&ordered)?;
    let mut reserved: HashSet<String> = ordered.iter().map(|x| x.table_name.clone()).collect();
    reserved.extend(generated.keys().cloned());
    let by_name: HashMap<String, TableDef> = built_by_order
        .iter()
        .map(|x| (x.table_name.clone(), x.clone()))
        .collect();
    let (authored_views, authored) = build_authored_views(&view_entries, &by_name, &reserved)?;
    let mut views = generated;
    views.extend(authored);
    Ok(BuiltSchema {
        tables,
        ordered_tables: ordered,
        authored_views,
        triggers,
        views,
    })
}
