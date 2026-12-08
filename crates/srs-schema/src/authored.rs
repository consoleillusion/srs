//! Authored views (`x-view`), as `src/db/build/view.ts`.

use std::collections::{HashMap, HashSet};

use indexmap::{IndexMap, IndexSet};
use serde_json::Value;

use crate::access::normalize_access;
use crate::build::relation_foreign_key;
use crate::columns::{build_column, validate_exposure};
use crate::derive::normalize_property_types;
use crate::js::{pascal_case, snake_case};
use crate::types::{
    child, is_false, is_true, text, title, AccessConfig, ColumnDef, LoadedSchema, Object, Result,
    TableDef, ViewDef,
};
use crate::views::{
    inverse_of, join_foreign_keys, json_object, json_value, quote, reference, view_value, ROW_KEY,
};

#[derive(Clone)]
struct Hop {
    table: TableDef,
    relation: Object,
    target: TableDef,
    join: Option<TableDef>,
}

enum Source {
    Column {
        hops: Vec<Hop>,
        column: Box<ColumnDef>,
    },
    Relation {
        table: Box<TableDef>,
        target: Box<TableDef>,
        hops: Vec<Hop>,
        relation: Object,
    },
}

fn need<'a>(
    map: &'a HashMap<String, TableDef>,
    name: &str,
    message: String,
) -> Result<&'a TableDef> {
    map.get(name).ok_or(message)
}

fn find_relation(table: &TableDef, name: &str) -> Option<Object> {
    let normalized = snake_case(name);
    table
        .relations
        .iter()
        .find(|(label, _)| *label == name || snake_case(label) == normalized)
        .and_then(|(_, r)| r.as_object().cloned())
}

fn hop_of(
    title: &str,
    key: &str,
    table: &TableDef,
    relation: &Object,
    tables: &HashMap<String, TableDef>,
) -> Result<Hop> {
    let target_name = text(relation, "table").unwrap_or_default();
    let target = need(
        tables,
        target_name,
        format!("{title}: property \"{key}\" relation targets unknown table \"{target_name}\""),
    )?;
    if !target.exposed {
        return Err(format!(
            "{title}: property \"{key}\" relation targets hidden table \"{target_name}\""
        ));
    }
    let Some(through) = text(relation, "through").filter(|x| !x.is_empty()) else {
        return Ok(Hop {
            table: table.clone(),
            relation: relation.clone(),
            target: target.clone(),
            join: None,
        });
    };
    let join = need(
        tables,
        through,
        format!("{title}: property \"{key}\" join table \"{through}\" does not exist"),
    )?;
    if !join.exposed {
        return Err(format!(
            "{title}: property \"{key}\" join table \"{through}\" is hidden"
        ));
    }
    Ok(Hop {
        table: table.clone(),
        relation: relation.clone(),
        target: target.clone(),
        join: Some(join.clone()),
    })
}

fn resolve_source(
    title: &str,
    key: &str,
    base: &TableDef,
    path: &str,
    tables: &HashMap<String, TableDef>,
) -> Result<Source> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.len() < 2 || snake_case(segments[0]) != base.table_name {
        return Err(format!(
            "{title}: property \"{key}\" x-source must start with \"{}.\"",
            base.table_name
        ));
    }
    let mut table = base.clone();
    let mut hops = Vec::new();
    for index in 1..segments.len() {
        let name = segments[index];
        let last = index == segments.len() - 1;
        if last {
            if let Some(column) = table
                .columns
                .iter()
                .find(|x| x.column_name == snake_case(name))
            {
                if !column.exposed {
                    return Err(format!(
                        "{title}: property \"{key}\" x-source names hidden column \"{}.{}\"",
                        table.table_name, column.column_name
                    ));
                }
                return Ok(Source::Column {
                    hops,
                    column: Box::new(column.clone()),
                });
            }
        }
        let Some(relation) = find_relation(&table, name) else {
            return Err(format!(
                "{title}: property \"{key}\" x-source names unknown {} \"{name}\" on \"{}\"",
                if last {
                    "column or relation"
                } else {
                    "relation"
                },
                table.table_name
            ));
        };
        if is_false(&relation, "exposed") {
            return Err(format!(
                "{title}: property \"{key}\" x-source names hidden relation \"{name}\" on \"{}\"",
                table.table_name
            ));
        }
        let hop = hop_of(title, key, &table, &relation, tables)?;
        if last {
            return Ok(Source::Relation {
                table: Box::new(table),
                target: Box::new(hop.target),
                hops,
                relation,
            });
        }
        table = hop.target.clone();
        hops.push(hop);
    }
    Err(format!("{title}: property \"{key}\" x-source is invalid"))
}

fn wrap_hop(
    hop: &Hop,
    parent: &str,
    target_alias: &str,
    join_alias: &str,
    inner: &str,
) -> Result<String> {
    let relation = &hop.relation;
    let into = format!(
        "FROM {} AS {}",
        quote(&hop.target.table_name),
        quote(target_alias)
    );
    if text(relation, "cardinality") == Some("one") {
        return Ok(format!(
            "(SELECT {inner} {into} WHERE {} = {} LIMIT 1)",
            reference(target_alias, text(relation, "column").unwrap_or("id")),
            reference(parent, &relation_foreign_key(relation))
        ));
    }
    if let Some(through) = text(relation, "through").filter(|x| !x.is_empty()) {
        let Some(join) = &hop.join else {
            return Err(format!(
                "{}: join table \"{through}\" does not exist",
                hop.table.table_name
            ));
        };
        let (Some(source), Some(target)) =
            join_foreign_keys(join, &hop.table.table_name, &hop.target.table_name)
        else {
            return Err(format!(
                "{}: join table \"{through}\" needs foreign keys to both tables",
                hop.table.table_name
            ));
        };
        return Ok(format!(
            "(SELECT coalesce(json_group_array({inner}), json('[]')) {into} JOIN {} AS {} ON {} = {} WHERE {} = {})",
            quote(through),
            quote(join_alias),
            reference(join_alias, &target.columns[0]),
            reference(target_alias, &target.foreign_columns[0]),
            reference(join_alias, &source.columns[0]),
            reference(parent, &source.foreign_columns[0])
        ));
    }
    let Some(inverse) = inverse_of(&hop.target, &hop.table.table_name) else {
        return Err(format!(
            "{}: many relation to \"{}\" needs a join table or an inverse one relation",
            hop.table.table_name, hop.target.table_name
        ));
    };
    Ok(format!(
        "(SELECT coalesce(json_group_array({inner}), json('[]')) {into} WHERE {} = {})",
        reference(target_alias, &relation_foreign_key(inverse)),
        reference(parent, text(inverse, "column").unwrap_or("id"))
    ))
}

fn through_hops(
    hops: &[Hop],
    leaf: &dyn Fn(&str) -> String,
    depth: usize,
    parent: &str,
) -> Result<String> {
    let Some(hop) = hops.get(depth) else {
        return Ok(leaf(parent));
    };
    let target_alias = format!("r{depth}");
    let inner = through_hops(hops, leaf, depth + 1, &target_alias)?;
    wrap_hop(hop, parent, &target_alias, &format!("j{depth}"), &inner)
}

fn require_scope_property(
    schema: &Object,
    base: &TableDef,
    column: &str,
    format: Option<&str>,
) -> Result<()> {
    let name = title(schema);
    let found =
        child(schema, "properties").and_then(|p| p.iter().find(|(k, _)| snake_case(k) == column));
    let Some((key, property)) = found else {
        return Err(format!("{name}: views must expose \"{column}\""));
    };
    if property.get("x-exposed") == Some(&Value::Bool(false)) {
        return Err(format!("{name}: view property \"{key}\" cannot be hidden"));
    }
    let expected = format!("{}.{column}", base.table_name);
    if property.get("x-source").and_then(Value::as_str) != Some(expected.as_str()) {
        return Err(format!("{name}: \"{key}\" must source \"{expected}\""));
    }
    if let Some(format) = format {
        if property.get("format").and_then(Value::as_str) != Some(format) {
            return Err(format!("{name}: \"{key}\" must use format \"{format}\""));
        }
    }
    Ok(())
}

/// Authored views, by name, with their view SQL.
pub fn build_authored_views(
    loaded: &[LoadedSchema],
    tables: &HashMap<String, TableDef>,
    reserved: &HashSet<String>,
) -> Result<(IndexMap<String, TableDef>, IndexMap<String, ViewDef>)> {
    let mut authored = IndexMap::new();
    let mut views = IndexMap::new();
    let mut used = HashSet::new();

    for entry in loaded {
        let mut schema = entry.schema.clone();
        let name_title = title(&schema);
        if let Some(Value::Object(properties)) = schema.get_mut("properties") {
            for (key, property) in properties.iter_mut() {
                normalize_property_types(&name_title, property, key)?;
            }
        }
        validate_exposure(&name_title, schema.get("x-exposed"), "view")?;
        if !text(&schema, "x-source").is_some_and(|x| !x.is_empty()) {
            return Err(format!(
                "{name_title}: x-view schemas need an x-source table"
            ));
        }
        if schema.contains_key("x-relations") {
            return Err(format!(
                "{name_title}: views declare relations as properties with x-source"
            ));
        }
        let view_access = normalize_access(&schema)?;
        if view_access.shareable {
            return Err(format!("{name_title}: views cannot be shareable"));
        }
        if view_access.inherit.is_some() {
            return Err(format!("{name_title}: views cannot inherit access"));
        }
        if let Some(create) = child(&schema, "x-access").and_then(|a| a.get("create")) {
            if create != "none" {
                return Err(format!(
                    "{name_title}: views are read-only; x-access create must be \"none\""
                ));
            }
        }

        let name = snake_case(&name_title);
        if reserved.contains(&name) {
            return Err(format!(
                "{name_title}: view name \"{name}\" is already in use"
            ));
        }
        if !used.insert(name.clone()) {
            return Err(format!("Duplicate view name \"{name}\""));
        }
        let source_table = snake_case(text(&schema, "x-source").unwrap());
        let base = need(
            tables,
            &source_table,
            format!("{name_title}: x-source table \"{source_table}\" does not exist"),
        )?;
        if !base.exposed {
            return Err(format!(
                "{name_title}: x-source table \"{source_table}\" is hidden"
            ));
        }

        let signed: IndexSet<String> = base
            .access
            .signed
            .iter()
            .chain(&view_access.signed)
            .cloned()
            .collect();
        let access = AccessConfig {
            read: if base.access.read == "public" && view_access.read == "public" {
                "public"
            } else {
                "session"
            }
            .into(),
            signed: signed.into_iter().collect(),
            roles: base.access.roles.clone(),
            create: "none".into(),
            ..view_access
        };

        let mut columns: Vec<ColumnDef> = Vec::new();
        let mut relations = Object::new();
        let mut select = Vec::new();
        let mut column_names = HashSet::new();
        let mut labels = HashSet::new();
        let required: HashSet<String> = match schema.get("required") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(Value::as_str)
                .map(snake_case)
                .collect(),
            _ => HashSet::new(),
        };

        for (key, property) in child(&schema, "properties").cloned().unwrap_or_default() {
            let property = property.as_object().cloned().unwrap_or_default();
            let Some(path) = text(&property, "x-source").filter(|x| !x.is_empty()) else {
                return Err(format!(
                    "{name_title}: property \"{key}\" needs an x-source path"
                ));
            };
            match resolve_source(&name_title, &key, base, path, tables)? {
                Source::Column { hops, column } => {
                    let column_name = snake_case(&key);
                    if column_names.contains(&column_name) {
                        return Err(format!("{name_title}: duplicate column \"{column_name}\""));
                    }
                    if hops
                        .iter()
                        .any(|x| text(&x.relation, "cardinality") == Some("many"))
                    {
                        return Err(format!(
                            "{name_title}: property \"{key}\" x-source crosses a to-many relation, which would produce an array of values"
                        ));
                    }
                    column_names.insert(column_name.clone());
                    let is_required = required.contains(&column_name);
                    let exposed = !is_false(&property, "x-exposed");
                    let sql = build_column(&key, &property, is_required, snake_case(&key) == "id");
                    columns.push(ColumnDef {
                        key: key.clone(),
                        column_name: column_name.clone(),
                        schema: property.clone(),
                        sql,
                        required: is_required,
                        injected: false,
                        exposed,
                    });
                    if exposed {
                        let value = if hops.is_empty() {
                            view_value(&column, "t")
                        } else {
                            through_hops(
                                &hops,
                                &|alias| {
                                    json_value(&column, &reference(alias, &column.column_name))
                                },
                                0,
                                "t",
                            )?
                        };
                        select.push(format!("{value} AS {}", quote(&column_name)));
                    }
                }
                Source::Relation {
                    table,
                    target,
                    hops,
                    relation,
                } => {
                    let label = key.clone();
                    if column_names.contains(&label) || labels.contains(&label) {
                        return Err(format!(
                            "{name_title}: property \"{key}\" conflicts with another property"
                        ));
                    }
                    labels.insert(label.clone());
                    if !hops.is_empty() {
                        return Err(format!(
                            "{name_title}: relation property \"{key}\" must name a relation of \"{}\"",
                            base.table_name
                        ));
                    }
                    let is_array = text(&property, "type") == Some("array");
                    if text(&relation, "cardinality") == Some("many") && !is_array {
                        return Err(format!("{name_title}: relation property \"{key}\" is to-many; its type must be array"));
                    }
                    if text(&relation, "cardinality") == Some("one") && is_array {
                        return Err(format!("{name_title}: relation property \"{key}\" is to-one; its type must not be array"));
                    }
                    let exposed = !is_false(&property, "x-exposed");
                    let mut copy = relation.clone();
                    copy.insert("exposed".into(), Value::Bool(exposed));
                    relations.insert(label.clone(), Value::Object(copy));
                    if exposed {
                        let final_hop = hop_of(&name_title, &key, &table, &relation, tables)?;
                        let mut all = hops.clone();
                        all.push(final_hop);
                        let value = through_hops(
                            &all,
                            &|alias| json_object(&target, alias, false),
                            0,
                            "t",
                        )?;
                        select.push(format!("{value} AS {}", quote(&label)));
                    }
                }
            }
        }

        if base.id_column != "id" {
            return Err(format!(
                "{name_title}: authored views need a base table keyed by a uuid id; \"{}\" is keyed by \"{}\"",
                base.table_name, base.id_column
            ));
        }
        require_scope_property(&schema, base, "id", Some("uuid"))?;
        require_scope_property(&schema, base, "owner", Some("uuid"))?;
        require_scope_property(&schema, base, "visibility", None)?;

        let mut entries = vec![format!("{} AS {}", reference("t", "id"), quote(ROW_KEY))];
        entries.extend(select);
        let sql = format!(
            "CREATE VIEW {} AS\nSELECT\n  {}\nFROM {} AS {}",
            quote(&name),
            entries.join(",\n  "),
            quote(&base.table_name),
            quote("t")
        );
        let definition = TableDef {
            key: pascal_case(&name_title),
            table_name: name.clone(),
            id_column: "id".into(),
            create_sql: String::new(),
            index_sql: vec![],
            is_system: is_true(&schema, "x-system"),
            derived: false,
            exposed: !is_false(&schema, "x-exposed"),
            schema,
            columns,
            access,
            relations,
            foreign_keys: vec![],
            unique_constraints: vec![],
            indexes: vec![],
            trigger: String::new(),
            guard_triggers: IndexMap::new(),
            source_table: Some(base.table_name.clone()),
        };
        authored.insert(name.clone(), definition);
        views.insert(
            name.clone(),
            ViewDef {
                drop_sql: format!("DROP VIEW IF EXISTS {};", quote(&name)),
                sql,
                name,
            },
        );
    }
    Ok((authored, views))
}
