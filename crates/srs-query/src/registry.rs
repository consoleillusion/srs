//! The resources the API serves, as `src/server/registry.ts`.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;
use srs_schema::types::{text, BuiltSchema, Result, TableDef};
use srs_schema::views::{api_name, quote, select_sql, RelationMode};

/// A relationship a resource serves.
#[derive(Debug, Clone)]
pub struct RelationshipMeta {
    pub label: String,
    pub cardinality: String,
    pub table: String,
    pub resource_type: String,
    pub link_any: bool,
}

/// A resource: a table or an authored view.
#[derive(Debug, Clone)]
pub struct ResourceMeta {
    pub resource_type: String,
    pub table: String,
    pub view: String,
    pub read_only: bool,
    pub definition: TableDef,
    pub columns: Vec<String>,
    pub attributes: Vec<String>,
    pub foreign_key_columns: Vec<String>,
    pub relationships: IndexMap<String, RelationshipMeta>,
    pub select: String,
}

/// Every resource, and the tables behind them.
#[derive(Debug, Clone)]
pub struct Registry {
    pub resources: IndexMap<String, ResourceMeta>,
    pub tables: HashMap<String, TableDef>,
}

impl Registry {
    /// The resource of a type.
    pub fn get(&self, resource_type: &str) -> Option<&ResourceMeta> {
        self.resources.get(resource_type)
    }
}

fn register(
    table: &TableDef,
    view: &str,
    read_only: bool,
    tables: &HashMap<String, TableDef>,
    exposed: &HashSet<String>,
) -> Result<ResourceMeta> {
    let relations: Vec<(&String, &Value)> = table
        .relations
        .iter()
        .filter(|(_, r)| {
            r.get("exposed") != Some(&Value::Bool(false))
                && r.get("table")
                    .and_then(Value::as_str)
                    .is_some_and(|t| exposed.contains(t))
        })
        .collect();
    let labels: HashSet<&String> = relations.iter().map(|(l, _)| *l).collect();
    let foreign_key = |r: &Value| -> Option<String> {
        let r = r.as_object()?;
        (text(r, "cardinality") == Some("one")).then(|| {
            text(r, "foreignKey")
                .filter(|x| !x.is_empty())
                .map(str::to_owned)
        })?
    };
    let relationship_keys: HashSet<String> = relations
        .iter()
        .filter_map(|(_, r)| foreign_key(r))
        .collect();
    let hidden_keys: HashSet<String> = table
        .relations
        .values()
        .filter(|r| r.get("exposed") == Some(&Value::Bool(false)))
        .filter_map(foreign_key)
        .collect();
    let columns: Vec<String> = table
        .columns
        .iter()
        .filter(|c| c.exposed && !hidden_keys.contains(&c.column_name))
        .map(|c| api_name(table, c))
        .collect();
    let attributes: Vec<String> = columns
        .iter()
        .filter(|x| *x != "id" && !labels.contains(x) && !relationship_keys.contains(*x))
        .cloned()
        .collect();
    let relationships: IndexMap<String, RelationshipMeta> = relations
        .iter()
        .map(|(label, r)| {
            let r = r.as_object().unwrap();
            let target = text(r, "table").unwrap_or_default().to_owned();
            (
                (*label).clone(),
                RelationshipMeta {
                    label: (*label).clone(),
                    cardinality: text(r, "cardinality").unwrap_or_default().to_owned(),
                    table: target.clone(),
                    resource_type: target,
                    link_any: r.get("x-link-any") == Some(&Value::Bool(true)),
                },
            )
        })
        .collect();
    let select = if read_only {
        format!("SELECT * FROM {} AS {}", quote(view), quote(view))
    } else {
        select_sql(table, tables, &|_| RelationMode::Full, view)?
    };
    Ok(ResourceMeta {
        resource_type: table.table_name.clone(),
        table: table.table_name.clone(),
        view: view.to_owned(),
        read_only,
        definition: table.clone(),
        columns,
        attributes,
        foreign_key_columns: table
            .foreign_keys
            .iter()
            .flat_map(|x| x.columns.clone())
            .collect::<IndexSet<_>>()
            .into_iter()
            .collect(),
        relationships,
        select,
    })
}

/// `buildRegistry`.
pub fn build_registry(built: &BuiltSchema) -> Result<Registry> {
    let tables: HashMap<String, TableDef> = built
        .ordered_tables
        .iter()
        .map(|x| (x.table_name.clone(), x.clone()))
        .collect();
    let exposed: HashSet<String> = built
        .ordered_tables
        .iter()
        .filter(|x| x.exposed)
        .map(|x| x.table_name.clone())
        .collect();
    let mut resources = IndexMap::new();
    for table in built.ordered_tables.iter().filter(|x| x.exposed) {
        let view = format!("{}_view", table.table_name);
        resources.insert(
            table.table_name.clone(),
            register(table, &view, false, &tables, &exposed)?,
        );
    }
    for view in built.authored_views.values().filter(|x| x.exposed) {
        resources.insert(
            view.table_name.clone(),
            register(view, &view.table_name, true, &tables, &exposed)?,
        );
    }
    Ok(Registry { resources, tables })
}
