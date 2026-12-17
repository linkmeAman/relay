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
    let accept_token = CancellationToken::new();
    let ws_drain_token = CancellationToken::new();
    let background_token = CancellationToken::new();
    let readiness = http::ReadinessState::new(pool.clone());
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let publisher = OutboxPublisher::new(
        postgres::outbox::PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        NoopPushPublisher,
        Arc::new(AtomicOutboxMetrics::default()),
    );
    let publisher_task = tokio::spawn(publisher.run(background_token.clone()));
    let code_pruner = EmailCodePruner::new(
        postgres::email_codes::PgEmailCodeRepository::new(pool.clone()),
        relay_domain::SystemClock,
    );
    let pruner_task = tokio::spawn(code_pruner.run(background_token.clone()));
    let ws_state = WsState::new(
        messaging,
        sync,
        Arc::clone(&wake_bus),
        registry,
        ws_drain_token,
    );
    let serve_result = serve_with_ordered_drain(
        listener,
        http::router_with_chat(state, conversations, ws_state.clone())
            .merge(http::readiness_router_with_state(readiness.clone())),
        readiness,
        accept_token,
        ws_state,
        async {
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
        },
        || std::future::ready(()),
    )
    .await;
    auth.shutdown_email().await;
    background_token.cancel();
    shutdown_task(publisher_task).await;
    shutdown_task(pruner_task).await;
    pool.close().await;
    serve_result?;
    Ok(())
}

/// Runs the HTTP/WebSocket server until `shutdown` resolves, then executes ordered drain
/// (`OPS-018`, `BE-034`):
/// 1. Mark `/readyz` not-ready (`503`) while acceptance stays open.
/// 2. Run `before_stop_accept` (no-op in production; synchronization hook in tests).
/// 3. Cancel acceptance (`accept_token`).
/// 4. Join in-flight HTTP shutdown and the `4010` WebSocket drain without cancelling either.
pub async fn serve_with_ordered_drain<M, S, W, F, H, Fut>(
    listener: tokio::net::TcpListener,
    router: axum::Router,
    readiness: http::ReadinessState,
    accept_token: CancellationToken,
    ws_state: WsState<M, S, W>,
    shutdown: F,
    before_stop_accept: H,
) -> std::io::Result<()>
where
    M: crate::transport::ws::MessageSender,
    S: crate::transport::ws::EventSyncer,
    W: crate::infrastructure::outbox::WakeBus + 'static,
    F: std::future::Future<Output = ()>,
    H: FnOnce() -> Fut,
    Fut: std::future::Future<Output = ()>,
{
    finish_ordered_drain(
        http::serve(listener, router, accept_token.clone()),
        readiness,
        accept_token,
        shutdown,
        async || before_stop_accept().await,
        ws_state.shutdown(),
    )
    .await
}

/// Keeps the server and socket drain owned until both finish, including server errors.
pub(crate) async fn finish_ordered_drain(
    server: impl std::future::Future<Output = std::io::Result<()>>,
    readiness: http::ReadinessState,
    accept_token: CancellationToken,
    shutdown: impl std::future::Future<Output = ()>,
    before_stop_accept: impl AsyncFnOnce(),
    drain: impl std::future::Future<Output = ()>,
) -> std::io::Result<()> {
    let stop_accept = async {
        shutdown.await;
        readiness.set_ready(false);
        before_stop_accept().await;
        accept_token.cancel();
    };
    tokio::pin!(server);
    let result = tokio::select! {
        result = &mut server => Some(result),
        () = stop_accept => None,
    };
    readiness.set_ready(false);
    accept_token.cancel();
    let (result, ()) = tokio::join!(
        async {
            match result {
                Some(result) => result,
                None => server.await,
            }
        },
        drain,
    );
    result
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

    #[tokio::test]
    async fn ordered_drain_marks_not_ready_before_cancelling_accept_and_ws_drain() {
        use std::sync::Arc;
        use tokio::sync::Notify;

        struct UnusedMessaging;
        impl crate::transport::ws::MessageSender for UnusedMessaging {
            async fn send(
                &self,
                _: relay_domain::UserId,
                _: relay_domain::DeviceId,
                _: crate::modules::messaging::SendCommand,
            ) -> Result<
                crate::modules::messaging::SendOutcome,
                crate::modules::messaging::MessagingError,
            > {
                unreachable!()
            }
        }
        struct UnusedSync;
        impl crate::transport::ws::EventSyncer for UnusedSync {
            async fn page(
                &self,
                _: relay_domain::UserId,
                _: relay_domain::EventSeq,
                _: usize,
            ) -> Result<crate::modules::sync::EventPage, crate::modules::sync::SyncError>
            {
                unreachable!()
            }
        }

        let pool = sqlx::postgres::PgPoolOptions::new()
            .connect_lazy("postgres://localhost/relay")
            .unwrap();
        let readiness = crate::transport::http::ReadinessState::new(pool.clone());
        let accept_token = super::CancellationToken::new();
        let ws_drain_token = super::CancellationToken::new();
        let ws_state = super::WsState::new(
            Arc::new(UnusedMessaging),
            Arc::new(UnusedSync),
            Arc::new(super::InProcessWakeBus::default()),
            super::ConnectionRegistry::default(),
            ws_drain_token.clone(),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();

        let trigger = Arc::new(Notify::new());
        let entered_not_ready = Arc::new(Notify::new());
        let allow_stop_accept = Arc::new(Notify::new());

        let task = tokio::spawn(super::serve_with_ordered_drain(
            listener,
            crate::transport::http::readiness_router_with_state(readiness.clone()),
            readiness.clone(),
            accept_token.clone(),
            ws_state,
            {
                let trigger = Arc::clone(&trigger);
                async move { trigger.notified().await }
            },
            {
                let entered_not_ready = Arc::clone(&entered_not_ready);
                let allow_stop_accept = Arc::clone(&allow_stop_accept);
                move || async move {
                    entered_not_ready.notify_one();
                    allow_stop_accept.notified().await;
                }
            },
        ));

        assert!(readiness.is_ready());
        assert!(!accept_token.is_cancelled());
        assert!(!ws_drain_token.is_cancelled());

        trigger.notify_one();
        entered_not_ready.notified().await;

        assert!(!readiness.is_ready(), "readiness must be false in phase 1");
        assert!(
            !accept_token.is_cancelled(),
            "acceptance must stay open while /readyz transitions to 503"
        );
        assert!(
            !ws_drain_token.is_cancelled(),
            "4010 socket drain must not fire before acceptance stops"
        );

        allow_stop_accept.notify_one();
        task.await.unwrap().unwrap();
        assert!(accept_token.is_cancelled());
        assert!(ws_drain_token.is_cancelled());
    }
}
