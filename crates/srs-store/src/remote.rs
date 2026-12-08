//! A remote Turso database over Turso's HTTP protocol (`/v3/pipeline`), one
//! stream per connection as `@tursodatabase/serverless` keeps it: the baton
//! the server returns carries the stream, so a transaction stays on it.

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use serde_json::{json, Value as Json};
use tokio::sync::Mutex;
use turso::Value;

use crate::{Outcome, Result, StoreError};

/// The stream a connection is on, and whether it has been closed.
struct Stream {
    baton: Option<String>,
    closed: bool,
}

/// A connection to a remote Turso database.
pub struct Remote {
    url: String,
    token: Option<String>,
    client: reqwest::Client,
    stream: Mutex<Stream>,
}

/// `libsql://` and `turso://` become `https://`, without a trailing slash.
pub fn base_url(url: &str) -> String {
    let url = url
        .strip_prefix("libsql://")
        .or_else(|| url.strip_prefix("turso://"))
        .map(|rest| format!("https://{rest}"))
        .unwrap_or_else(|| url.to_owned());
    url.trim_end_matches('/').to_owned()
}

fn encode(value: &Value) -> Json {
    match value {
        Value::Null => json!({"type": "null"}),
        Value::Integer(i) => json!({"type": "integer", "value": i.to_string()}),
        Value::Real(f) => json!({"type": "float", "value": f}),
        Value::Text(s) => json!({"type": "text", "value": s}),
        Value::Blob(b) => json!({"type": "blob", "base64": STANDARD.encode(b)}),
    }
}

fn decode(value: &Json) -> Value {
    match value["type"].as_str() {
        Some("integer") => value["value"]
            .as_str()
            .and_then(|x| x.parse().ok())
            .map(Value::Integer)
            .unwrap_or(Value::Null),
        Some("float") => value["value"]
            .as_f64()
            .map(Value::Real)
            .unwrap_or(Value::Null),
        Some("text") => Value::Text(value["value"].as_str().unwrap_or_default().to_owned()),
        Some("blob") => {
            let mut text = value["base64"].as_str().unwrap_or_default().to_owned();
            while !text.len().is_multiple_of(4) {
                text.push('=');
            }
            Value::Blob(STANDARD.decode(text).unwrap_or_default())
        }
        _ => Value::Null,
    }
}

fn lost(error: impl std::fmt::Display) -> StoreError {
    StoreError {
        message: format!("fetch failed: {error}"),
        connection_lost: true,
    }
}

impl Remote {
    /// A connection; nothing is sent until the first statement.
    pub fn new(url: &str, token: Option<String>) -> Self {
        Self {
            url: base_url(url),
            token,
            client: reqwest::Client::new(),
            stream: Mutex::new(Stream {
                baton: None,
                closed: false,
            }),
        }
    }

    async fn pipeline(&self, requests: Vec<Json>) -> Result<Vec<Json>> {
        let mut stream = self.stream.lock().await;
        if stream.closed {
            return Err(StoreError::new("The database connection is not open"));
        }
        let mut request = self
            .client
            .post(format!("{}/v3/pipeline", self.url))
            .json(&json!({
                "baton": stream.baton,
                "requests": requests,
            }));
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.map_err(lost)?;
        let status = response.status();
        if !status.is_success() {
            return Err(StoreError::new(format!(
                "HTTP error! status: {}",
                status.as_u16()
            )));
        }
        let body: Json = response.json().await.map_err(lost)?;
        stream.baton = body["baton"].as_str().map(str::to_owned);
        Ok(body["results"].as_array().cloned().unwrap_or_default())
    }

    fn result_of(result: &Json) -> Result<&Json> {
        match result["type"].as_str() {
            Some("ok") => Ok(&result["response"]),
            _ => Err(StoreError::new(
                result["error"]["message"]
                    .as_str()
                    .unwrap_or("The database refused the request")
                    .to_owned(),
            )),
        }
    }

    /// Run SQL that may hold several statements, returning nothing.
    pub async fn exec(&self, sql: &str) -> Result<()> {
        let results = self
            .pipeline(vec![json!({"type": "sequence", "sql": sql})])
            .await?;
        Self::result_of(results.first().unwrap_or(&Json::Null)).map(|_| ())
    }

    /// Run one statement with positional parameters, reading every row it gives.
    pub async fn query(&self, sql: &str, params: Vec<Value>) -> Result<Outcome> {
        let step = json!({"stmt": {"sql": sql, "args": params.iter().map(encode).collect::<Vec<_>>(), "named_args": [], "want_rows": true}});
        let results = self
            .pipeline(vec![json!({"type": "batch", "batch": {"steps": [step]}})])
            .await?;
        let response = Self::result_of(results.first().unwrap_or(&Json::Null))?;
        let batch = &response["result"];
        if let Some(error) = batch["step_errors"].get(0).filter(|x| !x.is_null()) {
            return Err(StoreError::new(
                error["message"]
                    .as_str()
                    .unwrap_or("The statement failed")
                    .to_owned(),
            ));
        }
        let result = &batch["step_results"][0];
        let columns = result["cols"]
            .as_array()
            .map(|cols| {
                cols.iter()
                    .map(|c| c["name"].as_str().unwrap_or_default().to_owned())
                    .collect()
            })
            .unwrap_or_default();
        let rows = result["rows"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| {
                        row.as_array()
                            .map(|r| r.iter().map(decode).collect())
                            .unwrap_or_default()
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Outcome {
            columns,
            rows,
            changes: result["affected_row_count"].as_u64().unwrap_or(0),
            last_insert_rowid: result["last_insert_rowid"]
                .as_str()
                .and_then(|x| x.parse().ok())
                .or_else(|| result["last_insert_rowid"].as_i64())
                .unwrap_or(0),
        })
    }

    /// Close the stream; later calls fail.
    pub async fn close(&self) -> Result<()> {
        let has_stream = self.stream.lock().await.baton.is_some();
        if has_stream {
            let _ = self.pipeline(vec![json!({"type": "close"})]).await;
        }
        let mut stream = self.stream.lock().await;
        stream.closed = true;
        stream.baton = None;
        Ok(())
    }
}
