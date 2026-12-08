//! Migration planning, as `src/db/migration-plan.ts`.

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use crate::build::create_table_sql;
use crate::types::{BuiltSchema, Result, TableDef};

/// A database object and the statements that create it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DbObject {
    pub key: String,
    pub statements: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
    #[serde(skip)]
    table: Option<TableDef>,
}

/// What a migration state file records for each object.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ObjectRecord {
    pub statements: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub columns: Option<Vec<String>>,
}

/// Recorded objects, by key.
pub type ObjectState = IndexMap<String, ObjectRecord>;

fn quote(name: &str) -> String {
    format!("`{name}`")
}

fn rebuild_table(table: &TableDef, previous: &[String]) -> Result<Vec<String>> {
    let name = quote(&table.table_name);
    let temporary = quote(&format!("__new_{}", table.table_name));
    let kept: Vec<String> = table
        .columns
        .iter()
        .map(|x| x.column_name.clone())
        .filter(|x| previous.contains(x))
        .map(|x| quote(&x))
        .collect();
    let kept = kept.join(", ");
    let mut out = vec![create_table_sql(
        table,
        &format!("__new_{}", table.table_name),
    )?];
    if !kept.is_empty() {
        out.push(format!(
            "INSERT INTO {temporary} ({kept}) SELECT {kept} FROM {name}"
        ));
    }
    out.push(format!("DROP TABLE {name}"));
    out.push(format!("ALTER TABLE {temporary} RENAME TO {name}"));
    out.extend(table.index_sql.iter().cloned());
    Ok(out)
}

/// Every object a built schema creates, in creation order.
pub fn database_objects(built: &BuiltSchema) -> Vec<DbObject> {
    let mut objects = Vec::new();
    for table in &built.ordered_tables {
        let mut statements = vec![table.create_sql.clone()];
        statements.extend(table.index_sql.iter().cloned());
        objects.push(DbObject {
            key: format!("table:{}", table.table_name),
            statements,
            columns: Some(
                table
                    .columns
                    .iter()
                    .map(|x| x.column_name.clone())
                    .collect(),
            ),
            table: Some(table.clone()),
        });
    }
    for table in &built.ordered_tables {
        objects.push(DbObject {
            key: format!("trigger:{}_updated", table.table_name),
            statements: vec![table.trigger.clone()],
            columns: None,
            table: None,
        });
    }
    for table in &built.ordered_tables {
        for (name, sql) in &table.guard_triggers {
            objects.push(DbObject {
                key: format!("trigger:{name}"),
                statements: vec![sql.clone()],
                columns: None,
                table: None,
            });
        }
    }
    for view in built.views.values() {
        objects.push(DbObject {
            key: format!("view:{}", view.name),
            statements: vec![view.sql.clone()],
            columns: None,
            table: None,
        });
    }
    objects
}

/// The state file for a list of objects.
pub fn state_of(objects: &[DbObject]) -> ObjectState {
    objects
        .iter()
        .map(|x| {
            (
                x.key.clone(),
                ObjectRecord {
                    statements: x.statements.clone(),
                    columns: x.columns.clone(),
                },
            )
        })
        .collect()
}

fn is_table(key: &str) -> bool {
    key.starts_with("table:")
}

fn drop_sql(key: &str) -> String {
    let (kind, name) = key.split_once(':').unwrap_or((key, ""));
    format!("DROP {} IF EXISTS {}", kind.to_uppercase(), quote(name))
}

/// The statements that take a database from `recorded` to `wanted`.
pub fn plan_migration(wanted: &[DbObject], recorded: &ObjectState) -> Result<Vec<String>> {
    let same = |object: &DbObject| {
        recorded
            .get(&object.key)
            .is_some_and(|r| r.statements == object.statements)
    };
    let wanted_keys: IndexSet<&str> = wanted.iter().map(|x| x.key.as_str()).collect();
    let gone_tables: Vec<&String> = recorded
        .keys()
        .filter(|x| is_table(x) && !wanted_keys.contains(x.as_str()))
        .collect();
    let tables: Vec<&DbObject> = wanted.iter().filter(|x| is_table(&x.key)).collect();
    let tables_changed = !gone_tables.is_empty()
        || tables
            .iter()
            .any(|x| recorded.contains_key(&x.key) && !same(x));
    let derived: Vec<&DbObject> = wanted.iter().filter(|x| !is_table(&x.key)).collect();
    let to_create: Vec<&DbObject> = derived
        .into_iter()
        .filter(|x| tables_changed || !same(x))
        .collect();
    let gone_derived: Vec<&String> = recorded
        .keys()
        .filter(|x| !is_table(x) && !wanted_keys.contains(x.as_str()))
        .collect();

    let mut drops: IndexSet<String> = IndexSet::new();
    for key in gone_derived
        .iter()
        .map(|x| x.as_str())
        .chain(to_create.iter().map(|x| x.key.as_str()))
    {
        drops.insert(drop_sql(key));
    }
    let mut out: Vec<String> = drops.into_iter().collect();
    out.extend(gone_tables.iter().map(|x| drop_sql(x)));
    for table in tables.iter().filter(|x| !same(x)) {
        match recorded.get(&table.key) {
            Some(previous) => out.extend(rebuild_table(
                table
                    .table
                    .as_ref()
                    .expect("table objects carry their table"),
                previous.columns.as_deref().unwrap_or(&[]),
            )?),
            None => out.extend(table.statements.iter().cloned()),
        }
    }
    for object in to_create {
        out.extend(object.statements.iter().cloned());
    }
    Ok(out)
}
