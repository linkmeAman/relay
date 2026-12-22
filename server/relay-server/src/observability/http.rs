//! Internal `/metrics` HTTP listener isolated from `RELAY_BIND_ADDR` (`OPS-017`, `ADR-028`).

use std::{net::SocketAddr, sync::Arc};

use axum::{
    Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use prometheus_client::encoding::prometheus_text;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use super::ServerMetrics;

/// OpenMetrics 1.0 text exposition media type (`ADR-028` §3).
pub const OPENMETRICS_CONTENT_TYPE: &str =
    "application/openmetrics-text; version=1.0.0; charset=utf-8";
/// Prometheus 0.0.4 text exposition media type (`ADR-028` §3).
pub const PROMETHEUS_TEXT_CONTENT_TYPE: &str = prometheus_text::CONTENT_TYPE;

/// Builds the internal `/metrics` router. Never merge this onto the public API router.
pub fn router(metrics: Arc<ServerMetrics>) -> Router {
    Router::new()
        .route(
            "/metrics",
            get(get_metrics).head(|| async { StatusCode::METHOD_NOT_ALLOWED }),
        )
        .with_state(metrics)
}

/// Binds the dedicated internal metrics listener.
pub async fn bind(addr: SocketAddr) -> std::io::Result<TcpListener> {
    TcpListener::bind(addr).await
}

/// Serves `/metrics` on `listener` until `token` cancels, then drains cleanly (`BE-031`, `BE-034`).
pub async fn serve(
    listener: TcpListener,
    metrics: Arc<ServerMetrics>,
    token: CancellationToken,
) -> std::io::Result<()> {
    axum::serve(listener, router(metrics))
        .with_graceful_shutdown(token.cancelled_owned())
        .await
}

async fn get_metrics(State(metrics): State<Arc<ServerMetrics>>, headers: HeaderMap) -> Response {
    let (content_type, encoded) = if prefers_prometheus_text(&headers) {
        (
            PROMETHEUS_TEXT_CONTENT_TYPE,
            metrics.encode_prometheus_text(),
        )
    } else {
        (OPENMETRICS_CONTENT_TYPE, metrics.encode_openmetrics())
    };
    match encoded {
        Ok(body) => (
            StatusCode::OK,
            [
                (header::CONTENT_TYPE, content_type),
                (header::VARY, "Accept"),
            ],
            body,
        )
            .into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

fn prefers_prometheus_text(headers: &HeaderMap) -> bool {
    let mut openmetrics_q: Option<f32> = None;
    let mut text_plain_q: Option<f32> = None;

    for raw in headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|v| v.to_str().ok())
    {
        for range in raw.split(',') {
            let mut parts = range.split(';').map(str::trim);
            let Some(media_type) = parts.next() else {
                continue;
            };
            let q = parts
                .find_map(|param| {
                    let (k, v) = param.split_once('=')?;
                    if k.trim().eq_ignore_ascii_case("q") {
                        v.trim().parse::<f32>().ok()
                    } else {
                        None
                    }
                })
                .filter(|q| q.is_finite() && (0.0..=1.0).contains(q))
                .unwrap_or(1.0);

            if media_type.eq_ignore_ascii_case("application/openmetrics-text") {
                openmetrics_q = Some(openmetrics_q.map_or(q, |prev| prev.max(q)));
            } else if media_type.eq_ignore_ascii_case("text/plain") {
                text_plain_q = Some(text_plain_q.map_or(q, |prev| prev.max(q)));
            }
        }
    }

    match (text_plain_q, openmetrics_q) {
        (Some(t), Some(o)) => t > 0.0 && t > o,
        (Some(t), None) => t > 0.0,
        _ => false,
    }
}
