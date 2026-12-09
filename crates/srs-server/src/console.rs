//! `console`: the browser page for using a server, as `src/console/serve.ts`.

use std::net::SocketAddr;

use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE, X_CONTENT_TYPE_OPTIONS};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;

/// The console's port unless told otherwise.
pub const CONSOLE_PORT: u16 = 5735;

const PAGE: &str = include_str!("../../../src/console/index.html");
const SCRIPT: &str = include_str!(concat!(env!("OUT_DIR"), "/console-app.js"));

fn reply(kind: &'static str, body: &'static str) -> impl IntoResponse {
    (
        [
            (CONTENT_TYPE, kind),
            (CACHE_CONTROL, "no-store"),
            (X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        body,
    )
}

/// Serve the page until stopped.
pub async fn serve(port: Option<u16>, host: Option<String>) -> Result<(), String> {
    if !cfg!(console_bundle) || SCRIPT.is_empty() {
        return Err("This srs was built without the console page. Build it with `bun run build:server`, which bundles the page first.".into());
    }
    let host = host.unwrap_or_else(|| "127.0.0.1".into());
    let port = port.unwrap_or(CONSOLE_PORT);
    let address: std::net::IpAddr = host
        .parse()
        .map_err(|_| format!("--host must be an IP address, got \"{host}\""))?;
    let listener = tokio::net::TcpListener::bind(SocketAddr::new(address, port))
        .await
        .map_err(|e| format!("Cannot listen on {host}:{port}: {e}"))?;
    let shown = if host == "0.0.0.0" {
        "YOUR-ADDRESS".to_owned()
    } else {
        host.clone()
    };
    let origin = format!("http://{shown}:{port}");
    println!(
        "SRS console: {origin}\n\nThe page and the server are different origins, so start the server with:\n\n  SRS_CORS_ORIGINS={origin}\n\nThen open the page, enter the server URL and the fingerprint printed by init, and connect."
    );
    let router = Router::new()
        .route(
            "/",
            get(|| async { reply("text/html; charset=utf-8", PAGE) }),
        )
        .route(
            "/index.html",
            get(|| async { reply("text/html; charset=utf-8", PAGE) }),
        )
        .route(
            "/app.js",
            get(|| async { reply("text/javascript; charset=utf-8", SCRIPT) }),
        )
        .fallback(|| async { (StatusCode::NOT_FOUND, "Not Found") });
    axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
        .map_err(|e| e.to_string())
}
