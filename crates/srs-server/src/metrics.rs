//! Prometheus metrics, as `src/server/metrics.ts`.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::http::header::CONTENT_TYPE;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;

/// The histogram's bucket bounds, in seconds.
pub const DURATION_BUCKETS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

#[derive(Default)]
struct Timing {
    buckets: [u64; 11],
    sum: f64,
    count: u64,
}

#[derive(Default)]
struct State {
    requests: BTreeMap<String, u64>,
    durations: BTreeMap<String, Timing>,
    success: u64,
    failure: u64,
    last_backup: Option<i64>,
}

/// The counters a server keeps.
#[derive(Default)]
pub struct Metrics {
    state: Mutex<State>,
}

fn label(value: &str) -> String {
    format!(
        "\"{}\"",
        value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
    )
}

fn number(value: f64) -> String {
    serde_json::Number::from_f64(value)
        .map_or_else(|| "0".into(), |n| srs_schema::js::number_string(&n))
}

impl Metrics {
    /// Count a request.
    pub fn request(&self, method: &str, route: &str, status: u16, seconds: f64) {
        let mut state = self.state.lock().unwrap();
        let key = format!(
            "method={},route={},status={}",
            label(method),
            label(route),
            label(&status.to_string())
        );
        *state.requests.entry(key).or_default() += 1;
        let timing = state
            .durations
            .entry(format!("method={},route={}", label(method), label(route)))
            .or_default();
        for (i, bound) in DURATION_BUCKETS.iter().enumerate() {
            if seconds <= *bound {
                timing.buckets[i] += 1;
            }
        }
        timing.sum += seconds;
        timing.count += 1;
    }

    /// Count a login.
    pub fn login(&self, ok: bool) {
        let mut state = self.state.lock().unwrap();
        if ok {
            state.success += 1;
        } else {
            state.failure += 1;
        }
    }

    /// Record a backup.
    pub fn backup(&self, at: i64) {
        self.state.lock().unwrap().last_backup = Some(at);
    }

    /// The Prometheus text format.
    pub fn render(&self, now: i64) -> String {
        let state = self.state.lock().unwrap();
        let mut lines = vec![
            "# HELP srs_http_requests_total Requests handled, by method, route pattern and status."
                .to_owned(),
            "# TYPE srs_http_requests_total counter".to_owned(),
        ];
        for (key, value) in &state.requests {
            lines.push(format!("srs_http_requests_total{{{key}}} {value}"));
        }
        lines.push("# HELP srs_http_request_duration_seconds Time to handle a request.".into());
        lines.push("# TYPE srs_http_request_duration_seconds histogram".into());
        let mut keys: Vec<&String> = state.durations.keys().collect();
        keys.sort_by(|a, b| srs_schema::js::locale_compare(a, b));
        for key in keys {
            let entry = &state.durations[key];
            for (i, bound) in DURATION_BUCKETS.iter().enumerate() {
                lines.push(format!(
                    "srs_http_request_duration_seconds_bucket{{{key},le=\"{}\"}} {}",
                    number(*bound),
                    entry.buckets[i]
                ));
            }
            lines.push(format!(
                "srs_http_request_duration_seconds_bucket{{{key},le=\"+Inf\"}} {}",
                entry.count
            ));
            lines.push(format!(
                "srs_http_request_duration_seconds_sum{{{key}}} {}",
                number(entry.sum)
            ));
            lines.push(format!(
                "srs_http_request_duration_seconds_count{{{key}}} {}",
                entry.count
            ));
        }
        lines.push("# HELP srs_logins_total Login attempts, by outcome.".into());
        lines.push("# TYPE srs_logins_total counter".into());
        lines.push(format!(
            "srs_logins_total{{outcome=\"success\"}} {}",
            state.success
        ));
        lines.push(format!(
            "srs_logins_total{{outcome=\"failure\"}} {}",
            state.failure
        ));
        if let Some(at) = state.last_backup {
            lines.push(
                "# HELP srs_backup_age_seconds Seconds since the last successful backup.".into(),
            );
            lines.push("# TYPE srs_backup_age_seconds gauge".into());
            lines.push(format!(
                "srs_backup_age_seconds {}",
                number(((now - at) as f64 / 1000.0).max(0.0))
            ));
        }
        lines.join("\n") + "\n"
    }
}

/// Serve `/metrics` on 127.0.0.1.
pub async fn serve(
    metrics: Arc<Metrics>,
    port: u16,
) -> Result<tokio::task::JoinHandle<()>, String> {
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .map_err(|e| format!("Cannot listen on port {port}: {e}"))?;
    let router = Router::new().route(
        "/metrics",
        get(move || {
            let metrics = metrics.clone();
            async move {
                (
                    [(CONTENT_TYPE, "text/plain; version=0.0.4")],
                    metrics.render(crate::util::now()),
                )
                    .into_response()
            }
        }),
    );
    Ok(tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_counters() {
        let metrics = Metrics::default();
        metrics.request("GET", "/:type", 200, 0.02);
        metrics.login(true);
        let text = metrics.render(0);
        assert!(text
            .contains("srs_http_requests_total{method=\"GET\",route=\"/:type\",status=\"200\"} 1"));
        assert!(text.contains("srs_http_request_duration_seconds_bucket{method=\"GET\",route=\"/:type\",le=\"0.025\"} 1"));
        assert!(text.contains("srs_http_request_duration_seconds_bucket{method=\"GET\",route=\"/:type\",le=\"0.01\"} 0"));
        assert!(text.contains("srs_logins_total{outcome=\"success\"} 1"));
        assert!(!text.contains("srs_backup_age_seconds"));
    }
}
