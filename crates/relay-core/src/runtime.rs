use crate::{
    AccountService, CoreError, NetworkAccountApi, NetworkChatApi,
    chat::{local_drafts::LocalDrafts, supervisor::DriverSupervisor},
    chat_runtime::ChatRuntime,
};
use relay_network::ApiClient;
use std::{
    future::Future,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    runtime::{Builder, Runtime},
    sync::{broadcast, oneshot, watch},
    task::{AbortHandle, JoinHandle, JoinSet},
};
use tokio_util::sync::CancellationToken;

/// Account/network configuration; chat storage is configured separately.
#[derive(Clone, PartialEq, Eq)]
pub struct EngineConfig {
    /// Base URL of the Relay server, including the scheme.
    pub server_url: String,
    /// `android` or `ios`.
    pub platform: String,
    /// Human-readable device name shown in the device list.
    pub device_name: Option<String>,
}

/// Explicit lifecycle; Online is reserved for a connected messaging transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EngineState {
    /// No work running; the engine can start.
    Stopped,
    /// Starting up, before credentials or the socket exist.
    Starting,
    /// Reserved for a connected messaging transport; not currently entered
    /// (`SyncState::Live` tracks live sync status).
    Online,
    /// Signed in with durable storage ready; the socket is reconnecting.
    Offline,
    /// Account work paused; chat and sockets are stopped.
    Paused,
    /// Shutting down, draining owned tasks.
    Stopping,
}

pub(crate) struct Lifecycle {
    pub(crate) state: EngineState,
    pub(crate) generation: u64,
    pub(crate) config: Option<EngineConfig>,
    account: Option<Arc<AccountService<NetworkAccountApi>>>,
}

#[cfg(test)]
pub(crate) struct ResumeGate {
    pub(crate) entered: oneshot::Sender<u64>,
    pub(crate) release: oneshot::Receiver<()>,
    pub(crate) finished: oneshot::Sender<()>,
}

#[cfg(test)]
pub(crate) struct SendOnDrop(pub(crate) Option<oneshot::Sender<()>>);

#[cfg(test)]
impl Drop for SendOnDrop {
    fn drop(&mut self) {
        if let Some(tx) = self.0.take() {
            let _ = tx.send(());
        }
    }
}

struct Tasks {
    root: CancellationToken,
    joins: JoinSet<()>,
    aborts: Vec<AbortHandle>,
}

/// Owns the one two-worker Tokio runtime. Lifecycle locks are never held while
/// draining tasks; dispatch uses a separate short-lived registry lock.
pub struct EngineRuntime {
    me: std::sync::Weak<Self>,
    runtime: Runtime,
    pub(crate) lifecycle: Mutex<Lifecycle>,
    pub(crate) chat_state: watch::Sender<crate::chat::sync_driver::SyncState>,
    pub(crate) chat_supervisor: DriverSupervisor,
    tasks: Mutex<Tasks>,
    listener: Mutex<CancellationToken>,
    pub(crate) chat: Arc<tokio::sync::Mutex<ChatRuntime<NetworkAccountApi>>>,
    /// Handed to every account service, which must not wait for `chat` (ADR-061).
    local_drafts: LocalDrafts,
    #[cfg(test)]
    pub(crate) resume_gates: Mutex<std::collections::VecDeque<ResumeGate>>,
    #[cfg(test)]
    pub(crate) awaiting_forwarder: Mutex<Option<oneshot::Sender<()>>>,
}

static ENGINE: OnceLock<Result<Arc<EngineRuntime>, CoreError>> = OnceLock::new();

impl EngineRuntime {
    fn create() -> Result<Arc<Self>, CoreError> {
        let runtime = Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("relay-engine-worker")
            .enable_all()
            .build()
            .map_err(|_| CoreError::Internal)?;
        let chat_changes = broadcast::channel(crate::chat::sync_driver::CHAT_CHANGE_CAPACITY).0;
        let chat_state = watch::channel(crate::chat::sync_driver::SyncState::SignedOut).0;
        let mut chat = ChatRuntime::with_changes(chat_changes.clone());
        let chat_supervisor = DriverSupervisor::new(chat_changes, chat_state.clone());
        chat.paused = chat_supervisor.paused.clone();
        let local_drafts = chat.local_drafts();
        Ok(Arc::new_cyclic(|me| Self {
            me: me.clone(),
            runtime,
            lifecycle: Mutex::new(Lifecycle {
                state: EngineState::Stopped,
                generation: 0,
                config: None,
                account: None,
            }),
            tasks: Mutex::new(Tasks {
                root: CancellationToken::new(),
                joins: JoinSet::new(),
                aborts: Vec::new(),
            }),
            listener: Mutex::new(CancellationToken::new()),
            chat: Arc::new(tokio::sync::Mutex::new(chat)),
            local_drafts,
            chat_supervisor,
            chat_state,
            #[cfg(test)]
            resume_gates: Mutex::new(std::collections::VecDeque::new()),
            #[cfg(test)]
            awaiting_forwarder: Mutex::new(None),
        }))
    }

    /// Obtain the process runtime, even before account configuration is supplied.
    /// FRB uses this pool instead of constructing its default runtime.
    pub fn global() -> Result<Arc<Self>, CoreError> {
        ENGINE.get_or_init(Self::create).clone()
    }

    /// Start, or reattach when a new Dart side finds the engine active (hot
    /// restart, or the app reopened after Android Back). Reattaching keeps the
    /// state: a paused engine stays `Paused` until [`Self::resume`]. A changed
    /// configuration is rejected while active so credentials cannot silently
    /// move to a different server.
    pub fn start(config: EngineConfig) -> Result<Arc<Self>, CoreError> {
        let engine = Self::global()?;
        Self::start_on(engine, config)
    }

    #[cfg(test)]
    pub(crate) fn start_isolated(config: EngineConfig) -> Result<Arc<Self>, CoreError> {
        Self::start_on(Self::create()?, config)
    }

    pub(crate) fn start_on(
        engine: Arc<Self>,
        config: EngineConfig,
    ) -> Result<Arc<Self>, CoreError> {
        if !matches!(config.platform.as_str(), "android" | "ios") {
            return Err(CoreError::InvalidInput);
        }
        if !cfg!(debug_assertions)
            && !config
                .server_url
                .get(..8)
                .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
        {
            return Err(CoreError::InvalidInput);
        }
        {
            let mut life = engine.lifecycle.lock().map_err(|_| CoreError::Internal)?;
            match life.state {
                EngineState::Stopped => {}
                EngineState::Offline | EngineState::Online | EngineState::Paused
                    if life.config.as_ref() == Some(&config) =>
                {
                    return Ok(engine.clone());
                }
                _ => return Err(CoreError::InvalidState),
            }
            let client =
                ApiClient::new(config.server_url.clone()).map_err(|_| CoreError::InvalidInput)?;
            let mut tasks = engine.tasks.lock().map_err(|_| CoreError::Internal)?;
            if tasks.root.is_cancelled() {
                tasks.root = CancellationToken::new();
            }
            life.generation = life.generation.wrapping_add(1);
            life.state = EngineState::Starting;
            life.account = Some(Arc::new(
                AccountService::new(NetworkAccountApi(client))
                    .with_local_drafts(engine.local_drafts.clone()),
            ));
            life.config = Some(config);
            // A shutdown can end a paused engine.
            engine.chat_supervisor.resume();
            life.state = EngineState::Offline;
        }
        engine.watch_chat_sessions()?;
        Ok(engine)
    }

    /// Current lifecycle state, with poison mapped to a sanitized typed error.
    pub fn state(&self) -> Result<EngineState, CoreError> {
        Ok(self
            .lifecycle
            .lock()
            .map_err(|_| CoreError::Internal)?
            .state)
    }

    pub(crate) fn is_resume_current(&self, generation: u64) -> Result<bool, CoreError> {
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        Ok(life.generation == generation
            && matches!(life.state, EngineState::Offline | EngineState::Online))
    }

    /// Enter `Paused` and stop the chat driver with its socket (CE-011, CE-047).
    pub fn pause(&self) -> Result<(), CoreError> {
        let mut life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if !matches!(life.state, EngineState::Online | EngineState::Offline) {
            return Err(CoreError::InvalidState);
        }
        life.generation = life.generation.wrapping_add(1);
        life.state = EngineState::Paused;
        self.chat_supervisor.pause();
        Ok(())
    }

    /// Leave `Paused` and restart the chat driver in the background, if chat is
    /// configured and signed in; the socket may open after this returns (CE-012).
    pub fn resume(&self) -> Result<(), CoreError> {
        let mut life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if life.state != EngineState::Paused {
            return Err(CoreError::InvalidState);
        }
        life.generation = life.generation.wrapping_add(1);
        let generation = life.generation;
        life.state = EngineState::Starting;
        life.state = EngineState::Offline;
        self.chat_supervisor.resume();
        drop(life);
        let engine = self.me.upgrade().ok_or(CoreError::Internal)?;
        self.spawn(async move {
            let _ = engine.resume_chat(generation).await;
        });
        Ok(())
    }

    /// Active account service; shutdown makes it inaccessible to new commands.
    pub fn account(&self) -> Result<Arc<AccountService<NetworkAccountApi>>, CoreError> {
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if !matches!(
            life.state,
            EngineState::Offline | EngineState::Online | EngineState::Paused
        ) {
            return Err(CoreError::InvalidState);
        }
        life.account.clone().ok_or(CoreError::InvalidState)
    }

    pub(crate) fn chat_api(&self) -> Result<NetworkChatApi, CoreError> {
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        let config = life.config.as_ref().ok_or(CoreError::InvalidState)?;
        Ok(NetworkChatApi(
            ApiClient::new(config.server_url.clone()).map_err(|_| CoreError::InvalidInput)?,
        ))
    }

    /// Login platform and optional device label from the active configuration.
    pub fn device_info(&self) -> Result<(String, Option<String>), CoreError> {
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        let config = life.config.as_ref().ok_or(CoreError::InvalidState)?;
        Ok((config.platform.clone(), config.device_name.clone()))
    }

    /// Child of the current task generation. Every dispatched command receives
    /// this token; shutdown cancels it before waiting for tracked completion.
    pub fn cancellation_token(&self) -> Result<CancellationToken, CoreError> {
        Ok(self
            .tasks
            .lock()
            .map_err(|_| CoreError::Internal)?
            .root
            .child_token())
    }

    /// Reattach the sole secure-storage listener after Flutter hot restart.
    /// Replacing a listener cancels the old stream without clearing credentials.
    pub fn replace_session_listener(&self) -> Result<CancellationToken, CoreError> {
        let mut listener = self.listener.lock().map_err(|_| CoreError::Internal)?;
        listener.cancel();
        *listener = self.cancellation_token()?;
        Ok(listener.clone())
    }

    /// FRB requires a native JoinHandle, which JoinSet cannot return. A JoinSet
    /// supervisor owns abort-on-drop plus completion acknowledgement, so dropping
    /// the returned handle never detaches work from engine shutdown (CE-007).
    pub fn spawn<F>(&self, future: F) -> JoinHandle<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        let mut tasks = self
            .tasks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        while tasks.joins.try_join_next().is_some() {}
        tasks.aborts.retain(|task| !task.is_finished());
        let token = tasks.root.child_token();
        let already_cancelled = token.is_cancelled();
        let (finished, completion) = oneshot::channel::<()>();
        let task = self.runtime.spawn(async move {
            let _completion = finished;
            let _token = token;
            if already_cancelled {
                return std::future::pending().await;
            }
            future.await
        });
        if already_cancelled {
            task.abort();
        }
        let abort = AbortOnDrop(task.abort_handle());
        tasks.aborts.push(task.abort_handle());
        tasks.joins.spawn_on(
            async move {
                let _abort = abort;
                let _ = completion.await;
            },
            self.runtime.handle(),
        );
        task
    }

    /// Called synchronously by the FFI host thread, never on a Tokio worker.
    /// Cancels the root, drains for five seconds, then aborts and acknowledges
    /// stragglers before clearing credentials and entering Stopped.
    pub fn shutdown(&self) -> Result<(), CoreError> {
        self.shutdown_with_timeout(Duration::from_secs(5))
    }

    pub(crate) fn shutdown_with_timeout(&self, timeout: Duration) -> Result<(), CoreError> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(CoreError::InvalidState);
        }
        let account = {
            let mut life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
            if life.state == EngineState::Stopping {
                return Err(CoreError::InvalidState);
            }
            life.generation = life.generation.wrapping_add(1);
            life.state = EngineState::Stopping;
            life.config = None;
            life.account.take()
        };
        let (mut joins, aborts) = {
            let mut tasks = self.tasks.lock().map_err(|_| CoreError::Internal)?;
            tasks.root.cancel();
            (
                std::mem::take(&mut tasks.joins),
                std::mem::take(&mut tasks.aborts),
            )
        };
        self.runtime.block_on(async {
            if tokio::time::timeout(timeout, async {
                while joins.join_next().await.is_some() {}
            })
            .await
            .is_err()
            {
                for task in aborts {
                    task.abort();
                }
                while joins.join_next().await.is_some() {}
            }
            if let Some(account) = account {
                account.clear().await;
            }
            self.chat.lock().await.clear();
        });
        self.chat_state.send_if_modified(|current| {
            if *current == crate::chat::sync_driver::SyncState::UpdateRequired {
                return false;
            }
            *current = crate::chat::sync_driver::SyncState::SignedOut;
            true
        });
        self.lifecycle
            .lock()
            .map_err(|_| CoreError::Internal)?
            .state = EngineState::Stopped;
        Ok(())
    }
}

struct AbortOnDrop(AbortHandle);
impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    #[test]
    fn shutdown_aborts_stalled_tasks_and_waits_for_future_drop() {
        let engine = EngineRuntime::global().unwrap();
        let mut state = engine.chat_state();
        engine
            .chat_state
            .send_replace(crate::chat::sync_driver::SyncState::Live);
        let (started, rx) = std::sync::mpsc::channel();
        let (dropped, completed) = std::sync::mpsc::channel();
        struct OnDrop(std::sync::mpsc::Sender<()>);
        impl Drop for OnDrop {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let task = engine.spawn(async move {
            let _drop = OnDrop(dropped);
            started.send(()).unwrap();
            std::future::pending::<()>().await;
        });
        rx.recv_timeout(Duration::from_secs(1)).unwrap();
        engine
            .shutdown_with_timeout(Duration::from_millis(10))
            .unwrap();
        completed.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(task.is_finished());
        assert_eq!(engine.state().unwrap(), EngineState::Stopped);
        assert_eq!(
            *state.borrow_and_update(),
            crate::chat::sync_driver::SyncState::SignedOut
        );
        assert!(engine.cancellation_token().unwrap().is_cancelled());
        assert_eq!(engine.runtime.metrics().num_workers(), 2);
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = ran.clone();
        let cancelled = engine.spawn(async move {
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        assert!(
            engine
                .runtime
                .block_on(cancelled)
                .unwrap_err()
                .is_cancelled()
        );
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    }
}
