use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::{
    config::{Config, DatabaseConfig},
    infrastructure::postgres,
    transport::http,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Serve,
    Migrate,
}

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("unknown subcommand `{0}`; expected no arguments or `migrate`")]
    UnknownSubcommand(String),
}

impl Command {
    /// Parses the first CLI argument without clap.
    pub fn from_arg(arg: Option<&str>) -> Result<Self, CliError> {
        match arg {
            None => Ok(Self::Serve),
            Some("migrate") => Ok(Self::Migrate),
            Some(other) => Err(CliError::UnknownSubcommand(other.to_owned())),
        }
    }
}

pub async fn dispatch(arg: Option<&str>) -> anyhow::Result<()> {
    match Command::from_arg(arg)? {
        Command::Serve => run().await,
        Command::Migrate => migrate().await,
    }
}

pub async fn migrate() -> anyhow::Result<()> {
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    let _ = tracing_subscriber::fmt().json().try_init();
    let pool = postgres::connect_pool(&db_config).await?;
    let result = postgres::run_migrations(&pool).await;
    pool.close().await;
    result?;
    Ok(())
}

pub async fn run() -> anyhow::Result<()> {
    let config = Config::from_env(|name| std::env::var(name).ok())?;
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    tracing_subscriber::fmt().json().init();
    let pool = postgres::connect_pool(&db_config).await?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    let token = CancellationToken::new();
    let server = http::serve(
        listener,
        axum::Router::new().route("/healthz", axum::routing::get(|| async { "ok" })),
        token.clone(),
    );
    tokio::pin!(server);
    let serve_result = tokio::select! {
        result = &mut server => result,
        _ = interrupt.recv() => {
            token.cancel();
            server.await
        }
        _ = terminate.recv() => {
            token.cancel();
            server.await
        }
    };
    pool.close().await;
    serve_result?;
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{CliError, Command};

    #[test]
    fn parses_cli_subcommand() {
        assert_eq!(Command::from_arg(None).unwrap(), Command::Serve);
        assert_eq!(
            Command::from_arg(Some("migrate")).unwrap(),
            Command::Migrate
        );
        assert!(matches!(
            Command::from_arg(Some("unknown")),
            Err(CliError::UnknownSubcommand(ref s)) if s == "unknown"
        ));
    }
}
