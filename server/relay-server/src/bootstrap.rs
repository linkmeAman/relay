use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc};

use pasetors::{
    keys::{AsymmetricKeyPair, Generate},
    paserk::FormatAsPaserk,
    version4::V4,
};
use rand::{TryRng, rngs::SysRng};
use time::OffsetDateTime;
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

use crate::{
    config::{AuthConfig, Config, DatabaseConfig},
    infrastructure::{
        email::smtp::SmtpEmailSender,
        outbox::{
            InProcessWakeBus,
            publisher::{AtomicOutboxMetrics, NoopPushPublisher, OutboxPublisher},
        },
        postgres::{self, ports::PgAuthPorts},
    },
    modules::auth::{AuthService, EmailCodePruner, PasswordHasherPool, TokenKeyring},
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, WsState, kicker::RegistryKicker},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Serve,
    Migrate,
    Keygen,
}

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error("unknown subcommand `{0}`; expected no arguments, `migrate`, or `keygen <path>`")]
    UnknownSubcommand(String),
    #[error("keygen requires a path")]
    MissingKeyPath,
}

impl Command {
    /// Parses the first CLI argument without clap.
    pub fn from_arg(arg: Option<&str>) -> Result<Self, CliError> {
        match arg {
            None => Ok(Self::Serve),
            Some("migrate") => Ok(Self::Migrate),
            Some("keygen") => Ok(Self::Keygen),
            Some(other) => Err(CliError::UnknownSubcommand(other.to_owned())),
        }
    }
}

pub async fn dispatch(arg: Option<&str>, path: Option<&str>) -> anyhow::Result<()> {
    match Command::from_arg(arg)? {
        Command::Serve => run().await,
        Command::Migrate => migrate().await,
        Command::Keygen => keygen(Path::new(path.ok_or(CliError::MissingKeyPath)?)),
    }
}

fn keygen(path: &Path) -> anyhow::Result<()> {
    let pair = AsymmetricKeyPair::<V4>::generate()
        .map_err(|_| anyhow::anyhow!("key generation failed"))?;
    let mut secret = String::new();
    pair.secret.fmt(&mut secret)?;
    let mut random = [0_u8; 4];
    SysRng
        .try_fill_bytes(&mut random)
        .map_err(|_| anyhow::anyhow!("key generation failed"))?;
    let now = OffsetDateTime::now_utc();
    let kid = format!(
        "k-{:04}{:02}{:02}-{:02x}{:02x}{:02x}{:02x}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        random[0],
        random[1],
        random[2],
        random[3]
    );
    let contents = serde_json::to_vec(
        &serde_json::json!({"active_kid": kid, "keys": [{"kid": kid, "secret": secret}]}),
    )?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    if let Err(error) = file.write_all(&contents) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(error.into());
    }
    println!("{} {}", path.display(), kid);
    Ok(())
}

pub async fn migrate() -> anyhow::Result<()> {
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    crate::telemetry::init_tracing();
    let pool = postgres::connect_pool(&db_config).await?;
    let result = postgres::run_migrations(&pool).await;
    pool.close().await;
    result?;
    Ok(())
}

pub async fn run() -> anyhow::Result<()> {
    let config = Config::from_env(|name| std::env::var(name).ok())?;
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    let auth_config = AuthConfig::from_env(|name| std::env::var(name).ok())?;
    let email = SmtpEmailSender::from_url(&auth_config.smtp_url, &auth_config.smtp_from)?;
    let keys = TokenKeyring::from_file(&auth_config.token_keys_file)?;
    crate::telemetry::init_tracing();
    let pool = postgres::connect_pool(&db_config).await?;
    let registry = ConnectionRegistry::default();
    let ports = PgAuthPorts::new(pool.clone(), email, RegistryKicker::new(registry.clone()));
    let auth = AuthService::new(
        ports,
        PasswordHasherPool::new(PasswordHasherPool::default_permits()),
        keys,
        auth_config.public_base_url,
    );
    let auth = Arc::new(auth);
    let state = AppState { auth: auth.clone() };
    let uow = postgres::PgUnitOfWork::new(pool.clone());
    let conversations = Arc::new(crate::modules::conversations::ConversationHttpService::new(
        crate::modules::conversations::ConversationsService::new(
            uow.clone(),
            postgres::conversations::PgConversationRepository,
            relay_domain::UuidV7Generator,
        ),
        crate::modules::users::UserService::new(postgres::users::PgUserRepository::new(
            pool.clone(),
        )),
        crate::modules::sync::SyncService::new(uow.clone(), postgres::sync::PgSyncRepository),
        postgres::outbox::PgOutboxWriter,
        postgres::messaging::PgMessageRepository,
    ));
    let messaging = Arc::new(crate::modules::messaging::MessagingService::new(
        postgres::ports::PgMessagingPorts::new(pool.clone()),
    ));
    let sync = Arc::new(crate::modules::sync::SyncService::new(
        uow,
        postgres::sync::PgSyncRepository,
    ));
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let listener = tokio::net::TcpListener::bind(config.bind_addr).await?;
    tracing::info!(bind_addr = %config.bind_addr, "server starting");
    let token = CancellationToken::new();
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let publisher = OutboxPublisher::new(
        postgres::outbox::PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    let publisher_task = tokio::spawn(publisher.run(token.clone()));
    let code_pruner = EmailCodePruner::new(
        postgres::email_codes::PgEmailCodeRepository::new(pool.clone()),
        relay_domain::SystemClock,
    );
    let pruner_task = tokio::spawn(code_pruner.run(token.clone()));
    let ws_state = WsState::new(
        messaging,
        sync,
        Arc::clone(&wake_bus),
        registry,
        token.clone(),
    );
    let server = http::serve(
        listener,
        http::router_with_chat(state, conversations, ws_state.clone())
            .merge(http::readiness_router(pool.clone())),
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
    token.cancel();
    ws_state.shutdown().await;
    auth.shutdown_email().await;
    shutdown_task(publisher_task).await;
    shutdown_task(pruner_task).await;
    pool.close().await;
    serve_result?;
    Ok(())
}

async fn shutdown_task(mut task: tokio::task::JoinHandle<()>) {
    if tokio::time::timeout(std::time::Duration::from_secs(5), &mut task)
        .await
        .is_err()
    {
        task.abort();
        let _ = task.await;
    }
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
