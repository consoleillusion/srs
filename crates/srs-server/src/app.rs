//! The server: its state, its routes and the layers every request passes
//! through, as `src/server/app/index.ts`, `src/server/http.ts`,
//! `src/server/noise-handshake.ts` and `src/server/noise-route.ts`.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use opaque_ke::ServerSetup;
use serde_json::json;
use srs_protocol::envelope::{
    decode_request, encode_response, open, parse_envelope, seal, SealedResponse, REQUEST_HEADERS,
    RESPONSE_HEADERS,
};
use srs_protocol::noise::{KeyPair, Responder};
use srs_protocol::server_keys::{prologue, ServerKeys};
use srs_query::registry::Registry;
use srs_query::scope::Viewer;
use srs_schema::types::BuiltSchema;
use srs_store::Value;

use crate::accounts;
use crate::api::{self, Ctx, How};
use crate::channels::ChannelStore;
use crate::db::Db;
use crate::error::*;
use crate::http::*;
use crate::keys::{public_bundle, Transition};
use crate::opaque::Suite;
use crate::util::{now, random, random_uuid, uuid_bytes};

/// The Noise media type.
pub const NOISE_MEDIA_TYPE: &str = "application/vnd.srs.noise";
/// Length of the first handshake message.
pub const MESSAGE_1_LENGTH: usize = 32 + 16;
/// Handshakes a client may start a minute.
pub const DEFAULT_HANDSHAKES_PER_MINUTE: u64 = 60;
/// The origin inner requests see.
pub const INNER_ORIGIN: &str = "http://srs.channel";
/// Paths served outside the channel.
pub const CLEAR_ROUTES: [&str; 5] = [
    "/healthz",
    "/readyz",
    "/noise/keys",
    "/noise/handshake",
    "/noise",
];

/// Everything the server keeps.
pub struct App {
    pub db: Db,
    pub built: BuiltSchema,
    pub registry: Registry,
    pub opaque: ServerSetup<Suite>,
    pub server_keys: Option<ServerKeys>,
    /// Whether requests come in the clear over TLS with bearer sessions, not through Noise channels.
    pub bearer: bool,
    pub rotation: Option<(ServerKeys, Transition)>,
    pub channels: ChannelStore,
    pub http: HttpOptions,
    pub admins: Vec<String>,
    pub retain_reads: bool,
    pub allow_reset: bool,
    pub audit: bool,
    pub base: String,
    pub rate: WindowLimiter,
    pub handshakes: WindowLimiter,
    pub metrics: Option<Arc<crate::metrics::Metrics>>,
}

impl App {
    /// Count a login for the metrics.
    pub fn login_outcome(&self, ok: bool) {
        if let Some(metrics) = &self.metrics {
            metrics.login(ok);
        }
    }
}

/// The route pattern a request matched, for the metrics.
fn route_label(req: &Req) -> String {
    let path = req.path.as_str();
    if CLEAR_ROUTES.contains(&path) || path == "/" {
        return path.to_owned();
    }
    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    if segments.first() == Some(&"account") {
        let id = |i: usize| segments.get(i).is_some_and(|x| !x.is_empty());
        let label = match segments.as_slice() {
            [_, "login", "current"] => "/account/login/current".to_owned(),
            [_, "users", _, action] if id(2) => format!("/account/users/:id/{action}"),
            [_, step, _] if id(2) => format!("/account/{step}/:id"),
            [_, step] => format!("/account/{step}"),
            [_, a, b] => format!("/account/{a}/{b}"),
            _ => "/*".to_owned(),
        };
        return label;
    }
    if segments.iter().any(|x| x.is_empty()) {
        return "/*".into();
    }
    match segments.len() {
        1 => "/:type".into(),
        2 => "/:type/:id".into(),
        3 => "/:type/:id/:rel".into(),
        4 if segments[2] == "relationships" => "/:type/:id/relationships/:rel".into(),
        _ => "/*".into(),
    }
}

/// `rolesOf`.
pub async fn roles_of(app: &App, user_id: &str) -> ApiResult<Vec<String>> {
    api::roles_of(app, user_id).await
}

type Boxed<'a> = Pin<Box<dyn Future<Output = Resp> + Send + 'a>>;

/// Answer a request, outer or inner.
pub fn handle<'a>(app: &'a Arc<App>, req: Req) -> Boxed<'a> {
    Box::pin(async move {
        let started = std::time::Instant::now();
        let logging = app.http.log && !(req.path == "/noise" && req.inner.is_none());
        let request_id = logging.then(|| match req.header("x-request-id") {
            Some(id)
                if !id.is_empty()
                    && id.len() <= 64
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)) =>
            {
                id.to_owned()
            }
            _ => random_uuid(),
        });
        let mut user = None;
        let mut resp = layered(app, &req, &mut user).await;
        if let Some(metrics) = &app.metrics {
            metrics.request(
                &req.method,
                &route_label(&req),
                resp.status,
                started.elapsed().as_secs_f64(),
            );
        }
        if let Some(id) = &request_id {
            resp.set("x-request-id", id.clone());
            println!(
                "{}",
                json!({
                    "time": crate::util::iso(now()),
                    "id": id,
                    "method": req.method,
                    "path": req.path,
                    "status": resp.status,
                    "ms": started.elapsed().as_millis() as u64,
                    "user": user,
                })
            );
        }
        resp
    })
}

async fn layered(app: &Arc<App>, req: &Req, user: &mut Option<String>) -> Resp {
    let mut extra: Vec<(String, String)> = SECURE_HEADERS
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();

    if !app.http.cors_origins.is_empty() {
        let any = app.http.cors_origins.iter().any(|x| x == "*");
        let origin = req.header("origin").unwrap_or_default();
        let allowed = if any {
            Some("*".to_owned())
        } else {
            app.http.cors_origins.iter().find(|x| *x == origin).cloned()
        };
        if let Some(allowed) = &allowed {
            extra.push(("access-control-allow-origin".into(), allowed.clone()));
        }
        if !any {
            extra.push(("vary".into(), "Origin".into()));
        }
        if req.method == "OPTIONS" {
            let mut resp = Resp::empty(204);
            resp.headers.extend(extra);
            resp.set("access-control-max-age", "600");
            resp.set(
                "access-control-allow-methods",
                "GET,HEAD,POST,PUT,PATCH,DELETE,OPTIONS",
            );
            resp.set(
                "access-control-allow-headers",
                "authorization,content-type,accept,x-srs-signature,x-srs-timestamp,x-srs-nonce",
            );
            return resp;
        }
        extra.push((
            "access-control-expose-headers".into(),
            "location,x-request-id,retry-after".into(),
        ));
    }

    let limit = app.rate.per_minute();
    if limit > 0 && req.inner.is_none() && req.path != "/healthz" && req.path != "/readyz" {
        let key = client_address(req, app.http.trusted_proxy_hops);
        let (count, reset) = app.rate.hit(&key, 50_000);
        extra.push(("ratelimit-limit".into(), limit.to_string()));
        extra.push((
            "ratelimit-remaining".into(),
            limit.saturating_sub(count).to_string(),
        ));
        if count > limit {
            let retry = ((reset - now()) as f64 / 1000.0).ceil().max(1.0) as i64;
            let mut resp = json_api(
                req,
                &error_document(
                    429,
                    "Too Many Requests",
                    "Too many requests; try again later",
                    None,
                ),
                429,
            );
            resp.set("retry-after", retry.to_string());
            return with_headers(resp, extra);
        }
    }

    if req.body.len() > app.http.max_body_bytes {
        return with_headers(
            json_api(
                req,
                &error_document(413, "Payload Too Large", "Request body is too large", None),
                413,
            ),
            extra,
        );
    }

    let resp = match route(app, req, user).await {
        Ok(resp) => resp,
        Err(error) => error_response(req, &error),
    };
    with_headers(resp, extra)
}

fn with_headers(mut resp: Resp, extra: Vec<(String, String)>) -> Resp {
    for (name, value) in extra {
        if resp.header(&name).is_none() {
            resp.headers.push((name, value));
        }
    }
    resp
}

/// Percent-decode a path segment, as Hono's path parameters.
fn decode_segment(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&segment[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| segment.to_owned())
}

/// The kind of resource route a path is.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Collection,
    Item,
    Relationship,
    Related,
}

const ALLOWED: [(Shape, &str, &str); 4] = [
    (
        Shape::Collection,
        "GET, HEAD, OPTIONS",
        "GET, HEAD, POST, OPTIONS",
    ),
    (
        Shape::Item,
        "GET, HEAD, OPTIONS",
        "GET, HEAD, PUT, PATCH, DELETE, OPTIONS",
    ),
    (
        Shape::Relationship,
        "GET, HEAD, OPTIONS",
        "GET, HEAD, PATCH, POST, DELETE, OPTIONS",
    ),
    (Shape::Related, "GET, HEAD, OPTIONS", "GET, HEAD, OPTIONS"),
];

fn upgrade_required(req: &Req) -> Resp {
    json_api(
        req,
        &error_document(
            426,
            "Upgrade Required",
            "This server accepts requests only through its Noise channel",
            None,
        ),
        426,
    )
}

async fn route(app: &Arc<App>, req: &Req, user: &mut Option<String>) -> ApiResult<Resp> {
    let method = req.method.as_str();
    let path = req.path.as_str();
    let get = method == "GET" || method == "HEAD";

    match (method, path) {
        ("GET" | "HEAD", "/healthz") => return Ok(Resp::json(200, &json!({ "status": "ok" }))),
        ("GET" | "HEAD", "/readyz") => {
            return Ok(match app.db.get("SELECT 1 AS ok", vec![]).await {
                Ok(_) => Resp::json(200, &json!({ "status": "ready" })),
                Err(error) => {
                    eprintln!("readiness check failed {}", error.message);
                    Resp::json(503, &json!({ "status": "unavailable" }))
                }
            })
        }
        _ => {}
    }

    if !app.bearer && req.inner.is_none() && req.local.is_none() && !CLEAR_ROUTES.contains(&path) {
        return Ok(upgrade_required(req));
    }

    if let Some(keys) = &app.server_keys {
        match (method, path) {
            ("GET" | "HEAD", "/noise/keys") => {
                return Ok(Resp::json(
                    200,
                    &public_bundle(keys, app.rotation.as_ref(), now() as u64),
                ))
            }
            ("POST", "/noise/handshake") => return Ok(handshake(app, keys, req)),
            ("POST", "/noise") => return Ok(envelope(app, req).await),
            _ => {}
        }
    }

    let segments: Vec<&str> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
    let decoded: Vec<String> = segments.iter().map(|x| decode_segment(x)).collect();

    // OPAQUE through `/key`, for bearer sessions.
    if decoded.first().map(String::as_str) == Some("key") && decoded.len() <= 2 {
        let client = client_address(req, app.http.trusted_proxy_hops);
        let found = match (method, decoded.get(1).map(String::as_str)) {
            ("POST", None) => Some(crate::bearer::post_key(app, req, &client).await),
            ("OPTIONS", None) => Some(Ok(Resp::empty(204).with("allow", "POST, OPTIONS"))),
            ("GET" | "HEAD", Some(id)) if !id.is_empty() => {
                Some(crate::bearer::get_key(app, id).await)
            }
            ("PATCH", Some(id)) if !id.is_empty() => {
                Some(crate::bearer::patch_key(app, req, id).await)
            }
            ("DELETE", Some(id)) if !id.is_empty() => {
                Some(crate::bearer::delete_key(app, id).await)
            }
            ("OPTIONS", Some(id)) if !id.is_empty() => Some(Ok(
                Resp::empty(204).with("allow", "GET, HEAD, PATCH, DELETE, OPTIONS")
            )),
            _ => None,
        };
        if let Some(result) = found {
            return result;
        }
    }

    // The account routes come before the resource routes.
    if decoded.first().map(String::as_str) == Some("account") {
        let rest: Vec<&str> = decoded[1..].iter().map(String::as_str).collect();
        let found = match (method, rest.as_slice()) {
            ("POST", ["registration"]) => Some(accounts::registration_start(app, req).await),
            ("PUT", ["registration", id]) => {
                Some(accounts::registration_finish(app, req, id).await)
            }
            ("POST", ["login"]) => Some(accounts::login_start(app, req).await),
            ("PUT", ["login", id]) => Some(accounts::login_finish(app, req, id).await),
            ("POST", ["session"]) => Some(accounts::session(app, req).await),
            ("DELETE", ["login", "current"]) => Some(accounts::logout(app, req).await),
            ("GET", ["logins"]) => Some(accounts::logins(app, req).await),
            ("DELETE", ["logins"]) => Some(accounts::end_other_logins(app, req).await),
            ("DELETE", ["logins", id]) => Some(accounts::end_one_login(app, req, id).await),
            ("POST", ["password"]) => Some(accounts::password_start(app, req).await),
            ("PUT", ["password", id]) => Some(accounts::password_finish(app, req, id).await),
            ("POST", ["identity", "revoke"]) => Some(accounts::revoke_own(app, req).await),
            ("POST", ["users", id, "revoke"]) => Some(accounts::revoke_user(app, req, id).await),
            ("POST", ["users", id, "disable"]) => {
                Some(accounts::set_disabled(app, req, id, true).await)
            }
            ("POST", ["users", id, "enable"]) => {
                Some(accounts::set_disabled(app, req, id, false).await)
            }
            ("POST", ["rekey"]) => Some(accounts::rekey_start(app, req).await),
            ("PUT", ["rekey", id]) => Some(accounts::rekey_finish(app, req, id).await),
            ("POST", ["resets"]) if app.allow_reset => Some(accounts::reset_issue(app, req).await),
            ("POST", ["reset"]) if app.allow_reset => Some(accounts::reset_start(app, req).await),
            ("PUT", ["reset", id]) if app.allow_reset => {
                Some(accounts::reset_finish(app, req, id).await)
            }
            _ => None,
        };
        if let Some(result) = found {
            if let Some(login) = req
                .inner
                .as_ref()
                .and_then(|i| app.channels.get(&i.sid))
                .and_then(|c| c.login)
            {
                *user = Some(login.user_id);
            }
            return result;
        }
    }

    if path == "/" {
        let (viewer, _) = session_of(app, req).await?;
        *user = viewer.user_id.clone();
        let ctx = Ctx::from(req, viewer, &app.base);
        return match method {
            "GET" | "HEAD" => Ok(api::catalog(app, req, &ctx)),
            "OPTIONS" => Ok(Resp::empty(204).with("allow", "GET, HEAD, OPTIONS")),
            _ => Err(not_found("Route not found")),
        };
    }

    if decoded.iter().any(String::is_empty) {
        return Err(not_found("Route not found"));
    }
    let shape = match decoded.len() {
        1 => Shape::Collection,
        2 => Shape::Item,
        3 => Shape::Related,
        4 if decoded[2] == "relationships" => Shape::Relationship,
        _ => return Err(not_found("Route not found")),
    };
    let kind = decoded[0].as_str();
    let id = decoded.get(1).map(String::as_str).unwrap_or_default();
    let label = match shape {
        Shape::Related => decoded[2].as_str(),
        Shape::Relationship => decoded[3].as_str(),
        _ => "",
    };
    let nested = matches!(shape, Shape::Related | Shape::Relationship);

    let ctx = guard(app, req, kind, nested).await?;
    *user = ctx.viewer.user_id.clone();
    let base = app.base.as_str();

    let result = match (shape, method) {
        (_, "OPTIONS") => {
            let read_only = app.registry.get(kind).is_some_and(|r| r.read_only);
            let (_, read, write) = ALLOWED.iter().find(|(s, _, _)| *s == shape).unwrap();
            Ok(Resp::empty(204).with("allow", if read_only { *read } else { *write }))
        }
        (Shape::Collection, _) if get => api::list(app, req, &ctx, kind).await,
        (Shape::Collection, "POST") => api::create(app, req, &ctx, kind, base).await,
        (Shape::Item, _) if get => api::get_one(app, req, &ctx, kind, id).await,
        (Shape::Item, "PUT") => api::update(app, req, &ctx, kind, id, "put").await,
        (Shape::Item, "PATCH") => api::update(app, req, &ctx, kind, id, "patch").await,
        (Shape::Item, "DELETE") => api::remove(app, req, &ctx, kind, id).await,
        (Shape::Relationship, _) if get => {
            api::get_relationship(app, req, &ctx, kind, id, label).await
        }
        (Shape::Relationship, "PATCH") => {
            api::write_relationship(app, req, &ctx, kind, id, label, How::Replace).await
        }
        (Shape::Relationship, "POST") => {
            api::write_relationship(app, req, &ctx, kind, id, label, How::Add).await
        }
        (Shape::Relationship, "DELETE") => {
            api::write_relationship(app, req, &ctx, kind, id, label, How::Remove).await
        }
        (Shape::Related, _) if get => api::get_related(app, req, &ctx, kind, id, label).await,
        _ => Err(not_found("Route not found")),
    }?;

    // Signed reads are kept in the audit log.
    let operation = operation_of(method, nested);
    let signed_access = app
        .registry
        .get(kind)
        .is_some_and(|r| r.definition.access.signed.iter().any(|x| x == operation));
    if let Some(inner) = &req.inner {
        if inner.signed
            && operation == "read"
            && result.status < 300
            && app.registry.get("audit_log").is_some()
            && (signed_access || app.retain_reads)
            && ctx.viewer.user_id.is_some()
        {
            let actor = ctx
                .viewer
                .user_id
                .as_deref()
                .and_then(uuid_bytes)
                .map_or(Value::Null, Value::Blob);
            let resource_id = if shape == Shape::Collection {
                Value::Null
            } else {
                Value::Text(id.to_owned())
            };
            api::audit_insert(
                &app.db,
                actor,
                "read",
                kind,
                resource_id,
                api::retained_signature(req, app),
            )
            .await?;
        }
    }
    Ok(result)
}

/// `operationOf`.
pub fn operation_of(method: &str, nested: bool) -> &'static str {
    match method {
        "GET" | "HEAD" | "OPTIONS" => "read",
        _ if nested || method == "PUT" || method == "PATCH" => "update",
        "POST" => "create",
        _ => "delete",
    }
}

/// One entry of an `Accept` or `Content-Type` header.
struct MediaType {
    kind: String,
    params: Vec<(String, String)>,
    q: f64,
}

/// `parseAccept`.
fn parse_accept(header: &str) -> Vec<MediaType> {
    let mut out: Vec<MediaType> = header
        .split(',')
        .filter_map(|part| {
            let mut pieces = part.split(';').map(str::trim);
            let kind = pieces.next()?.to_owned();
            if kind.is_empty() {
                return None;
            }
            let params: Vec<(String, String)> = pieces
                .filter_map(|p| {
                    let (k, v) = p.split_once('=')?;
                    Some((k.trim().to_owned(), v.trim().trim_matches('"').to_owned()))
                })
                .collect();
            let q = params
                .iter()
                .find(|(k, _)| k == "q")
                .and_then(|(_, v)| v.parse().ok())
                .unwrap_or(1.0);
            Some(MediaType { kind, params, q })
        })
        .collect();
    out.sort_by(|a, b| b.q.partial_cmp(&a.q).unwrap_or(std::cmp::Ordering::Equal));
    out
}

fn json_api_media_type(value: &MediaType, allow_quality: bool) -> bool {
    value.kind.eq_ignore_ascii_case(JSON_API)
        && value.q > 0.0
        && value.params.iter().all(|(name, _)| {
            let key = name.to_lowercase();
            key == "ext" || key == "profile" || (allow_quality && key == "q")
        })
}

/// `negotiate`.
fn negotiate(req: &Req, nested: bool, known: bool) -> ApiResult<()> {
    let ours: Vec<MediaType> = parse_accept(req.header("accept").unwrap_or_default())
        .into_iter()
        .filter(|v| v.kind.eq_ignore_ascii_case(JSON_API))
        .collect();
    if !ours.is_empty() && !ours.iter().any(|v| json_api_media_type(v, true)) {
        return Err(not_acceptable(format!(
            "Accept must include {JSON_API} without unsupported media type parameters"
        )));
    }
    let method = req.method.as_str();
    if known && (matches!(method, "POST" | "PUT" | "PATCH") || (method == "DELETE" && nested)) {
        let types = parse_accept(req.header("content-type").unwrap_or_default());
        if !types.first().is_some_and(|t| json_api_media_type(t, false)) {
            return Err(unsupported_media_type(format!(
                "Content-Type must be {JSON_API}"
            )));
        }
    }
    Ok(())
}

/// The viewer of a request that needs a session, and its bearer session if it came in the clear.
async fn session_of(app: &App, req: &Req) -> ApiResult<(Viewer, Option<crate::bearer::Session>)> {
    let viewer = |user_id: String| Viewer {
        user_id: Some(user_id),
        anonymous: false,
        roles: vec![],
        signed: false,
    };
    if let Some(user) = &req.local {
        return Ok((viewer(user.clone()), None));
    }
    if let Some(inner) = &req.inner {
        let login = app
            .channels
            .get(&inner.sid)
            .and_then(|c| c.login)
            .ok_or_else(|| unauthorized("Session is required"))?;
        return Ok((viewer(login.user_id), None));
    }
    let session = crate::bearer::session(app, req).await?;
    Ok((viewer(session.user_id.clone()), Some(session)))
}

/// The guard in front of every resource route.
async fn guard(app: &App, req: &Req, kind: &str, nested: bool) -> ApiResult<Ctx> {
    let resource = app.registry.get(kind);
    if resource.is_some_and(|r| r.read_only)
        && !matches!(req.method.as_str(), "GET" | "HEAD" | "OPTIONS")
    {
        return Err(method_not_allowed(format!(
            "\"{kind}\" is a read-only view and cannot be written"
        )));
    }
    negotiate(req, nested, resource.is_some())?;
    let access = resource.map(|r| &r.definition.access);
    let operation = operation_of(&req.method, nested);
    let signed = access.is_some_and(|a| a.signed.iter().any(|x| x == operation));
    let open = !signed
        && ((operation == "read" && access.is_some_and(|a| a.read == "public"))
            || (operation == "create" && access.is_some_and(|a| a.create == "public")));
    let login = req
        .inner
        .as_ref()
        .and_then(|i| app.channels.get(&i.sid))
        .and_then(|c| c.login);
    if open && req.header("authorization").is_none() && login.is_none() && req.local.is_none() {
        return Ok(Ctx::from(
            req,
            Viewer {
                user_id: None,
                anonymous: true,
                roles: vec![],
                signed: false,
            },
            &app.base,
        ));
    }
    let (mut viewer, session) = session_of(app, req).await?;
    viewer.signed = match (&req.inner, &session) {
        // A request from an embedding app, in its own process, counts as signed.
        (None, None) if req.local.is_some() => true,
        (Some(inner), _) => {
            if signed && !inner.signed {
                return Err(unauthorized("This request must be signed"));
            }
            inner.signed
        }
        (None, Some(session)) => {
            let ctx = Ctx::from(req, Viewer::default(), &app.base);
            let public_path = ctx
                .url
                .strip_prefix(&req.origin)
                .unwrap_or(&ctx.url)
                .to_owned();
            crate::bearer::verify_signed_request(app, req, session, signed, &public_path).await?
        }
        (None, None) => false,
    };
    viewer.roles = roles_of(app, viewer.user_id.as_deref().unwrap_or_default()).await?;
    Ok(Ctx::from(req, viewer, &app.base))
}

fn noise_reply(body: Vec<u8>) -> Resp {
    Resp {
        status: 200,
        headers: vec![
            ("content-type".into(), NOISE_MEDIA_TYPE.into()),
            ("cache-control".into(), "no-store".into()),
        ],
        body,
    }
}

/// `POST /noise/handshake`.
fn handshake(app: &App, keys: &ServerKeys, req: &Req) -> Resp {
    if !app
        .handshakes
        .allow(&client_address(req, app.http.trusted_proxy_hops))
    {
        return json_api(
            req,
            &error_document(
                429,
                "Too Many Requests",
                "Too many handshakes; try again later",
                None,
            ),
            429,
        );
    }
    let failed = || {
        json_api(
            req,
            &error_document(400, "Bad Request", "Handshake failed", None),
            400,
        )
    };
    if req.body.len() != MESSAGE_1_LENGTH {
        return failed();
    }
    let mut bundles = vec![keys];
    if let Some((previous, transition)) = &app.rotation {
        if (now() as u64) < transition.stop_at {
            bundles.push(previous);
        }
    }
    let mut accepted = None;
    for keys in bundles {
        let Ok(prologue) = prologue(&keys.public) else {
            continue;
        };
        let Ok(mut responder) =
            Responder::new(&prologue, KeyPair::from_private(keys.x25519_private), None)
        else {
            continue;
        };
        match responder.read_message_1(&req.body) {
            Ok(payload) if payload.is_empty() => {
                accepted = Some(responder);
                break;
            }
            Ok(_) => return failed(),
            Err(_) => {}
        }
    }
    let Some(mut responder) = accepted else {
        return failed();
    };
    let sid = random::<16>();
    let Ok((reply, result)) = responder.write_message_2(&sid) else {
        return failed();
    };
    app.channels.open(sid, &result);
    noise_reply(reply)
}

/// `POST /noise`.
async fn envelope(app: &Arc<App>, req: &Req) -> Resp {
    let clear = |status: u16, detail: &str| {
        let title = match status {
            401 => "Unauthorized",
            409 => "Conflict",
            _ => "Bad Request",
        };
        json_api(req, &error_document(status, title, detail, None), status)
    };
    let Ok(envelope) = parse_envelope(&req.body) else {
        return clear(400, "Invalid envelope");
    };
    let Some(channel) = app.channels.get(&envelope.sid) else {
        return clear(401, "Unknown or ended channel");
    };
    if !app.channels.fresh(&channel.sid, envelope.n) {
        return clear(409, "Counter already used");
    }
    let request = match open(
        &channel.client_to_server,
        &channel.sid,
        envelope.n,
        &envelope.ciphertext,
    )
    .and_then(|plain| decode_request(&plain))
    {
        Ok(request) => request,
        Err(_) => return clear(400, "Invalid envelope"),
    };
    if !app.channels.accept(&channel.sid, envelope.n) {
        return clear(409, "Counter already used");
    }
    let n = envelope.n;
    let reply = |status: u16, headers: Vec<(String, String)>, body: Vec<u8>| {
        let encoded = encode_response(&SealedResponse {
            status,
            headers,
            body,
            signature: vec![],
        })
        .expect("a response encodes");
        noise_reply(
            seal(&channel.server_to_client, &channel.sid, n, &encoded).expect("a response seals"),
        )
    };
    if request.path.starts_with("/noise") {
        return reply(404, vec![], vec![]);
    }

    let content_type = request
        .headers
        .iter()
        .find(|(name, _)| name == "content-type")
        .map_or("", |(_, v)| v.as_str());
    let mut signed = false;
    let mut signature = None;
    let mut signed_message = None;
    if let Some((ok, message)) = accounts::signature_check(
        &channel,
        &request.method,
        &request.path,
        content_type,
        &request.body,
        &request.signature,
        n,
    ) {
        if !ok {
            let body = srs_schema::js::stringify(&error_document(
                401,
                "Unauthorized",
                "This request must be signed",
                None,
            ))
            .into_bytes();
            return reply(401, vec![("content-type".into(), JSON_API.into())], body);
        }
        signed = true;
        signature = Some(request.signature.clone());
        signed_message = Some(message);
    }

    let (path, query) = match request.path.split_once('?') {
        Some((p, q)) => (p.to_owned(), q.to_owned()),
        None => (request.path.clone(), String::new()),
    };
    let headers: Vec<(String, String)> = request
        .headers
        .iter()
        .filter(|(name, _)| REQUEST_HEADERS.contains(&name.as_str()))
        .map(|(n, v)| (n.clone(), v.clone()))
        .collect();
    let with_body = request.method != "GET" && request.method != "HEAD";
    let inner = Req {
        method: request.method.to_uppercase(),
        path,
        query,
        headers,
        body: if with_body {
            request.body.clone()
        } else {
            vec![]
        },
        peer: req.peer.clone(),
        origin: INNER_ORIGIN.into(),
        inner: Some(Inner {
            sid: channel.sid,
            client: client_address(req, app.http.trusted_proxy_hops),
            signed,
            signature,
            signed_message,
        }),
        local: None,
    };
    let response = handle(app, inner).await;
    let kept: Vec<(String, String)> = RESPONSE_HEADERS
        .iter()
        .filter_map(|name| {
            response
                .header(name)
                .map(|v| ((*name).to_owned(), v.to_owned()))
        })
        .collect();
    reply(response.status, kept, response.body)
}
