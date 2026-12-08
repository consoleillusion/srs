//! The query and access conformance operations (`query.list`,
//! `access.decide`), as `spec/conformance/engine-operations.ts` defines them,
//! minus running SQL: `query.list` needs none, and `access.decide` is given
//! a function that runs a statement on a database prepared by the caller.

use serde_json::{json, Value};
use srs_schema::build_schema;
use srs_schema::conformance::{error_code, load_inline};
use srs_schema::types::BuiltSchema;

use crate::ids::key_param;
use crate::params::{Param, Scope};
use crate::query::parse_list_query;
use crate::read::list_statements;
use crate::registry::build_registry;
use crate::scope::{delete_scope, from_sql, key_sql, read_scope, write_scope, Viewer};

/// A case's outcome: its output, or a failure code and message.
pub type Outcome = Result<Value, (String, String)>;

/// `application/x-www-form-urlencoded` pairs, as `URLSearchParams` reads them.
pub fn search_params(query: &str) -> Vec<(String, String)> {
    let decode = |text: &str| -> String {
        let bytes = text.replace('+', " ").into_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'%' && i + 2 < bytes.len() {
                if let Ok(b) = u8::from_str_radix(
                    std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"),
                    16,
                ) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
            out.push(bytes[i]);
            i += 1;
        }
        String::from_utf8_lossy(&out).into_owned()
    };
    query
        .trim_start_matches('?')
        .split('&')
        .filter(|x| !x.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (decode(k), decode(v)),
            None => (decode(pair), String::new()),
        })
        .collect()
}

/// Build inline schemas, reporting failures by their stable code.
pub fn build(schemas: &[Value]) -> Result<BuiltSchema, (String, String)> {
    load_inline(schemas)
        .and_then(|loaded| build_schema(&loaded))
        .map_err(|message| (error_code(&message).unwrap_or("error").to_owned(), message))
}

/// A viewer from a case: `{ user?, roles?, anonymous? }`.
pub fn viewer(input: &Value) -> Viewer {
    Viewer {
        user_id: input["user"].as_str().map(str::to_owned),
        anonymous: input["anonymous"] == Value::Bool(true),
        roles: input["roles"]
            .as_array()
            .map(|x| {
                x.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default(),
        signed: false,
    }
}

/// `query.list`: the statements a list read runs.
pub fn query_list(input: &Value) -> Outcome {
    let built = build(
        input["schemas"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    )?;
    let registry = build_registry(&built).map_err(|m| ("error".to_owned(), m))?;
    let resource = registry
        .get(input["resource"].as_str().unwrap_or_default())
        .ok_or(("unknown-resource".to_owned(), String::new()))?;
    let query = parse_list_query(
        &search_params(input["query"].as_str().unwrap_or_default()),
        resource,
        &registry,
    )
    .map_err(|e| ("bad-query".to_owned(), e.detail))?;
    let who = viewer(&input["viewer"]);
    let scopes = vec![read_scope(&who, resource, &registry, &resource.view, 0)];
    let statements = list_statements(&registry, resource, &query, scopes, &|target, alias| {
        read_scope(&who, target, &registry, alias, 0)
    })
    .map_err(|e| ("error".to_owned(), format!("{e:?}")))?;
    let mut calls = Vec::new();
    if let Some(count) = statements.count {
        calls.push(count);
    }
    calls.push(statements.rows);
    Ok(serde_json::to_value(calls).unwrap())
}

/// One access check: the statement that finds the row if the viewer may act on it.
pub fn access_check(
    built: &BuiltSchema,
    check: &Value,
) -> Result<(String, Vec<Param>), (String, String)> {
    let registry = build_registry(built).map_err(|m| ("error".to_owned(), m))?;
    let resource = registry
        .get(check["resource"].as_str().unwrap_or_default())
        .ok_or(("unknown-resource".to_owned(), String::new()))?;
    let who = viewer(&check["viewer"]);
    let scope: Scope = match check["operation"].as_str() {
        Some("read") => read_scope(&who, resource, &registry, &resource.view, 0),
        Some("update") => write_scope(&who, resource),
        _ => delete_scope(&who, resource),
    };
    let sql = format!(
        "SELECT 1 AS found FROM {} WHERE {} = ?{} LIMIT 1",
        from_sql(resource, &resource.view),
        key_sql(resource, &resource.view),
        if scope.sql.is_empty() {
            String::new()
        } else {
            format!(" AND ({})", scope.sql)
        }
    );
    let mut params = vec![key_param(
        &resource.definition,
        check["id"].as_str().unwrap_or_default(),
    )];
    params.extend(scope.params);
    Ok((sql, params))
}

/// A row's values as the database stores them: uuids as 16 bytes, booleans as 0 or 1.
pub fn stored(built: &BuiltSchema, table: &str, column: &str, value: &Value) -> Param {
    let schema = built
        .ordered_tables
        .iter()
        .find(|x| x.table_name == table)
        .and_then(|t| t.columns.iter().find(|c| c.column_name == column))
        .map(|c| c.schema.clone())
        .unwrap_or_default();
    match value {
        Value::Null => Param::Null,
        _ if schema.get("format") == Some(&json!("uuid")) => Param::Bytes(
            crate::ids::uuid_to_bytes(value.as_str().unwrap_or_default()).unwrap_or_default(),
        ),
        _ if schema.get("type") == Some(&json!("boolean")) => {
            Param::Integer(srs_schema::js::truthy(value) as i64)
        }
        Value::Bool(b) => Param::Integer(*b as i64),
        Value::Number(n) => n
            .as_i64()
            .map(Param::Integer)
            .unwrap_or(Param::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Param::Text(s.clone()),
        other => Param::Text(other.to_string()),
    }
}
