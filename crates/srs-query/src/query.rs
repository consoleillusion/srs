//! JSON:API list query parameters, as `src/server/query.ts`.

use std::sync::OnceLock;

use indexmap::{IndexMap, IndexSet};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::registry::{Registry, ResourceMeta};

const MAX_INCLUDE_DEPTH: usize = 3;
const DEFAULT_PAGE_SIZE: f64 = 20.0;
const MAX_PAGE_SIZE: f64 = 100.0;

/// The filter operators.
pub const FILTER_OPERATORS: [&str; 12] = [
    "eq", "ne", "gt", "ge", "lt", "le", "in", "nin", "contains", "starts", "ends", "null",
];

/// A `400 Bad Request`: what is wrong, and the parameter at fault.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BadRequest {
    pub detail: String,
    pub parameter: String,
}

fn bad(detail: String, parameter: &str) -> BadRequest {
    BadRequest {
        detail,
        parameter: parameter.to_owned(),
    }
}

/// One sort field.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SortField {
    pub field: String,
    pub direction: String,
}

/// One step of a filter path through a relationship.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Hop {
    pub from: String,
    pub label: String,
    pub to: String,
}

/// One filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FilterField {
    pub key: String,
    pub path: Vec<Hop>,
    pub field: String,
    pub operator: String,
    pub value: String,
}

/// Includes as a tree of relationship labels.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct IncludeTree(pub IndexMap<String, IncludeTree>);

/// A parsed list query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListQuery {
    pub page_number: f64,
    pub page_size: f64,
    pub total: bool,
    pub sort: Vec<SortField>,
    pub filters: Vec<FilterField>,
    pub fields: IndexMap<String, IndexSet<String>>,
    pub include: Vec<String>,
    pub include_tree: IncludeTree,
}

/// Query parameters in order, as `URLSearchParams` holds them.
pub type Params = [(String, String)];

fn get<'a>(params: &'a Params, name: &str) -> Option<&'a str> {
    params
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}')
}

fn integer_parameter(
    params: &Params,
    name: &str,
    fallback: f64,
    min: f64,
    max: f64,
) -> Result<f64, BadRequest> {
    let Some(raw) = get(params, name) else {
        return Ok(fallback);
    };
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad(format!("\"{name}\" must be a positive integer"), name));
    }
    let value: f64 = raw.parse().unwrap_or(f64::INFINITY);
    if value < min || value > max {
        return Err(bad(
            format!(
                "\"{name}\" must be between {} and {}",
                srs_schema::js::float_string(min),
                srs_schema::js::float_string(max)
            ),
            name,
        ));
    }
    Ok(value)
}

fn parse_sort(params: &Params, resource: &ResourceMeta) -> Result<Vec<SortField>, BadRequest> {
    let Some(raw) = get(params, "sort") else {
        return Ok(vec![]);
    };
    let mut result = Vec::new();
    for entry in raw.split(',') {
        let item = js_trim(entry);
        if item.is_empty() {
            return Err(bad("\"sort\" contains an empty field".into(), "sort"));
        }
        let descending = item.starts_with('-');
        let field = if descending { &item[1..] } else { item };
        if !resource.columns.iter().any(|x| x == field) {
            return Err(bad(
                format!("Cannot sort by unknown field \"{field}\""),
                "sort",
            ));
        }
        result.push(SortField {
            field: field.to_owned(),
            direction: if descending { "desc" } else { "asc" }.into(),
        });
    }
    Ok(result)
}

fn parse_filters(
    params: &Params,
    resource: &ResourceMeta,
    registry: &Registry,
) -> Result<Vec<FilterField>, BadRequest> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern =
        PATTERN.get_or_init(|| Regex::new(r"^filter\[([^\]]+)\](?:\[([^\]]+)\])?$").unwrap());
    let mut result = Vec::new();
    for (key, value) in params {
        if !key.starts_with("filter") {
            continue;
        }
        let Some(found) = pattern.captures(key) else {
            return Err(bad(
                "Filters must look like filter[field]=value or filter[field][operator]=value"
                    .into(),
                key,
            ));
        };
        let name = &found[1];
        let operator = found.get(2).map_or("eq", |m| m.as_str());
        let mut labels: Vec<&str> = name.split('.').collect();
        let field = labels.pop().unwrap();
        if labels.len() > MAX_INCLUDE_DEPTH {
            return Err(bad(
                format!("Filter path \"{name}\" is deeper than {MAX_INCLUDE_DEPTH} relationships"),
                key,
            ));
        }
        let mut path = Vec::new();
        let mut target = resource;
        for label in labels {
            let next = target
                .relationships
                .get(label)
                .and_then(|r| registry.get(&r.resource_type));
            let Some(next) = next else {
                return Err(bad(
                    format!(
                        "Unknown relationship \"{label}\" for resource \"{}\"",
                        target.resource_type
                    ),
                    key,
                ));
            };
            path.push(Hop {
                from: target.resource_type.clone(),
                label: label.to_owned(),
                to: next.resource_type.clone(),
            });
            target = next;
        }
        if !target.columns.iter().any(|x| x == field) {
            return Err(bad(
                format!("Cannot filter by unknown field \"{name}\""),
                key,
            ));
        }
        if !FILTER_OPERATORS.contains(&operator) {
            return Err(bad(
                format!(
                    "Unknown filter operator \"{operator}\"; use one of {}",
                    FILTER_OPERATORS.join(", ")
                ),
                key,
            ));
        }
        result.push(FilterField {
            key: key.clone(),
            path,
            field: field.to_owned(),
            operator: operator.to_owned(),
            value: value.clone(),
        });
    }
    Ok(result)
}

fn parse_fields(
    params: &Params,
    registry: &Registry,
) -> Result<IndexMap<String, IndexSet<String>>, BadRequest> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"^fields\[([^\]]+)\]$").unwrap());
    let mut fields = IndexMap::new();
    for (key, value) in params {
        let Some(found) = pattern.captures(key) else {
            continue;
        };
        let resource_type = &found[1];
        let Some(resource) = registry.get(resource_type) else {
            return Err(bad(
                format!("Unknown resource type \"{resource_type}\""),
                key,
            ));
        };
        let mut selected = IndexSet::new();
        for entry in value.split(',') {
            let field = js_trim(entry);
            if field.is_empty() {
                continue;
            }
            let allowed = resource.attributes.iter().any(|x| x == field)
                || resource.relationships.contains_key(field);
            if !allowed {
                return Err(bad(
                    format!("Unknown field \"{field}\" for resource \"{resource_type}\""),
                    key,
                ));
            }
            selected.insert(field.to_owned());
        }
        fields.insert(resource_type.to_owned(), selected);
    }
    Ok(fields)
}

fn parse_include(
    params: &Params,
    resource: &ResourceMeta,
    registry: &Registry,
) -> Result<IncludeTree, BadRequest> {
    let mut tree = IncludeTree::default();
    for entry in get(params, "include").unwrap_or("").split(',') {
        let path = js_trim(entry);
        if path.is_empty() {
            continue;
        }
        let labels: Vec<&str> = path.split('.').collect();
        if labels.len() > MAX_INCLUDE_DEPTH {
            return Err(bad(
                format!("Include path \"{path}\" is deeper than {MAX_INCLUDE_DEPTH} relationships"),
                "include",
            ));
        }
        let mut level = &mut tree;
        let mut from = Some(resource);
        for label in labels {
            let relationship = from.and_then(|r| r.relationships.get(label));
            let Some(relationship) = relationship else {
                let owner = from.map(|r| r.resource_type.as_str()).unwrap_or(path);
                return Err(bad(
                    format!("Unknown relationship \"{label}\" for resource \"{owner}\""),
                    "include",
                ));
            };
            level = level.0.entry(label.to_owned()).or_default();
            from = registry.get(&relationship.resource_type);
        }
    }
    Ok(tree)
}

fn boolean_parameter(params: &Params, name: &str, fallback: bool) -> Result<bool, BadRequest> {
    match get(params, name) {
        None => Ok(fallback),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(bad(
            format!("Query parameter \"{name}\" must be true or false"),
            name,
        )),
    }
}

/// `parseListQuery`.
pub fn parse_list_query(
    params: &Params,
    resource: &ResourceMeta,
    registry: &Registry,
) -> Result<ListQuery, BadRequest> {
    let include_tree = parse_include(params, resource, registry)?;
    Ok(ListQuery {
        page_number: integer_parameter(params, "page[number]", 1.0, 1.0, 1_000_000.0)?,
        page_size: integer_parameter(params, "page[size]", DEFAULT_PAGE_SIZE, 1.0, MAX_PAGE_SIZE)?,
        total: boolean_parameter(params, "page[total]", true)?,
        sort: parse_sort(params, resource)?,
        filters: parse_filters(params, resource, registry)?,
        fields: parse_fields(params, registry)?,
        include: include_tree.0.keys().cloned().collect(),
        include_tree,
    })
}
