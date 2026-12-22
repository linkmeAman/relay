//! Lazy, account-scoped chat storage; the key is memory-only and never Debug.
use crate::{
    AccountApi, AccountService, ChatService, CoreError, EngineRuntime, NetworkAccountApi,
    NetworkChatApi, SessionIdentity, StoreHandle,
    account::session::{SessionGeneration, SessionSnapshot, SessionStamp},
    chat::{
        Me,
        sync_driver::{CHAT_CHANGE_CAPACITY, ChatChange},
    },
};
use std::{path::PathBuf, sync::Arc};

pub(crate) struct DriverControl {
    token: tokio_util::sync::CancellationToken,
    publication: std::sync::Mutex<()>,
}

impl DriverControl {
    pub(crate) fn new(token: tokio_util::sync::CancellationToken) -> Self {
        Self {
            token,
            publication: std::sync::Mutex::new(()),
        }
    }

    pub(crate) fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    pub(crate) fn cancel(&self) {
        let _guard = self.publication.lock().unwrap_or_else(|e| e.into_inner());
        self.token.cancel();
    }

    pub(crate) fn publish(&self, action: impl FnOnce()) {
        let _guard = self.publication.lock().unwrap_or_else(|e| e.into_inner());
        if !self.token.is_cancelled() {
            action();
        }
    }
}

// Re-export storage values for bridge mapping without a second storage dependency (ARC-009).
pub use relay_storage::{
    ConfirmedMessage, ConversationOverview, ConversationRow, OpenOutcome, PendingSend,
    PendingStatus, PreviewKind, PreviewState,
};

#[derive(PartialEq, Eq)]
struct ChatConfig {
    data_dir: PathBuf,
    key: [u8; 32],
}

pub(crate) struct ChatRuntime<B: AccountApi> {
    config: Option<ChatConfig>,
    session: Option<SessionStamp>,
    pending_me_clear: Vec<relay_domain::UserId>,
    last_cleared_generation: Option<SessionGeneration>,
    service: Option<(SessionStamp, Arc<ChatService<NetworkChatApi, B>>)>,
    recovery: Arc<tokio::sync::Mutex<()>>,
    driver: Option<Arc<DriverControl>>,
    /// Identity of the last started driver. A `4012` stop gates only this identity;
    /// another account or device starts normally (ADR-040).
    started_for: Option<SessionIdentity>,
    changes: tokio::sync::broadcast::Sender<ChatChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionReaction {
    None,
    ClearReplaced,
    SignedOut,
}

impl<B: AccountApi> Default for ChatRuntime<B> {
    fn default() -> Self {
        Self::with_changes(tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY).0)
    }
}

impl<B: AccountApi> ChatRuntime<B> {
    /// Services publish their local invalidations on `changes`.
    pub(crate) fn with_changes(changes: tokio::sync::broadcast::Sender<ChatChange>) -> Self {
        Self {
            config: None,
            session: None,
            pending_me_clear: Vec::new(),
            last_cleared_generation: None,
            service: None,
            recovery: Arc::new(tokio::sync::Mutex::new(())),
            driver: None,
            started_for: None,
            changes,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.stop_driver();
        self.started_for = None;
        self.session = None;
        self.last_cleared_generation = None;
        self.service = None;
        self.config = None;
    }

    fn stop_driver(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.cancel();
        }
    }

    /// Reconcile an observed internal stream update with the current account session
    /// before clearing cached `/me`, stopping a driver, or publishing `SignedOut`.
    async fn reconcile(
        &mut self,
        observed: SessionSnapshot,
        current: SessionSnapshot,
    ) -> SessionReaction {
        let effective = match (observed, current) {
            (SessionSnapshot::SignedOut { .. }, SessionSnapshot::Active(active)) => {
                SessionSnapshot::Active(active)
            }
            (_, current) => current,
        };
        match effective {
            SessionSnapshot::Active(active) => {
                let lifts_gate = self.lifts_replaced_gate(active.identity);
                self.session_changed(Some(active));
                if lifts_gate {
                    SessionReaction::ClearReplaced
                } else {
                    SessionReaction::None
                }
            }
            SessionSnapshot::SignedOut {
                generation,
                signed_out,
            } => {
                // Apply sign-out only when the active runtime session matches the
                // signed-out generation (or has already been superseded by a newer one).
                if let Some(active) = self.session
                    && signed_out != Some(active)
                    && active.generation >= generation
                {
                    return SessionReaction::None;
                }
                if let Some(target) = signed_out
                    && self.last_cleared_generation != Some(generation)
                {
                    self.clear_me_for(target).await;
                    self.last_cleared_generation = Some(generation);
                }
                self.session_changed(None);
                SessionReaction::SignedOut
            }
        }
    }

    /// Clear `/me` even when restore has not opened the chat service (ADR-031).
    async fn clear_me_for(&mut self, target: SessionStamp) {
        self.pending_me_clear.push(target.identity.user_id);
        if let Some((current, service)) = &self.service
            && *current == target
        {
            if service.clear_me().await.is_ok() {
                self.pending_me_clear
                    .retain(|id| *id != target.identity.user_id);
            }
        } else if let Some(config) = &self.config {
            let path = config
                .data_dir
                .join(format!("relay-{}.db", target.identity.user_id));
            if let Ok(store) = StoreHandle::open(path, config.key).await
                && store
                    .run(|s| s.delete_setting(crate::chat::ME_KEY))
                    .await
                    .is_ok()
            {
                self.pending_me_clear
                    .retain(|id| *id != target.identity.user_id);
            }
        }
    }

    fn session_changed(&mut self, session: Option<SessionStamp>) {
        self.session = session;
        if session.is_none() {
            self.started_for = None;
        }
        if self
            .service
            .as_ref()
            .is_some_and(|(current, _)| Some(*current) != session)
        {
            self.stop_driver();
            self.service = None;
        }
    }

    /// Whether moving to `identity` leaves the last started driver's identity,
    /// lifting the `4012` gate (ADR-040).
    fn lifts_replaced_gate(&self, identity: SessionIdentity) -> bool {
        self.started_for != Some(identity)
    }

    fn configure(&mut self, data_dir: PathBuf, key: Vec<u8>) -> Result<(), CoreError> {
        let key = key.try_into().map_err(|_| CoreError::InvalidInput)?;
        if data_dir.as_os_str().is_empty() {
            return Err(CoreError::InvalidInput);
        }
        let config = ChatConfig { data_dir, key };
        if self.config.as_ref() != Some(&config) {
            self.stop_driver();
            self.service = None;
            self.config = Some(config);
        }
        Ok(())
    }

    // The caller holds the chat mutex across open, serializing recovery and configuration.
    async fn get(
        &mut self,
        account: Arc<AccountService<B>>,
        api: NetworkChatApi,
    ) -> Result<Arc<ChatService<NetworkChatApi, B>>, CoreError> {
        self.config.as_ref().ok_or(CoreError::ChatNotConfigured)?;
        let stamp = match account.session_stamp().await {
            Ok(stamp) => stamp,
            Err(error) => {
                self.stop_driver();
                self.service = None;
                self.session = None;
                return Err(error);
            }
        };
        self.session = Some(stamp);
        if let Some((current, service)) = &self.service
            && *current == stamp
        {
            return Ok(service.clone());
        }
        self.stop_driver();
        let config = self.config.as_ref().ok_or(CoreError::ChatNotConfigured)?;
        self.service = None;
        let recovery_path = config
            .data_dir
            .join(format!("relay-{}.db", stamp.identity.user_id));
        let key = config.key;
        let exclusive = self.recovery.clone().lock_owned().await;
        let (store, outcome) = tokio::task::spawn_blocking(move || {
            // Recovery cannot be aborted; retain serialization after caller cancellation.
            let _exclusive = exclusive;
            std::fs::create_dir_all(recovery_path.parent().ok_or(CoreError::InvalidInput)?)
                .map_err(|_| CoreError::Storage)?;
            relay_storage::open_or_recover(&recovery_path, &key).map_err(CoreError::from)
        })
        .await
        .map_err(|_| CoreError::Internal)??;
        let store = StoreHandle::from_opened(store, outcome);
        if account.session_stamp().await? != stamp {
            return Err(CoreError::NotSignedIn);
        }
        let service = Arc::new(
            ChatService::new(api, account, stamp.identity.user_id, store)
                .with_changes(self.changes.clone()),
        );
        if self.pending_me_clear.contains(&stamp.identity.user_id) {
            service.clear_me().await?;
            self.pending_me_clear
                .retain(|id| *id != stamp.identity.user_id);
        }
        self.service = Some((stamp, service.clone()));
        Ok(service)
    }
}

impl EngineRuntime {
    /// Configure memory-only SQLCipher custody; repeated identical configuration reattaches.
    pub async fn chat_configure(&self, data_dir: PathBuf, key: Vec<u8>) -> Result<(), CoreError> {
        self.account()?;
        self.chat.lock().await.configure(data_dir, key)
    }

    async fn chat_service(
        &self,
    ) -> Result<Arc<ChatService<NetworkChatApi, NetworkAccountApi>>, CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let mut chat = self.chat.lock().await;
        chat.get(account, api).await
    }

    /// Lazily open the signed-in user's encrypted store after chat configuration.
    /// This starts the sync driver if none runs, but never restarts one that a
    /// newer connection of this device replaced (`4012`, ADR-040) or that stopped
    /// after repeated post-refresh authentication failures (ADR-042).
    pub async fn chat(
        &self,
    ) -> Result<Arc<ChatService<NetworkChatApi, NetworkAccountApi>>, CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let mut chat = self.chat.lock().await;
        let service = chat.get(account.clone(), api).await?;
        self.start_chat_driver(&mut chat, account, false).await?;
        Ok(service)
    }

    /// The user's explicit reconnect: restart sync after a newer connection of
    /// this device replaced this one (`4012`, ADR-040), or retry after the
    /// connection failed (ADR-042) with a fresh failure count. The stored session,
    /// cursor and pending sends are reused. A running driver is left as it is.
    pub async fn chat_reconnect(&self) -> Result<(), CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let mut chat = self.chat.lock().await;
        chat.get(account.clone(), api).await?;
        self.start_chat_driver(&mut chat, account, true).await
    }

    /// Fetch `/me` and, when chat storage is configured, cache it (ADR-031).
    pub async fn account_me(&self) -> Result<Me, CoreError> {
        let me = self.account()?.me().await?;
        let me = Me {
            user_id: me.user_id,
            handle: me.handle,
            email: me.email,
        };
        match self.chat().await {
            Ok(chat) => chat.store_me(&me).await?,
            Err(CoreError::ChatNotConfigured) => {}
            Err(error) => return Err(error),
        }
        Ok(me)
    }

    /// The cached `/me` value of the signed-in user, with no network call (ADR-031).
    pub async fn account_me_cached(&self) -> Result<Option<Me>, CoreError> {
        match self.chat_service().await {
            Ok(chat) => chat.cached_me().await,
            Err(CoreError::NotSignedIn) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Subscribe to bounded chat invalidations instead of polling local state (CE-016).
    pub fn chat_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<crate::chat::sync_driver::ChatChange> {
        self.chat_supervisor.subscribe_changes()
    }

    /// Subscribe to the current sync state; each value supersedes the previous one.
    pub fn chat_state(&self) -> tokio::sync::watch::Receiver<crate::chat::sync_driver::SyncState> {
        self.chat_supervisor.subscribe_state()
    }

    /// A real lifecycle resume may restart a replaced or connection-failed driver
    /// (`PRO-030`, ADR-040, ADR-042).
    pub(crate) async fn resume_chat(&self) -> Result<(), CoreError> {
        let account = self.account()?;
        let mut chat = self.chat.lock().await;
        self.start_chat_driver(&mut chat, account, true).await
    }

    /// `explicit` is a user reconnect or a lifecycle resume; only these may
    /// restart after `4012` (ADR-040).
    async fn start_chat_driver(
        &self,
        chat: &mut ChatRuntime<NetworkAccountApi>,
        account: Arc<AccountService<NetworkAccountApi>>,
        explicit: bool,
    ) -> Result<(), CoreError> {
        use crate::chat::{network::NetworkSyncTransport, sync_driver::SyncDriver};
        if explicit {
            self.chat_supervisor.retire_replaced();
        }
        if self.chat_supervisor.is_live() {
            return Ok(());
        }
        if let Some(task) = self.chat_supervisor.take_forwarder() {
            let _ = task.await;
        }
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if !matches!(
            life.state,
            crate::EngineState::Offline | crate::EngineState::Online
        ) {
            return Ok(());
        }
        let Some((stamp, service)) = &chat.service else {
            return Ok(());
        };
        let config = life.config.as_ref().ok_or(CoreError::InvalidState)?;
        let url = config.server_url.clone();
        let api = NetworkChatApi(
            relay_network::ApiClient::new(url.clone()).map_err(|_| CoreError::InvalidInput)?,
        );
        let store = service.store.clone();
        let outbound = service.outbound_signal();
        let stamp = *stamp;
        if chat.started_for != Some(stamp.identity) {
            // The replacement gate belonged to another session identity.
            self.chat_supervisor.clear_replaced();
        }
        let token = self.cancellation_token()?;
        let spawn = |token: tokio_util::sync::CancellationToken| {
            SyncDriver::spawn_stamped(
                NetworkSyncTransport::new(url),
                api,
                account,
                store,
                stamp,
                outbound,
                token,
            )
        };
        let track = |forwarder: crate::chat::supervisor::Forwarder| self.spawn(forwarder);
        let control = if explicit {
            self.chat_supervisor.start_explicit(token, spawn, track)
        } else {
            self.chat_supervisor.start(token, spawn, track)
        };
        if let Some(control) = control {
            chat.driver = Some(control);
            chat.started_for = Some(stamp.identity);
        }
        Ok(())
    }

    pub(crate) fn watch_chat_sessions(&self) -> Result<(), CoreError> {
        let account = self.account()?;
        let snapshots = account.identity_stream();
        let chat = self.chat.clone();
        let token = self.cancellation_token()?;
        let state = self.chat_state.clone();
        self.spawn(run_session_watcher(
            account,
            snapshots,
            chat,
            state,
            token,
            #[cfg(test)]
            None,
        ));
        Ok(())
    }
}

#[cfg(test)]
struct SignOutGate {
    arrived: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
    finished: tokio::sync::oneshot::Sender<()>,
}

async fn run_session_watcher<B: AccountApi>(
    account: Arc<AccountService<B>>,
    mut snapshots: tokio::sync::watch::Receiver<SessionSnapshot>,
    chat: Arc<tokio::sync::Mutex<ChatRuntime<B>>>,
    state: tokio::sync::watch::Sender<crate::chat::sync_driver::SyncState>,
    token: tokio_util::sync::CancellationToken,
    #[cfg(test)] sign_out_gate: Option<Arc<std::sync::Mutex<Option<SignOutGate>>>>,
) {
    loop {
        tokio::select! {
            biased;
            _ = token.cancelled() => break,
            result = snapshots.changed() => {
                if result.is_err() { break; }
                let observed = *snapshots.borrow_and_update();
                #[cfg(test)]
                let active_gate = if matches!(
                    observed,
                    SessionSnapshot::SignedOut { signed_out: Some(_), .. }
                ) {
                    sign_out_gate
                        .as_ref()
                        .and_then(|gate| gate.lock().unwrap_or_else(|e| e.into_inner()).take())
                } else {
                    None
                };
                #[cfg(test)]
                let finished = if let Some(gate) = active_gate {
                    let _ = gate.arrived.send(());
                    let _ = gate.release.await;
                    Some(gate.finished)
                } else {
                    None
                };
                let mut chat = chat.lock().await;
                let current = account.session_snapshot();
                match chat.reconcile(observed, current).await {
                    SessionReaction::None => {}
                    SessionReaction::ClearReplaced => {
                        crate::chat::supervisor::clear_replaced(&state);
                    }
                    SessionReaction::SignedOut => {
                        state.send_if_modified(|current_state| {
                            if *current_state == crate::chat::sync_driver::SyncState::UpdateRequired {
                                return false;
                            }
                            *current_state = crate::chat::sync_driver::SyncState::SignedOut;
                            true
                        });
                    }
                }
                #[cfg(test)]
                if let Some(done) = finished {
                    let _ = done.send(());
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, dead_code)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::chat::{
        ports::{SyncReceiver, SyncSender, SyncTransport},
        supervisor::DriverSupervisor,
        sync_driver::{SyncDriver, SyncState},
    };
    use relay_network::{
        ApiClient,
        ws::{ServerFrame, WsError},
    };
    use relay_protocol::{MessageSend, SyncAck, SyncCaughtUp, SyncHello};
    use support::{Fake, stored};
    use tokio::sync::{mpsc, oneshot};

    #[tokio::test]
    async fn stale_driver_cannot_use_or_clear_replacement_session() {
        let fake = Fake::default();
        let account = AccountService::new(fake.clone());
        account.restore(stored("first")).await.unwrap();
        let first = account.session_stamp().await.unwrap();
        let mut replacement = stored("second");
        replacement.session_id = "00000000-0000-0000-0000-000000000004".parse().unwrap();
        let current = account.restore(replacement).await.unwrap().identity();
        let calls = fake.calls().len();
        assert_eq!(
            account.access_token(first).await,
            Err(CoreError::NotSignedIn)
        );
        assert_eq!(
            account.force_refresh(first).await,
            Err(CoreError::NotSignedIn)
        );
        assert_eq!(
            account
                .with_session_access(first, |_| async { Ok(()) })
                .await,
            Err(CoreError::NotSignedIn)
        );
        account.clear_if(first).await;
        assert_eq!(account.whoami().await.unwrap(), current);
        // Even after restoring the exact same identity again, the old generation stays rejected.
        let again = account.restore(stored("first")).await.unwrap().identity();
        assert_eq!(again, first.identity);
        assert_eq!(
            account.access_token(first).await,
            Err(CoreError::NotSignedIn)
        );
        account.clear_if(first).await;
        assert_eq!(account.whoami().await.unwrap(), again);
        assert_eq!(fake.calls().len(), calls + 1);
    }

    /// ADR-040: only a rotation to another identity lifts the `4012` gate. New tokens
    /// for the same user, device and session keep it; a changed user, device or
    /// session id alone lifts it. Sign-out has its own path (state `SignedOut`).
    #[test]
    fn replaced_gate_follows_the_session_identity() {
        use crate::StoredSession;
        let replaced = stored("refresh");
        let mut chat = ChatRuntime::<Fake>::default();
        assert!(chat.lifts_replaced_gate(replaced.identity()));
        chat.started_for = Some(replaced.identity());
        let rotated = StoredSession {
            refresh_token: "rotated-refresh".into(),
            ..replaced.clone()
        };
        assert_ne!(rotated.refresh_token, replaced.refresh_token);
        assert!(!chat.lifts_replaced_gate(rotated.identity()));
        let user = StoredSession {
            user_id: "00000000-0000-0000-0000-000000000091".parse().unwrap(),
            ..replaced.clone()
        };
        let device = StoredSession {
            device_id: "00000000-0000-0000-0000-000000000092".parse().unwrap(),
            ..replaced.clone()
        };
        let session = StoredSession {
            session_id: "00000000-0000-0000-0000-000000000093".parse().unwrap(),
            ..replaced
        };
        for changed in [user, device, session] {
            assert!(chat.lifts_replaced_gate(changed.identity()));
        }
    }

    #[test]
    fn cancelled_driver_cannot_publish() {
        let driver = DriverControl {
            token: tokio_util::sync::CancellationToken::new(),
            publication: std::sync::Mutex::new(()),
        };
        let mut published = 0;
        driver.publish(|| published += 1);
        driver.cancel();
        driver.publish(|| published += 1);
        assert_eq!(published, 1);
    }

    #[tokio::test]
    async fn session_change_cancels_the_chat_driver() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh")).await.unwrap();
        let stamp = account.session_stamp().await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let api = NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());
        chat.get(account, api).await.unwrap();
        let token = tokio_util::sync::CancellationToken::new();
        chat.driver = Some(Arc::new(DriverControl {
            token: token.clone(),
            publication: std::sync::Mutex::new(()),
        }));
        chat.session_changed(Some(stamp));
        assert!(!token.is_cancelled());
        chat.session_changed(None);
        assert!(token.is_cancelled());
        assert!(chat.service.is_none());
    }

    /// CE-016: the engine stream the bridge forwards to Dart holds at most
    /// `CHAT_CHANGE_CAPACITY` changes; a listener that falls further behind lags (and
    /// the bridge turns that into one resync) instead of queueing every invalidation.
    #[test]
    fn bridge_stream_backpressure_engine_chat_changes_are_bounded() {
        let engine = EngineRuntime::global().unwrap();
        let mut changes = engine.chat_changes();
        let publisher = engine.chat.blocking_lock().changes.clone();
        for _ in 0..=CHAT_CHANGE_CAPACITY {
            publisher.send(ChatChange::ConversationsChanged).unwrap();
        }
        assert_eq!(
            changes.try_recv(),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(1))
        );
    }

    #[tokio::test]
    async fn me_cache_survives_restart_changes_only_on_change_and_clears_on_sign_out() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let session = account.restore(stored("refresh")).await.unwrap();
        let mut chat = ChatRuntime::default();
        let mut changes = chat.changes.subscribe();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert_eq!(service.cached_me().await.unwrap(), None);
        let me = Me {
            user_id: session.user_id,
            handle: "alice".into(),
            email: "alice@example.test".into(),
        };
        service.store_me(&me).await.unwrap();
        assert_eq!(changes.try_recv().unwrap(), ChatChange::MeChanged);
        service.store_me(&me).await.unwrap();
        assert!(changes.try_recv().is_err());
        let other = Me {
            user_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
            ..me.clone()
        };
        service.store_me(&other).await.unwrap();
        assert!(changes.try_recv().is_err());
        assert_eq!(service.cached_me().await.unwrap(), Some(me.clone()));
        assert!(!format!("{me:?}").contains("alice@example.test"));
        // A restart reopens the same encrypted store and keeps the value.
        drop(service);
        chat.clear();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert_eq!(service.cached_me().await.unwrap(), Some(me.clone()));
        let renamed = Me {
            handle: "alice2".into(),
            ..me.clone()
        };
        service.store_me(&renamed).await.unwrap();
        assert_eq!(changes.try_recv().unwrap(), ChatChange::MeChanged);
        drop(service);
        account.clear().await;
        let snapshot = account.session_snapshot();
        assert_eq!(
            chat.reconcile(snapshot, snapshot).await,
            SessionReaction::SignedOut
        );
        assert_eq!(changes.try_recv().unwrap(), ChatChange::MeChanged);
        assert!(chat.service.is_none());
        account.restore(stored("refresh")).await.unwrap();
        let service = chat.get(account, api()).await.unwrap();
        assert_eq!(service.cached_me().await.unwrap(), None);
    }

    #[tokio::test]
    async fn restore_then_sign_out_without_opening_chat_clears_me() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let session = account.restore(stored("refresh")).await.unwrap();
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());
        let mut previous = ChatRuntime::default();
        previous
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = previous.get(account.clone(), api()).await.unwrap();
        service
            .store_me(&Me {
                user_id: session.user_id,
                handle: "alice".into(),
                email: "alice@example.test".into(),
            })
            .await
            .unwrap();
        drop(service);
        drop(previous);
        let mut restarted = ChatRuntime::default();
        restarted
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let active = account.session_snapshot();
        restarted.reconcile(active, active).await;
        assert!(restarted.service.is_none());
        account.clear().await;
        let signed_out = account.session_snapshot();
        assert_eq!(
            restarted.reconcile(signed_out, signed_out).await,
            SessionReaction::SignedOut
        );
        account.restore(stored("refresh")).await.unwrap();
        assert_eq!(
            restarted
                .get(account, api())
                .await
                .unwrap()
                .cached_me()
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn coalesced_sign_out_never_returns_me_for_another_session() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let session = account.restore(stored("refresh")).await.unwrap();
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());
        let mut previous = ChatRuntime::default();
        previous
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let old_service = previous.get(account.clone(), api()).await.unwrap();
        let me = Me {
            user_id: session.user_id,
            handle: "alice".into(),
            email: "alice@example.test".into(),
        };
        old_service.store_me(&me).await.unwrap();
        drop(previous);
        let mut restarted = ChatRuntime::default();
        restarted
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        // Restore and clear coalesce: this runtime receives SignedOut only.
        account.restore(stored("refresh")).await.unwrap();
        account.clear().await;
        let signed_out = account.session_snapshot();
        assert_eq!(
            restarted.reconcile(signed_out, signed_out).await,
            SessionReaction::SignedOut
        );
        assert_eq!(old_service.cached_me().await.unwrap(), None);
        assert_eq!(
            old_service
                .store
                .run(|s| s.setting(crate::chat::ME_KEY))
                .await
                .unwrap(),
            None
        );
        let mut other = stored("other");
        other.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        account.restore(other).await.unwrap();
        assert_eq!(old_service.cached_me().await.unwrap(), None);
        let service = restarted.get(account, api()).await.unwrap();
        // A persisted value also validates its owner instead of trusting the file name.
        let value = me.encode();
        service
            .store
            .run(move |s| s.put_setting(crate::chat::ME_KEY, &value))
            .await
            .unwrap();
        assert_eq!(service.cached_me().await.unwrap(), None);
    }

    #[tokio::test]
    async fn configuration_session_account_paths_and_logout() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let mut chat = ChatRuntime::default();
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());
        assert!(matches!(
            chat.get(account.clone(), api()).await,
            Err(CoreError::ChatNotConfigured)
        ));
        assert_eq!(
            chat.configure(dir.path().to_path_buf(), vec![7; 31]),
            Err(CoreError::InvalidInput)
        );
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        assert!(matches!(
            chat.get(account.clone(), api()).await,
            Err(CoreError::NotSignedIn)
        ));
        let first = account.restore(stored("refresh")).await.unwrap();
        let first_stamp = account.session_stamp().await.unwrap();
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert_eq!(service.open_outcome(), &relay_storage::OpenOutcome::Opened);
        let recovered_store = StoreHandle::from_opened(
            relay_storage::Store::open(dir.path().join("recovered-test.db"), &[7; 32]).unwrap(),
            OpenOutcome::Recovered {
                pending_restored: 2,
                pending_lost: 1,
            },
        );
        let recovered_service =
            ChatService::new(api(), account.clone(), first.user_id, recovered_store);
        assert_eq!(
            recovered_service.open_outcome(),
            &OpenOutcome::Recovered {
                pending_restored: 2,
                pending_lost: 1,
            }
        );
        assert!(
            dir.path()
                .join(format!("relay-{}.db", first.user_id))
                .exists()
        );
        assert!(Arc::ptr_eq(
            &service,
            &chat.get(account.clone(), api()).await.unwrap()
        ));
        chat.session_changed(Some(first_stamp));
        assert!(Arc::ptr_eq(
            &service,
            &chat.get(account.clone(), api()).await.unwrap()
        ));
        let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        service
            .send(conversation, "offline message".into())
            .await
            .unwrap();
        let weak = Arc::downgrade(&service);
        drop(service);
        account.clear().await;
        chat.session_changed(None);
        assert!(weak.upgrade().is_none());
        assert!(matches!(
            chat.get(account.clone(), api()).await,
            Err(CoreError::NotSignedIn)
        ));
        assert!(weak.upgrade().is_none());
        let mut second = stored("refresh");
        second.user_id = "00000000-0000-0000-0000-000000000005".parse().unwrap();
        account.restore(second.clone()).await.unwrap();
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert!(
            dir.path()
                .join(format!("relay-{}.db", second.user_id))
                .exists()
        );
        assert!(service.pending().await.unwrap().is_empty());
        let weak = Arc::downgrade(&service);
        drop(service);
        account.restore(first).await.unwrap();
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert!(weak.upgrade().is_none());
        assert_eq!(service.pending().await.unwrap().len(), 1);
        // Pending sends carry RFC3339 UTC with milliseconds (ADR-032 §4).
        let created_at = service.pending().await.unwrap()[0].created_at.clone();
        assert_eq!(created_at.len(), "2026-12-09T10:00:00.000Z".len());
        assert_eq!(
            (&created_at[4..5], &created_at[10..11], &created_at[19..20]),
            ("-", "T", ".")
        );
        assert!(created_at.ends_with('Z'));
        // Reconfiguring identically after hot restart retains the live store.
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        assert!(Arc::ptr_eq(
            &service,
            &chat.get(account.clone(), api()).await.unwrap()
        ));
        drop(service);
        chat.service = None;
        let path = dir.path().join(format!(
            "relay-{}.db",
            account.whoami().await.unwrap().user_id
        ));
        std::fs::rename(&path, path.with_extension("db.corrupt")).unwrap();
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert_eq!(service.pending().await.unwrap().len(), 1);
        drop(service);
        chat.configure(dir.path().to_path_buf(), vec![8; 32])
            .unwrap();
        assert!(matches!(
            chat.get(account, api()).await,
            Err(CoreError::StorageUnreadable)
        ));
    }

    struct ScriptTransport {
        connections: std::sync::Mutex<Vec<mpsc::Receiver<Result<ServerFrame, WsError>>>>,
        connects: std::sync::atomic::AtomicUsize,
    }
    struct ScriptSender;
    struct ScriptReceiver(mpsc::Receiver<Result<ServerFrame, WsError>>);

    impl SyncTransport for ScriptTransport {
        type Sender = ScriptSender;
        type Receiver = ScriptReceiver;
        async fn connect(&self, _: String) -> Result<(ScriptSender, ScriptReceiver), WsError> {
            self.connects
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let rx = self.connections.lock().unwrap().remove(0);
            Ok((ScriptSender, ScriptReceiver(rx)))
        }
    }

    impl SyncSender for ScriptSender {
        async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
            Ok("req-1".into())
        }
        async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
            Ok(())
        }
        async fn close(&self) -> Result<(), WsError> {
            Ok(())
        }
    }

    impl SyncReceiver for ScriptReceiver {
        async fn recv(&mut self) -> Result<ServerFrame, WsError> {
            self.0
                .recv()
                .await
                .unwrap_or(Err(WsError::ConnectionClosed))
        }
        async fn close(self) {}
    }

    #[tokio::test]
    async fn late_sign_out_for_a_is_ignored_when_chat_runtime_is_on_b() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        account.restore(stored("refresh-a")).await.unwrap();
        let stamp_a = account.session_stamp().await.unwrap();
        let stale_sign_out = SessionSnapshot::SignedOut {
            generation: SessionGeneration::next(),
            signed_out: Some(stamp_a),
        };

        let mut session_b = stored("refresh-b");
        session_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        session_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        account.restore(session_b.clone()).await.unwrap();

        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service_b = chat.get(account.clone(), api()).await.unwrap();
        let me_b = Me {
            user_id: session_b.user_id,
            handle: "bob".into(),
            email: "bob@example.test".into(),
        };
        service_b.store_me(&me_b).await.unwrap();
        let driver_token = tokio_util::sync::CancellationToken::new();
        chat.driver = Some(Arc::new(DriverControl::new(driver_token.clone())));
        chat.started_for = Some(session_b.identity());

        let current = account.session_snapshot();
        assert_eq!(
            chat.reconcile(stale_sign_out, current).await,
            SessionReaction::None
        );
        assert!(!driver_token.is_cancelled());
        assert!(chat.service.is_some());
        assert_eq!(service_b.cached_me().await.unwrap(), Some(me_b));
    }

    #[tokio::test]
    async fn held_back_sign_out_of_a_does_not_touch_offline_restored_b() {
        let dir = tempfile::tempdir().unwrap();
        let api_fake = Fake::default();
        let account = Arc::new(AccountService::new(api_fake.clone()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, mut state_rx) = tokio::sync::watch::channel(SyncState::SignedOut);
        let supervisor = DriverSupervisor::new(changes_tx.clone(), state_tx.clone());
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::with_changes(
            changes_tx,
        )));
        chat.lock()
            .await
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();

        let (arrived_tx, arrived_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let (finished_tx, finished_rx) = oneshot::channel();
        let gate = Arc::new(std::sync::Mutex::new(Some(SignOutGate {
            arrived: arrived_tx,
            release: release_rx,
            finished: finished_tx,
        })));

        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(gate),
        ));

        let session_a = stored("refresh-a");
        let mut session_b = stored("refresh-b");
        session_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        session_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        let me_b = Me {
            user_id: session_b.user_id,
            handle: "bob".into(),
            email: "bob@example.test".into(),
        };
        // Pre-seed B's cached /me as from a prior online session.
        {
            let b_path = dir.path().join(format!("relay-{}.db", session_b.user_id));
            let store = relay_storage::Store::open(&b_path, &[7; 32]).unwrap();
            let encoded = serde_json::json!({
                "user_id": me_b.user_id.to_string(),
                "handle": me_b.handle,
                "email": me_b.email,
            })
            .to_string();
            store.put_setting(crate::chat::ME_KEY, &encoded).unwrap();
        }

        // Start A with a live driver and cached /me.
        account.restore(session_a.clone()).await.unwrap();
        let (tx_a, rx_a) = mpsc::channel(4);
        let (tx_b, rx_b) = mpsc::channel(4);
        let transport = Arc::new(ScriptTransport {
            connections: std::sync::Mutex::new(vec![rx_a, rx_b]),
            connects: std::sync::atomic::AtomicUsize::new(0),
        });
        {
            let mut guard = chat.lock().await;
            let svc_a = guard.get(account.clone(), api()).await.unwrap();
            svc_a
                .store_me(&Me {
                    user_id: session_a.user_id,
                    handle: "alice".into(),
                    email: "alice@example.test".into(),
                })
                .await
                .unwrap();
            let stamp_a = account.session_stamp().await.unwrap();
            let t = SharedScriptTransport(transport.clone());
            let acc = account.clone();
            let st = svc_a.store.clone();
            let out = svc_a.outbound_signal();
            let ctrl = supervisor
                .start(
                    watcher_cancel.child_token(),
                    move |tok| {
                        SyncDriver::spawn_stamped(t, FakeChatApi, acc, st, stamp_a, out, tok)
                    },
                    |fwd| tokio::spawn(fwd),
                )
                .unwrap();
            guard.driver = Some(ctrl);
            guard.started_for = Some(stamp_a.identity);
        }
        tx_a.send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp {
                head: relay_domain::EventSeq(0),
            },
        }))
        .await
        .unwrap();
        while *state_rx.borrow_and_update() != SyncState::Live {
            state_rx.changed().await.unwrap();
        }

        // Sign out A, and hold the watcher's sign-out processing at the gate.
        account.logout().await.unwrap();
        arrived_rx.await.unwrap();

        // While sign-out of A is held back, offline-restore B and run chat() flow for B.
        api_fake.refresh_error(CoreError::Network);
        assert_eq!(account.restore(session_b.clone()).await, Ok(session_b));
        {
            let mut guard = chat.lock().await;
            let svc_b = guard.get(account.clone(), api()).await.unwrap();
            let stamp_b = account.session_stamp().await.unwrap();
            supervisor.clear_replaced();
            if let Some(prev_fwd) = supervisor.take_forwarder() {
                let _ = prev_fwd.await;
            }
            let t = SharedScriptTransport(transport.clone());
            let acc = account.clone();
            let st = svc_b.store.clone();
            let out = svc_b.outbound_signal();
            let ctrl = supervisor
                .start(
                    watcher_cancel.child_token(),
                    move |tok| {
                        SyncDriver::spawn_stamped(t, FakeChatApi, acc, st, stamp_b, out, tok)
                    },
                    |fwd| tokio::spawn(fwd),
                )
                .unwrap();
            guard.driver = Some(ctrl);
            guard.started_for = Some(stamp_b.identity);
        }
        tx_b.send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp {
                head: relay_domain::EventSeq(0),
            },
        }))
        .await
        .unwrap();
        while *state_rx.borrow_and_update() != SyncState::Live {
            state_rx.changed().await.unwrap();
        }

        // Now release the held-back sign-out of A and wait for reconciliation to finish.
        release_tx.send(()).unwrap();
        finished_rx.await.unwrap();

        // B stays active with its cached /me, live driver, and Live state.
        let svc_b = chat.lock().await.get(account.clone(), api()).await.unwrap();
        assert_eq!(svc_b.cached_me().await.unwrap(), Some(me_b));
        assert!(supervisor.is_live());
        assert!(!tx_b.is_closed());
        assert_eq!(*state_rx.borrow(), SyncState::Live);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[derive(Clone)]
    struct SharedScriptTransport(Arc<ScriptTransport>);
    impl SyncTransport for SharedScriptTransport {
        type Sender = ScriptSender;
        type Receiver = ScriptReceiver;
        async fn connect(&self, access: String) -> Result<(ScriptSender, ScriptReceiver), WsError> {
            self.0.connect(access).await
        }
    }

    struct FakeChatApi;
    impl crate::ChatApi for FakeChatApi {
        async fn open_direct(
            &self,
            _: String,
            _: String,
        ) -> Result<relay_protocol::http::ConversationSummary, CoreError> {
            Err(CoreError::Internal)
        }
        async fn list_conversations(
            &self,
            _: String,
            _: Option<String>,
        ) -> Result<relay_protocol::http::ConversationListResponse, CoreError> {
            Err(CoreError::Internal)
        }
        async fn history(
            &self,
            _: String,
            _: relay_domain::ConversationId,
            _: relay_protocol::http::HistoryQuery,
        ) -> Result<relay_protocol::http::ConversationMessagesResponse, CoreError> {
            Err(CoreError::Internal)
        }
    }
}
