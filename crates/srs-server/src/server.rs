//! The HTTP listener: every request becomes a [`Req`] for [`crate::app::handle`].

use std::net::SocketAddr;
use std::sync::Arc;

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{HeaderName, HeaderValue, StatusCode};
use axum::response::Response;
use axum::Router;

use crate::app::{handle, App};
use crate::http::{error_document, json_api, Req};

async fn answer(
    State(app): State<Arc<App>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    request: Request,
) -> Response {
    let (parts, body) = request.into_parts();
    let host = parts
        .headers
        .get("host")
        .and_then(|x| x.to_str().ok())
        .unwrap_or("localhost")
        .to_owned();
    let headers: Vec<(String, String)> = parts
        .headers
        .iter()
        .filter_map(|(name, value)| {
            value
                .to_str()
                .ok()
                .map(|v| (name.as_str().to_lowercase(), v.to_owned()))
        })
        .collect();
    let limit = app.http.max_body_bytes;
    let mut req = Req {
        method: parts.method.as_str().to_uppercase(),
        path: parts.uri.path().to_owned(),
        query: parts.uri.query().unwrap_or_default().to_owned(),
        headers,
        body: vec![],
        peer: peer.ip().to_string(),
        origin: format!("http://{host}"),
        inner: None,
        local: None,
    };
    match to_bytes(body, limit.saturating_add(1)).await {
        Ok(bytes) if bytes.len() <= limit => req.body = bytes.to_vec(),
        _ => {
            let resp = json_api(
                &req,
                &error_document(413, "Payload Too Large", "Request body is too large", None),
                413,
            );
            return convert(resp, req.method == "HEAD");
        }
    }
    let head = req.method == "HEAD";
    convert(handle(&app, req).await, head)
}

fn convert(resp: crate::http::Resp, head: bool) -> Response {
    let mut response = Response::new(if head {
        Body::empty()
    } else {
        Body::from(resp.body)
    });
    *response.status_mut() =
        StatusCode::from_u16(resp.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in resp.headers {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(&value),
        ) {
            response.headers_mut().append(name, value);
        }
    }
    response
}

/// Serve until SIGINT or SIGTERM.
pub async fn run(app: Arc<App>, port: u16) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port))
        .await
        .map_err(|e| format!("Cannot listen on port {port}: {e}"))?;
    let port = listener.local_addr().map(|a| a.port()).unwrap_or(port);
    println!("Server listening on http://localhost:{port}");
    let router = Router::new().fallback(answer).with_state(app.clone());
    let shutdown = async {
        let interrupt = tokio::signal::ctrl_c();
        #[cfg(unix)]
        {
            let mut terminate =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                    .expect("a signal handler");
            tokio::select! {
                _ = interrupt => {}
                _ = terminate.recv() => {}
            }
        }
        #[cfg(not(unix))]
        {
            let _ = interrupt.await;
        }
    };
    axum::serve(
        listener,
        router.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown)
    .await
    .map_err(|e| e.to_string())?;
    app.db.close().await;
    Ok(())
}
