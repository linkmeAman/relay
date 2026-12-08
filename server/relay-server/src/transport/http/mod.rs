pub mod error;
pub mod extract;

use axum::{Router, routing::get};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

pub async fn serve(listener: TcpListener, token: CancellationToken) -> std::io::Result<()> {
    let router = Router::new().route("/healthz", get(|| async { "ok" }));
    axum::serve(listener, router)
        .with_graceful_shutdown(token.cancelled_owned())
        .await
}
