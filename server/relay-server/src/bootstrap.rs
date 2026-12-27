use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt, path::Path, sync::Arc};

use anyhow::Context;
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
    config::{AuthConfig, Config, DatabaseConfig, MatchingAccess, MetricsConfig},
    infrastructure::{
        email::smtp::SmtpEmailSender,
        outbox::{InProcessWakeBus, publisher::OutboxPublisher, push_handover::PushHandoverWorker},
        postgres::{
            self,
            ports::{PgAuthPorts, PgReceiptsPorts},
        },
    },
    modules::{
        auth::{AuthService, EmailCodePruner, PasswordHasherPool, TokenKeyring},
        deletion::DeletionJobs,
        receipts::ReceiptsService,
    },
    observability::{self, ServerMetrics},
    transport::{
        http::{self, state::AppState},
        ws::{ConnectionRegistry, MeteredReceipts, WsState, kicker::RegistryKicker},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Serve,
    Migrate,
    Keygen,
    MatchingCards,
    MatchingRound,
    MatchingReports,
    PushDelivery,
}

#[derive(Debug, thiserror::Error)]
pub enum CliError {
    #[error(
        "unknown subcommand `{0}`; expected no arguments, `migrate`, `keygen <path>`, `matching-cards <folder>`, `matching-round <number> [--trial]`, `matching-reports [--handled <id>]`, or `push-delivery <on|off|status>`"
    )]
    UnknownSubcommand(String),
    #[error("keygen requires a path")]
    MissingKeyPath,
    #[error("matching-cards requires a folder")]
    MissingCardsFolder,
}

impl Command {
    /// Parses the first CLI argument without clap.
    pub fn from_arg(arg: Option<&str>) -> Result<Self, CliError> {
        match arg {
            None => Ok(Self::Serve),
            Some("migrate") => Ok(Self::Migrate),
            Some("keygen") => Ok(Self::Keygen),
            Some("matching-cards") => Ok(Self::MatchingCards),
            Some("matching-round") => Ok(Self::MatchingRound),
            Some("matching-reports") => Ok(Self::MatchingReports),
            Some("push-delivery") => Ok(Self::PushDelivery),
            Some(other) => Err(CliError::UnknownSubcommand(other.to_owned())),
        }
    }
}

pub async fn dispatch(args: &[&str]) -> anyhow::Result<()> {
    let arg = args.first().copied();
    let rest = args.get(1..).unwrap_or(&[]);
    match Command::from_arg(arg)? {
        Command::Serve => run().await,
        Command::Migrate => migrate().await,
        Command::PushDelivery => push_delivery(rest).await,
        Command::Keygen => keygen(Path::new(
            rest.first().copied().ok_or(CliError::MissingKeyPath)?,
        )),
        Command::MatchingRound => crate::commands::matching_round::run(rest).await,
        Command::MatchingReports => crate::commands::matching_reports::run(rest)
            .await
            .map_err(Into::into),
        Command::MatchingCards => {
            crate::commands::matching_cards::run(Path::new(
                rest.first().copied().ok_or(CliError::MissingCardsFolder)?,
            ))
            .await?;
            Ok(())
        }
    }
}

async fn push_delivery(args: &[&str]) -> anyhow::Result<()> {
    if !matches!(args, ["on"] | ["off"] | ["status"]) {
        anyhow::bail!("usage: relay-server push-delivery <on|off|status>");
    }
    if args == ["on"] {
        anyhow::bail!("this version can't send alerts yet");
    }
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    let pool = postgres::connect_pool(&db_config).await?;
    let control = postgres::push_attempts::PgPushControl(pool.clone());
    let state = match args[0] {
        "off" => control.set_enabled(false).await,
        _ => control.state().await,
    }?;
    println!(
        "enabled={} started_at={:?}",
        state.enabled, state.started_at
    );
    pool.close().await;
    Ok(())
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

/// Once deletion has created a job, all syncing clients must understand parked history.
pub async fn deletion_gate_at_start(
    jobs: &postgres::deletion_jobs::PgDeletionJobs,
    enabled: bool,
) -> Result<bool, crate::modules::uow::StorageError> {
    Ok(enabled || jobs.any().await?)
}

pub async fn run() -> anyhow::Result<()> {
    // Lossy on purpose: a value that is not UTF-8 stays set and is refused as malformed.
    let matching = MatchingAccess::from_env(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })?;
    let contact_stops_enabled = crate::config::contact_stops_enabled(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })?;
    crate::config::validate_matching_contact_stops(matching.enabled(), contact_stops_enabled)?;
    let deletion_enabled = crate::config::deletion_enabled(|name| {
        std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
    })?;
    let config = Config::from_env(|name| std::env::var(name).ok())?;
    let metrics_config = MetricsConfig::from_env(|name| std::env::var(name).ok())?;
    let db_config = DatabaseConfig::from_env(|name| std::env::var(name).ok())?;
    let auth_config = AuthConfig::from_env(|name| std::env::var(name).ok())?;
    let email = SmtpEmailSender::from_url(&auth_config.smtp_url, &auth_config.smtp_from)?;
    let keys = TokenKeyring::from_file(&auth_config.token_keys_file)?;
    crate::telemetry::init_tracing();
    let pool = postgres::connect_pool(&db_config).await?;
    let deletion_gate = deletion_gate_at_start(
        &postgres::deletion_jobs::PgDeletionJobs(pool.clone()),
        deletion_enabled,
    )
    .await?;
    if deletion_enabled {
        tracing::info!("account deletion enabled on owner-only server");
    }
    let registry = ConnectionRegistry::default();
    let ports = PgAuthPorts::new(pool.clone(), email, RegistryKicker::new(registry.clone()));
    let auth = AuthService::new(
        ports,
        PasswordHasherPool::new(PasswordHasherPool::default_permits()),
        keys,
        auth_config.public_base_url,
    );
    let auth = Arc::new(auth);
    if contact_stops_enabled {
        tracing::info!("contact stops enabled");
    }
    let deletion_wake = Arc::new(tokio::sync::Notify::new());
    let deletion = Arc::new(crate::modules::deletion::AccountDeletionService {
        auth: auth.clone(),
        uow: postgres::PgUnitOfWork::new(pool.clone()),
        users: postgres::users::PgUserRepository::new(pool.clone()),
        jobs: postgres::deletion_jobs::PgDeletionJobs(pool.clone()),
        kicker: RegistryKicker::new(registry.clone()),
        wake: deletion_wake.clone(),
    });
    let metrics = Arc::new(ServerMetrics::new());
    let mut state = AppState::new(auth.clone());
    state.metrics = Arc::clone(&metrics);
    state.contact_stops_enabled = contact_stops_enabled;
    state.matching = matching;
    let matching_services = match start_matching(&state.matching, &db_config).await {
        Ok(Some((matching_pool, taste))) => {
            let introductions = introduction_service(&matching_pool, state.matching.clone());
            state = state
                .with_taste(taste.clone())
                .with_introductions(introductions.clone());
            Some((matching_pool, taste, introductions))
        }
        Ok(None) => None,
        Err(err) => {
            pool.close().await;
            return Err(err);
        }
    };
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
    let contact_stops = Arc::new(crate::modules::conversations::ContactStopsService::new(
        uow.clone(),
        postgres::conversations::PgConversationRepository,
        crate::modules::users::UserService::new(postgres::users::PgUserRepository::new(
            pool.clone(),
        )),
        crate::modules::sync::SyncService::new(uow.clone(), postgres::sync::PgSyncRepository),
        postgres::outbox::PgOutboxWriter,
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
    let metrics_listener = match metrics_config.addr {
        Some(addr) => Some((addr, bind_metrics_listener(addr).await?)),
        None => None,
    };
    tracing::info!(bind_addr = %config.bind_addr, "server starting");
    let accept_token = CancellationToken::new();
    let ws_drain_token = CancellationToken::new();
    let background_token = CancellationToken::new();
    let readiness = http::ReadinessState::new(pool.clone());
    let wake_bus = Arc::new(InProcessWakeBus::default());
    let receipts = Arc::new(MeteredReceipts::new(
        ReceiptsService::new(PgReceiptsPorts::new(pool.clone())),
        metrics.receipts(),
    ));
    let publisher = OutboxPublisher::new(
        postgres::outbox::PgOutboxStore::new(pool.clone()),
        Arc::clone(&wake_bus),
        Arc::new(metrics.outbox()),
    );
    let mut background_tasks = tokio::task::JoinSet::new();
    background_tasks.spawn(publisher.run(background_token.clone()));
    let push_handover = PushHandoverWorker::new(
        postgres::push_handover::PgPushHandoverStore::new(pool.clone()),
        Arc::new(metrics.outbox()),
    );
    background_tasks.spawn(push_handover.run(background_token.clone()));
    background_tasks.spawn(postgres::push_attempts::refresh_push_age(
        postgres::push_attempts::PgPushControl(pool.clone()),
        Arc::clone(&metrics),
        background_token.clone(),
    ));
    background_tasks.spawn(postgres::push_attempts::maintain_push(
        postgres::push_attempts::PgPushControl(pool.clone()),
        Arc::clone(&metrics),
        background_token.clone(),
    ));
    let code_pruner = EmailCodePruner::new(
        postgres::email_codes::PgEmailCodeRepository::new(pool.clone()),
        relay_domain::SystemClock,
    );
    background_tasks.spawn(code_pruner.run(background_token.clone()));
    background_tasks.spawn(
        postgres::devices::PgDeviceRepository::new(pool.clone()).run_push_retention(
            relay_domain::SystemClock,
            Arc::clone(&metrics),
            background_token.clone(),
        ),
    );
    // Taste data can remain after the matching switch is turned off.
    let taste_pruner = crate::modules::taste::TastePruner::new(
        crate::modules::taste::TasteRemoval::new(
            postgres::PgUnitOfWork::new(pool.clone()),
            postgres::taste::PgTasteRepository,
            postgres::conversations::PgConversationRepository,
            postgres::users::PgUserRepository::new(pool.clone()),
            relay_domain::SystemClock,
        ),
        crate::modules::taste::ReportAdmin::new(
            postgres::PgUnitOfWork::new(pool.clone()),
            postgres::taste::PgTasteRepository,
        ),
    );
    background_tasks.spawn(taste_pruner.run(background_token.clone()));
    let chat_pruner = crate::modules::conversations::ChatReportPruner::new(
        crate::modules::conversations::ChatReportAdmin::new(
            postgres::PgUnitOfWork::new(pool.clone()),
            postgres::conversations::PgConversationRepository,
        ),
    );
    background_tasks.spawn(chat_pruner.run(background_token.clone()));
    background_tasks.spawn(
        deletion_worker(&pool, &metrics).run_with_wake(background_token.clone(), deletion_wake),
    );
    if let Some((metrics_addr, metrics_listener)) = metrics_listener {
        tracing::info!(metrics_addr = %metrics_addr, "metrics listener starting");
        spawn_metrics_server(
            &mut background_tasks,
            metrics_listener,
            Arc::clone(&metrics),
            background_token.clone(),
        );
    }
    let ws_state = WsState::new(
        messaging,
        sync,
        receipts,
        Arc::clone(&wake_bus),
        registry,
        ws_drain_token,
    )
    .with_deletion_gate(deletion_gate)
    .with_close_metrics(Arc::new(metrics.ws_close()))
    .with_safety_poll_metrics(Arc::new(metrics.safety_polls()));
    let mut app = http::router_with_chat_unchecked(state.clone(), conversations, ws_state.clone())
        .merge(http::account_deletion_router(
            state.clone(),
            deletion,
            deletion_enabled,
        ))
        .merge(http::contact_stops_router(
            state.clone(),
            Arc::clone(&contact_stops),
        ))
        .merge(http::readiness_router_with_state(readiness.clone()));
    if let Some((matching_pool, taste, introductions)) = &matching_services {
        let pictures = Arc::new(crate::modules::taste::PictureService::new(
            postgres::PgUnitOfWork::new(matching_pool.clone()),
            postgres::taste::PgTasteRepository,
        ));
        // Replies and reports write ordinary chats and blocks and wait for locks: ordinary pool.
        let replies = introduction_service(&pool, state.matching.clone());
        let reports = Arc::new(crate::modules::taste::ReportService::new(
            postgres::PgUnitOfWork::new(pool.clone()),
            postgres::taste::PgTasteRepository,
            postgres::conversations::PgConversationRepository,
            contact_stops,
            relay_domain::UuidV7Generator,
            contact_stops_enabled,
        ));
        app = app
            .merge(http::taste_router(state.clone(), Arc::clone(taste)))
            .merge(http::picture_router(state.clone(), pictures))
            .merge(http::meeting_router(
                state.clone(),
                Arc::clone(introductions),
                replies,
                reports,
            ));
    }
    let serve_result = serve_with_ordered_drain(
        listener,
        http::apply_matching_gate(app, state),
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
    shutdown_tasks(background_tasks).await;
    if let Some((matching_pool, ..)) = matching_services {
        matching_pool.close().await;
    }
    pool.close().await;
    serve_result?;
    Ok(())
}

fn deletion_worker(
    pool: &sqlx::PgPool,
    metrics: &ServerMetrics,
) -> crate::modules::deletion::DeletionWorker<
    postgres::PgUnitOfWork,
    postgres::conversations::PgConversationRepository,
    postgres::messaging::PgMessageRepository,
    postgres::users::PgUserRepository,
    postgres::sync::PgSyncRepository,
    postgres::outbox::PgOutboxWriter,
    postgres::devices::PgDeviceRepository,
    postgres::auth::PgSessionRepository,
    postgres::email_codes::PgEmailCodeRepository,
    postgres::push_attempts::PgRemovalPushAttempts,
    postgres::deletion_matching::PgRemovalMatching,
    postgres::deletion_jobs::PgDeletionJobs,
> {
    crate::modules::deletion::DeletionWorker {
        uow: postgres::PgUnitOfWork::new(pool.clone()),
        chats: postgres::conversations::PgConversationRepository,
        messages: postgres::messaging::PgMessageRepository,
        users: postgres::users::PgUserRepository::new(pool.clone()),
        sync: postgres::sync::PgSyncRepository,
        outbox: postgres::outbox::PgOutboxWriter,
        devices: postgres::devices::PgDeviceRepository::new(pool.clone()),
        sessions: postgres::auth::PgSessionRepository::new(pool.clone()),
        credentials: postgres::email_codes::PgEmailCodeRepository::new(pool.clone()),
        push: postgres::push_attempts::PgRemovalPushAttempts,
        matching: postgres::deletion_matching::PgRemovalMatching::new(pool.clone()),
        jobs: postgres::deletion_jobs::PgDeletionJobs(pool.clone()),
        metrics: Arc::new(metrics.deletion()),
    }
}

type MatchingTasteService = crate::modules::taste::TasteService<
    postgres::PgUnitOfWork,
    postgres::taste::PgTasteRepository,
    postgres::conversations::PgConversationRepository,
    postgres::users::PgUserRepository,
    relay_domain::UuidV7Generator,
>;

type MatchingIntroductionService = crate::modules::taste::IntroductionService<
    postgres::PgUnitOfWork,
    postgres::taste_introductions::PgIntroductionRepository,
    postgres::conversations::PgConversationRepository,
    postgres::users::PgUserRepository,
    relay_domain::UuidV7Generator,
    postgres::sync::PgSyncRepository,
    postgres::outbox::PgOutboxWriter,
>;

fn introduction_service(
    pool: &sqlx::PgPool,
    access: MatchingAccess,
) -> Arc<MatchingIntroductionService> {
    let uow = postgres::PgUnitOfWork::new(pool.clone());
    Arc::new(crate::modules::taste::IntroductionService::new(
        uow.clone(),
        postgres::taste_introductions::PgIntroductionRepository,
        postgres::conversations::PgConversationRepository,
        crate::modules::users::UserService::new(postgres::users::PgUserRepository::new(
            pool.clone(),
        )),
        crate::modules::conversations::ConversationsService::new(
            uow.clone(),
            postgres::conversations::PgConversationRepository,
            relay_domain::UuidV7Generator,
        ),
        crate::modules::sync::SyncService::new(uow, postgres::sync::PgSyncRepository),
        postgres::outbox::PgOutboxWriter,
        access,
    ))
}

async fn start_matching(
    matching: &MatchingAccess,
    db_config: &DatabaseConfig,
) -> anyhow::Result<Option<(sqlx::PgPool, Arc<MatchingTasteService>)>> {
    if !matching.enabled() {
        return Ok(None);
    }
    let matching_pool = postgres::connect_matching_pool(db_config)
        .await
        .map_err(|err| {
            postgres::failure::log_storage_failure("matching_pool_connect", &err);
            anyhow::anyhow!("failed to connect matching database pool")
        })?;
    let service = Arc::new(crate::modules::taste::TasteService::new(
        postgres::PgUnitOfWork::new(matching_pool.clone()),
        postgres::taste::PgTasteRepository,
        postgres::conversations::PgConversationRepository,
        crate::modules::users::UserService::new(postgres::users::PgUserRepository::new(
            matching_pool.clone(),
        )),
        relay_domain::UuidV7Generator,
    ));
    Ok(Some((matching_pool, service)))
}

/// Binds the dedicated internal `/metrics` listener, failing startup with context on error (`OPS-017`, `BE-047`).
pub async fn bind_metrics_listener(
    addr: std::net::SocketAddr,
) -> anyhow::Result<tokio::net::TcpListener> {
    observability::http::bind(addr)
        .await
        .with_context(|| format!("failed to bind RELAY_METRICS_ADDR at {addr}"))
}

/// Spawns the internal `/metrics` HTTP server onto `tasks` with graceful shutdown (`BE-031`, `ADR-028`).
pub fn spawn_metrics_server(
    tasks: &mut tokio::task::JoinSet<()>,
    listener: tokio::net::TcpListener,
    metrics: Arc<ServerMetrics>,
    cancel: CancellationToken,
) {
    tasks.spawn(async move {
        if let Err(err) = observability::http::serve(listener, metrics, cancel).await {
            tracing::error!(error = %err, "metrics listener failed");
        }
    });
}

/// Runs the HTTP/WebSocket server until `shutdown` resolves, then executes ordered drain
/// (`OPS-018`, `BE-034`):
/// 1. Mark `/readyz` not-ready (`503`) while acceptance stays open.
/// 2. Run `before_stop_accept` (no-op in production; synchronization hook in tests).
/// 3. Cancel acceptance (`accept_token`).
/// 4. Join in-flight HTTP shutdown and the `4010` WebSocket drain without cancelling either.
pub async fn serve_with_ordered_drain<M, S, R, W, F, H, Fut>(
    listener: tokio::net::TcpListener,
    router: axum::Router,
    readiness: http::ReadinessState,
    accept_token: CancellationToken,
    ws_state: WsState<M, S, R, W>,
    shutdown: F,
    before_stop_accept: H,
) -> std::io::Result<()>
where
    M: crate::transport::ws::MessageSender,
    S: crate::transport::ws::EventSyncer,
    R: crate::transport::ws::ReceiptWriter,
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

/// Awaits tracked background tasks up to 5 seconds after cancellation before aborting stragglers (`BE-031`, `BE-034`).
pub async fn shutdown_tasks(mut tasks: tokio::task::JoinSet<()>) {
    let drain = async {
        while let Some(res) = tasks.join_next().await {
            if let Err(err) = res {
                tracing::error!(error = %err, "background task panicked");
            }
        }
    };
    if tokio::time::timeout(std::time::Duration::from_secs(5), drain)
        .await
        .is_err()
    {
        tasks.shutdown().await;
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{CliError, Command};

    #[tokio::test]
    async fn parses_cli_subcommand() {
        assert_eq!(Command::from_arg(None).unwrap(), Command::Serve);
        assert_eq!(
            Command::from_arg(Some("migrate")).unwrap(),
            Command::Migrate
        );
        assert_eq!(Command::from_arg(Some("keygen")).unwrap(), Command::Keygen);
        assert_eq!(
            Command::from_arg(Some("matching-cards")).unwrap(),
            Command::MatchingCards
        );
        assert_eq!(
            Command::from_arg(Some("matching-round")).unwrap(),
            Command::MatchingRound
        );
        assert_eq!(
            Command::from_arg(Some("matching-reports")).unwrap(),
            Command::MatchingReports
        );
        assert_eq!(
            Command::from_arg(Some("push-delivery")).unwrap(),
            Command::PushDelivery
        );
        assert_eq!(
            super::dispatch(&["push-delivery", "on"])
                .await
                .unwrap_err()
                .to_string(),
            "this version can't send alerts yet"
        );
        assert!(matches!(
            Command::from_arg(Some("unknown")),
            Err(CliError::UnknownSubcommand(ref s)) if s == "unknown"
        ));
        assert!(
            super::dispatch(&["keygen"])
                .await
                .unwrap_err()
                .downcast_ref::<CliError>()
                .is_some_and(|err| matches!(err, CliError::MissingKeyPath))
        );
        assert!(
            super::dispatch(&["matching-cards"])
                .await
                .unwrap_err()
                .downcast_ref::<CliError>()
                .is_some_and(|err| matches!(err, CliError::MissingCardsFolder))
        );
    }

    #[tokio::test]
    async fn start_matching_skips_when_off_and_fails_clearly_when_pool_fails() {
        let db = crate::config::DatabaseConfig::from_env(|k| {
            (k == "RELAY_DATABASE_URL")
                .then(|| "postgres://postgres:secret_pw@127.0.0.1:1/relay".to_owned())
        })
        .unwrap();
        let off = crate::config::MatchingAccess::default();
        assert!(super::start_matching(&off, &db).await.unwrap().is_none());

        let on = crate::config::MatchingAccess::from_env(|k| {
            (k == "RELAY_MATCHING").then(|| "true".to_owned())
        })
        .unwrap();
        let err = super::start_matching(&on, &db).await.err().unwrap();
        let msg = err.to_string();
        assert!(msg.contains("matching database pool"), "{msg}");
        assert!(!msg.contains("secret_pw"));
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
        struct UnusedReceipts;
        impl crate::transport::ws::ReceiptWriter for UnusedReceipts {
            async fn ack_cursor(
                &self,
                _: relay_domain::UserId,
                _: relay_domain::DeviceId,
                _: relay_domain::EventSeq,
            ) -> Result<crate::modules::receipts::AckOutcome, crate::modules::receipts::ReceiptsError>
            {
                unreachable!()
            }
            async fn mark_read(
                &self,
                _: relay_domain::UserId,
                _: relay_domain::DeviceId,
                _: relay_domain::ConversationId,
                _: relay_domain::SequenceNumber,
            ) -> Result<
                crate::modules::receipts::ReadOutcome,
                crate::modules::receipts::ReceiptsError,
            > {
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
            Arc::new(UnusedReceipts),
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
