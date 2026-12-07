use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::{config::Config, transport::http};

pub async fn run() -> anyhow::Result<()> {
    let config = Config::from_env(|name| std::env::var(name).ok())?;
    tracing_subscriber::fmt().json().init();
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    let token = CancellationToken::new();
    let server = http::serve(listener, token.clone());
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => result?,
        _ = interrupt.recv() => {
            token.cancel();
            server.await?;
        }
        _ = terminate.recv() => {
            token.cancel();
            server.await?;
        }
    }
    Ok(())
}
