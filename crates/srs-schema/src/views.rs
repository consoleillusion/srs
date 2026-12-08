//! Generated views and SQL helpers, as `src/db/views.ts`.

use std::collections::HashMap;

use indexmap::IndexMap;
use serde_json::Value;

use crate::build::relation_foreign_key;
use crate::js::locale_compare;
use crate::types::{
    stored_as_json, text, ColumnDef, ForeignKeyDef, Object, Result, TableDef, ViewDef,
};

/// A quoted identifier; backticks inside are doubled.
pub fn quote(value: &str) -> String {
    format!("`{}`", value.replace('`', "``"))
}

fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// `alias.column`.
pub fn reference(alias: &str, column: &str) -> String {
    format!("{}.{}", quote(alias), quote(column))
}

/// A 16-byte uuid as its text form.
pub fn uuid_string(value: &str) -> String {
    format!(
        "(CASE WHEN {value} IS NULL THEN NULL ELSE (lower(hex(substr({value}, 1, 4))) || '-' || lower(hex(substr({value}, 5, 2))) || '-' || lower(hex(substr({value}, 7, 2))) || '-' || lower(hex(substr({value}, 9, 2))) || '-' || lower(hex(substr({value}, 11, 6)))) END)"
    )
}

/// A column's value as JSON.
pub fn json_value(column: &ColumnDef, value: &str) -> String {
    let schema = &column.schema;
    match text(schema, "format") {
        Some("uuid") => return uuid_string(value),
        Some("byte") => {
            return format!("(CASE WHEN {value} IS NULL THEN NULL ELSE lower(hex({value})) END)")
        }
        _ => {}
    }
    if text(schema, "type") == Some("boolean") {
        return format!("(CASE WHEN {value} IS NULL THEN NULL WHEN {value} THEN json('true') ELSE json('false') END)");
    }
    if stored_as_json(schema) {
        return format!("json({value})");
    }
    value.to_owned()
}

const LIGHT_COLUMNS: [&str; 3] = ["id", "owner", "visibility"];

/// The column that carries the row key in every view.
pub const ROW_KEY: &str = "_key";

/// The column's name in the API: the key column is always `id`.
pub fn api_name(table: &TableDef, column: &ColumnDef) -> String {
    if column.column_name == table.id_column {
        "id".into()
    } else {
        column.column_name.clone()
    }
}

/// A row as a JSON object.
pub fn json_object(table: &TableDef, alias: &str, light: bool) -> String {
    let args: Vec<String> = table
        .columns
        .iter()
        .filter(|c| c.exposed && (!light || LIGHT_COLUMNS.contains(&api_name(table, c).as_str())))
        .flat_map(|c| {
            [
                literal(&api_name(table, c)),
                json_value(c, &reference(alias, &c.column_name)),
            ]
        })
        .collect();
    format!("json_object({})", args.join(", "))
}

/// A column's value in a view.
pub fn view_value(column: &ColumnDef, alias: &str) -> String {
    let value = reference(alias, &column.column_name);
    if text(&column.schema, "format") == Some("uuid") {
        uuid_string(&value)
    } else {
        value
    }
}

/// The join table's foreign keys to the source and target tables.
pub fn join_foreign_keys<'a>(
    join: &'a TableDef,
    source: &str,
    target: &str,
) -> (Option<&'a ForeignKeyDef>, Option<&'a ForeignKeyDef>) {
    let to_source: Vec<&ForeignKeyDef> = join
        .foreign_keys
        .iter()
        .filter(|x| x.foreign_table == source)
        .collect();
    let to_target: Vec<&ForeignKeyDef> = if source == target {
        to_source.iter().skip(1).copied().collect()
    } else {
        join.foreign_keys
            .iter()
            .filter(|x| x.foreign_table == target)
            .collect()
    };
    (to_source.first().copied(), to_target.first().copied())
}

fn need<'a>(
    map: &'a HashMap<String, TableDef>,
    name: &str,
    message: String,
) -> Result<&'a TableDef> {
    map.get(name).ok_or(message)
}

fn grouped_select(target: &TableDef, join_sql: &str, where_sql: &str, light: bool) -> String {
    format!(
        "(SELECT coalesce(json_group_array({}), json('[]')) FROM {} AS {}{join_sql} WHERE {where_sql} ORDER BY {})",
        json_object(target, "r", light),
        quote(&target.table_name),
        quote("r"),
        reference("r", &target.id_column)
    )
}

fn relation_column(relation: &Object) -> String {
    text(relation, "column").unwrap_or("id").to_owned()
}

/// The to-one relation of `target` that points back at `table`.
pub fn inverse_of<'a>(target: &'a TableDef, table: &str) -> Option<&'a Object> {
    target
        .relations
        .values()
        .filter_map(Value::as_object)
        .find(|x| text(x, "cardinality") == Some("one") && text(x, "table") == Some(table))
}

fn one_expression(
    table: &TableDef,
    relation: &Object,
    tables: &HashMap<String, TableDef>,
    light: bool,
    t: &str,
) -> Result<String> {
    let target_name = text(relation, "table").unwrap_or_default();
    let target = need(
        tables,
        target_name,
        format!(
            "{}: relation targets unknown table \"{target_name}\"",
            table.table_name
        ),
    )?;
    Ok(format!(
        "(SELECT {} FROM {} AS {} WHERE {} = {} LIMIT 1)",
        json_object(target, "r", light),
        quote(&target.table_name),
        quote("r"),
        reference("r", &relation_column(relation)),
        reference(t, &relation_foreign_key(relation))
    ))
}

fn many_expression(
    table: &TableDef,
    relation: &Object,
    tables: &HashMap<String, TableDef>,
    light: bool,
    t: &str,
) -> Result<String> {
    let target_name = text(relation, "table").unwrap_or_default();
    let target = need(
        tables,
        target_name,
        format!(
            "{}: relation targets unknown table \"{target_name}\"",
            table.table_name
        ),
    )?;
    if let Some(through) = text(relation, "through").filter(|x| !x.is_empty()) {
        let join = need(
            tables,
            through,
            format!(
                "{}: join table \"{through}\" does not exist",
                table.table_name
            ),
        )?;
        let (Some(source_fk), Some(target_fk)) =
            join_foreign_keys(join, &table.table_name, &target.table_name)
        else {
            return Err(format!(
                "{}: join table \"{through}\" needs foreign keys to both tables",
                table.table_name
            ));
        };
        return Ok(grouped_select(
            target,
            &format!(
                " JOIN {} AS {} ON {} = {}",
                quote(&join.table_name),
                quote("j"),
                reference("j", &target_fk.columns[0]),
                reference("r", &target_fk.foreign_columns[0])
            ),
            &format!(
                "{} = {}",
                reference("j", &source_fk.columns[0]),
                reference(t, &source_fk.foreign_columns[0])
            ),
            light,
        ));
    }
    let Some(inverse) = inverse_of(target, &table.table_name) else {
        return Err(format!(
            "{}: many relation to \"{target_name}\" needs a join table or an inverse one relation",
            table.table_name
        ));
    };
    Ok(grouped_select(
        target,
        "",
        &format!(
            "{} = {}",
            reference("r", &relation_foreign_key(inverse)),
            reference(t, &relation_column(inverse))
        ),
        light,
    ))
}

/// How a relation appears in a select.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RelationMode {
    Full,
    Light,
    None,
}

/// `selectSql`.
pub fn select_sql(
    table: &TableDef,
    tables: &HashMap<String, TableDef>,
    mode: &dyn Fn(&str) -> RelationMode,
    alias: &str,
) -> Result<String> {
    let mut relations: Vec<(&String, &Object)> = table
        .relations
        .iter()
        .filter_map(|(label, r)| r.as_object().map(|r| (label, r)))
        .filter(|(label, r)| {
            r.get("exposed") != Some(&Value::Bool(false)) && mode(label) != RelationMode::None
        })
        .collect();
    relations.sort_by(|(a, _), (b, _)| locale_compare(a, b));
    for (label, _) in &relations {
        if table.columns.iter().any(|c| &c.column_name == *label) {
            return Err(format!(
                "{}: relation \"{label}\" conflicts with a column",
                table.table_name
            ));
        }
    }
    let mut entries = vec![format!(
        "{} AS {}",
        reference(alias, &table.id_column),
        quote(ROW_KEY)
    )];
    entries.extend(
        table
            .columns
            .iter()
            .filter(|c| c.exposed)
            .map(|c| format!("{} AS {}", view_value(c, alias), quote(&api_name(table, c)))),
    );
    for (label, relation) in relations {
        let light = mode(label) == RelationMode::Light;
        let expression = if text(relation, "cardinality") == Some("one") {
            one_expression(table, relation, tables, light, alias)?
        } else {
            many_expression(table, relation, tables, light, alias)?
        };
        entries.push(format!("{expression} AS {}", quote(label)));
    }
    Ok(format!(
        "SELECT\n{}\nFROM {} AS {}",
        entries
            .iter()
            .map(|x| format!("  {x}"))
            .collect::<Vec<_>>()
            .join(",\n"),
        quote(&table.table_name),
        quote(alias)
    ))
}

/// The generated view of every exposed table.
pub fn build_views(ordered: &[TableDef]) -> Result<IndexMap<String, ViewDef>> {
    let tables: HashMap<String, TableDef> = ordered
        .iter()
        .map(|x| (x.table_name.clone(), x.clone()))
        .collect();
    let mut views = IndexMap::new();
    for table in ordered.iter().filter(|x| x.exposed) {
        let name = format!("{}_view", table.table_name);
        let select = select_sql(table, &tables, &|_| RelationMode::Full, "t")?;
        views.insert(
            name.clone(),
            ViewDef {
                sql: format!("CREATE VIEW {} AS\n{select}", quote(&name)),
                drop_sql: format!("DROP VIEW IF EXISTS {};", quote(&name)),
                name,
            },
        );
    }
    Ok(views)
}

/// `relationJoin`: the joins from alias `s` of `table` to alias `t` of the
/// relation's target, through alias `j` of a join table when there is one.
#[allow(clippy::too_many_arguments)]
pub fn relation_join(
    table: &TableDef,
    relation: &Object,
    tables: &HashMap<String, TableDef>,
    s: &str,
    t: &str,
    j: &str,
    source_table: &str,
) -> Result<String> {
    let target_name = text(relation, "table").unwrap_or_default();
    let target = need(
        tables,
        target_name,
        format!(
            "{}: relation targets unknown table \"{target_name}\"",
            table.table_name
        ),
    )?;
    let into = format!("JOIN {} AS {} ON ", quote(&target.table_name), quote(t));
    if text(relation, "cardinality") == Some("one") {
        return Ok(format!(
            "{into}{} = {}",
            reference(t, &relation_column(relation)),
            reference(s, &relation_foreign_key(relation))
        ));
    }
    if let Some(through) = text(relation, "through").filter(|x| !x.is_empty()) {
        let join = need(
            tables,
            through,
            format!(
                "{}: join table \"{through}\" does not exist",
                table.table_name
            ),
        )?;
        let (Some(source), Some(target_fk)) =
            join_foreign_keys(join, source_table, &target.table_name)
        else {
            return Err(format!(
                "{}: join table \"{through}\" needs foreign keys to both tables",
                table.table_name
            ));
        };
        return Ok(format!(
            "JOIN {} AS {} ON {} = {} {into}{} = {}",
            quote(&join.table_name),
            quote(j),
            reference(j, &source.columns[0]),
            reference(s, &source.foreign_columns[0]),
            reference(t, &target_fk.foreign_columns[0]),
            reference(j, &target_fk.columns[0])
        ));
    }
    let Some(inverse) = inverse_of(target, source_table) else {
        return Err(format!(
            "{}: many relation to \"{target_name}\" needs a join table or an inverse one relation",
            table.table_name
        ));
    };
    Ok(format!(
        "{into}{} = {}",
        reference(t, &relation_foreign_key(inverse)),
        reference(s, &relation_column(inverse))
    ))
}
