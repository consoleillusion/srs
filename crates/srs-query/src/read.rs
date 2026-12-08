//! The SQL that reads rows, as `src/server/read.ts` and `rows.ts`.

use serde::Serialize;
use srs_schema::js::date_parse;
use srs_schema::types::{text, ColumnDef};
use srs_schema::views::{api_name, quote, relation_join, select_sql, view_value, RelationMode};

use crate::ids::key_param;
use crate::params::{number, Param, Scope};
use crate::query::{BadRequest, FilterField, ListQuery};
use crate::registry::{Registry, ResourceMeta};
use crate::scope::{from_sql, key_sql};

/// A statement to run.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<Param>,
}

/// The statements of a list read: the count when asked for, then the rows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ListStatements {
    pub count: Option<Statement>,
    pub rows: Statement,
}

/// The fields and includes a read selects.
pub struct Selection<'a> {
    pub fields: &'a indexmap::IndexMap<String, indexmap::IndexSet<String>>,
    pub include: &'a [String],
}

fn relation_source(resource: &ResourceMeta) -> String {
    if resource.read_only {
        resource
            .definition
            .source_table
            .clone()
            .unwrap_or_else(|| resource.table.clone())
    } else {
        resource.table.clone()
    }
}

/// `columnSql`.
pub fn column_sql(resource: &ResourceMeta, alias: &str, field: &str) -> Option<String> {
    if resource.read_only {
        return Some(format!("{}.{}", quote(alias), quote(field)));
    }
    let table = &resource.definition;
    table
        .columns
        .iter()
        .find(|c| api_name(table, c) == field)
        .map(|c| view_value(c, alias))
}

/// `sortSql`.
pub fn sort_sql(resource: &ResourceMeta, alias: &str, field: &str) -> String {
    if !resource.read_only && field == "id" {
        key_sql(resource, alias)
    } else {
        format!("{}.{}", quote(alias), quote(field))
    }
}

/// `rowSelect`.
pub fn row_select(
    registry: &Registry,
    resource: &ResourceMeta,
    query: Option<&Selection>,
) -> Result<String, String> {
    if resource.read_only {
        return Ok(format!(
            "SELECT * FROM {}",
            from_sql(resource, &resource.view)
        ));
    }
    let mode = |label: &str| -> RelationMode {
        let Some(query) = query else {
            return RelationMode::Full;
        };
        if !resource.relationships.contains_key(label) {
            return RelationMode::None;
        }
        if query.include.iter().any(|x| x == label) {
            return RelationMode::Full;
        }
        match query.fields.get(&resource.resource_type) {
            None => RelationMode::Light,
            Some(selection) if selection.contains(label) => RelationMode::Light,
            Some(_) => RelationMode::None,
        }
    };
    select_sql(
        &resource.definition,
        &registry.tables,
        &mode,
        &resource.view,
    )
}

/// `Number(text)` in JavaScript.
pub fn js_number(raw: &str) -> f64 {
    let text = raw.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if text.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [
        ("0x", 16),
        ("0X", 16),
        ("0o", 8),
        ("0O", 8),
        ("0b", 2),
        ("0B", 2),
    ] {
        if let Some(digits) = text.strip_prefix(prefix) {
            return u64::from_str_radix(digits, radix)
                .map(|x| x as f64)
                .unwrap_or(f64::NAN);
        }
    }
    match text {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    let valid = text
        .bytes()
        .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    if valid {
        text.parse().unwrap_or(f64::NAN)
    } else {
        f64::NAN
    }
}

fn filter_value(column: &ColumnDef, key: &str, raw: &str) -> Result<Param, BadRequest> {
    let fail = |expected: &str| BadRequest {
        detail: format!("Filter \"{key}\" expects {expected}"),
        parameter: key.to_owned(),
    };
    let schema = &column.schema;
    if text(schema, "format") == Some("date-time") {
        let time = if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
            js_number(raw)
        } else {
            date_parse(raw).map(|x| x as f64).unwrap_or(f64::NAN)
        };
        return if time.is_finite() {
            Ok(number(time))
        } else {
            Err(fail("a date-time"))
        };
    }
    match text(schema, "type") {
        Some("integer" | "number") => {
            let value = js_number(raw);
            if !raw.trim().is_empty() && value.is_finite() {
                Ok(number(value))
            } else {
                Err(fail("a number"))
            }
        }
        Some("boolean") => match raw {
            "true" => Ok(Param::Integer(1)),
            "false" => Ok(Param::Integer(0)),
            _ => Err(fail("true or false")),
        },
        _ => Ok(Param::Text(raw.to_owned())),
    }
}

fn escape_like(value: &str) -> String {
    let mut out = String::new();
    for c in value.chars() {
        if matches!(c, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn column_scope(
    resource: &ResourceMeta,
    alias: &str,
    filter: &FilterField,
) -> Result<Scope, BadRequest> {
    let table = &resource.definition;
    let column = table
        .columns
        .iter()
        .find(|c| api_name(table, c) == filter.field)
        .expect("a checked field");
    let name = column_sql(resource, alias, &filter.field).expect("a checked field");
    let typed = |raw: &str| filter_value(column, &filter.key, raw);
    let comparison = match filter.operator.as_str() {
        "eq" => Some("="),
        "ne" => Some("<>"),
        "gt" => Some(">"),
        "ge" => Some(">="),
        "lt" => Some("<"),
        "le" => Some("<="),
        _ => None,
    };
    if let Some(op) = comparison {
        return Ok(Scope {
            sql: format!("{name} {op} ?"),
            params: vec![typed(&filter.value)?],
        });
    }
    match filter.operator.as_str() {
        "in" | "nin" => {
            let values = filter
                .value
                .split(',')
                .map(typed)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Scope {
                sql: format!(
                    "{name} {} ({})",
                    if filter.operator == "in" {
                        "IN"
                    } else {
                        "NOT IN"
                    },
                    values.iter().map(|_| "?").collect::<Vec<_>>().join(", ")
                ),
                params: values,
            })
        }
        "null" => match filter.value.as_str() {
            "true" => Ok(Scope {
                sql: format!("{name} IS NULL"),
                params: vec![],
            }),
            "false" => Ok(Scope {
                sql: format!("{name} IS NOT NULL"),
                params: vec![],
            }),
            _ => Err(BadRequest {
                detail: format!("Filter \"{}\" null expects true or false", filter.key),
                parameter: filter.key.clone(),
            }),
        },
        operator => {
            let escaped = escape_like(&filter.value);
            let pattern = match operator {
                "contains" => format!("%{escaped}%"),
                "starts" => format!("{escaped}%"),
                _ => format!("%{escaped}"),
            };
            Ok(Scope {
                sql: format!("{name} LIKE ? ESCAPE '\\'"),
                params: vec![Param::Text(pattern)],
            })
        }
    }
}

/// The scope of the rows of `resource` a filter hop may read, at an alias.
pub type ScopeFor<'a> = dyn Fn(&ResourceMeta, &str) -> Scope + 'a;

fn filter_scope(
    registry: &Registry,
    filter: &FilterField,
    scope_for: &ScopeFor,
    resource: &ResourceMeta,
    alias: &str,
    step: usize,
) -> Result<Scope, ReadError> {
    let Some(hop) = filter.path.get(step) else {
        return column_scope(resource, alias, filter).map_err(ReadError::BadRequest);
    };
    let [s, t, j, f] = ["s", "t", "j", "f"].map(|x| format!("{x}{step}"));
    let from = registry
        .get(&hop.from)
        .ok_or_else(|| ReadError::Engine(format!("unknown resource {}", hop.from)))?;
    let to = registry
        .get(&hop.to)
        .ok_or_else(|| ReadError::Engine(format!("unknown resource {}", hop.to)))?;
    let relation = from
        .definition
        .relations
        .get(&hop.label)
        .and_then(|x| x.as_object())
        .ok_or_else(|| ReadError::Engine(format!("unknown relation {}", hop.label)))?;
    let readable = scope_for(to, &f);
    let inner = filter_scope(registry, filter, scope_for, to, &f, step + 1)?;
    let from_table = relation_source(from);
    let id_of = |name: &str| {
        registry
            .tables
            .get(name)
            .map(|t| t.id_column.clone())
            .unwrap_or_else(|| "id".into())
    };
    let correlated = Scope {
        sql: format!(
            "{}.{} = {}",
            quote(&s),
            quote(&id_of(&from_table)),
            key_sql(resource, alias)
        ),
        params: vec![],
    };
    let target_table = text(relation, "table").unwrap_or_default();
    let (where_sql, params) = where_sql(vec![correlated, readable, inner]);
    let join = relation_join(
        &from.definition,
        relation,
        &registry.tables,
        &s,
        &t,
        &j,
        &from_table,
    )
    .map_err(ReadError::Engine)?;
    Ok(Scope {
        sql: format!(
            "EXISTS (SELECT 1 FROM {} AS {} {join} JOIN {} ON {} = {}.{}{where_sql})",
            quote(&from_table),
            quote(&s),
            from_sql(to, &f),
            key_sql(to, &f),
            quote(&t),
            quote(&id_of(target_table))
        ),
        params,
    })
}

/// `whereSql`: ` WHERE (a) AND (b)` for the non-empty scopes.
pub fn where_sql(scopes: Vec<Scope>) -> (String, Vec<Param>) {
    let active: Vec<Scope> = scopes.into_iter().filter(|x| !x.sql.is_empty()).collect();
    if active.is_empty() {
        return (String::new(), vec![]);
    }
    let sql = format!(
        " WHERE {}",
        active
            .iter()
            .map(|x| format!("({})", x.sql))
            .collect::<Vec<_>>()
            .join(" AND ")
    );
    (sql, active.into_iter().flat_map(|x| x.params).collect())
}

/// Why a read could not be built.
#[derive(Debug, Clone, PartialEq)]
pub enum ReadError {
    /// The request is wrong: `400`.
    BadRequest(BadRequest),
    /// The schema is wrong.
    Engine(String),
}

/// The statements of `listRows`.
pub fn list_statements(
    registry: &Registry,
    resource: &ResourceMeta,
    query: &ListQuery,
    scopes: Vec<Scope>,
    scope_for: &ScopeFor,
) -> Result<ListStatements, ReadError> {
    let mut all = Vec::new();
    for filter in &query.filters {
        all.push(filter_scope(
            registry,
            filter,
            scope_for,
            resource,
            &resource.view,
            0,
        )?);
    }
    all.extend(scopes);
    let (where_text, where_params) = where_sql(all);
    let order = if query.sort.is_empty() {
        format!("{} ASC", key_sql(resource, &resource.view))
    } else {
        query
            .sort
            .iter()
            .map(|x| {
                format!(
                    "{} {}",
                    sort_sql(resource, &resource.view, &x.field),
                    x.direction.to_uppercase()
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let count = query.total.then(|| Statement {
        sql: format!(
            "SELECT COUNT(*) AS count FROM {}{where_text}",
            from_sql(resource, &resource.view)
        ),
        params: where_params.clone(),
    });
    let selection = Selection {
        fields: &query.fields,
        include: &query.include,
    };
    let select = row_select(registry, resource, Some(&selection)).map_err(ReadError::Engine)?;
    let mut params = where_params;
    params.push(number(
        query.page_size + if query.total { 0.0 } else { 1.0 },
    ));
    params.push(number((query.page_number - 1.0) * query.page_size));
    Ok(ListStatements {
        count,
        rows: Statement {
            sql: format!("{select}{where_text} ORDER BY {order} LIMIT ? OFFSET ?"),
            params,
        },
    })
}

/// The statement of `readRow`.
pub fn read_row_statement(
    registry: &Registry,
    resource: &ResourceMeta,
    selection: Option<&Selection>,
    id: &str,
    scope: Scope,
) -> Result<Statement, String> {
    let key = Scope {
        sql: format!("{} = ?", key_sql(resource, &resource.view)),
        params: vec![key_param(&resource.definition, id)],
    };
    let (where_text, params) = where_sql(vec![key, scope]);
    Ok(Statement {
        sql: format!(
            "{}{where_text} LIMIT 1",
            row_select(registry, resource, selection)?
        ),
        params,
    })
}

const ID_CHUNK: usize = 500;

/// The statements of `readRowsByIds`, one per chunk of keys.
pub fn read_rows_statements(
    registry: &Registry,
    resource: &ResourceMeta,
    selection: &Selection,
    ids: &[String],
    scope: Scope,
) -> Result<Vec<Statement>, String> {
    let select = row_select(registry, resource, Some(selection))?;
    Ok(ids
        .chunks(ID_CHUNK)
        .map(|chunk| {
            let keys = Scope {
                sql: format!(
                    "{} IN ({})",
                    key_sql(resource, &resource.view),
                    chunk.iter().map(|_| "?").collect::<Vec<_>>().join(", ")
                ),
                params: chunk
                    .iter()
                    .map(|x| key_param(&resource.definition, x))
                    .collect(),
            };
            let (where_text, params) = where_sql(vec![keys, scope.clone()]);
            Statement {
                sql: format!("{select}{where_text}"),
                params,
            }
        })
        .collect())
}
