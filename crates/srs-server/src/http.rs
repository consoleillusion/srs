//! Requests and responses as the server's routes see them, and the layers
//! every request passes through, as `src/server/http.ts` and
//! `src/server/app/document.ts`.

use std::collections::HashMap;
use std::sync::Mutex;

use serde_json::{json, Value};

use crate::error::ApiError;
use crate::util::now;

/// The JSON:API media type.
pub const JSON_API: &str = "application/vnd.api+json";

/// What the server says about a request that came through a channel.
#[derive(Clone)]
pub struct Inner {
    /// The channel id.
    pub sid: [u8; 16],
    /// The client address of the outer request.
    pub client: String,
    /// Whether the request carried a valid signature.
    pub signed: bool,
    pub signature: Option<Vec<u8>>,
    pub signed_message: Option<Vec<u8>>,
}

/// A request.
#[derive(Clone)]
pub struct Req {
    /// Upper-case method.
    pub method: String,
    /// The path, without the query.
    pub path: String,
    /// The raw query, without `?`.
    pub query: String,
    /// Header names (lower case) and values.
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The socket address of the peer.
    pub peer: String,
    /// `scheme://host` the request was made to.
    pub origin: String,
    /// Set for a request that came out of a channel envelope.
    pub inner: Option<Inner>,
    /// Set for a request an embedding app makes in process: the user it is made as.
    pub local: Option<String>,
}

impl Req {
    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    /// The query's parameters, decoded, in order.
    pub fn query_pairs(&self) -> Vec<(String, String)> {
        srs_query::conformance::search_params(&self.query)
    }

    /// The first value of a query parameter.
    pub fn query_param(&self, name: &str) -> Option<String> {
        self.query_pairs()
            .into_iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v)
    }

    /// The body as JSON, as `readJson`.
    pub fn json(&self) -> Result<Value, ApiError> {
        serde_json::from_slice(&self.body)
            .map_err(|_| crate::error::bad_request("Request body must be valid JSON"))
    }
}

/// A response.
#[derive(Debug, Clone)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    /// An empty response.
    pub fn empty(status: u16) -> Self {
        Self {
            status,
            headers: vec![],
            body: vec![],
        }
    }

    /// `c.json(value, status)`.
    pub fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: srs_schema::js::stringify(value).into_bytes(),
        }
    }

    /// Add a header.
    pub fn with(mut self, name: &str, value: impl Into<String>) -> Self {
        self.set(name, value);
        self
    }

    /// Set a header, replacing any value it had.
    pub fn set(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        match self.headers.iter_mut().find(|(n, _)| n == name) {
            Some(entry) => entry.1 = value,
            None => self.headers.push((name.to_owned(), value)),
        }
    }

    /// A header's value.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }
}

/// `jsonApi(c, document, status)`: no body for HEAD.
pub fn json_api(req: &Req, document: &Value, status: u16) -> Resp {
    Resp {
        status,
        headers: vec![("content-type".into(), JSON_API.into())],
        body: if req.method == "HEAD" {
            vec![]
        } else {
            srs_schema::js::stringify(document).into_bytes()
        },
    }
}

/// `errorDocument`.
pub fn error_document(status: u16, title: &str, detail: &str, parameter: Option<&str>) -> Value {
    let mut error = json!({ "status": status.to_string(), "title": title, "detail": detail });
    if let Some(parameter) = parameter {
        error["source"] = json!({ "parameter": parameter });
    }
    json!({ "errors": [error], "jsonapi": { "version": "1.0" } })
}

/// An error as a response.
pub fn error_response(req: &Req, error: &ApiError) -> Resp {
    json_api(
        req,
        &error_document(
            error.status,
            error.title,
            &error.detail,
            error.parameter.as_deref(),
        ),
        error.status,
    )
}

/// The settings `httpOptionsFromEnv` reads.
#[derive(Debug, Clone)]
pub struct HttpOptions {
    pub max_body_bytes: usize,
    pub cors_origins: Vec<String>,
    pub trusted_proxy_hops: usize,
    pub rate_limit_per_minute: u64,
    pub log: bool,
}

/// The default body limit.
pub const DEFAULT_MAX_BODY_BYTES: usize = 1024 * 1024;

impl HttpOptions {
    /// Read the settings from the environment.
    pub fn from_env() -> Result<Self, String> {
        let integer = |name: &str, fallback: u64| -> Result<u64, String> {
            match std::env::var(name) {
                Ok(raw) if !raw.is_empty() => {
                    if !raw.bytes().all(|b| b.is_ascii_digit()) {
                        return Err(format!(
                            "{name} must be a non-negative integer, got \"{raw}\""
                        ));
                    }
                    raw.parse().map_err(|_| {
                        format!("{name} must be a non-negative integer, got \"{raw}\"")
                    })
                }
                _ => Ok(fallback),
            }
        };
        Ok(Self {
            max_body_bytes: integer("SRS_MAX_BODY_BYTES", DEFAULT_MAX_BODY_BYTES as u64)? as usize,
            cors_origins: std::env::var("SRS_CORS_ORIGINS")
                .unwrap_or_default()
                .split(',')
                .map(|x| x.trim().to_owned())
                .filter(|x| !x.is_empty())
                .collect(),
            trusted_proxy_hops: integer("SRS_TRUSTED_PROXY_HOPS", 0)? as usize,
            rate_limit_per_minute: integer("SRS_RATE_LIMIT_PER_MINUTE", 600)?,
            log: std::env::var("SRS_LOG").map_or(true, |x| x != "false"),
        })
    }
}

/// `clientAddress`: the channel's outer client, or the peer, or the
/// forwarded address `hops` proxies back.
pub fn client_address(req: &Req, hops: usize) -> String {
    if let Some(inner) = &req.inner {
        return inner.client.clone();
    }
    if req.local.is_some() {
        return "local".into();
    }
    if hops == 0 {
        return req.peer.clone();
    }
    let forwarded: Vec<&str> = req
        .header("x-forwarded-for")
        .unwrap_or("")
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .collect();
    forwarded
        .len()
        .checked_sub(hops)
        .and_then(|i| forwarded.get(i))
        .map_or_else(|| req.peer.clone(), |x| (*x).to_owned())
}

/// A fixed window per key, as `createWindowLimiter` and the rate limiter.
pub struct WindowLimiter {
    per_minute: u64,
    windows: Mutex<HashMap<String, (u64, i64)>>,
}

impl WindowLimiter {
    pub fn new(per_minute: u64) -> Self {
        Self {
            per_minute,
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// Count a request; the count so far and when the window resets.
    pub fn hit(&self, key: &str, limit_tracked: usize) -> (u64, i64) {
        let now = now();
        let mut windows = self.windows.lock().unwrap();
        if windows.len() >= limit_tracked {
            windows.retain(|_, (_, reset)| *reset > now);
        }
        let entry = windows.entry(key.to_owned()).or_insert((0, now + 60_000));
        if entry.1 <= now {
            *entry = (0, now + 60_000);
        }
        entry.0 += 1;
        *entry
    }

    /// Whether a request is within the limit.
    pub fn allow(&self, key: &str) -> bool {
        self.hit(key, 50_000).0 <= self.per_minute
    }

    pub fn per_minute(&self) -> u64 {
        self.per_minute
    }
}

/// The headers Hono's `secureHeaders()` adds by default.
pub const SECURE_HEADERS: [(&str, &str); 11] = [
    ("cross-origin-resource-policy", "same-origin"),
    ("cross-origin-opener-policy", "same-origin"),
    ("origin-agent-cluster", "?1"),
    ("referrer-policy", "no-referrer"),
    (
        "strict-transport-security",
        "max-age=15552000; includeSubDomains",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-dns-prefetch-control", "off"),
    ("x-download-options", "noopen"),
    ("x-frame-options", "SAMEORIGIN"),
    ("x-permitted-cross-domain-policies", "none"),
    ("x-xss-protection", "0"),
];
