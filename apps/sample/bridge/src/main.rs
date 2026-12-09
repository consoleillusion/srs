//! `srs-sample-bridge <data folder> <port>`: the sample app's screens in a
//! browser. The screens' requests go to `POST /request` and `GET /types`
//! instead of the app's commands; everything else is a file from `dist`.

#[path = "../../src-tauri/src/schemas.rs"]
mod schemas;

use std::path::PathBuf;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use srs_server::device::Device;

#[derive(Clone)]
struct Bridge {
    device: Device,
    dist: PathBuf,
}

#[derive(serde::Deserialize)]
struct Request {
    method: String,
    path: String,
    body: Option<String>,
}

async fn request(State(bridge): State<Bridge>, Json(req): Json<Request>) -> impl IntoResponse {
    let answer = bridge
        .device
        .request(&req.method, &req.path, req.body.map(String::into_bytes))
        .await;
    Json(
        serde_json::json!({ "status": answer.status, "body": String::from_utf8_lossy(&answer.body) }),
    )
}

async fn types() -> impl IntoResponse {
    Json(schemas::TYPES)
}

async fn file(State(bridge): State<Bridge>, path: Option<Path<String>>) -> impl IntoResponse {
    let name = path.map(|Path(p)| p).unwrap_or_else(|| "index.html".into());
    if name.split('/').any(|part| part == ".." || part.is_empty()) {
        return (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain")],
            Vec::new(),
        );
    }
    let kind = match name.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    match tokio::fs::read(bridge.dist.join(&name)).await {
        Ok(bytes) => (StatusCode::OK, [(header::CONTENT_TYPE, kind)], bytes),
        Err(_) => (
            StatusCode::NOT_FOUND,
            [(header::CONTENT_TYPE, "text/plain")],
            Vec::new(),
        ),
    }
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, port] = args.as_slice() else {
        return Err("usage: srs-sample-bridge <data folder> <port>".into());
    };
    let device = Device::open(std::path::Path::new(folder), schemas::FILES).await?;
    let dist = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../dist");
    let app = Router::new()
        .route("/request", post(request))
        .route("/types", get(types))
        .route("/", get(file))
        .route("/{*path}", get(file))
        .with_state(Bridge { device, dist });
    let listener = tokio::net::TcpListener::bind((
        "127.0.0.1",
        port.parse::<u16>().map_err(|e| e.to_string())?,
    ))
    .await
    .map_err(|e| e.to_string())?;
    println!("listening on http://127.0.0.1:{port}");
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}
