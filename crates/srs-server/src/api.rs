//! The JSON:API: listing, reading, writing and deleting rows and their
//! relationships, as `src/server/app/crud.ts`, `relationships.ts`,
//! `services.ts`, `src/server/serialize.ts` and `src/server/mutations/`.

use std::collections::{HashMap, HashSet};

use base64::Engine;
use indexmap::{IndexMap, IndexSet};
use serde_json::{json, Map, Value as Json};
use srs_query::ids::{id_kind_of, id_to_db, is_valid_id, key_param, IdKind};
use srs_query::params::Scope;
use srs_query::query::{parse_list_query, IncludeTree, ListQuery};
use srs_query::read::{
    list_statements, read_row_statement, read_rows_statements, ReadError, Selection,
};
use srs_query::registry::{RelationshipMeta, ResourceMeta};
use srs_query::scope::{
    delete_scope, from_sql, granted, key_sql, quick_read, read_scope, write_scope, Viewer,
};
use srs_schema::types::{stored_as_json, ColumnDef, TableDef};
use srs_schema::views::{join_foreign_keys, quote};
use srs_store::Value;

use crate::app::App;
use crate::db::{values, Db, Row};
use crate::error::*;
use crate::http::{json_api, Req, Resp};
use crate::util::{b64, hex, uuid_bytes, uuid_text};

/// The JSON:API version member.
pub fn version() -> Json {
    json!({ "version": "1.0" })
}

/// Who is asking, and how the request reached the server.
#[derive(Clone, Default)]
pub struct Ctx {
    pub viewer: Viewer,
    /// The link origin and base path, as `linkRoot`.
    pub root: String,
    /// The request URL as clients see it, as `publicUrl`.
    pub url: String,
    pub query: String,
}

impl Ctx {
    pub fn from(req: &Req, viewer: Viewer, base: &str) -> Self {
        let root = format!("{}{base}", req.origin);
        let path = if base.is_empty() {
            req.path.clone()
        } else if req.path == "/" {
            base.to_owned()
        } else {
            format!("{base}{}", req.path)
        };
        let query = if req.query.is_empty() {
            String::new()
        } else {
            format!("?{}", req.query)
        };
        Self {
            viewer,
            url: format!("{}{path}{query}", req.origin),
            root,
            query: req.query.clone(),
        }
    }
}

// ----- values -----

/// A database value as JSON, as the JavaScript driver gives it to the server.
pub fn to_json(value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Integer(i) => json!(i),
        Value::Real(f) => serde_json::Number::from_f64(*f).map_or(Json::Null, Json::Number),
        Value::Text(s) => Json::String(s.clone()),
        Value::Blob(b) => json!({ "type": "Buffer", "data": b }),
    }
}

/// `String(row.id)`.
fn id_string(value: Option<&Json>) -> String {
    match value {
        Some(Json::String(s)) => s.clone(),
        Some(Json::Number(n)) => srs_schema::js::number_string(n),
        None => "undefined".into(),
        Some(Json::Null) => "null".into(),
        Some(other) => srs_schema::js::stringify(other),
    }
}

fn param_value(param: srs_query::params::Param) -> Value {
    crate::db::value(param)
}

fn scope_none() -> Scope {
    Scope {
        sql: String::new(),
        params: vec![],
    }
}

// ----- reading -----

fn bad(e: srs_query::query::BadRequest) -> ApiError {
    bad_request_at(e.detail, e.parameter)
}

fn query_of(app: &App, ctx: &Ctx, resource: &ResourceMeta) -> ApiResult<ListQuery> {
    let params = srs_query::conformance::search_params(&ctx.query);
    parse_list_query(&params, resource, &app.registry).map_err(bad)
}

fn reading(app: &App, ctx: &Ctx, resource: &ResourceMeta) -> Scope {
    read_scope(&ctx.viewer, resource, &app.registry, &resource.view, 0)
}

async fn list_rows(
    app: &App,
    ctx: &Ctx,
    resource: &ResourceMeta,
    query: &ListQuery,
    extra: Vec<Scope>,
) -> ApiResult<(Vec<Row>, Option<f64>, bool)> {
    let mut scopes = vec![reading(app, ctx, resource)];
    scopes.extend(extra);
    let viewer = ctx.viewer.clone();
    let registry = &app.registry;
    let scope_for =
        move |target: &ResourceMeta, alias: &str| read_scope(&viewer, target, registry, alias, 0);
    let statements = list_statements(&app.registry, resource, query, scopes, &scope_for).map_err(
        |e| match e {
            ReadError::BadRequest(e) => bad(e),
            ReadError::Engine(e) => internal(e),
        },
    )?;
    let total = match statements.count {
        Some(count) => Some(
            app.db
                .get(&count.sql, values(count.params))
                .await?
                .and_then(|row| crate::db::number(&row, "count"))
                .unwrap_or(0.0),
        ),
        None => None,
    };
    let mut rows = app
        .db
        .all(&statements.rows.sql, values(statements.rows.params))
        .await?;
    let more = rows.len() as f64 > query.page_size;
    if more {
        rows.truncate(query.page_size as usize);
    }
    Ok((rows, total, more))
}

async fn read_row(
    app: &App,
    db: &Db,
    resource: &ResourceMeta,
    query: &ListQuery,
    id: &str,
    scope: Scope,
) -> ApiResult<Option<Row>> {
    let selection = Selection {
        fields: &query.fields,
        include: &query.include,
    };
    let statement = read_row_statement(&app.registry, resource, Some(&selection), id, scope)
        .map_err(internal)?;
    Ok(db.get(&statement.sql, values(statement.params)).await?)
}

/// `readResourceRow`: the row behind a resource's full select.
async fn read_resource_row(
    app: &App,
    db: &Db,
    resource: &ResourceMeta,
    id: &str,
    scope: Scope,
) -> ApiResult<Option<Row>> {
    let mut sql = format!(
        "{} WHERE {} = ?",
        resource.select,
        key_sql(resource, &resource.view)
    );
    let mut params = vec![param_value(key_param(&resource.definition, id))];
    if !scope.sql.is_empty() {
        sql.push_str(&format!(" AND {}", scope.sql));
        params.extend(values(scope.params));
    }
    sql.push_str(" LIMIT 1");
    let _ = app;
    Ok(db.get(&sql, params).await?)
}

/// `createReader`: the rows of a table the viewer may read.
async fn readable(
    app: &App,
    viewer: &Viewer,
    table: &str,
    rows: Vec<Map<String, Json>>,
) -> ApiResult<Vec<Map<String, Json>>> {
    let Some(resource) = app.registry.get(table) else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for row in rows {
        let ok = match quick_read(viewer, resource, &row) {
            Some(answer) => answer,
            None => {
                let scope = read_scope(viewer, resource, &app.registry, &resource.view, 0);
                let mut sql = format!(
                    "SELECT 1 AS found FROM {} WHERE {} = ?",
                    from_sql(resource, &resource.view),
                    key_sql(resource, &resource.view)
                );
                if !scope.sql.is_empty() {
                    sql.push_str(&format!(" AND {}", scope.sql));
                }
                let mut params = vec![param_value(key_param(
                    &resource.definition,
                    &id_string(row.get("id")),
                ))];
                params.extend(values(scope.params));
                app.db.get(&sql, params).await?.is_some()
            }
        };
        if ok {
            out.push(row);
        }
    }
    Ok(out)
}

// ----- serializing -----

fn decode_attribute(column: &ColumnDef, value: &Value) -> Json {
    match value {
        Value::Null => Json::Null,
        Value::Blob(bytes) if srs_schema::types::text(&column.schema, "format") == Some("byte") => {
            Json::String(hex(bytes))
        }
        _ if srs_schema::types::text(&column.schema, "type") == Some("boolean") => Json::Bool(
            matches!(value, Value::Integer(1))
                || matches!(value, Value::Real(f) if *f == 1.0)
                || matches!(value, Value::Text(t) if t == "1"),
        ),
        Value::Text(text) if stored_as_json(&column.schema) => {
            serde_json::from_str(text).unwrap_or_else(|_| Json::String(text.clone()))
        }
        other => to_json(other),
    }
}

fn decode_json_attribute(column: &ColumnDef, value: &Json) -> Json {
    match value {
        Json::Null => Json::Null,
        _ if srs_schema::types::text(&column.schema, "format") == Some("byte") => value.clone(),
        _ if srs_schema::types::text(&column.schema, "type") == Some("boolean") => Json::Bool(
            *value == Json::Bool(true)
                || value.as_f64() == Some(1.0)
                || value.as_str() == Some("1"),
        ),
        Json::String(text) if stored_as_json(&column.schema) => {
            serde_json::from_str(text).unwrap_or_else(|_| value.clone())
        }
        other => other.clone(),
    }
}

/// A row as the serializer sees it: from SQL, or parsed from a relation's JSON.
#[derive(Clone)]
enum Item {
    Sql(Row),
    Json(Map<String, Json>),
}

impl Item {
    fn id(&self) -> String {
        match self {
            Item::Sql(row) => id_string(row.get("id").map(to_json).as_ref()),
            Item::Json(map) => id_string(map.get("id")),
        }
    }

    fn relation(&self, label: &str) -> Json {
        match self {
            Item::Sql(row) => row.get(label).map_or(Json::Null, to_json),
            Item::Json(map) => map.get(label).cloned().unwrap_or(Json::Null),
        }
    }
}

struct Serializer<'a> {
    app: &'a App,
    ctx: &'a Ctx,
    fields: &'a IndexMap<String, IndexSet<String>>,
    included: IndexMap<String, Map<String, Json>>,
}

impl Serializer<'_> {
    fn attributes(&self, resource: &ResourceMeta) -> Vec<String> {
        match self.fields.get(&resource.resource_type) {
            Some(selection) => resource
                .attributes
                .iter()
                .filter(|x| selection.contains(*x))
                .cloned()
                .collect(),
            None => resource.attributes.clone(),
        }
    }

    fn to_object(&self, resource: &ResourceMeta, item: &Item) -> Map<String, Json> {
        let columns: HashMap<&str, &ColumnDef> = resource
            .definition
            .columns
            .iter()
            .map(|c| (c.column_name.as_str(), c))
            .collect();
        let mut attributes = Map::new();
        for name in self.attributes(resource) {
            let value = match item {
                Item::Sql(row) => row.get(&name).map(|v| {
                    columns
                        .get(name.as_str())
                        .map_or_else(|| to_json(v), |c| decode_attribute(c, v))
                }),
                Item::Json(map) => map.get(&name).map(|v| {
                    columns
                        .get(name.as_str())
                        .map_or_else(|| v.clone(), |c| decode_json_attribute(c, v))
                }),
            };
            if let Some(value) = value {
                attributes.insert(name, value);
            }
        }
        let mut object = Map::new();
        object.insert("type".into(), Json::String(resource.resource_type.clone()));
        object.insert("id".into(), Json::String(item.id()));
        object.insert("attributes".into(), Json::Object(attributes));
        object.insert("relationships".into(), Json::Object(Map::new()));
        object
    }

    async fn relation_value(
        &self,
        value: Json,
        relationship: &RelationshipMeta,
    ) -> ApiResult<(bool, Vec<Map<String, Json>>)> {
        let parsed = match value {
            Json::String(text) => serde_json::from_str(&text).unwrap_or(Json::Null),
            other => other,
        };
        let all: Vec<Map<String, Json>> = match parsed {
            Json::Null => vec![],
            Json::Array(items) => items
                .into_iter()
                .filter_map(|x| x.as_object().cloned())
                .collect(),
            Json::Object(map) => vec![map],
            _ => vec![],
        };
        let allowed =
            readable(self.app, &self.ctx.viewer, &relationship.table, all.clone()).await?;
        let rows = if relationship.link_any {
            all.into_iter()
                .map(|x| {
                    if allowed.contains(&x) {
                        x
                    } else {
                        Map::from_iter([(
                            "id".to_owned(),
                            x.get("id").cloned().unwrap_or(Json::Null),
                        )])
                    }
                })
                .collect()
        } else {
            allowed
        };
        let many = relationship.cardinality == "many";
        Ok((
            many,
            if many {
                rows
            } else {
                rows.into_iter().take(1).collect()
            },
        ))
    }

    async fn link(
        &mut self,
        resource: &ResourceMeta,
        items: Vec<Item>,
        objects: &mut IndexMap<String, Map<String, Json>>,
        labels: Vec<String>,
        level: &IncludeTree,
    ) -> ApiResult<()> {
        for label in labels {
            let Some(relationship) = resource.relationships.get(&label) else {
                continue;
            };
            let Some(target) = self.app.registry.resources.get(&relationship.resource_type) else {
                continue;
            };
            let mut related = Vec::new();
            for item in &items {
                let (many, found) =
                    Box::pin(self.relation_value(item.relation(&label), relationship)).await?;
                let identifier = |row: &Map<String, Json>| json!({ "type": target.resource_type, "id": id_string(row.get("id")) });
                let data = if many {
                    Json::Array(found.iter().map(identifier).collect())
                } else {
                    found.first().map_or(Json::Null, identifier)
                };
                if let Some(object) = objects.get_mut(&item.id()) {
                    object["relationships"]
                        .as_object_mut()
                        .unwrap()
                        .insert(label.clone(), json!({ "data": data }));
                }
                related.extend(found);
            }
            let Some(below) = level.0.get(&label) else {
                continue;
            };
            let mut reached: IndexMap<String, Map<String, Json>> = IndexMap::new();
            for row in related {
                let id = id_string(row.get("id"));
                let key = format!("{}:{id}", target.resource_type);
                if !self.included.contains_key(&key) {
                    let object = self.to_object(target, &Item::Json(row));
                    self.included.insert(key.clone(), object);
                }
                reached.insert(id, self.included[&key].clone());
            }
            if below.0.is_empty() || reached.is_empty() {
                continue;
            }
            let next: Vec<String> = below.0.keys().cloned().collect();
            let ids: Vec<String> = reached.keys().cloned().collect();
            let selection = Selection {
                fields: self.fields,
                include: &next,
            };
            let scope = read_scope(
                &self.ctx.viewer,
                target,
                &self.app.registry,
                &target.view,
                0,
            );
            let mut rows = Vec::new();
            for statement in
                read_rows_statements(&self.app.registry, target, &selection, &ids, scope)
                    .map_err(internal)?
            {
                rows.extend(
                    self.app
                        .db
                        .all(&statement.sql, values(statement.params))
                        .await?,
                );
            }
            Box::pin(self.link(
                target,
                rows.into_iter().map(Item::Sql).collect(),
                &mut reached,
                next,
                below,
            ))
            .await?;
            for (id, object) in reached {
                self.included
                    .insert(format!("{}:{id}", target.resource_type), object);
            }
        }
        Ok(())
    }
}

/// Serialize one row, many rows or nothing, as `services.serialize`.
async fn serialize(
    app: &App,
    ctx: &Ctx,
    resource: &ResourceMeta,
    query: &ListQuery,
    data: Option<Vec<Row>>,
    many: bool,
) -> ApiResult<Map<String, Json>> {
    let Some(rows) = data else {
        return Ok(Map::from_iter([("data".to_owned(), Json::Null)]));
    };
    let mut serializer = Serializer {
        app,
        ctx,
        fields: &query.fields,
        included: IndexMap::new(),
    };
    let items: Vec<Item> = rows.into_iter().map(Item::Sql).collect();
    let mut objects: IndexMap<String, Map<String, Json>> = IndexMap::new();
    for item in &items {
        objects.insert(item.id(), serializer.to_object(resource, item));
    }
    let mut labels: Vec<String> = match query.fields.get(&resource.resource_type) {
        Some(selection) => resource
            .relationships
            .keys()
            .filter(|x| selection.contains(*x))
            .cloned()
            .collect(),
        None => resource.relationships.keys().cloned().collect(),
    };
    for label in query.include_tree.0.keys() {
        if resource.relationships.contains_key(label) && !labels.contains(label) {
            labels.push(label.clone());
        }
    }
    serializer
        .link(
            resource,
            items.clone(),
            &mut objects,
            labels,
            &query.include_tree,
        )
        .await?;
    let mut document = Map::new();
    let pick = |item: &Item| Json::Object(objects.get(&item.id()).cloned().unwrap_or_default());
    document.insert(
        "data".into(),
        if many {
            Json::Array(items.iter().map(pick).collect())
        } else {
            items.first().map_or(Json::Null, pick)
        },
    );
    if !query.include_tree.0.is_empty() {
        for key in objects.keys() {
            serializer
                .included
                .shift_remove(&format!("{}:{key}", resource.resource_type));
        }
        document.insert(
            "included".into(),
            Json::Array(
                serializer
                    .included
                    .into_values()
                    .map(Json::Object)
                    .collect(),
            ),
        );
    }
    Ok(document)
}

/// `URLSearchParams` serialisation of one value.
fn form_encode(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(byte as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// `pageLinks`.
fn page_links(ctx: &Ctx, query: &ListQuery, total: Option<f64>, more: bool) -> Map<String, Json> {
    let pages = total.map(|t| (t / query.page_size).ceil().max(1.0));
    let base_url = ctx.url.split('?').next().unwrap_or_default().to_owned();
    let pairs = srs_query::conformance::search_params(&ctx.query);
    let at = |page: f64| {
        let mut pairs = pairs.clone();
        for (name, value) in [("page[number]", page), ("page[size]", query.page_size)] {
            let value =
                srs_schema::js::number_string(&serde_json::Number::from_f64(value).unwrap());
            match pairs.iter().position(|(k, _)| k == name) {
                Some(first) => {
                    pairs[first].1 = value;
                    let mut index = 0;
                    pairs.retain(|(k, _)| {
                        index += 1;
                        index - 1 == first || k != name
                    });
                }
                None => pairs.push((name.to_owned(), value)),
            }
        }
        let query = pairs
            .iter()
            .map(|(k, v)| format!("{}={}", form_encode(k), form_encode(v)))
            .collect::<Vec<_>>()
            .join("&");
        Json::String(format!("{base_url}?{query}"))
    };
    let mut links = Map::new();
    links.insert("first".into(), at(1.0));
    if let Some(pages) = pages {
        links.insert("last".into(), at(pages));
    }
    links.insert(
        "prev".into(),
        if query.page_number > 1.0 {
            at(query.page_number - 1.0)
        } else {
            Json::Null
        },
    );
    let has_next = match pages {
        Some(pages) => query.page_number < pages,
        None => more,
    };
    links.insert(
        "next".into(),
        if has_next {
            at(query.page_number + 1.0)
        } else {
            Json::Null
        },
    );
    links
}

/// `withLinks`.
fn with_links(ctx: &Ctx, mut document: Map<String, Json>, extra: Map<String, Json>) -> Json {
    let link_item = |item: &mut Json| {
        let Some(object) = item.as_object_mut() else {
            return;
        };
        let Some(id) = object
            .get("id")
            .and_then(Json::as_str)
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
        else {
            return;
        };
        let kind = object
            .get("type")
            .and_then(Json::as_str)
            .unwrap_or_default()
            .to_owned();
        let own = format!("{}/{kind}/{id}", ctx.root);
        object.insert("links".into(), json!({ "self": own }));
        if let Some(Json::Object(relationships)) = object.get_mut("relationships") {
            for (label, relationship) in relationships.iter_mut() {
                relationship["links"] = json!({ "self": format!("{own}/relationships/{label}"), "related": format!("{own}/{label}") });
            }
        }
    };
    match document.get_mut("data") {
        Some(Json::Array(items)) => items.iter_mut().for_each(link_item),
        Some(item) => link_item(item),
        None => {}
    }
    let included = document.shift_remove("included");
    if let Some(Json::Array(items)) = &included {
        let mut items = items.clone();
        items.iter_mut().for_each(link_item);
        let include_asked = srs_query::conformance::search_params(&ctx.query)
            .iter()
            .any(|(k, _)| k == "include");
        if !items.is_empty() || include_asked {
            document.insert("included".into(), Json::Array(items));
        }
    } else if srs_query::conformance::search_params(&ctx.query)
        .iter()
        .any(|(k, _)| k == "include")
    {
        document.insert("included".into(), json!([]));
    }
    document.insert("jsonapi".into(), version());
    let mut links = Map::from_iter([("self".to_owned(), Json::String(ctx.url.clone()))]);
    links.extend(extra);
    document.insert("links".into(), Json::Object(links));
    Json::Object(document)
}

fn missing(resource: &ResourceMeta, id: &str) -> ApiError {
    not_found(format!(
        "Resource \"{}\" with id \"{id}\" was not found",
        resource.resource_type
    ))
}

// ----- writing -----

/// A parsed write document.
#[derive(Debug, Clone, Default)]
pub struct WriteDocument {
    pub id: Option<String>,
    pub attributes: Map<String, Json>,
    pub relationships: IndexMap<String, Linkage>,
}

/// A relationship's new value.
#[derive(Debug, Clone)]
pub enum Linkage {
    One(Option<String>),
    Many(Vec<String>),
}

impl Linkage {
    fn ids(&self) -> Vec<String> {
        match self {
            Linkage::One(id) => id.iter().cloned().collect(),
            Linkage::Many(ids) => ids.clone(),
        }
    }
}

fn target_table<'a>(app: &'a App, meta: &RelationshipMeta) -> &'a TableDef {
    app.registry
        .tables
        .get(&meta.table)
        .expect("relation targets exist")
}

fn canonical_id(table: &TableDef, value: &str) -> String {
    if id_kind_of(table) == IdKind::Uuid {
        value.to_lowercase()
    } else {
        value.to_owned()
    }
}

fn writable_attributes(resource: &ResourceMeta) -> Vec<String> {
    let read_only: HashSet<&str> = resource
        .definition
        .columns
        .iter()
        .filter(|c| c.schema.get("readOnly") == Some(&Json::Bool(true)))
        .map(|c| c.column_name.as_str())
        .collect();
    resource
        .attributes
        .iter()
        .filter(|x| *x != "updated_at" && !read_only.contains(x.as_str()))
        .cloned()
        .collect()
}

fn identifier(app: &App, value: &Json, label: &str, meta: &RelationshipMeta) -> ApiResult<String> {
    let target = target_table(app, meta);
    match value {
        Json::Object(map)
            if map.get("type").and_then(Json::as_str) == Some(meta.resource_type.as_str())
                && map
                    .get("id")
                    .and_then(Json::as_str)
                    .is_some_and(|id| is_valid_id(target, id)) =>
        {
            Ok(canonical_id(target, map["id"].as_str().unwrap()))
        }
        _ => Err(bad_request_at(
            format!(
                "Relationship \"{label}\" must contain \"{}\" identifiers",
                meta.resource_type
            ),
            format!("relationships.{label}"),
        )),
    }
}

/// `parseRelationship`.
pub fn parse_relationship(
    app: &App,
    label: &str,
    value: &Json,
    meta: &RelationshipMeta,
) -> ApiResult<Linkage> {
    let Some(data) = value.as_object().and_then(|x| x.get("data")) else {
        return Err(bad_request_at(
            format!("Relationship \"{label}\" must contain \"data\""),
            format!("relationships.{label}"),
        ));
    };
    if meta.cardinality == "one" {
        return Ok(Linkage::One(if data.is_null() {
            None
        } else {
            Some(identifier(app, data, label, meta)?)
        }));
    }
    let Json::Array(items) = data else {
        return Err(bad_request_at(
            format!("Relationship \"{label}\" must contain an array of identifiers"),
            format!("relationships.{label}"),
        ));
    };
    let mut ids: IndexSet<String> = IndexSet::new();
    for item in items {
        ids.insert(identifier(app, item, label, meta)?);
    }
    Ok(Linkage::Many(ids.into_iter().collect()))
}

/// `parseWriteDocument`.
fn parse_write_document(
    app: &App,
    resource: &ResourceMeta,
    body: Json,
    path_id: Option<&str>,
) -> ApiResult<WriteDocument> {
    let Some(data) = body
        .as_object()
        .and_then(|x| x.get("data"))
        .and_then(Json::as_object)
    else {
        return Err(bad_request(
            "Request body must contain a JSON:API \"data\" object",
        ));
    };
    if data.get("type").and_then(Json::as_str) != Some(resource.resource_type.as_str()) {
        return Err(bad_request_at(
            format!("Resource type must be \"{}\"", resource.resource_type),
            "data.type",
        ));
    }
    let table = &resource.definition;
    let mut id = None;
    if let Some(raw) = data.get("id") {
        match raw.as_str() {
            Some(text) if is_valid_id(table, text) => id = Some(canonical_id(table, text)),
            _ => {
                return Err(bad_request_at(
                    match id_kind_of(table) {
                        IdKind::Uuid => "Resource id must be a canonical UUID",
                        IdKind::Integer => "Resource id must be a whole number, as a string",
                        IdKind::Text => "Resource id must be a string of 1 to 255 characters",
                    },
                    "data.id",
                ))
            }
        }
    }
    if let (Some(path), Some(id)) = (path_id, &id) {
        if *id != canonical_id(table, path) {
            return Err(bad_request_at(
                "Resource id does not match the request path",
                "data.id",
            ));
        }
    }
    let raw_attributes = match data.get("attributes") {
        None | Some(Json::Null) => Map::new(),
        Some(Json::Object(map)) => map.clone(),
        Some(_) => {
            return Err(bad_request_at(
                "Attributes must be an object",
                "data.attributes",
            ))
        }
    };
    let writable = writable_attributes(resource);
    for name in raw_attributes.keys() {
        if !writable.contains(name) {
            return Err(bad_request_at(
                if resource.attributes.contains(name) {
                    format!("Attribute \"{name}\" is read-only")
                } else {
                    format!(
                        "Unknown attribute \"{name}\" for resource \"{}\"",
                        resource.resource_type
                    )
                },
                format!("data.attributes.{name}"),
            ));
        }
    }
    let properties: Map<String, Json> = resource
        .definition
        .columns
        .iter()
        .filter(|c| writable.contains(&c.column_name))
        .map(|c| (c.column_name.clone(), Json::Object(c.schema.clone())))
        .collect();
    let schema =
        json!({ "type": "object", "additionalProperties": false, "properties": properties });
    if let Some(failure) = crate::ajv::validate(&schema, &Json::Object(raw_attributes.clone())) {
        let field = failure.field("data.attributes");
        return Err(bad_request_at(
            format!("Attribute \"{field}\" is invalid"),
            format!("data.attributes.{field}"),
        ));
    }
    let raw_relationships = match data.get("relationships") {
        None | Some(Json::Null) => Map::new(),
        Some(Json::Object(map)) => map.clone(),
        Some(_) => {
            return Err(bad_request_at(
                "Relationships must be an object",
                "data.relationships",
            ))
        }
    };
    let mut relationships = IndexMap::new();
    for (label, value) in &raw_relationships {
        let Some(meta) = resource.relationships.get(label) else {
            return Err(bad_request_at(
                format!(
                    "Unknown relationship \"{label}\" for resource \"{}\"",
                    resource.resource_type
                ),
                format!("data.relationships.{label}"),
            ));
        };
        relationships.insert(label.clone(), parse_relationship(app, label, value, meta)?);
    }
    Ok(WriteDocument {
        id,
        attributes: raw_attributes,
        relationships,
    })
}

/// What a mutation runs with.
struct Mutation<'a> {
    app: &'a App,
    db: &'a Db,
    viewer: &'a Viewer,
    is_owner: Option<bool>,
}

fn exposed_relations<'a>(
    resource: &'a ResourceMeta,
    cardinality: Option<&str>,
) -> Vec<(&'a String, &'a Map<String, Json>)> {
    resource
        .definition
        .relations
        .iter()
        .filter_map(|(label, relation)| relation.as_object().map(|r| (label, r)))
        .filter(|(_, r)| {
            r.get("exposed") != Some(&Json::Bool(false))
                && cardinality
                    .is_none_or(|c| r.get("cardinality").and_then(Json::as_str) == Some(c))
        })
        .collect()
}

fn relation_text<'a>(relation: &'a Map<String, Json>, key: &str) -> Option<&'a str> {
    relation.get(key).and_then(Json::as_str)
}

fn foreign_key_column(table: &TableDef, relation: &Map<String, Json>) -> ApiResult<String> {
    if let Some(column) = relation_text(relation, "foreignKey") {
        return Ok(column.to_owned());
    }
    let target = relation_text(relation, "table").unwrap_or_default();
    table
        .foreign_keys
        .iter()
        .find(|x| x.foreign_table == target)
        .and_then(|x| x.columns.first().cloned())
        .ok_or_else(|| {
            internal(format!(
                "{}: relation to \"{target}\" has no foreign key",
                table.table_name
            ))
        })
}

fn write_error(error: srs_store::StoreError) -> ApiError {
    if error.message.to_lowercase().contains("constraint failed") {
        conflict(error.message)
    } else {
        internal(error.message)
    }
}

fn table_named<'a>(app: &'a App, name: &str) -> Option<&'a TableDef> {
    app.built
        .ordered_tables
        .iter()
        .find(|x| x.table_name == name)
}

fn id_value(table: &TableDef, id: &str) -> Value {
    param_value(id_to_db(table, id))
}

fn id_from_db(table: &TableDef, value: Option<&Value>) -> String {
    match (id_kind_of(table), value) {
        (IdKind::Uuid, Some(Value::Blob(b))) if b.len() == 16 => uuid_text(b),
        (IdKind::Uuid, Some(Value::Text(t))) => t.to_lowercase(),
        (_, Some(v)) => id_string(Some(&to_json(v))),
        (_, None) => "undefined".into(),
    }
}

/// A JSON number as the JavaScript driver binds it.
fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 && n.abs() <= 9_007_199_254_740_991.0 {
        Value::Integer(n as i64)
    } else {
        Value::Real(n)
    }
}

fn coerce(column: &ColumnDef, value: &Json) -> ApiResult<Value> {
    if value.is_null() {
        return Ok(Value::Null);
    }
    let format = srs_schema::types::text(&column.schema, "format");
    match format {
        Some("uuid") => {
            return value
                .as_str()
                .and_then(uuid_bytes)
                .map(Value::Blob)
                .ok_or_else(|| internal(format!("Invalid UUID for \"{}\"", column.column_name)))
        }
        Some("date-time") => {
            if let Some(n) = value.as_f64() {
                return Ok(Value::Integer(n.trunc() as i64));
            }
            if let Some(text) = value.as_str() {
                return Ok(srs_schema::js::date_parse(text).map_or(Value::Null, Value::Integer));
            }
        }
        Some("byte") => {
            let text = value.as_str().unwrap_or_default();
            let cleaned: String = text
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .trim_end_matches('=')
                .replace('-', "+")
                .replace('_', "/");
            let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                .decode(&cleaned)
                .unwrap_or_default();
            return Ok(Value::Blob(bytes));
        }
        _ => {}
    }
    if stored_as_json(&column.schema) {
        return Ok(Value::Text(srs_schema::js::stringify(value)));
    }
    if srs_schema::types::text(&column.schema, "type") == Some("boolean") {
        let truthy = match value {
            Json::Bool(b) => *b,
            Json::Number(n) => n.as_f64() != Some(0.0),
            Json::String(s) => !s.is_empty(),
            _ => true,
        };
        return Ok(Value::Integer(i64::from(truthy)));
    }
    Ok(match value {
        Json::String(s) => Value::Text(s.clone()),
        Json::Number(n) => number_value(n.as_f64().unwrap_or(0.0)),
        Json::Bool(b) => Value::Integer(i64::from(*b)),
        other => Value::Text(srs_schema::js::stringify(other)),
    })
}

fn column_for<'a>(resource: &'a ResourceMeta, name: &str) -> ApiResult<&'a ColumnDef> {
    resource
        .definition
        .columns
        .iter()
        .find(|c| c.column_name == name)
        .ok_or_else(|| {
            internal(format!(
                "{}: column \"{name}\" does not exist",
                resource.resource_type
            ))
        })
}

fn assert_required_attributes(
    resource: &ResourceMeta,
    provided: &Map<String, Json>,
) -> ApiResult<()> {
    for column in &resource.definition.columns {
        if !column.exposed
            || !column.required
            || column.injected
            || column.column_name == resource.definition.id_column
            || column.column_name == "updated_at"
            || resource.foreign_key_columns.contains(&column.column_name)
            || column.schema.contains_key("default")
        {
            continue;
        }
        if !provided.contains_key(&column.column_name) {
            return Err(bad_request_at(
                format!("Attribute \"{}\" is required", column.column_name),
                format!("data.attributes.{}", column.column_name),
            ));
        }
    }
    Ok(())
}

type Values = IndexMap<String, Value>;

fn attribute_assignments(
    m: &Mutation,
    resource: &ResourceMeta,
    document: &WriteDocument,
    mode: &str,
) -> ApiResult<Values> {
    let names: Vec<String> = if mode == "put" {
        writable_attributes(resource)
    } else {
        document.attributes.keys().cloned().collect()
    };
    let mut out = Values::new();
    for name in names {
        if name == "owner" {
            continue;
        }
        if name == "visibility" && m.is_owner == Some(false) {
            if document.attributes.contains_key(&name) {
                return Err(forbidden_at(
                    "Only the owner can change visibility",
                    "data.attributes.visibility",
                ));
            }
            continue;
        }
        let column = column_for(resource, &name)?;
        let value = match document.attributes.get(&name) {
            Some(value) => value.clone(),
            None => {
                let default = column.schema.get("default");
                if column.required && default.is_none() {
                    return Err(bad_request_at(
                        format!("Attribute \"{name}\" is required"),
                        format!("data.attributes.{name}"),
                    ));
                }
                if column.required {
                    default.cloned().unwrap_or(Json::Null)
                } else {
                    Json::Null
                }
            }
        };
        out.insert(name, coerce(column, &value)?);
    }
    Ok(out)
}

fn foreign_key_assignments(
    app: &App,
    resource: &ResourceMeta,
    document: &WriteDocument,
    mode: &str,
) -> ApiResult<Values> {
    let mut out = Values::new();
    for (label, relation) in exposed_relations(resource, Some("one")) {
        let column = foreign_key_column(&resource.definition, relation)?;
        let required = relation.get("required") == Some(&Json::Bool(true));
        let missing = || {
            bad_request_at(
                format!("Relationship \"{label}\" is required"),
                format!("data.relationships.{label}"),
            )
        };
        match document.relationships.get(label) {
            None => {
                if required && mode != "patch" {
                    return Err(missing());
                }
                if mode == "put" {
                    out.insert(column, Value::Null);
                }
            }
            Some(Linkage::Many(_)) => {
                return Err(internal(format!("Relationship \"{label}\" is not to-one")))
            }
            Some(Linkage::One(None)) => {
                if required {
                    return Err(missing());
                }
                out.insert(column, Value::Null);
            }
            Some(Linkage::One(Some(id))) => {
                let value = match resource.relationships.get(label) {
                    Some(meta) => id_value(target_table(app, meta), id),
                    None => uuid_bytes(id).map_or(Value::Null, Value::Blob),
                };
                out.insert(column, value);
            }
        }
    }
    Ok(out)
}

fn where_of(conditions: &Values) -> String {
    conditions
        .keys()
        .map(|k| format!("{} = ?", quote(k)))
        .collect::<Vec<_>>()
        .join(" AND ")
}

async fn sql_exists(db: &Db, table: &str, conditions: &Values) -> ApiResult<bool> {
    Ok(db
        .get(
            &format!(
                "SELECT 1 AS found FROM {} WHERE {} LIMIT 1",
                quote(table),
                where_of(conditions)
            ),
            conditions.values().cloned().collect(),
        )
        .await?
        .is_some())
}

async fn sql_insert(
    db: &Db,
    table: &str,
    mut row: Values,
    key: &str,
    uuid_key: bool,
) -> Result<Option<Row>, srs_store::StoreError> {
    if uuid_key && !row.contains_key(key) {
        let mut with_key = Values::new();
        with_key.insert(
            key.to_owned(),
            Value::Blob(uuid_bytes(&crate::util::new_uuid()).unwrap()),
        );
        with_key.extend(row);
        row = with_key;
    }
    let columns = if row.is_empty() {
        "DEFAULT VALUES".to_owned()
    } else {
        format!(
            "({}) VALUES ({})",
            row.keys().map(|k| quote(k)).collect::<Vec<_>>().join(", "),
            row.keys().map(|_| "?").collect::<Vec<_>>().join(", ")
        )
    };
    db.get(
        &format!(
            "INSERT INTO {} {columns} RETURNING {}",
            quote(table),
            quote(key)
        ),
        row.into_values().collect(),
    )
    .await
}

async fn sql_update(
    db: &Db,
    table: &str,
    set: &Values,
    conditions: &Values,
) -> Result<u64, srs_store::StoreError> {
    let assignments = set
        .keys()
        .map(|k| format!("{} = ?", quote(k)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut params: Vec<Value> = set.values().cloned().collect();
    params.extend(conditions.values().cloned());
    db.run(
        &format!(
            "UPDATE {} SET {assignments} WHERE {}",
            quote(table),
            where_of(conditions)
        ),
        params,
    )
    .await
}

async fn sql_remove(
    db: &Db,
    table: &str,
    conditions: &Values,
) -> Result<u64, srs_store::StoreError> {
    db.run(
        &format!(
            "DELETE FROM {} WHERE {}",
            quote(table),
            where_of(conditions)
        ),
        conditions.values().cloned().collect(),
    )
    .await
}

fn key_condition(table: &TableDef, id: &str) -> Values {
    Values::from_iter([(table.id_column.clone(), id_value(table, id))])
}

/// `assertMayCreate`.
fn assert_may_create(viewer: &Viewer, resource: &ResourceMeta) -> ApiResult<()> {
    let create = resource.definition.access.create.as_str();
    if create == "none" {
        return Err(forbidden(format!(
            "\"{}\" rows are created by the server, not through the API",
            resource.resource_type
        )));
    }
    if create == "role"
        && (viewer.user_id.is_some() || viewer.anonymous)
        && !granted(viewer, resource, "create")
    {
        return Err(forbidden(format!(
            "Creating \"{}\" needs a role that allows it",
            resource.resource_type
        )));
    }
    Ok(())
}

async fn not_writable(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    id: &str,
    action: &str,
) -> ApiResult<ApiError> {
    let scope = read_scope(m.viewer, resource, &m.app.registry, &resource.view, 0);
    Ok(
        if read_resource_row(m.app, m.db, resource, id, scope)
            .await?
            .is_some()
        {
            forbidden(format!(
                "You may read this {} but not {action} it",
                resource.resource_type
            ))
        } else {
            missing(resource, id)
        },
    )
}

async fn not_linkable(m: &Mutation<'_>, table: &str, id: &str) -> ApiResult<ApiError> {
    let readable = match m.app.registry.get(table) {
        Some(target) => {
            let scope = read_scope(m.viewer, target, &m.app.registry, &target.view, 0);
            read_resource_row(m.app, m.db, target, id, scope)
                .await?
                .is_some()
        }
        None => false,
    };
    Ok(if readable {
        forbidden(format!("You may read {table} \"{id}\" but not link to it"))
    } else {
        not_found(format!("Related {table} \"{id}\" was not found"))
    })
}

async fn assert_relationship_targets(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    document: &WriteDocument,
) -> ApiResult<()> {
    if m.viewer.user_id.is_none() && !m.viewer.anonymous {
        return Ok(());
    }
    for (label, relation) in exposed_relations(resource, None) {
        let Some(value) = document.relationships.get(label) else {
            continue;
        };
        let table = relation_text(relation, "table").unwrap_or_default();
        let parent = if resource.definition.access.inherit.as_deref() == Some(label.as_str()) {
            m.app.registry.get(table)
        } else {
            None
        };
        for id in value.ids() {
            if let Some(parent) = parent {
                if read_resource_row(m.app, m.db, parent, &id, write_scope(m.viewer, parent))
                    .await?
                    .is_none()
                {
                    return Err(not_linkable(m, table, &id).await?);
                }
                continue;
            }
            let Some(target) = table_named(m.app, table) else {
                return Err(internal(format!("Unknown table {table}")));
            };
            let mut condition = key_condition(target, &id);
            if relation.get("x-link-any") != Some(&Json::Bool(true)) {
                match &m.viewer.user_id {
                    Some(user) => condition.insert(
                        "owner".into(),
                        Value::Blob(uuid_bytes(user).unwrap_or_default()),
                    ),
                    None => condition.insert("visibility".into(), Value::Text("public".into())),
                };
            }
            if !sql_exists(m.db, table, &condition).await? {
                return Err(not_linkable(m, table, &id).await?);
            }
        }
    }
    Ok(())
}

fn assert_required_many(
    resource: &ResourceMeta,
    document: &WriteDocument,
    mode: &str,
) -> ApiResult<()> {
    for (label, relation) in exposed_relations(resource, Some("many")) {
        if relation.get("required") != Some(&Json::Bool(true)) {
            continue;
        }
        let empty = match document.relationships.get(label) {
            Some(Linkage::Many(ids)) => ids.is_empty(),
            Some(Linkage::One(_)) => false,
            None => mode != "patch",
        };
        if empty {
            return Err(bad_request_at(
                format!("Relationship \"{label}\" needs at least one member"),
                format!("data.relationships.{label}"),
            ));
        }
    }
    Ok(())
}

async fn replace_many_relationship(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    relation: &Map<String, Json>,
    source: &str,
    targets: &[String],
) -> ApiResult<()> {
    let table = relation_text(relation, "table").unwrap_or_default();
    if let Some(through) = relation_text(relation, "through") {
        let join = table_named(m.app, through).ok_or_else(|| {
            internal(format!(
                "{}: join table \"{through}\" does not exist",
                resource.resource_type
            ))
        })?;
        let (source_key, target_key) = join_foreign_keys(join, &resource.table, table);
        let (Some(source_key), Some(target_key)) = (source_key, target_key) else {
            return Err(internal(format!(
                "{}: join table \"{through}\" needs foreign keys to both tables",
                resource.resource_type
            )));
        };
        let source_column = source_key.columns[0].clone();
        let target_column = target_key.columns[0].clone();
        let target_table = table_named(m.app, table).ok_or_else(|| internal("missing table"))?;
        let source_value = id_value(&resource.definition, source);
        sql_remove(
            m.db,
            &join.table_name,
            &Values::from_iter([(source_column.clone(), source_value.clone())]),
        )
        .await
        .map_err(write_error)?;
        for target in targets {
            let mut row = Values::new();
            row.insert(source_column.clone(), source_value.clone());
            row.insert(target_column.clone(), id_value(target_table, target));
            if let Some(user) = &m.viewer.user_id {
                row.insert(
                    "owner".into(),
                    Value::Blob(uuid_bytes(user).unwrap_or_default()),
                );
            }
            sql_insert(m.db, &join.table_name, row, "id", true)
                .await
                .map_err(write_error)?;
        }
        return Ok(());
    }
    let target = table_named(m.app, table).ok_or_else(|| {
        internal(format!(
            "{}: relation table \"{table}\" does not exist",
            resource.resource_type
        ))
    })?;
    let inverse = target
        .relations
        .values()
        .filter_map(Json::as_object)
        .find(|r| relation_text(r, "cardinality") == Some("one") && relation_text(r, "table") == Some(resource.table.as_str()))
        .ok_or_else(|| bad_request(format!("Cannot write many relationship \"{table}\" without a join table or inverse one relation")))?;
    let foreign_key = foreign_key_column(target, inverse)?;
    let source_value = id_value(&resource.definition, source);
    sql_update(
        m.db,
        &target.table_name,
        &Values::from_iter([(foreign_key.clone(), Value::Null)]),
        &Values::from_iter([(foreign_key.clone(), source_value.clone())]),
    )
    .await
    .map_err(write_error)?;
    for id in targets {
        sql_update(
            m.db,
            &target.table_name,
            &Values::from_iter([(foreign_key.clone(), source_value.clone())]),
            &key_condition(target, id),
        )
        .await
        .map_err(write_error)?;
    }
    Ok(())
}

async fn replace_many_relationships(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    id: &str,
    document: &WriteDocument,
    mode: &str,
) -> ApiResult<()> {
    for (label, relation) in exposed_relations(resource, Some("many")) {
        let targets = match document.relationships.get(label) {
            Some(linkage) => linkage.ids(),
            None if mode == "put" => vec![],
            None => continue,
        };
        replace_many_relationship(m, resource, relation, id, &targets).await?;
    }
    Ok(())
}

async fn create_resource(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    document: &WriteDocument,
) -> ApiResult<String> {
    assert_may_create(m.viewer, resource)?;
    assert_required_attributes(resource, &document.attributes)?;
    assert_required_many(resource, document, "create")?;
    assert_relationship_targets(m, resource, document).await?;
    let table = &resource.definition;
    if document.id.is_none() && id_kind_of(table) == IdKind::Text {
        return Err(bad_request_at(
            format!(
                "\"{}\" rows are named by the client: send \"data.id\"",
                resource.resource_type
            ),
            "data.id",
        ));
    }
    let mut assignments = Values::new();
    if let Some(id) = &document.id {
        assignments.extend(key_condition(table, id));
    }
    for (k, v) in attribute_assignments(m, resource, document, "create")? {
        assignments
            .entry(k)
            .and_modify(|x| *x = v.clone())
            .or_insert(v);
    }
    if let Some(user) = &m.viewer.user_id {
        let owner = Value::Blob(uuid_bytes(user).unwrap_or_default());
        assignments
            .entry("owner".into())
            .and_modify(|x| *x = owner.clone())
            .or_insert(owner);
    }
    for (k, v) in foreign_key_assignments(m.app, resource, document, "create")? {
        assignments
            .entry(k)
            .and_modify(|x| *x = v.clone())
            .or_insert(v);
    }
    let inserted = sql_insert(
        m.db,
        &resource.table,
        assignments,
        &table.id_column,
        id_kind_of(table) == IdKind::Uuid,
    )
    .await
    .map_err(write_error)?;
    let id = id_from_db(
        table,
        inserted.as_ref().and_then(|row| row.get(&table.id_column)),
    );
    replace_many_relationships(m, resource, &id, document, "create").await?;
    Ok(id)
}

async fn update_resource(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    id: &str,
    document: &WriteDocument,
    mode: &str,
) -> ApiResult<()> {
    let existing =
        read_resource_row(m.app, m.db, resource, id, write_scope(m.viewer, resource)).await?;
    let Some(existing) = existing else {
        return Err(not_writable(m, resource, id, "change").await?);
    };
    let owner = crate::db::text(&existing, "owner");
    let is_owner = m.viewer.user_id.is_none()
        || owner.is_some() && owner == m.viewer.user_id
        || granted(m.viewer, resource, "update");
    let m = Mutation {
        is_owner: Some(is_owner),
        ..*m
    };
    assert_required_many(resource, document, mode)?;
    assert_relationship_targets(&m, resource, document).await?;
    let mut assignments = attribute_assignments(&m, resource, document, mode)?;
    for (k, v) in foreign_key_assignments(m.app, resource, document, mode)? {
        assignments.insert(k, v);
    }
    if !assignments.is_empty() {
        sql_update(
            m.db,
            &resource.table,
            &assignments,
            &key_condition(&resource.definition, id),
        )
        .await
        .map_err(write_error)?;
    }
    replace_many_relationships(&m, resource, id, document, mode).await
}

async fn delete_resource(m: &Mutation<'_>, resource: &ResourceMeta, id: &str) -> ApiResult<()> {
    if read_resource_row(m.app, m.db, resource, id, delete_scope(m.viewer, resource))
        .await?
        .is_none()
    {
        return Err(not_writable(m, resource, id, "delete").await?);
    }
    let key = id_value(&resource.definition, id);
    for table in &m.app.built.ordered_tables {
        if !table.derived {
            continue;
        }
        for foreign_key in &table.foreign_keys {
            if foreign_key.foreign_table != resource.table {
                continue;
            }
            sql_remove(
                m.db,
                &table.table_name,
                &Values::from_iter([(foreign_key.columns[0].clone(), key.clone())]),
            )
            .await
            .map_err(write_error)?;
        }
    }
    sql_remove(
        m.db,
        &resource.table,
        &key_condition(&resource.definition, id),
    )
    .await
    .map_err(write_error)?;
    Ok(())
}

/// How a relationship route changes a relationship.
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    Replace,
    Add,
    Remove,
}

async fn change_relationship(
    m: &Mutation<'_>,
    resource: &ResourceMeta,
    id: &str,
    label: &str,
    value: Linkage,
    how: How,
) -> ApiResult<()> {
    let relationships = IndexMap::from_iter([(label.to_owned(), value.clone())]);
    let document = WriteDocument {
        id: None,
        attributes: Map::new(),
        relationships,
    };
    if how == How::Replace {
        return update_resource(m, resource, id, &document, "patch").await;
    }
    let relation = resource
        .definition
        .relations
        .get(label)
        .and_then(Json::as_object)
        .ok_or_else(|| internal("missing relation"))?;
    let Linkage::Many(ids) = &value else {
        return Err(forbidden(format!(
            "Relationship \"{label}\" is to-one; replace it with PATCH"
        )));
    };
    if relation_text(relation, "cardinality") != Some("many") {
        return Err(forbidden(format!(
            "Relationship \"{label}\" is to-one; replace it with PATCH"
        )));
    }
    let Some(existing) =
        read_resource_row(m.app, m.db, resource, id, write_scope(m.viewer, resource)).await?
    else {
        return Err(not_writable(m, resource, id, "change").await?);
    };
    if how == How::Add {
        assert_relationship_targets(m, resource, &document).await?;
    }
    let text = crate::db::text(&existing, label).unwrap_or_else(|| "[]".into());
    let current: Vec<String> = serde_json::from_str::<Json>(&text)
        .ok()
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
        .iter()
        .map(|x| id_string(x.get("id")))
        .collect();
    let next: Vec<String> = if how == How::Add {
        let mut all: IndexSet<String> = current.into_iter().collect();
        all.extend(ids.iter().cloned());
        all.into_iter().collect()
    } else {
        current.into_iter().filter(|x| !ids.contains(x)).collect()
    };
    if relation.get("required") == Some(&Json::Bool(true)) && next.is_empty() {
        return Err(bad_request_at(
            format!("Relationship \"{label}\" needs at least one member"),
            format!("relationships.{label}"),
        ));
    }
    replace_many_relationship(m, resource, relation, id, &next).await
}

/// The work of one mutation.
enum Work {
    Create(WriteDocument),
    Update(String, WriteDocument, &'static str),
    Delete(String),
    Relationship(String, String, Linkage, How),
}

async fn run(m: &Mutation<'_>, resource: &ResourceMeta, work: &Work) -> ApiResult<String> {
    match work {
        Work::Create(document) => create_resource(m, resource, document).await,
        Work::Update(id, document, mode) => update_resource(m, resource, id, document, mode)
            .await
            .map(|_| id.clone()),
        Work::Delete(id) => delete_resource(m, resource, id).await.map(|_| id.clone()),
        Work::Relationship(id, label, value, how) => {
            change_relationship(m, resource, id, label, value.clone(), *how)
                .await
                .map(|_| id.clone())
        }
    }
}

/// `retainedSignature`.
pub fn retained_signature(req: &Req, app: &App) -> Vec<(&'static str, Value)> {
    let inner = req.inner.as_ref().expect("an inner request");
    let channel = app.channels.get(&inner.sid);
    vec![
        (
            "signature",
            inner
                .signature
                .as_ref()
                .map_or(Value::Null, |s| Value::Text(b64(s))),
        ),
        (
            "certificate_id",
            channel
                .and_then(|c| c.login)
                .and_then(|l| uuid_bytes(&l.certificate_id))
                .map_or(Value::Null, Value::Blob),
        ),
        (
            "signed_message",
            inner
                .signed_message
                .as_ref()
                .map_or(Value::Null, |s| Value::Text(b64(s))),
        ),
        (
            "body",
            if req.body.is_empty() {
                Value::Null
            } else {
                Value::Text(String::from_utf8_lossy(&req.body).into_owned())
            },
        ),
    ]
}

/// Insert an audit row with the retained signature fields.
pub async fn audit_insert(
    db: &Db,
    actor: Value,
    action: &str,
    resource: &str,
    resource_id: Value,
    extra: Vec<(&'static str, Value)>,
) -> ApiResult<()> {
    let mut row = Values::new();
    row.insert("actor".into(), actor);
    row.insert("action".into(), Value::Text(action.into()));
    row.insert("resource".into(), Value::Text(resource.into()));
    row.insert("resource_id".into(), resource_id);
    for (k, v) in extra {
        row.insert(k.into(), v);
    }
    sql_insert(db, "audit_log", row, "id", true).await?;
    Ok(())
}

async fn mutate(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    resource: &ResourceMeta,
    operation: &str,
    work: Work,
) -> ApiResult<String> {
    let retained = req.inner.as_ref().is_some_and(|x| x.signed);
    let audited = (resource
        .definition
        .access
        .audited
        .iter()
        .any(|x| x == operation)
        || retained)
        && app.registry.get("audit_log").is_some();
    let audit = |db: &Db, id: String| {
        let actor = ctx
            .viewer
            .user_id
            .as_deref()
            .and_then(uuid_bytes)
            .map_or(Value::Null, Value::Blob);
        let extra = if retained {
            retained_signature(req, app)
        } else {
            vec![("signature", Value::Null)]
        };
        let db = db.clone();
        let kind = resource.resource_type.clone();
        async move { audit_insert(&db, actor, operation, &kind, Value::Text(id), extra).await }
    };
    if !audited {
        let m = Mutation {
            app,
            db: &app.db,
            viewer: &ctx.viewer,
            is_owner: None,
        };
        return run(&m, resource, &work).await;
    }
    let tx = app.db.begin().await?;
    let result = async {
        let m = Mutation {
            app,
            db: &tx,
            viewer: &ctx.viewer,
            is_owner: None,
        };
        let id = run(&m, resource, &work).await?;
        audit(&tx, id.clone()).await?;
        Ok(id)
    }
    .await;
    crate::accounts::finish(tx, result).await
}

// ----- routes -----

fn resource_for<'a>(app: &'a App, kind: &str) -> ApiResult<&'a ResourceMeta> {
    app.registry
        .get(kind)
        .ok_or_else(|| not_found(format!("Unknown resource type \"{kind}\"")))
}

fn relationship_for<'a>(
    resource: &'a ResourceMeta,
    label: &str,
) -> ApiResult<&'a RelationshipMeta> {
    resource.relationships.get(label).ok_or_else(|| {
        not_found(format!(
            "Unknown relationship \"{label}\" for resource \"{}\"",
            resource.resource_type
        ))
    })
}

async fn collection(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    resource: &ResourceMeta,
    extra: Vec<Scope>,
) -> ApiResult<Resp> {
    let query = query_of(app, ctx, resource)?;
    let (rows, total, more) = list_rows(app, ctx, resource, &query, extra).await?;
    let mut document = serialize(app, ctx, resource, &query, Some(rows), true).await?;
    let mut page = Map::new();
    page.insert("number".into(), json!(query.page_number));
    page.insert("size".into(), json!(query.page_size));
    if let Some(total) = total {
        page.insert("total".into(), json!(total));
        page.insert("pages".into(), json!((total / query.page_size).ceil()));
    }
    document.insert("meta".into(), json!({ "page": page }));
    let links = page_links(ctx, &query, total, more);
    Ok(json_api(
        req,
        &normalize(with_links(ctx, document, links)),
        200,
    ))
}

/// Whole floats in a document as integers, as `JSON.stringify` prints them.
fn normalize(value: Json) -> Json {
    match value {
        Json::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() && f.fract() == 0.0 && f.abs() < 9e15 => json!(f as i64),
            _ => Json::Number(n),
        },
        Json::Array(items) => Json::Array(items.into_iter().map(normalize).collect()),
        Json::Object(map) => {
            Json::Object(map.into_iter().map(|(k, v)| (k, normalize(v))).collect())
        }
        other => other,
    }
}

/// `GET /:type`.
pub async fn list(app: &App, req: &Req, ctx: &Ctx, kind: &str) -> ApiResult<Resp> {
    collection(app, req, ctx, resource_for(app, kind)?, vec![]).await
}

/// `GET /:type/:id`.
pub async fn get_one(app: &App, req: &Req, ctx: &Ctx, kind: &str, id: &str) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let query = query_of(app, ctx, resource)?;
    let row = read_row(
        app,
        &app.db,
        resource,
        &query,
        id,
        reading(app, ctx, resource),
    )
    .await?;
    let Some(row) = row else {
        return Err(missing(resource, id));
    };
    let document = serialize(app, ctx, resource, &query, Some(vec![row]), false).await?;
    Ok(json_api(req, &with_links(ctx, document, Map::new()), 200))
}

/// `POST /:type`.
pub async fn create(app: &App, req: &Req, ctx: &Ctx, kind: &str, base: &str) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let query = query_of(app, ctx, resource)?;
    assert_may_create(&ctx.viewer, resource)?;
    let document = parse_write_document(app, resource, req.json()?, None)?;
    let id = mutate(app, req, ctx, resource, "create", Work::Create(document)).await?;
    let row = read_row(app, &app.db, resource, &query, &id, scope_none()).await?;
    let location = format!("{}/{}/{id}", ctx.root, resource.resource_type);
    let mut document = match with_links(
        ctx,
        serialize(app, ctx, resource, &query, row.map(|r| vec![r]), false).await?,
        Map::new(),
    ) {
        Json::Object(map) => map,
        _ => unreachable!(),
    };
    document.insert("links".into(), json!({ "self": location }));
    Ok(json_api(req, &Json::Object(document), 201).with(
        "location",
        format!("{base}/{}/{id}", resource.resource_type),
    ))
}

/// `PUT` and `PATCH /:type/:id`.
pub async fn update(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    kind: &str,
    id: &str,
    mode: &'static str,
) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let query = query_of(app, ctx, resource)?;
    let document = parse_write_document(app, resource, req.json()?, Some(id))?;
    mutate(
        app,
        req,
        ctx,
        resource,
        "update",
        Work::Update(id.to_owned(), document, mode),
    )
    .await?;
    match read_row(
        app,
        &app.db,
        resource,
        &query,
        id,
        reading(app, ctx, resource),
    )
    .await?
    {
        Some(row) => {
            let document = serialize(app, ctx, resource, &query, Some(vec![row]), false).await?;
            Ok(json_api(req, &with_links(ctx, document, Map::new()), 200))
        }
        None => Ok(Resp::empty(204)),
    }
}

/// `DELETE /:type/:id`.
pub async fn remove(app: &App, req: &Req, ctx: &Ctx, kind: &str, id: &str) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    mutate(
        app,
        req,
        ctx,
        resource,
        "delete",
        Work::Delete(id.to_owned()),
    )
    .await?;
    Ok(Resp::empty(204))
}

async fn linked_rows(
    app: &App,
    ctx: &Ctx,
    resource: &ResourceMeta,
    meta: &RelationshipMeta,
    id: &str,
    linkage: bool,
) -> ApiResult<Vec<Map<String, Json>>> {
    let parent = read_resource_row(app, &app.db, resource, id, reading(app, ctx, resource)).await?;
    let Some(parent) = parent else {
        return Err(missing(resource, id));
    };
    let rows: Vec<Map<String, Json>> = match parent.get(&meta.label) {
        None | Some(Value::Null) => vec![],
        Some(value) => {
            let text = match value {
                Value::Text(t) => t.clone(),
                other => srs_schema::js::stringify(&to_json(other)),
            };
            match serde_json::from_str::<Json>(&text).map_err(|e| internal(e.to_string()))? {
                Json::Array(items) => items
                    .into_iter()
                    .filter_map(|x| x.as_object().cloned())
                    .collect(),
                Json::Object(map) => vec![map],
                _ => vec![],
            }
        }
    };
    if linkage && meta.link_any {
        Ok(rows)
    } else {
        readable(app, &ctx.viewer, &meta.table, rows).await
    }
}

async fn relationship_document(
    app: &App,
    ctx: &Ctx,
    resource: &ResourceMeta,
    meta: &RelationshipMeta,
    id: &str,
) -> ApiResult<Json> {
    let identifiers: Vec<Json> = linked_rows(app, ctx, resource, meta, id, true)
        .await?
        .iter()
        .map(|x| json!({ "type": meta.resource_type, "id": id_string(x.get("id")) }))
        .collect();
    let own = format!("{}/{}/{id}", ctx.root, resource.resource_type);
    Ok(json!({
        "jsonapi": version(),
        "links": { "self": format!("{own}/relationships/{}", meta.label), "related": format!("{own}/{}", meta.label) },
        "data": if meta.cardinality == "many" { Json::Array(identifiers) } else { identifiers.into_iter().next().unwrap_or(Json::Null) },
    }))
}

/// `GET /:type/:id/relationships/:rel`.
pub async fn get_relationship(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    kind: &str,
    id: &str,
    label: &str,
) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let meta = relationship_for(resource, label)?;
    Ok(json_api(
        req,
        &relationship_document(app, ctx, resource, meta, id).await?,
        200,
    ))
}

/// `PATCH`, `POST` and `DELETE /:type/:id/relationships/:rel`.
pub async fn write_relationship(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    kind: &str,
    id: &str,
    label: &str,
    how: How,
) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let meta = relationship_for(resource, label)?;
    if how != How::Replace && meta.cardinality == "one" {
        return Err(forbidden(format!(
            "Relationship \"{}\" is to-one; replace it with PATCH",
            meta.label
        )));
    }
    let value = parse_relationship(app, &meta.label, &req.json()?, meta)?;
    mutate(
        app,
        req,
        ctx,
        resource,
        "update",
        Work::Relationship(id.to_owned(), meta.label.clone(), value, how),
    )
    .await?;
    if read_resource_row(app, &app.db, resource, id, reading(app, ctx, resource))
        .await?
        .is_some()
    {
        Ok(json_api(
            req,
            &relationship_document(app, ctx, resource, meta, id).await?,
            200,
        ))
    } else {
        Ok(Resp::empty(204))
    }
}

/// `GET /:type/:id/:rel`.
pub async fn get_related(
    app: &App,
    req: &Req,
    ctx: &Ctx,
    kind: &str,
    id: &str,
    label: &str,
) -> ApiResult<Resp> {
    let resource = resource_for(app, kind)?;
    let meta = relationship_for(resource, label)?;
    let target = app
        .registry
        .get(&meta.resource_type)
        .ok_or_else(|| internal("missing target"))?;
    let ids: Vec<String> = linked_rows(app, ctx, resource, meta, id, false)
        .await?
        .iter()
        .map(|x| id_string(x.get("id")))
        .collect();
    if meta.cardinality == "many" {
        let scope = if ids.is_empty() {
            Scope {
                sql: "0".into(),
                params: vec![],
            }
        } else {
            Scope {
                sql: format!(
                    "{} IN ({})",
                    key_sql(target, &target.view),
                    ids.iter().map(|_| "?").collect::<Vec<_>>().join(", ")
                ),
                params: ids
                    .iter()
                    .map(|x| key_param(&target.definition, x))
                    .collect(),
            }
        };
        return collection(app, req, ctx, target, vec![scope]).await;
    }
    let query = query_of(app, ctx, target)?;
    let row = match ids.first() {
        Some(first) => {
            read_row(
                app,
                &app.db,
                target,
                &query,
                first,
                reading(app, ctx, target),
            )
            .await?
        }
        None => None,
    };
    let document = serialize(app, ctx, target, &query, row.map(|r| vec![r]), false).await?;
    Ok(json_api(req, &with_links(ctx, document, Map::new()), 200))
}

const ATTRIBUTE_KEYWORDS: [&str; 13] = [
    "description",
    "format",
    "enum",
    "minLength",
    "maxLength",
    "pattern",
    "minimum",
    "maximum",
    "exclusiveMinimum",
    "exclusiveMaximum",
    "multipleOf",
    "items",
    "default",
];

/// `describeResource`.
fn describe(resource: &ResourceMeta) -> Json {
    let columns: HashMap<&str, &ColumnDef> = resource
        .definition
        .columns
        .iter()
        .map(|c| (c.column_name.as_str(), c))
        .collect();
    let required: Vec<&str> = resource
        .definition
        .schema
        .get("required")
        .and_then(Json::as_array)
        .map(|x| x.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    let access = &resource.definition.access;
    let mut attributes = Map::new();
    for name in &resource.attributes {
        let column = columns.get(name.as_str());
        let empty = Map::new();
        let schema = column.map_or(&empty, |c| &c.schema);
        let kind = match schema.get("type") {
            Some(Json::Array(types)) => types.iter().find(|x| x.as_str() != Some("null")).cloned(),
            other => other.cloned(),
        };
        let mut entry = Map::new();
        entry.insert("type".into(), kind.unwrap_or(json!("string")));
        entry.insert("required".into(), json!(required.contains(&name.as_str())));
        entry.insert(
            "readOnly".into(),
            json!(
                schema.get("readOnly") == Some(&Json::Bool(true))
                    || (column.is_some_and(|c| c.injected) && name != "visibility")
            ),
        );
        for keyword in ATTRIBUTE_KEYWORDS {
            if let Some(value) = schema.get(keyword) {
                entry.insert(keyword.into(), value.clone());
            }
        }
        attributes.insert(name.clone(), Json::Object(entry));
    }
    let relationships: Map<String, Json> = resource
        .relationships
        .values()
        .map(|meta| {
            (
                meta.label.clone(),
                json!({ "type": meta.resource_type, "cardinality": meta.cardinality }),
            )
        })
        .collect();
    json!({
        "summary": resource.definition.schema.get("description").cloned().unwrap_or(Json::Null),
        "access": { "read": access.read, "create": access.create, "signed": access.signed },
        "attributes": attributes,
        "relationships": relationships,
    })
}

/// `GET /`.
pub fn catalog(app: &App, req: &Req, ctx: &Ctx) -> Resp {
    let resources: Vec<Json> = app
        .registry
        .resources
        .values()
        .map(|resource| {
            json!({
                "type": resource.resource_type,
                "readOnly": resource.read_only,
                "attributes": resource.attributes,
                "relationships": resource.relationships.keys().collect::<Vec<_>>(),
                "description": describe(resource),
            })
        })
        .collect();
    json_api(
        req,
        &json!({ "jsonapi": version(), "links": { "self": ctx.url }, "meta": { "resources": resources } }),
        200,
    )
}

/// `rolesOf`.
pub async fn roles_of(app: &App, user_id: &str) -> ApiResult<Vec<String>> {
    if app.registry.get("user_role").is_none() {
        return Ok(vec![]);
    }
    let user = Value::Blob(uuid_bytes(user_id).unwrap_or_default());
    let mut roles: Vec<String> = app
        .db
        .all(
            "SELECT `role` FROM `user_role` WHERE `user_id` = ?",
            vec![user.clone()],
        )
        .await?
        .iter()
        .map(|row| match row.get("role") {
            Some(Value::Text(t)) => t.clone(),
            Some(other) => id_string(Some(&to_json(other))),
            None => "undefined".into(),
        })
        .collect();
    if !app.admins.is_empty() && !roles.iter().any(|r| r == "admin") {
        if let Some(row) = app
            .db
            .get(
                "SELECT lower(`username`) AS `name` FROM `user` WHERE `id` = ?",
                vec![user],
            )
            .await?
        {
            if crate::db::text(&row, "name").is_some_and(|name| app.admins.contains(&name)) {
                roles.push("admin".into());
            }
        }
    }
    Ok(roles)
}
