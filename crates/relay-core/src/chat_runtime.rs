//! Lazy, account-scoped chat storage; the key is memory-only and never Debug.
use crate::{
    AccountApi, AccountService, ChatService, CoreError, EngineRuntime, NetworkAccountApi,
    NetworkChatApi, SessionIdentity, StoreHandle,
    account::session::{SessionSnapshot, SessionStamp},
    chat::{
        Me,
        drafts::Drafts,
        local_drafts::{ChatConfig, LocalDrafts, SharedConfig},
        store::RetiredStore,
        sync_driver::{CHAT_CHANGE_CAPACITY, ChatChange},
    },
    taste::TasteService,
};
use std::{future::Future, path::PathBuf, sync::Arc};

#[cfg(test)]
type MeDeleteHook = Arc<
    dyn Fn(
            relay_domain::UserId,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), CoreError>> + Send>>
        + Send
        + Sync,
>;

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
    PendingStatus, PreviewKind, PreviewState, ReceiptCursors, ReportedCursors,
};

pub(crate) struct ChatRuntime<B: AccountApi> {
    config: SharedConfig,
    session: Option<SessionStamp>,
    service: Option<(SessionStamp, Arc<ChatService<NetworkChatApi, B>>)>,
    /// The Memes service on the store of `service`; dropped with it.
    taste: Option<Arc<TasteService<B>>>,
    /// One slot is enough: `get` waits for it and empties it before installing another service.
    retired: Option<RetiredStore>,
    recovery: Arc<tokio::sync::Mutex<()>>,
    me_clear: Arc<tokio::sync::Mutex<()>>,
    driver: Option<Arc<DriverControl>>,
    /// Identity of the last started driver. A `4012` stop gates only this identity;
    /// another account or device starts normally (ADR-040).
    started_for: Option<SessionIdentity>,
    /// Shared with the driver supervisor, which sets it.
    pub(crate) paused: Arc<std::sync::atomic::AtomicBool>,
    changes: tokio::sync::broadcast::Sender<ChatChange>,
    #[cfg(test)]
    me_delete_hook: Option<MeDeleteHook>,
    /// Told when an open finds the retired store still busy.
    #[cfg(test)]
    barrier_blocked: Option<tokio::sync::mpsc::UnboundedSender<()>>,
    /// Lets the clean-up of drafts fail at the next open.
    #[cfg(test)]
    pub(crate) begin_fails: bool,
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
            config: SharedConfig::default(),
            session: None,
            service: None,
            taste: None,
            retired: None,
            recovery: Arc::new(tokio::sync::Mutex::new(())),
            me_clear: Arc::new(tokio::sync::Mutex::new(())),
            driver: None,
            started_for: None,
            paused: Arc::default(),
            changes,
            #[cfg(test)]
            me_delete_hook: None,
            #[cfg(test)]
            barrier_blocked: None,
            #[cfg(test)]
            begin_fails: false,
        }
    }

    /// What a sign-out needs of this runtime without its lock.
    pub(crate) fn local_drafts(&self) -> LocalDrafts {
        LocalDrafts::new(self.config.clone(), self.recovery.clone())
    }

    pub(crate) fn clear(&mut self) {
        self.stop_driver();
        self.started_for = None;
        self.session = None;
        self.drop_service();
        self.config.set(None);
    }

    /// The only way a service is dropped: the next open must wait for its store.
    fn drop_service(&mut self) {
        if let Some(taste) = self.taste.take() {
            taste.close();
        }
        if let Some((_, service)) = self.service.take() {
            self.retired = Some(service.store.retire());
        }
    }

    fn stop_driver(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.cancel();
        }
    }

    /// Reconcile the current account session snapshot with the chat runtime
    /// without awaiting, so the caller can hold the `identities` watch guard
    /// while updating `SyncState` atomically.
    fn reconcile(&mut self, current: SessionSnapshot) -> SessionReaction {
        match current {
            SessionSnapshot::Active(active) => {
                let lifts_gate = self.lifts_replaced_gate(current);
                self.session_changed(Some(active));
                if lifts_gate {
                    SessionReaction::ClearReplaced
                } else {
                    SessionReaction::None
                }
            }
            SessionSnapshot::SignedOut { .. } => {
                self.session_changed(None);
                SessionReaction::SignedOut
            }
        }
    }

    fn me_cleanup(&self) -> MeCleanup {
        MeCleanup {
            config: self.config.get(),
            changes: self.changes.clone(),
            me_clear: self.me_clear.clone(),
            #[cfg(test)]
            me_delete_hook: self.me_delete_hook.clone(),
            #[cfg(test)]
            lock_waiting: None,
        }
    }

    #[cfg(test)]
    async fn drain_pending_me_clear(&self, account: &AccountService<B>) {
        self.me_cleanup().drain(account).await;
    }

    async fn clear_pending_me_on_service(
        &self,
        account: &AccountService<B>,
        service: &ChatService<NetworkChatApi, B>,
        user_id: relay_domain::UserId,
    ) -> Result<(), CoreError> {
        let _guard = self.me_clear.lock().await;
        let Some(pending_gen) = account.pending_me_clear_for(user_id) else {
            return Ok(());
        };
        #[cfg(test)]
        if let Some(hook) = &self.me_delete_hook {
            hook(user_id).await?;
        }
        service.clear_me().await?;
        account.complete_me_clear(user_id, pending_gen);
        Ok(())
    }

    fn session_changed(&mut self, session: Option<SessionStamp>) {
        self.session = session;
        if self
            .service
            .as_ref()
            .is_some_and(|(current, _)| Some(*current) != session)
        {
            self.stop_driver();
            self.drop_service();
        }
    }

    /// Whether moving to `snapshot` leaves the last started driver's identity,
    /// lifting the `4012` gate (ADR-040). `SignedOut` never lifts it for the
    /// same identity.
    fn lifts_replaced_gate(&self, snapshot: SessionSnapshot) -> bool {
        matches!(
            snapshot,
            SessionSnapshot::Active(active) if self.started_for != Some(active.identity)
        )
    }

    pub(crate) fn configure(&mut self, data_dir: PathBuf, key: Vec<u8>) -> Result<(), CoreError> {
        let key = key.try_into().map_err(|_| CoreError::InvalidInput)?;
        if data_dir.as_os_str().is_empty() {
            return Err(CoreError::InvalidInput);
        }
        let config = Some(ChatConfig { data_dir, key });
        if self.config.get() != config {
            self.stop_driver();
            self.drop_service();
            self.config.set(config);
        }
        Ok(())
    }

    // The caller holds the chat mutex across open, serializing recovery and configuration.
    pub(crate) async fn get(
        &mut self,
        account: Arc<AccountService<B>>,
        api: NetworkChatApi,
    ) -> Result<Arc<ChatService<NetworkChatApi, B>>, CoreError> {
        let config = self.config.get().ok_or(CoreError::ChatNotConfigured)?;
        let stamp = match account.active_stamp().await {
            Ok(stamp) => stamp,
            Err(error) => {
                self.stop_driver();
                self.drop_service();
                self.session = None;
                return Err(error);
            }
        };
        self.session = Some(stamp);
        if let Some((current, service)) = &self.service
            && *current == stamp
        {
            if account
                .pending_me_clear_for(stamp.identity.user_id)
                .is_some()
            {
                let service = service.clone();
                let result = self
                    .clear_pending_me_on_service(&account, &service, stamp.identity.user_id)
                    .await;
                if account.active_stamp().await.ok() != Some(stamp) {
                    return Err(CoreError::NotSignedIn);
                }
                result?;
            }
            return Ok(service.clone());
        }
        self.stop_driver();
        self.drop_service();
        let recovery_path = config.database(stamp.identity.user_id);
        let key = config.key;
        // An old write that already passed its session check finishes before the new open.
        if let Some(retired) = &self.retired {
            retired
                .settle(
                    #[cfg(test)]
                    self.barrier_blocked.clone(),
                )
                .await?;
            self.retired = None;
        }
        let exclusive = self.recovery.clone().lock_owned().await;
        let opening_account = account.clone();
        #[cfg(test)]
        let begin_fails = std::mem::take(&mut self.begin_fails);
        let opened = tokio::task::spawn_blocking(move || {
            // Recovery cannot be aborted; retain serialization after caller cancellation.
            let _exclusive = exclusive;
            std::fs::create_dir_all(recovery_path.parent().ok_or(CoreError::InvalidInput)?)
                .map_err(|_| CoreError::Storage)?;
            let (mut store, outcome) = relay_storage::open_or_recover(&recovery_path, &key)?;
            // A sign-out that has begun keeps its mark. It writes the mark under the lock
            // held here, so it can't begin unseen between this question and the clean-up.
            let may_begin = opening_account.may_begin(stamp);
            #[cfg(test)]
            let may_begin = may_begin && !begin_fails;
            // A failure leaves the mark, which hides the drafts, and the chats still open.
            // Opening a draft tries again.
            let begun = may_begin && store.begin_session(stamp.identity.session_id).is_ok();
            Ok::<_, CoreError>((store, outcome, begun))
        })
        .await
        .map_err(|_| CoreError::Internal);
        if account.active_stamp().await.ok() != Some(stamp) {
            return Err(CoreError::NotSignedIn);
        }
        let (store, outcome, begun) = opened??;
        let store = StoreHandle::from_opened(store, outcome);
        let service = Arc::new(
            ChatService::new(api, account.clone(), stamp.identity.user_id, store)
                .with_changes(self.changes.clone())
                .with_drafts(Drafts::new(stamp, self.recovery.clone(), begun)),
        );
        if account
            .pending_me_clear_for(stamp.identity.user_id)
            .is_some()
        {
            let result = self
                .clear_pending_me_on_service(&account, &service, stamp.identity.user_id)
                .await;
            if account.active_stamp().await.ok() != Some(stamp) {
                return Err(CoreError::NotSignedIn);
            }
            result?;
        }
        self.service = Some((stamp, service.clone()));
        Ok(service)
    }
}

struct MeCleanup {
    config: Option<ChatConfig>,
    changes: tokio::sync::broadcast::Sender<ChatChange>,
    me_clear: Arc<tokio::sync::Mutex<()>>,
    #[cfg(test)]
    me_delete_hook: Option<MeDeleteHook>,
    /// Told when `drain` has to wait for the cleanup lock.
    #[cfg(test)]
    lock_waiting: Option<tokio::sync::mpsc::UnboundedSender<()>>,
}

/// Reports on `waiting` whenever `future` is polled and has to wait.
#[cfg(test)]
pub(crate) async fn report_if_pending<F: std::future::Future>(
    future: F,
    waiting: Option<&tokio::sync::mpsc::UnboundedSender<()>>,
) -> F::Output {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(|cx| {
        let poll = future.as_mut().poll(cx);
        if poll.is_pending()
            && let Some(waiting) = waiting
        {
            let _ = waiting.send(());
        }
        poll
    })
    .await
}

impl MeCleanup {
    async fn drain<B: AccountApi>(&self, account: &AccountService<B>) {
        if account.pending_me_clears().is_empty() {
            return;
        }
        let lock = self.me_clear.lock();
        #[cfg(test)]
        let lock = report_if_pending(lock, self.lock_waiting.as_ref());
        let _guard = lock.await;
        for (user_id, generation) in account.pending_me_clears() {
            if self.delete_me_for(account, user_id).await.is_ok() {
                account.complete_me_clear(user_id, generation);
            }
        }
    }

    async fn delete_me_for<B: AccountApi>(
        &self,
        account: &AccountService<B>,
        user_id: relay_domain::UserId,
    ) -> Result<(), CoreError> {
        let config = self.config.as_ref().ok_or(CoreError::ChatNotConfigured)?;
        let path = config.database(user_id);
        let probe = path.clone();
        let exists = tokio::task::spawn_blocking(move || probe.try_exists())
            .await
            .map_err(|_| CoreError::Internal)?;
        match exists {
            Ok(false) => return Ok(()),
            Ok(true) => {}
            Err(_) => return Err(CoreError::Storage),
        }
        #[cfg(test)]
        if let Some(hook) = &self.me_delete_hook {
            hook(user_id).await?;
        }
        let store = StoreHandle::open(path, config.key).await?;
        if store.run(|s| s.delete_setting(crate::chat::ME_KEY)).await?
            && account
                .session_snapshot()
                .active()
                .is_none_or(|s| s.identity.user_id == user_id)
        {
            let _ = self.changes.send(ChatChange::MeChanged);
        }
        Ok(())
    }
}

impl EngineRuntime {
    /// Check whether chat storage has been configured.
    pub async fn require_chat_configured(&self) -> Result<(), CoreError> {
        self.chat
            .lock()
            .await
            .config
            .get()
            .ok_or(CoreError::ChatNotConfigured)?;
        Ok(())
    }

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
        self.start_chat_driver(&mut chat, account, DriverStart::Ordinary)
            .await?;
        Ok(service)
    }

    /// The signed-in user's Memes service, opened at the first Memes call on
    /// the chat's store and closed with the chat service.
    pub async fn taste(&self) -> Result<Arc<TasteService<NetworkAccountApi>>, CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let taste_api = self.chat_api()?.0;
        let mut chat = self.chat.lock().await;
        chat.get(account.clone(), api).await?;
        if let Some(taste) = &chat.taste {
            return Ok(taste.clone());
        }
        // The user of the very session whose store this is.
        let (stamp, service) = chat.service.as_ref().ok_or(CoreError::InvalidState)?;
        let (user, store) = (stamp.identity.user_id, service.store.clone());
        let cancel = self.cancellation_token()?;
        let taste = TasteService::new(taste_api, account, store, user, cancel, |task| {
            self.spawn(task);
        })
        .await?;
        chat.taste = Some(taste.clone());
        Ok(taste)
    }

    /// The user's explicit reconnect: restart sync after a newer connection of
    /// this device replaced this one (`4012`, ADR-040), or retry after the
    /// connection failed (ADR-042, ADR-056) with a fresh failure count. The stored session,
    /// cursor and pending sends are reused. A running driver is left as it is.
    pub async fn chat_reconnect(&self) -> Result<(), CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let mut chat = self.chat.lock().await;
        chat.get(account.clone(), api).await?;
        self.start_chat_driver(&mut chat, account, DriverStart::Explicit)
            .await
    }

    /// Fetch `/me` and, when chat storage is configured, cache it (ADR-031).
    pub async fn account_me(&self) -> Result<Me, CoreError> {
        let account = self.account()?;
        let me_clear = self.chat.lock().await.me_clear.clone();
        fetch_me_for_session(&account, &me_clear, self.chat()).await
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
    /// (`PRO-030`, ADR-040, ADR-042). A late task exits without retiring or
    /// starting a driver once a newer pause or resume has happened.
    pub(crate) async fn resume_chat(&self, generation: u64) -> Result<(), CoreError> {
        #[cfg(test)]
        let _finished = {
            let gate = self
                .resume_gates
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            if let Some(gate) = gate {
                let _ = gate.entered.send(generation);
                let _ = gate.release.await;
                Some(crate::runtime::SendOnDrop(Some(gate.finished)))
            } else {
                None
            }
        };
        if !self.is_resume_current(generation)? {
            return Ok(());
        }
        let account = self.account()?;
        let mut chat = self.chat.lock().await;
        {
            let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
            if life.generation != generation
                || !matches!(
                    life.state,
                    crate::EngineState::Offline | crate::EngineState::Online
                )
            {
                return Ok(());
            }
            // Same lock order as in `run_session_watcher`, under `lifecycle` so no pause races.
            let sessions = account.identity_stream();
            let session = sessions.borrow();
            if session.active().is_none() {
                crate::chat::supervisor::publish_signed_out(&self.chat_state, &chat.paused);
            }
        }
        self.start_chat_driver(&mut chat, account, DriverStart::Resume(generation))
            .await
    }

    async fn start_chat_driver(
        &self,
        chat: &mut ChatRuntime<NetworkAccountApi>,
        account: Arc<AccountService<NetworkAccountApi>>,
        mode: DriverStart,
    ) -> Result<(), CoreError> {
        use crate::chat::{network::NetworkSyncTransport, sync_driver::SyncDriver};
        let explicit = !matches!(mode, DriverStart::Ordinary);
        match mode {
            DriverStart::Ordinary => {}
            DriverStart::Explicit => self.chat_supervisor.retire_replaced(),
            DriverStart::Resume(generation) => {
                let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
                if life.generation != generation
                    || !matches!(
                        life.state,
                        crate::EngineState::Offline | crate::EngineState::Online
                    )
                {
                    return Ok(());
                }
                self.chat_supervisor.retire_replaced();
            }
        }
        if self.chat_supervisor.is_live() {
            return Ok(());
        }
        if let Some(task) = self.chat_supervisor.take_forwarder() {
            #[cfg(test)]
            if let Some(tx) = self
                .awaiting_forwarder
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .take()
            {
                let _ = tx.send(());
            }
            let _ = task.await;
        }
        let life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if !matches!(
            life.state,
            crate::EngineState::Offline | crate::EngineState::Online
        ) {
            return Ok(());
        }
        if let DriverStart::Resume(generation) = mode
            && life.generation != generation
        {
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

#[derive(Clone, Copy)]
enum DriverStart {
    Ordinary,
    Explicit,
    Resume(u64),
}

/// Fetches `/me` and caches it in the service `select` opens (ADR-031). A session that
/// ended or was replaced meanwhile gets `NotSignedIn` and nothing is stored; token
/// rotation keeps the session.
async fn fetch_me_for_session<B: AccountApi>(
    account: &AccountService<B>,
    me_clear: &tokio::sync::Mutex<()>,
    select: impl Future<Output = Result<Arc<ChatService<NetworkChatApi, B>>, CoreError>>,
) -> Result<Me, CoreError> {
    fetch_me_for_session_gated(account, me_clear, select, std::future::ready(())).await
}

async fn fetch_me_for_session_gated<B: AccountApi>(
    account: &AccountService<B>,
    me_clear: &tokio::sync::Mutex<()>,
    select: impl Future<Output = Result<Arc<ChatService<NetworkChatApi, B>>, CoreError>>,
    before_request: impl Future<Output = ()>,
) -> Result<Me, CoreError> {
    let asked = account.session_stamp().await?;
    before_request.await;
    let me = account.me_for(asked).await?;
    let me = Me {
        user_id: me.user_id,
        handle: me.handle,
        email: me.email,
    };
    let chat = match select.await {
        Ok(chat) => Some(chat),
        Err(CoreError::ChatNotConfigured) => None,
        Err(error) => return Err(error),
    };
    // Sign-out cleanup takes this lock too: it either runs after the store below, or the
    // session has already changed here.
    let _guard = me_clear.lock().await;
    if account.session_snapshot().active() != Some(asked) {
        return Err(CoreError::NotSignedIn);
    }
    if let Some(chat) = chat {
        chat.store_me(&me).await?;
    }
    // The session can end during that write; a later change is inherent to any returned value.
    if account.session_snapshot().active() != Some(asked) {
        return Err(CoreError::NotSignedIn);
    }
    Ok(me)
}

async fn run_session_watcher<B: AccountApi>(
    account: Arc<AccountService<B>>,
    mut snapshots: tokio::sync::watch::Receiver<SessionSnapshot>,
    chat: Arc<tokio::sync::Mutex<ChatRuntime<B>>>,
    state: tokio::sync::watch::Sender<crate::chat::sync_driver::SyncState>,
    token: tokio_util::sync::CancellationToken,
    #[cfg(test)] on_cycle: Option<tokio::sync::mpsc::UnboundedSender<SessionSnapshot>>,
) {
    loop {
        tokio::select! {
            biased;
            _ = token.cancelled() => break,
            result = snapshots.changed() => {
                if result.is_err() { break; }
                let (_observed, cleanup) = {
                    let mut chat = chat.lock().await;
                    // Lock order: `identities` watch read guard -> `state` watch lock.
                    // AccountService only touches `identities` (never `state`), and
                    // DriverSupervisor/SyncDriver only touch `state` or drop the
                    // `identities` read guard before touching `state`, so no code
                    // takes these two locks in the opposite order.
                    let current = snapshots.borrow_and_update();
                    let snapshot = *current;
                    match chat.reconcile(snapshot) {
                        SessionReaction::None => {}
                        SessionReaction::ClearReplaced => {
                            crate::chat::supervisor::clear_replaced(&state);
                        }
                        SessionReaction::SignedOut => {
                            crate::chat::supervisor::publish_signed_out(&state, &chat.paused);
                        }
                    }
                    drop(current);
                    (snapshot, chat.me_cleanup())
                };
                cleanup.drain(&account).await;
                #[cfg(test)]
                if let Some(tx) = &on_cycle {
                    let _ = tx.send(_observed);
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, dead_code)]
#[path = "../tests/support/mod.rs"]
pub(crate) mod support;

#[cfg(test)]
#[allow(clippy::unwrap_used, dead_code)]
#[path = "../tests/support/loopback.rs"]
mod loopback;

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::account::session::SessionGeneration;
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
    use support::{Fake, stored, within};
    use tokio::sync::{mpsc, oneshot};

    #[tokio::test]
    async fn local_selection_and_cached_me_do_not_wait_for_authenticated_http() {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let account = Arc::new(AccountService::new(fake.clone()));
        account.restore(stored("first")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = chat.get(account.clone(), me_api()).await.unwrap();
        let me = Me {
            user_id: stored("").user_id,
            handle: "alice".into(),
            email: "a@example.test".into(),
        };
        service.store_me(&me).await.unwrap();
        let (mut accepted, release) = fake.gate_me();
        let request_account = account.clone();
        let request = tokio::spawn(async move { request_account.me().await });
        within("HTTP request", accepted.recv()).await.unwrap();
        assert_eq!(
            within("cached me", service.cached_me()).await.unwrap(),
            Some(me)
        );
        within(
            "open service selection",
            chat.get(account.clone(), me_api()),
        )
        .await
        .unwrap();
        chat.drop_service();
        drop(service);
        within("store opening", chat.get(account.clone(), me_api()))
            .await
            .unwrap();
        release.send(()).unwrap();
        within("HTTP completion", request).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn provisional_restore_waits_and_releases_on_all_exits() {
        for outcome in 0..4 {
            let fake = Fake::default();
            let account = Arc::new(AccountService::new(fake.clone()));
            if outcome == 1 {
                fake.refresh_error(CoreError::Network);
            }
            if outcome == 2 {
                fake.refresh_error(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::InvalidToken,
                ));
            }
            let (mut accepted, release) = fake.gate_refresh();
            let restoring = account.clone();
            let task = tokio::spawn(async move { restoring.restore(stored("first")).await });
            within("restore refresh", accepted.recv()).await.unwrap();
            let checking = account.clone();
            let stamp = queued(async move { checking.active_stamp().await }).await;
            if outcome == 3 {
                task.abort();
                let _ = task.await;
                drop(release);
            } else {
                release.send(()).unwrap();
                let result = within("restore", task).await.unwrap();
                assert_eq!(result.is_err(), outcome == 2);
            }
            let result = within("stamp after restore", stamp).await.unwrap();
            // same as before: a cancelled or failed restore retains its provisional session unless rejected.
            assert_eq!(result.is_err(), outcome == 2);
            assert_eq!(account.active_stamp().await.is_err(), outcome == 2);
        }
    }

    #[tokio::test]
    async fn selection_rejects_same_identity_replaced_while_opening() {
        for open_fails in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store");
            if open_fails {
                std::fs::write(&path, b"not a directory").unwrap();
            }
            let account = Arc::new(AccountService::new(Fake::default()));
            account.restore(stored("first")).await.unwrap();
            let mut chat = ChatRuntime::default();
            chat.configure(path, vec![7; 32]).unwrap();
            let recovery = chat.recovery.clone().lock_owned().await;
            let selecting_account = account.clone();
            let selection =
                queued(async move { chat.get(selecting_account, me_api()).await }).await;
            account.logout().await.unwrap();
            account.restore(stored("second")).await.unwrap();
            drop(recovery);
            assert!(matches!(
                within("selection after replacement", selection)
                    .await
                    .unwrap(),
                Err(CoreError::NotSignedIn)
            ));
        }
    }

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
        let stamp = |identity| SessionStamp {
            identity,
            generation: SessionGeneration::next(),
        };
        let mut chat = ChatRuntime::<Fake>::default();
        assert!(chat.lifts_replaced_gate(SessionSnapshot::Active(stamp(replaced.identity()))));
        chat.started_for = Some(replaced.identity());
        let rotated = StoredSession {
            refresh_token: "rotated-refresh".into(),
            ..replaced.clone()
        };
        assert_ne!(rotated.refresh_token, replaced.refresh_token);
        assert!(!chat.lifts_replaced_gate(SessionSnapshot::Active(stamp(rotated.identity()))));
        let signed_out = SessionSnapshot::SignedOut {
            generation: SessionGeneration::next(),
        };
        assert!(!chat.lifts_replaced_gate(signed_out));
        assert_eq!(chat.reconcile(signed_out), SessionReaction::SignedOut);
        assert_eq!(chat.started_for, Some(replaced.identity()));
        assert!(!chat.lifts_replaced_gate(SessionSnapshot::Active(stamp(replaced.identity()))));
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
            assert!(chat.lifts_replaced_gate(SessionSnapshot::Active(stamp(changed.identity()))));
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

    #[tokio::test]
    async fn the_memes_service_closes_with_the_chat_service() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let api = || ApiClient::new("http://127.0.0.1:8080".into()).unwrap();
        let store = chat
            .get(account.clone(), NetworkChatApi(api()))
            .await
            .unwrap()
            .store
            .clone();
        let cancel = tokio_util::sync::CancellationToken::new();
        let taste = TasteService::new(
            api(),
            account,
            store,
            stored("").user_id,
            cancel.clone(),
            drop,
        )
        .await
        .unwrap();
        chat.taste = Some(taste.clone());
        chat.session_changed(None);
        assert!(taste.is_closed());
        assert!(chat.taste.is_none());
        assert!(cancel.is_cancelled());
    }

    #[test]
    fn the_engine_opens_the_memes_service_once_and_closes_it_at_sign_out() {
        use crate::chat::local_drafts::tests::{engine, engine_store, on_engine};
        let dir = tempfile::tempdir().unwrap();
        let engine = engine();
        let (runner, path) = (engine.clone(), dir.path().to_path_buf());
        on_engine(&engine, async move {
            engine_store(&runner, path).await;
            let taste = runner.taste().await.unwrap();
            assert!(Arc::ptr_eq(&taste, &runner.taste().await.unwrap()));
            assert!(!taste.is_closed());
            // The revocation finds no server; the session is gone either way.
            let _ = runner.account().unwrap().logout().await;
            assert_eq!(runner.taste().await.err(), Some(CoreError::NotSignedIn));
            assert!(taste.is_closed());
        });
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
        assert_eq!(chat.reconcile(snapshot), SessionReaction::SignedOut);
        chat.drain_pending_me_clear(&account).await;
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
        chat_assert_active_reconcile(&mut restarted, active);
        assert!(restarted.service.is_none());
        account.clear().await;
        let signed_out = account.session_snapshot();
        assert_eq!(restarted.reconcile(signed_out), SessionReaction::SignedOut);
        restarted.drain_pending_me_clear(&account).await;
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
        assert_eq!(restarted.reconcile(signed_out), SessionReaction::SignedOut);
        restarted.drain_pending_me_clear(&account).await;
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
        async fn send_conversation_read(
            &self,
            _: relay_protocol::ConversationRead,
        ) -> Result<String, WsError> {
            Ok("read-1".into())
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

    fn chat_assert_active_reconcile(chat: &mut ChatRuntime<Fake>, active: SessionSnapshot) {
        assert_eq!(chat.reconcile(active), SessionReaction::ClearReplaced);
    }

    #[tokio::test]
    async fn late_sign_out_for_a_is_ignored_when_chat_runtime_is_on_b() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        account.restore(stored("refresh-a")).await.unwrap();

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
        assert_eq!(chat.reconcile(current), SessionReaction::None);
        assert!(!driver_token.is_cancelled());
        assert!(chat.service.is_some());
        assert_eq!(service_b.cached_me().await.unwrap(), Some(me_b));
    }

    #[tokio::test]
    async fn paused_cleanup_of_a_does_not_publish_signed_out_or_drop_b_service() {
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

        let session_a = stored("refresh-a");
        let mut session_b = stored("refresh-b");
        session_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        session_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        let me_b = Me {
            user_id: session_b.user_id,
            handle: "bob".into(),
            email: "bob@example.test".into(),
        };

        let (arrived_tx, arrived_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let (finished_tx, finished_rx) = oneshot::channel();
        let gate = Arc::new(std::sync::Mutex::new(Some((
            arrived_tx,
            release_rx,
            finished_tx,
        ))));
        let a_uid = session_a.user_id;
        {
            let mut guard = chat.lock().await;
            guard
                .configure(dir.path().to_path_buf(), vec![7; 32])
                .unwrap();
            guard.me_delete_hook = Some(Arc::new(move |uid| {
                let gate = gate.clone();
                Box::pin(async move {
                    let taken = if uid == a_uid {
                        gate.lock().unwrap_or_else(|e| e.into_inner()).take()
                    } else {
                        None
                    };
                    if let Some((arrived, release, finished)) = taken {
                        let _ = arrived.send(());
                        let _ = within("the release of A's deletion", release).await;
                        let _ = finished.send(());
                    }
                    Ok(())
                })
            }));
        }

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));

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
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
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
        within("sync state Live", async {
            while *state_rx.borrow_and_update() != SyncState::Live {
                state_rx.changed().await.unwrap();
            }
        })
        .await;

        // Sign out A, wait for SignedOut to publish and cleanup to pause inside A's deletion.
        account.logout().await.unwrap();
        within("A's deletion to start", arrived_rx).await.unwrap();
        within("sync state SignedOut", async {
            while *state_rx.borrow_and_update() != SyncState::SignedOut {
                state_rx.changed().await.unwrap();
            }
        })
        .await;

        // Record every state published from the moment B starts restoring.
        let mut observe_rx = state_rx.clone();
        observe_rx.borrow_and_update();
        let seen_states = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen_bg = seen_states.clone();
        let observer = tokio::spawn(async move {
            while observe_rx.changed().await.is_ok() {
                seen_bg
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(observe_rx.borrow().clone());
            }
        });

        // While cleanup of A is paused inside deletion, offline-restore B and open B's service.
        api_fake.refresh_error(CoreError::Network);
        assert_eq!(account.restore(session_b.clone()).await, Ok(session_b));
        let svc_b = {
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
            svc_b
        };
        tx_b.send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp {
                head: relay_domain::EventSeq(0),
            },
        }))
        .await
        .unwrap();
        within("sync state Live", async {
            while *state_rx.borrow_and_update() != SyncState::Live {
                state_rx.changed().await.unwrap();
            }
        })
        .await;

        // Release A's deletion and wait for both A's cycle and B's wakeup cycle to finish.
        release_tx.send(()).unwrap();
        within("A's deletion to finish", finished_rx).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(s) if s.identity.user_id == me_b.user_id
        ));

        observer.abort();
        let _ = observer.await;
        assert!(
            !seen_states
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&SyncState::SignedOut)
        );
        let current_b = chat.lock().await.get(account.clone(), api()).await.unwrap();
        assert!(Arc::ptr_eq(&svc_b, &current_b));
        assert_eq!(svc_b.cached_me().await.unwrap(), Some(me_b));
        assert!(supervisor.is_live());
        assert!(!tx_b.is_closed());
        assert_eq!(*state_rx.borrow(), SyncState::Live);
        assert!(account.pending_me_clears().is_empty());

        let a_store =
            relay_storage::Store::open(dir.path().join(format!("relay-{a_uid}.db")), &[7; 32])
                .unwrap();
        assert_eq!(a_store.setting(crate::chat::ME_KEY).unwrap(), None);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn second_logout_before_watcher_polls_still_clears_me() {
        let dir = tempfile::tempdir().unwrap();
        let api_fake = Fake::default();
        let account = Arc::new(AccountService::new(api_fake));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, _) = tokio::sync::watch::channel(SyncState::SignedOut);
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::with_changes(
            changes_tx,
        )));
        chat.lock()
            .await
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();

        let session_a = stored("refresh-a");
        account.restore(session_a.clone()).await.unwrap();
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
        }

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let snapshots = account.identity_stream();
        // Hold the chat mutex so the watcher cannot poll until both logouts happen.
        let guard = chat.lock().await;
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            snapshots,
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));

        account.logout().await.unwrap();
        account.logout().await.unwrap();
        drop(guard);

        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert!(account.pending_me_clears().is_empty());

        account.restore(session_a).await.unwrap();
        let svc_a = chat.lock().await.get(account.clone(), api()).await.unwrap();
        assert_eq!(svc_a.cached_me().await.unwrap(), None);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn sign_out_seen_only_after_other_user_restored_clears_a_me_without_touching_b() {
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

        let session_a = stored("refresh-a");
        let mut session_b = stored("refresh-b");
        session_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        session_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        let me_b = Me {
            user_id: session_b.user_id,
            handle: "bob".into(),
            email: "bob@example.test".into(),
        };

        account.restore(session_a.clone()).await.unwrap();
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
        }
        let snapshots = account.identity_stream();

        // A signs out, then B is restored and opened before the watcher polls.
        account.logout().await.unwrap();
        account.restore(session_b.clone()).await.unwrap();
        let (_tx_b, rx_b) = mpsc::channel(4);
        let transport = Arc::new(ScriptTransport {
            connections: std::sync::Mutex::new(vec![rx_b]),
            connects: std::sync::atomic::AtomicUsize::new(0),
        });
        let svc_b = {
            let mut guard = chat.lock().await;
            let svc_b = guard.get(account.clone(), api()).await.unwrap();
            svc_b.store_me(&me_b).await.unwrap();
            let stamp_b = account.session_stamp().await.unwrap();
            let t = SharedScriptTransport(transport.clone());
            let acc = account.clone();
            let st = svc_b.store.clone();
            let out = svc_b.outbound_signal();
            let ctrl = supervisor
                .start(
                    tokio_util::sync::CancellationToken::new(),
                    move |tok| {
                        SyncDriver::spawn_stamped(t, FakeChatApi, acc, st, stamp_b, out, tok)
                    },
                    |fwd| tokio::spawn(fwd),
                )
                .unwrap();
            guard.driver = Some(ctrl);
            guard.started_for = Some(stamp_b.identity);
            svc_b
        };
        _tx_b
            .send(Ok(ServerFrame::SyncCaughtUp {
                request_id: None,
                payload: SyncCaughtUp {
                    head: relay_domain::EventSeq(0),
                },
            }))
            .await
            .unwrap();
        within("sync state Live", async {
            while *state_rx.borrow_and_update() != SyncState::Live {
                state_rx.changed().await.unwrap();
            }
        })
        .await;

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            snapshots,
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(s) if s.identity.user_id == session_b.user_id
        ));

        assert!(supervisor.is_live());
        assert_eq!(*state_rx.borrow(), SyncState::Live);
        assert_eq!(svc_b.cached_me().await.unwrap(), Some(me_b));
        assert!(account.pending_me_clears().is_empty());

        // Later offline restore of A must show no old /me.
        api_fake.refresh_error(CoreError::Network);
        assert_eq!(account.restore(session_a.clone()).await, Ok(session_a));
        let svc_a = chat.lock().await.get(account.clone(), api()).await.unwrap();
        assert_eq!(svc_a.cached_me().await.unwrap(), None);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn failed_me_deletion_is_retried_on_next_wake_and_next_open() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, _) = tokio::sync::watch::channel(SyncState::SignedOut);
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::with_changes(
            changes_tx,
        )));

        let session_a = stored("refresh-a");
        let mut session_b = stored("refresh-b");
        session_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        session_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        let remaining_failures = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let failures_bg = remaining_failures.clone();
        {
            let mut guard = chat.lock().await;
            guard
                .configure(dir.path().to_path_buf(), vec![7; 32])
                .unwrap();
            guard.me_delete_hook = Some(Arc::new(move |_| {
                let failures = failures_bg.clone();
                Box::pin(async move {
                    if failures
                        .try_update(
                            std::sync::atomic::Ordering::SeqCst,
                            std::sync::atomic::Ordering::SeqCst,
                            |n| n.checked_sub(1),
                        )
                        .is_ok()
                    {
                        return Err(CoreError::Storage);
                    }
                    Ok(())
                })
            }));
        }

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));

        let me_a = Me {
            user_id: session_a.user_id,
            handle: "alice".into(),
            email: "alice@example.test".into(),
        };
        let a_path = dir.path().join(format!("relay-{}.db", session_a.user_id));

        // 1. Retry on next wake: fail on logout wake, succeed on next wake (B restore).
        account.restore(session_a.clone()).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        chat.lock()
            .await
            .get(account.clone(), api())
            .await
            .unwrap()
            .store_me(&me_a)
            .await
            .unwrap();
        remaining_failures.store(1, std::sync::atomic::Ordering::SeqCst);
        account.logout().await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert_eq!(account.pending_me_clears().len(), 1);
        assert!(
            relay_storage::Store::open(&a_path, &[7; 32])
                .unwrap()
                .setting(crate::chat::ME_KEY)
                .unwrap()
                .is_some()
        );

        account.restore(session_b).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        assert!(account.pending_me_clears().is_empty());
        assert_eq!(
            relay_storage::Store::open(&a_path, &[7; 32])
                .unwrap()
                .setting(crate::chat::ME_KEY)
                .unwrap(),
            None
        );

        // 2. Retry on next open: fail on logout wake, restore wake, and first open;
        //    the second open must clear /me before returning the service.
        account.restore(session_a.clone()).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        chat.lock()
            .await
            .get(account.clone(), api())
            .await
            .unwrap()
            .store_me(&me_a)
            .await
            .unwrap();
        remaining_failures.store(3, std::sync::atomic::Ordering::SeqCst);
        account.logout().await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        account.restore(session_a).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        assert_eq!(account.pending_me_clears().len(), 1);
        assert!(matches!(
            chat.lock().await.get(account.clone(), api()).await,
            Err(CoreError::Storage)
        ));
        assert_eq!(account.pending_me_clears().len(), 1);

        let svc_a = chat.lock().await.get(account.clone(), api()).await.unwrap();
        assert!(account.pending_me_clears().is_empty());
        assert_eq!(svc_a.cached_me().await.unwrap(), None);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn paused_cleanup_keeps_newer_sign_out_generation_for_same_user() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, _) = tokio::sync::watch::channel(SyncState::SignedOut);
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::with_changes(
            changes_tx,
        )));

        let session_a = stored("refresh-a");
        let (arrived_tx, arrived_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let (second_arrived_tx, second_arrived_rx) = oneshot::channel();
        let (second_release_tx, second_release_rx) = oneshot::channel();
        let gates = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from([
            (arrived_tx, release_rx),
            (second_arrived_tx, second_release_rx),
        ])));
        {
            let mut guard = chat.lock().await;
            guard
                .configure(dir.path().to_path_buf(), vec![7; 32])
                .unwrap();
            guard.me_delete_hook = Some(Arc::new(move |_| {
                let gates = gates.clone();
                Box::pin(async move {
                    let taken = gates.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    if let Some((arrived, release)) = taken {
                        let _ = arrived.send(());
                        let _ = within("the release of a deletion", release).await;
                    }
                    Ok(())
                })
            }));
        }

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat.clone(),
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));

        account.restore(session_a.clone()).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        chat.lock()
            .await
            .get(account.clone(), api())
            .await
            .unwrap()
            .store_me(&Me {
                user_id: session_a.user_id,
                handle: "alice".into(),
                email: "alice@example.test".into(),
            })
            .await
            .unwrap();

        account.logout().await.unwrap();
        within("the gen_1 deletion to start", arrived_rx)
            .await
            .unwrap();

        // While gen_1 cleanup is paused, A restores (gen_2) and signs out again.
        account.restore(session_a).await.unwrap();
        let gen_2 = account.session_stamp().await.unwrap().generation;
        account.logout().await.unwrap();

        release_tx.send(()).unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        // gen_1 completion must not drop gen_2; the next watcher cycle drains gen_2,
        // and is held inside that deletion while the entry is inspected.
        within("the gen_2 deletion to start", second_arrived_rx)
            .await
            .unwrap();
        assert_eq!(
            account.pending_me_clear_for(stored("x").user_id),
            Some(gen_2)
        );
        second_release_tx.send(()).unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert!(account.pending_me_clears().is_empty());

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    #[tokio::test]
    async fn signed_out_preserves_update_required_state() {
        let account = Arc::new(AccountService::new(Fake::default()));
        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, state_rx) = tokio::sync::watch::channel(SyncState::UpdateRequired);
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::with_changes(
            changes_tx,
        )));

        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let watcher_cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat,
            state_tx,
            watcher_cancel.clone(),
            Some(cycle_tx),
        ));

        account.restore(stored("refresh-a")).await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::Active(_)
        ));
        account.logout().await.unwrap();
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert_eq!(*state_rx.borrow(), SyncState::UpdateRequired);

        watcher_cancel.cancel();
        let _ = watcher.await;
    }

    /// A sign-out reaches the state twice: from the ending driver and from the session
    /// watcher. The watcher can be late, so a pause can come between the two.
    #[tokio::test]
    async fn late_sign_out_does_not_replace_the_paused_state() {
        const PAUSED: SyncState = SyncState::Offline { retry_in_ms: 0 };
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, mut state_rx) = tokio::sync::watch::channel(SyncState::SignedOut);
        let supervisor = DriverSupervisor::new(changes_tx.clone(), state_tx.clone());
        let mut runtime = ChatRuntime::with_changes(changes_tx);
        runtime.paused = supervisor.paused.clone();
        let chat = Arc::new(tokio::sync::Mutex::new(runtime));
        let (cycle_tx, mut cycle_rx) = mpsc::unbounded_channel();
        let cancel = tokio_util::sync::CancellationToken::new();
        let watcher = tokio::spawn(run_session_watcher(
            account.clone(),
            account.identity_stream(),
            chat.clone(),
            state_tx,
            cancel.clone(),
            Some(cycle_tx),
        ));
        account.restore(stored("first")).await.unwrap();
        within("a watcher cycle", cycle_rx.recv()).await.unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [7; 32])
            .await
            .unwrap();
        let stamp = account.session_stamp().await.unwrap();
        let (_frames, incoming) = mpsc::channel(4);
        let transport = SharedScriptTransport(Arc::new(ScriptTransport {
            connections: std::sync::Mutex::new(vec![incoming]),
            connects: std::sync::atomic::AtomicUsize::new(0),
        }));
        let driver_account = account.clone();
        supervisor
            .start(
                cancel.child_token(),
                move |token| {
                    let outbound = Arc::new(tokio::sync::Notify::new());
                    SyncDriver::spawn_stamped(
                        transport,
                        FakeChatApi,
                        driver_account,
                        store,
                        stamp,
                        outbound,
                        token,
                    )
                },
                |forwarder| tokio::spawn(forwarder),
            )
            .unwrap();

        // The watcher needs this lock, so only the ending driver publishes the sign-out.
        let held = chat.lock().await;
        account.logout().await.unwrap();
        within("the driver's SignedOut", async {
            while *state_rx.borrow_and_update() != SyncState::SignedOut {
                state_rx.changed().await.unwrap();
            }
        })
        .await;
        supervisor.pause();
        assert_eq!(*state_rx.borrow(), PAUSED);
        drop(held);
        assert!(matches!(
            within("a watcher cycle", cycle_rx.recv()).await.unwrap(),
            SessionSnapshot::SignedOut { .. }
        ));
        assert_eq!(*state_rx.borrow(), PAUSED, "after the late sign-out");

        // A login while paused leaves the state to the resume.
        account.restore(stored("second")).await.unwrap();
        within("a watcher cycle", cycle_rx.recv()).await.unwrap();
        assert_eq!(*state_rx.borrow(), PAUSED, "after the login");

        // Once resumed, the watcher alone publishes a real sign-out again.
        supervisor.resume();
        account.logout().await.unwrap();
        within("a watcher cycle", cycle_rx.recv()).await.unwrap();
        assert_eq!(*state_rx.borrow(), SyncState::SignedOut);

        cancel.cancel();
        watcher.await.unwrap();
    }

    #[tokio::test]
    async fn drain_does_not_delete_new_me_when_get_already_cleared_pending_sign_out() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        let api = || NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap());

        let session_a = stored("refresh-a");
        let old_me = Me {
            user_id: session_a.user_id,
            handle: "alice-old".into(),
            email: "old@example.test".into(),
        };
        let new_me = Me {
            user_id: session_a.user_id,
            handle: "alice-new".into(),
            email: "new@example.test".into(),
        };

        let (arrived_tx, arrived_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        // A second deletion can only be the drain acting on a list it read before the
        // lock; it is held until the new value is stored, so that it would remove it.
        let (stored_tx, stored_rx) = oneshot::channel();
        let gates = Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from([
            (arrived_tx, release_rx),
            (oneshot::channel().0, stored_rx),
        ])));
        let chat = Arc::new(tokio::sync::Mutex::new(ChatRuntime::default()));
        {
            let mut guard = chat.lock().await;
            guard
                .configure(dir.path().to_path_buf(), vec![7; 32])
                .unwrap();
            account.restore(session_a.clone()).await.unwrap();
            guard
                .get(account.clone(), api())
                .await
                .unwrap()
                .store_me(&old_me)
                .await
                .unwrap();
            guard.me_delete_hook = Some(Arc::new(move |_| {
                let gates = gates.clone();
                Box::pin(async move {
                    let taken = gates.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    if let Some((arrived, release)) = taken {
                        let _ = arrived.send(());
                        let _ = within("the release of a deletion", release).await;
                    }
                    Ok(())
                })
            }));
        }

        account.logout().await.unwrap();
        account.restore(session_a).await.unwrap();
        let mut cleanup = chat.lock().await.me_cleanup();
        let (waiting_tx, mut waiting_rx) = mpsc::unbounded_channel();
        cleanup.lock_waiting = Some(waiting_tx);

        let chat_bg = chat.clone();
        let account_bg = account.clone();
        let get_task =
            tokio::spawn(async move { chat_bg.lock().await.get(account_bg, api()).await });
        within("get to start the deletion", arrived_rx)
            .await
            .unwrap();

        let account_drain = account.clone();
        let drain_task = tokio::spawn(async move {
            cleanup.drain(&account_drain).await;
        });
        let waiting = within("the drain to reach the cleanup lock", waiting_rx.recv()).await;
        assert!(waiting.is_some(), "the drain ended without waiting");

        release_tx.send(()).unwrap();
        let svc = within("get to finish", get_task).await.unwrap().unwrap();
        svc.store_me(&new_me).await.unwrap();
        let _ = stored_tx.send(());
        within("the drain to finish", drain_task).await.unwrap();

        assert_eq!(svc.cached_me().await.unwrap(), Some(new_me));
    }

    /// Polls `future` until it first has to wait, so it is queued on what blocks it.
    async fn queued<T: Send + 'static>(
        future: impl Future<Output = T> + Send + 'static,
    ) -> tokio::task::JoinHandle<T> {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move { report_if_pending(future, Some(&tx)).await });
        within("a task to queue", rx.recv()).await.unwrap();
        task
    }

    /// An open `/me` fetch of A, held inside the server call.
    struct HeldFetch {
        dir: tempfile::TempDir,
        account: Arc<AccountService<Fake>>,
        chat: Arc<tokio::sync::Mutex<ChatRuntime<Fake>>>,
        changes: tokio::sync::broadcast::Receiver<ChatChange>,
        release: oneshot::Sender<()>,
        task: tokio::task::JoinHandle<Result<Me, CoreError>>,
    }

    fn me_api() -> NetworkChatApi {
        NetworkChatApi(ApiClient::new("http://127.0.0.1:8080".into()).unwrap())
    }

    async fn held_fetch(api: Fake) -> HeldFetch {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(api.clone()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut runtime = ChatRuntime::default();
        runtime
            .configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let changes = runtime.changes.subscribe();
        let me_clear = runtime.me_clear.clone();
        let chat = Arc::new(tokio::sync::Mutex::new(runtime));
        let (mut accepted, release) = api.gate_me();
        let (acc, runtime) = (account.clone(), chat.clone());
        let task = tokio::spawn(async move {
            let select = async { runtime.lock().await.get(acc.clone(), me_api()).await };
            fetch_me_for_session(&acc, &me_clear, select).await
        });
        within("the /me request", accepted.recv()).await.unwrap();
        HeldFetch {
            dir,
            account,
            chat,
            changes,
            release,
            task,
        }
    }

    fn cached_value(dir: &tempfile::TempDir, user: relay_domain::UserId) -> Option<String> {
        let path = dir.path().join(format!("relay-{user}.db"));
        if !path.exists() {
            return None;
        }
        relay_storage::Store::open(path, &[7; 32])
            .unwrap()
            .setting(crate::chat::ME_KEY)
            .unwrap()
    }

    #[tokio::test]
    async fn account_me_of_a_replaced_session_returns_and_stores_nothing() {
        let a = stored("refresh-a");
        let mut b = stored("refresh-b");
        b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        // Another account, then the same account signed in again.
        for next in [b, a.clone()] {
            let mut held = held_fetch(Fake::default()).await;
            let seeded = Me {
                user_id: next.user_id,
                handle: "seeded".into(),
                email: "seeded@example.test".into(),
            }
            .encode();
            if next.user_id != a.user_id {
                let path = held.dir.path().join(format!("relay-{}.db", next.user_id));
                relay_storage::Store::open(path, &[7; 32])
                    .unwrap()
                    .put_setting(crate::chat::ME_KEY, &seeded)
                    .unwrap();
            }
            // Both queue on the session lock the held request owns, in this order.
            let acc = held.account.clone();
            let logout = queued(async move { acc.logout().await }).await;
            let acc = held.account.clone();
            let session = next.clone();
            let restore = queued(async move { acc.restore(session).await }).await;

            held.release.send(()).unwrap();
            let result = within("the fetch", held.task).await.unwrap();
            within("logout", logout).await.unwrap().unwrap();
            within("restore", restore).await.unwrap().unwrap();

            assert_eq!(result, Err(CoreError::NotSignedIn));
            let expected = (next.user_id != a.user_id).then_some(seeded);
            assert_eq!(cached_value(&held.dir, next.user_id), expected);
            assert!(held.changes.try_recv().is_err());
        }
    }

    #[tokio::test]
    async fn account_me_after_sign_out_returns_and_stores_nothing() {
        let mut held = held_fetch(Fake::default()).await;
        let acc = held.account.clone();
        let logout = queued(async move { acc.logout().await }).await;

        held.release.send(()).unwrap();
        assert_eq!(
            within("the fetch", held.task).await.unwrap(),
            Err(CoreError::NotSignedIn)
        );
        within("logout", logout).await.unwrap().unwrap();
        assert_eq!(cached_value(&held.dir, stored("x").user_id), None);
        assert!(held.changes.try_recv().is_err());
    }

    #[tokio::test]
    async fn account_me_keeps_the_profile_across_a_token_rotation() {
        let api = Fake::default();
        api.me_errors([CoreError::Api(
            relay_protocol::http::HttpErrorCode::Unauthorized,
        )]);
        let held = held_fetch(api).await;
        let generation = held.account.session_snapshot().active();

        held.release.send(()).unwrap();
        let me = within("the fetch", held.task).await.unwrap().unwrap();

        assert!(matches!(
            &*held.account.session_stream().borrow(),
            crate::SessionEvent::Rotated(s) if s.refresh_token == "rotated-refresh"
        ));
        assert_eq!(held.account.session_snapshot().active(), generation);
        let service = held
            .chat
            .lock()
            .await
            .get(held.account.clone(), me_api())
            .await
            .unwrap();
        assert_eq!(service.cached_me().await.unwrap(), Some(me));
    }

    #[tokio::test]
    async fn account_me_checks_the_session_under_the_cleanup_lock() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = chat.get(account.clone(), me_api()).await.unwrap();
        let me_clear = chat.me_clear.clone();

        // Cleanup holds the lock; the session ends while the store waits for it.
        let guard = me_clear.lock().await;
        let (acc, lock) = (account.clone(), me_clear.clone());
        let task = queued(async move {
            fetch_me_for_session(&acc, &lock, std::future::ready(Ok(service))).await
        })
        .await;
        account.clear().await;
        drop(guard);

        assert_eq!(
            within("the fetch", task).await.unwrap(),
            Err(CoreError::NotSignedIn)
        );
        assert_eq!(cached_value(&dir, stored("x").user_id), None);
    }

    #[tokio::test]
    async fn account_me_signed_out_while_the_store_opens_stores_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let mut changes = chat.changes.subscribe();
        let me_clear = chat.me_clear.clone();
        let select = async {
            let service = chat.get(account.clone(), me_api()).await;
            account.clear().await;
            service
        };

        let result = fetch_me_for_session(&account, &me_clear, select).await;

        assert_eq!(result, Err(CoreError::NotSignedIn));
        assert_eq!(cached_value(&dir, stored("x").user_id), None);
        assert!(changes.try_recv().is_err());
    }

    #[tokio::test]
    async fn account_me_signed_out_during_the_store_write_returns_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = chat.get(account.clone(), me_api()).await.unwrap();
        let me_clear = chat.me_clear.clone();

        // Keep the store busy, so the profile write has to wait for it.
        let (busy_tx, busy_rx) = oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let store = service.store.clone();
        let holder = tokio::spawn(async move {
            store
                .run(move |_| {
                    let _ = busy_tx.send(());
                    let _ = release_rx.recv_timeout(std::time::Duration::from_secs(10));
                    Ok(())
                })
                .await
        });
        within("the store to be busy", busy_rx).await.unwrap();

        let acc = account.clone();
        let task = queued(async move {
            fetch_me_for_session(&acc, &me_clear, std::future::ready(Ok(service))).await
        })
        .await;
        account.clear().await;
        release_tx.send(()).unwrap();

        assert_eq!(
            within("the fetch", task).await.unwrap(),
            Err(CoreError::NotSignedIn)
        );
        within("the store holder", holder).await.unwrap().unwrap();
        // The write did run, so the sign-out came after the check before it; cleanup removes it.
        assert!(cached_value(&dir, stored("x").user_id).is_some());
        chat.drain_pending_me_clear(&account).await;
        assert_eq!(cached_value(&dir, stored("x").user_id), None);
    }

    /// Delivers scripted frames and tells when the last one has been taken.
    struct LastFrame {
        frames: std::sync::Mutex<Option<std::collections::VecDeque<ServerFrame>>>,
        taken: std::sync::Mutex<Option<oneshot::Sender<()>>>,
        go: std::sync::Mutex<Option<oneshot::Receiver<()>>>,
    }
    struct LastFrameReceiver {
        frames: std::collections::VecDeque<ServerFrame>,
        taken: Option<oneshot::Sender<()>>,
        go: Option<oneshot::Receiver<()>>,
    }
    impl SyncTransport for LastFrame {
        type Sender = ScriptSender;
        type Receiver = LastFrameReceiver;
        async fn connect(&self, _: String) -> Result<(ScriptSender, LastFrameReceiver), WsError> {
            let receiver = LastFrameReceiver {
                frames: self.frames.lock().unwrap().take().unwrap(),
                taken: self.taken.lock().unwrap().take(),
                go: self.go.lock().unwrap().take(),
            };
            Ok((ScriptSender, receiver))
        }
    }
    impl SyncReceiver for LastFrameReceiver {
        async fn recv(&mut self) -> Result<ServerFrame, WsError> {
            if let Some(go) = self.go.take() {
                go.await.unwrap();
            }
            let Some(frame) = self.frames.pop_front() else {
                return std::future::pending().await;
            };
            if self.frames.is_empty()
                && let Some(taken) = self.taken.take()
            {
                let _ = taken.send(());
            }
            Ok(frame)
        }
        async fn close(self) {}
    }

    /// A chat API whose conversation list is empty and tells that it was read.
    struct EmptyList(std::sync::Mutex<Option<oneshot::Sender<()>>>);
    impl crate::ChatApi for EmptyList {
        async fn conversation(
            &self,
            _: String,
            _: relay_domain::ConversationId,
        ) -> Result<relay_protocol::http::ConversationSummary, crate::CoreError> {
            Err(crate::CoreError::Network)
        }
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
            if let Some(read) = self.0.lock().unwrap().take() {
                let _ = read.send(());
            }
            Ok(relay_protocol::http::ConversationListResponse {
                conversations: Vec::new(),
                next_cursor: None,
            })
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

    /// Runs a driver until its write for `frames` is queued behind a held store
    /// thread, signs the same account in again, lets the new session write, then
    /// releases the thread. `queued_by_api` selects which signal marks the queueing.
    fn old_write_after_new_sign_in(frames: Vec<ServerFrame>, queued_by_api: bool, new_cursor: u64) {
        // One blocking thread: blocking jobs run one at a time, in the order queued.
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .max_blocking_threads(1)
            .build()
            .unwrap();
        runtime.block_on(async {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            let account = Arc::new(AccountService::new(Fake::default()));
            account.restore(stored("first")).await.unwrap();
            let session = account.session_stamp().await.unwrap();
            let store = StoreHandle::open(path.clone(), [7; 32]).await.unwrap();

            let (taken_tx, taken_rx) = oneshot::channel();
            let (go_tx, go_rx) = oneshot::channel();
            let (read_tx, read_rx) = oneshot::channel();
            let transport = LastFrame {
                frames: std::sync::Mutex::new(Some(frames.into())),
                taken: std::sync::Mutex::new(Some(taken_tx)),
                go: std::sync::Mutex::new(Some(go_rx)),
            };
            let mut handle = SyncDriver::spawn_stamped(
                transport,
                EmptyList(std::sync::Mutex::new(Some(read_tx))),
                account.clone(),
                store,
                session,
                Arc::new(tokio::sync::Notify::new()),
                tokio_util::sync::CancellationToken::new(),
            )
            .unwrap();
            within("the driver to connect", async {
                while *handle.state.borrow_and_update() != SyncState::CatchingUp {
                    handle.state.changed().await.unwrap();
                }
            })
            .await;

            let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
            let held = tokio::task::spawn_blocking(move || {
                let _ = release_rx.recv_timeout(std::time::Duration::from_secs(10));
            });
            go_tx.send(()).unwrap();
            if queued_by_api {
                within("the snapshot fetch", read_rx).await.unwrap();
            } else {
                within("the last frame", taken_rx).await.unwrap();
            }

            account.restore(stored("again")).await.unwrap();
            let conversation = relay_storage::ConversationRow {
                peer_deleted: false,
                id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
                peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                peer_handle: "peer".into(),
                last_sequence: relay_domain::SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            };
            let mut new_session = relay_storage::Store::open(&path, &[7; 32]).unwrap();
            new_session.upsert_conversation(&conversation).unwrap();
            new_session
                .apply_batch(&[], relay_domain::EventSeq(new_cursor), stored("").user_id)
                .unwrap();

            release_tx.send(()).unwrap();
            within("the held job", held).await.unwrap();
            // Queued after the old write, so it has run once this returns.
            within("the old write", tokio::task::spawn_blocking(|| ()))
                .await
                .unwrap();

            assert_eq!(
                new_session.cursor().unwrap(),
                relay_domain::EventSeq(new_cursor)
            );
            assert_eq!(new_session.conversations().unwrap(), vec![conversation]);
            assert!(handle.changes.try_recv().is_err());
        });
    }

    #[test]
    fn stale_batch_queued_before_a_new_sign_in_writes_nothing() {
        let delivered = relay_protocol::Event {
            event_seq: relay_domain::EventSeq(1),
            event_type: relay_protocol::EventType::MessageDelivered,
            conversation_id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
            message_id: None,
            sequence_number: None,
            actor_id: None,
        };
        old_write_after_new_sign_in(
            vec![
                ServerFrame::Event(delivered),
                ServerFrame::SyncCaughtUp {
                    request_id: None,
                    payload: SyncCaughtUp {
                        head: relay_domain::EventSeq(1),
                    },
                },
            ],
            false,
            // Behind the old batch: storage never moves a cursor backwards by itself.
            0,
        );
    }

    #[test]
    fn stale_snapshot_reset_queued_before_a_new_sign_in_writes_nothing() {
        let payload = relay_protocol::SyncResetRequired {
            head: Some(relay_domain::EventSeq(1)),
        };
        old_write_after_new_sign_in(
            vec![ServerFrame::SyncResetRequired {
                request_id: None,
                payload,
            }],
            true,
            5,
        );
    }

    #[tokio::test]
    async fn stale_session_during_profile_cleanup_gets_no_service() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh-a")).await.unwrap();
        account.clear().await;
        account.restore(stored("refresh-a")).await.unwrap();
        let mut other = stored("refresh-b");
        other.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        // Another account is restored while the pending profile cleanup runs.
        let acc = account.clone();
        chat.me_delete_hook = Some(Arc::new(move |_| {
            let (acc, other) = (acc.clone(), other.clone());
            Box::pin(async move { acc.restore(other).await.map(|_| ()) })
        }));

        let result = chat.get(account.clone(), me_api()).await;

        assert!(matches!(result, Err(CoreError::NotSignedIn)));
        assert!(chat.service.is_none());
    }

    #[tokio::test]
    async fn same_user_relogin_during_cleanup_rejects_the_old_generation() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("first")).await.unwrap();
        account.clear().await;
        account.restore(stored("again")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let acc = account.clone();
        chat.me_delete_hook = Some(Arc::new(move |_| {
            let acc = acc.clone();
            Box::pin(async move {
                acc.clear().await;
                acc.restore(stored("third")).await?;
                Err(CoreError::Storage)
            })
        }));
        assert!(matches!(
            chat.get(account, me_api()).await,
            Err(CoreError::NotSignedIn)
        ));
        assert!(chat.service.is_none());
    }

    #[tokio::test]
    async fn stale_stamp_starts_no_driver_and_leaves_the_next_start_free() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("first")).await.unwrap();
        let stale = account.session_stamp().await.unwrap();
        account.restore(stored("again")).await.unwrap();
        let current = account.session_stamp().await.unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [7; 32])
            .await
            .unwrap();
        let (changes_tx, _) = tokio::sync::broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state_tx, mut state) =
            tokio::sync::watch::channel(SyncState::Offline { retry_in_ms: 0 });
        let supervisor = DriverSupervisor::new(changes_tx, state_tx);
        let (_tx, rx) = mpsc::channel(4);
        let transport = Arc::new(ScriptTransport {
            connections: std::sync::Mutex::new(vec![rx]),
            connects: std::sync::atomic::AtomicUsize::new(0),
        });
        let start = |stamp| {
            let t = SharedScriptTransport(transport.clone());
            let (acc, st) = (account.clone(), store.clone());
            supervisor.start(
                tokio_util::sync::CancellationToken::new(),
                move |token| {
                    let outbound = Arc::new(tokio::sync::Notify::new());
                    SyncDriver::spawn_stamped(t, FakeChatApi, acc, st, stamp, outbound, token)
                },
                |forwarder| tokio::spawn(forwarder),
            )
        };

        assert!(start(stale).is_none());
        assert!(!supervisor.is_live());
        assert!(!state.has_changed().unwrap());

        assert!(start(current).is_some());
        assert!(supervisor.is_live());
        within("the new session's driver to connect", async {
            while *state.borrow_and_update() != SyncState::CatchingUp {
                state.changed().await.unwrap();
            }
        })
        .await;
    }

    /// An old write that has passed its session check is inside its operation when the
    /// same account signs in again; the next open must wait for it.
    async fn open_waits_for_the_old_write(signed_out_between: bool) {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("first")).await.unwrap();
        let session = account.session_stamp().await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let store = chat
            .get(account.clone(), me_api())
            .await
            .unwrap()
            .store
            .clone();

        let (inside_tx, inside_rx) = oneshot::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
        let finished = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (acc, done) = (account.clone(), finished.clone());
        let write = tokio::spawn(async move {
            let current = move || acc.session_snapshot() == SessionSnapshot::Active(session);
            store
                .run_if(current, move |s| {
                    let _ = inside_tx.send(());
                    let _ = release_rx.recv_timeout(std::time::Duration::from_secs(10));
                    let empty = relay_storage::Snapshot {
                        conversations: Vec::new(),
                        messages: Vec::new(),
                    };
                    let result = s.reset_snapshot(&empty, relay_domain::EventSeq(9));
                    done.store(true, std::sync::atomic::Ordering::SeqCst);
                    result
                })
                .await
        });
        within("the old write to start", inside_rx).await.unwrap();

        if signed_out_between {
            account.clear().await;
            let signed_out = account.session_snapshot();
            assert_eq!(chat.reconcile(signed_out), SessionReaction::SignedOut);
        }
        account.restore(stored("again")).await.unwrap();
        let (blocked_tx, mut blocked_rx) = mpsc::unbounded_channel();
        chat.barrier_blocked = Some(blocked_tx);
        let (acc, done) = (account.clone(), finished.clone());
        let open = tokio::spawn(async move {
            let service = chat.get(acc, me_api()).await;
            (service, done.load(std::sync::atomic::Ordering::SeqCst))
        });
        within("the open to block on the old write", blocked_rx.recv())
            .await
            .unwrap();
        release_tx.send(()).unwrap();

        let (service, old_write_had_finished) = within("the open", open).await.unwrap();
        assert!(old_write_had_finished);
        let service = service.unwrap();
        assert_eq!(within("the old write", write).await.unwrap(), Ok(Some(())));
        let conversation = relay_storage::ConversationRow {
            peer_deleted: false,
            id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
            peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            peer_handle: "peer".into(),
            last_sequence: relay_domain::SequenceNumber(0),
            last_activity: "2026-12-09T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        };
        let row = conversation.clone();
        service
            .store
            .run(move |s| {
                s.upsert_conversation(&row)?;
                s.apply_batch(&[], relay_domain::EventSeq(12), stored("").user_id)
            })
            .await
            .unwrap();
        assert_eq!(
            service.store.run(|s| s.cursor()).await.unwrap(),
            relay_domain::EventSeq(12)
        );
        assert_eq!(service.conversations().await.unwrap(), vec![conversation]);
    }

    #[tokio::test]
    async fn stale_write_in_flight_finishes_before_the_next_open() {
        open_waits_for_the_old_write(false).await;
    }

    #[tokio::test]
    async fn stale_write_in_flight_across_a_sign_out_finishes_before_the_next_open() {
        open_waits_for_the_old_write(true).await;
    }

    #[tokio::test]
    async fn stale_store_with_a_poisoned_lock_does_not_block_the_next_open() {
        let dir = tempfile::tempdir().unwrap();
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("first")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let service = chat.get(account.clone(), me_api()).await.unwrap();
        // An operation that panics leaves the lock poisoned.
        let poisoned: Result<(), CoreError> = service
            .store
            .run(|_| std::panic::resume_unwind(Box::new("poison")))
            .await;
        assert_eq!(poisoned, Err(CoreError::Internal));
        account.restore(stored("again")).await.unwrap();

        let next = within("the open", chat.get(account.clone(), me_api())).await;

        assert_eq!(next.unwrap().conversations().await.unwrap(), Vec::new());
        drop(service);
    }

    /// Told when the held request starts; releases it.
    type Hold = (oneshot::Sender<()>, oneshot::Receiver<()>);

    /// Records every request's access token; can hold one request or reject the first.
    #[derive(Clone, Default)]
    struct PagedChat {
        tokens: Arc<std::sync::Mutex<Vec<String>>>,
        hold: Arc<std::sync::Mutex<Option<Hold>>>,
        reject_first: bool,
    }

    impl PagedChat {
        async fn called(&self, access: String) -> Result<(), CoreError> {
            let first = {
                let mut tokens = self.tokens.lock().unwrap();
                tokens.push(access);
                tokens.len() == 1
            };
            let hold = self.hold.lock().unwrap().take();
            if let Some((started, release)) = hold {
                let _ = started.send(());
                let _ = within("the release of a request", release).await;
            }
            if first && self.reject_first {
                return Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::Unauthorized,
                ));
            }
            Ok(())
        }

        fn calls(&self) -> usize {
            self.tokens.lock().unwrap().len()
        }
    }

    fn summary(n: u8) -> relay_protocol::http::ConversationSummary {
        relay_protocol::http::ConversationSummary {
            id: format!("00000000-0000-0000-0000-0000000000{n:02}")
                .parse()
                .unwrap(),
            kind: relay_protocol::http::ConversationKind::Direct,
            peer: relay_protocol::http::ConversationPeer {
                user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                handle: "peer".into(),
                deleted: false,
            },
            last_sequence: relay_domain::SequenceNumber(1),
            last_read_sequence: None,
            peer_delivered_sequence: None,
            peer_read_sequence: None,
            contact_state: None,
            created_at: "2026-12-09T00:00:00Z".into(),
        }
    }

    impl crate::ChatApi for PagedChat {
        async fn conversation(
            &self,
            _: String,
            _: relay_domain::ConversationId,
        ) -> Result<relay_protocol::http::ConversationSummary, crate::CoreError> {
            Err(crate::CoreError::Network)
        }
        async fn open_direct(
            &self,
            access: String,
            _: String,
        ) -> Result<relay_protocol::http::ConversationSummary, CoreError> {
            self.called(access).await?;
            Ok(summary(10))
        }
        /// Two pages of one conversation each.
        async fn list_conversations(
            &self,
            access: String,
            cursor: Option<String>,
        ) -> Result<relay_protocol::http::ConversationListResponse, CoreError> {
            self.called(access).await?;
            Ok(relay_protocol::http::ConversationListResponse {
                conversations: vec![summary(if cursor.is_none() { 10 } else { 12 })],
                next_cursor: cursor.is_none().then(|| "2".into()),
            })
        }
        async fn history(
            &self,
            access: String,
            _: relay_domain::ConversationId,
            _: relay_protocol::http::HistoryQuery,
        ) -> Result<relay_protocol::http::ConversationMessagesResponse, CoreError> {
            self.called(access).await?;
            Ok(relay_protocol::http::ConversationMessagesResponse {
                messages: vec![relay_protocol::http::MessageSummary {
                    id: "00000000-0000-0000-0000-000000000031".parse().unwrap(),
                    sequence_number: relay_domain::SequenceNumber(1),
                    sender_id: stored("").user_id,
                    sender_device_id: stored("").device_id,
                    client_message_id: "00000000-0000-0000-0000-000000000021".parse().unwrap(),
                    content_type: "text/plain".into(),
                    body: Some("hello".into()),
                    created_at: "2026-12-09T00:00:00Z".into(),
                    parked: false,
                }],
                next_before: None,
            })
        }
    }

    #[derive(Debug, Clone, Copy)]
    enum Request {
        Refresh,
        OpenDirect,
        Messages,
    }
    const REQUESTS: [Request; 3] = [Request::Refresh, Request::OpenDirect, Request::Messages];

    async fn run_request(
        service: &ChatService<PagedChat, Fake>,
        request: Request,
    ) -> Result<(), CoreError> {
        match request {
            Request::Refresh => service.refresh_conversations().await,
            Request::OpenDirect => service.open_direct("peer".into()).await.map(|_| ()),
            Request::Messages => service.messages(summary(10).id, None, 1).await.map(|_| ()),
        }
    }

    /// User A's service. For history, A's store already knows the conversation.
    async fn service_of_a(
        dir: &tempfile::TempDir,
        api: PagedChat,
        request: Request,
    ) -> (Arc<AccountService<Fake>>, ChatService<PagedChat, Fake>) {
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh-a")).await.unwrap();
        let path = dir.path().join("a.db");
        if matches!(request, Request::Messages) {
            relay_storage::Store::open(&path, &[7; 32])
                .unwrap()
                .upsert_conversation(&relay_storage::ConversationRow {
                    peer_deleted: false,
                    id: summary(10).id,
                    peer_user_id: summary(10).peer.user_id,
                    peer_handle: "peer".into(),
                    last_sequence: relay_domain::SequenceNumber(1),
                    last_activity: "2026-12-09T00:00:00Z".into(),
                    created_at: None,
                    reported: relay_storage::ReportedCursors::default(),
                    contact_state: None,
                })
                .unwrap();
        }
        let store = StoreHandle::open(path, [7; 32]).await.unwrap();
        let service = ChatService::new(api, account.clone(), stored("").user_id, store);
        (account, service)
    }

    fn user_b() -> crate::StoredSession {
        let mut b = stored("refresh-b");
        b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        b
    }

    /// Nothing a request could have added is in the store.
    async fn assert_nothing_written(service: &ChatService<PagedChat, Fake>, request: Request) {
        let rows = service.conversations().await.unwrap();
        match request {
            Request::Messages => {
                let id = summary(10).id;
                let page = service.store.run(move |s| s.page(id, None, 10)).await;
                assert_eq!(page.unwrap(), Vec::new(), "{request:?}");
            }
            _ => assert_eq!(rows, Vec::new(), "{request:?}"),
        }
    }

    #[tokio::test]
    async fn chat_service_of_another_user_sends_no_request() {
        for request in REQUESTS {
            let dir = tempfile::tempdir().unwrap();
            let api = PagedChat::default();
            let (account, service) = service_of_a(&dir, api.clone(), request).await;
            account.restore(user_b()).await.unwrap();

            let result = run_request(&service, request).await;

            assert_eq!(result, Err(CoreError::NotSignedIn), "{request:?}");
            assert_eq!(api.calls(), 0, "{request:?}");
            assert_nothing_written(&service, request).await;
        }
    }

    #[tokio::test]
    async fn chat_service_writes_nothing_when_the_user_changes_during_a_request() {
        for request in REQUESTS {
            let dir = tempfile::tempdir().unwrap();
            let api = PagedChat::default();
            let (started_tx, started_rx) = oneshot::channel();
            let (release_tx, release_rx) = oneshot::channel();
            *api.hold.lock().unwrap() = Some((started_tx, release_rx));
            let (account, service) = service_of_a(&dir, api.clone(), request).await;
            let service = Arc::new(service);
            let held = service.clone();
            let task = tokio::spawn(async move { run_request(&held, request).await });
            within("the request", started_rx).await.unwrap();
            let acc = account.clone();
            let switch = queued(async move { acc.restore(user_b()).await }).await;
            release_tx.send(()).unwrap();

            let result = within("the call", task).await.unwrap();
            within("the switch", switch).await.unwrap().unwrap();

            assert_eq!(result, Err(CoreError::NotSignedIn), "{request:?}");
            assert_eq!(api.calls(), 1, "{request:?}");
            assert_nothing_written(&service, request).await;
        }
    }

    #[tokio::test]
    async fn chat_service_stops_paging_when_the_user_changes_between_pages() {
        let dir = tempfile::tempdir().unwrap();
        let api = PagedChat::default();
        let (started_tx, started_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        *api.hold.lock().unwrap() = Some((started_tx, release_rx));
        let (account, mut service) = service_of_a(&dir, api.clone(), Request::Refresh).await;
        let (writing_tx, mut writing_rx) = mpsc::unbounded_channel();
        service.write_waiting = Some(writing_tx);
        let service = Arc::new(service);
        // Hold the store, so the first page's write waits after its request.
        let (busy_tx, busy_rx) = oneshot::channel();
        let (free_tx, free_rx) = std::sync::mpsc::channel::<()>();
        let store = service.store.clone();
        let holder = tokio::spawn(async move {
            store
                .run(move |_| {
                    let _ = busy_tx.send(());
                    let _ = free_rx.recv_timeout(std::time::Duration::from_secs(10));
                    Ok(())
                })
                .await
        });
        within("the store to be busy", busy_rx).await.unwrap();
        let held = service.clone();
        let task = tokio::spawn(async move { held.refresh_conversations().await });
        within("the first request", started_rx).await.unwrap();
        release_tx.send(()).unwrap();
        // The first page passed the check and its write is queued behind the held store.
        within("the page write", writing_rx.recv()).await.unwrap();
        account.restore(user_b()).await.unwrap();
        free_tx.send(()).unwrap();

        let result = within("the refresh", task).await.unwrap();
        within("the store holder", holder).await.unwrap().unwrap();

        // The first page passed the check and is A's own data, so its write still lands in
        // A's store after the switch. The second page is never requested.
        assert_eq!(result, Err(CoreError::NotSignedIn));
        assert_eq!(api.calls(), 1);
        let rows = service.conversations().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, summary(10).id);
    }

    #[tokio::test]
    async fn chat_service_keeps_working_for_its_user_across_a_rotation() {
        for request in REQUESTS {
            let dir = tempfile::tempdir().unwrap();
            let api = PagedChat {
                reject_first: true,
                ..PagedChat::default()
            };
            let (account, service) = service_of_a(&dir, api.clone(), request).await;
            // A new session of the same user; the rejected first request rotates it.
            account.restore(stored("again")).await.unwrap();
            let before = account.session_stamp().await.unwrap();

            run_request(&service, request).await.unwrap();

            assert!(api.calls() >= 2, "{request:?}");
            assert_eq!(account.session_stamp().await.unwrap(), before);
            assert!(!service.conversations().await.unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn account_me_switch_between_stamp_and_request_sends_no_request_with_new_token() {
        let dir = tempfile::tempdir().unwrap();
        let api = Fake::default();
        let account = Arc::new(AccountService::new(api.clone()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let mut changes = chat.changes.subscribe();
        let me_clear = chat.me_clear.clone();
        let chat = Arc::new(tokio::sync::Mutex::new(chat));

        let (stamped_tx, stamped_rx) = oneshot::channel();
        let (proceed_tx, proceed_rx) = oneshot::channel();
        let (acc, runtime) = (account.clone(), chat.clone());
        let task = tokio::spawn(async move {
            let select = async { runtime.lock().await.get(acc.clone(), me_api()).await };
            fetch_me_for_session_gated(&acc, &me_clear, select, async {
                let _ = stamped_tx.send(());
                let _ = proceed_rx.await;
            })
            .await
        });
        within("the session stamp to be read", stamped_rx)
            .await
            .unwrap();

        let mut user_b = stored("refresh-b");
        user_b.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
        user_b.session_id = "00000000-0000-0000-0000-000000000098".parse().unwrap();
        api.refresh_response(relay_protocol::http::RefreshResponse {
            access_token: "access-b".into(),
            refresh_token: "refresh-b-rotated".into(),
            access_expires_at: "2099-01-01T00:00:00Z".into(),
        });
        account.restore(user_b.clone()).await.unwrap();
        let calls_before = api.calls().len();
        proceed_tx.send(()).unwrap();

        let result = within("the fetch", task).await.unwrap();
        assert_eq!(result, Err(CoreError::NotSignedIn));
        assert!(
            !api.calls()[calls_before..]
                .iter()
                .any(|call| call.starts_with("me:")),
            "expected no /me request after switch, got {:?}",
            &api.calls()[calls_before..]
        );
        assert_eq!(cached_value(&dir, stored("x").user_id), None);
        assert_eq!(cached_value(&dir, user_b.user_id), None);
        assert!(changes.try_recv().is_err());
    }

    #[tokio::test]
    async fn account_me_relogin_same_user_between_stamp_and_request_sends_no_request() {
        let dir = tempfile::tempdir().unwrap();
        let api = Fake::default();
        let account = Arc::new(AccountService::new(api.clone()));
        account.restore(stored("refresh-a")).await.unwrap();
        let mut chat = ChatRuntime::default();
        chat.configure(dir.path().to_path_buf(), vec![7; 32])
            .unwrap();
        let me_clear = chat.me_clear.clone();
        let chat = Arc::new(tokio::sync::Mutex::new(chat));

        let (stamped_tx, stamped_rx) = oneshot::channel();
        let (proceed_tx, proceed_rx) = oneshot::channel();
        let (acc, runtime) = (account.clone(), chat.clone());
        let task = tokio::spawn(async move {
            let select = async { runtime.lock().await.get(acc.clone(), me_api()).await };
            fetch_me_for_session_gated(&acc, &me_clear, select, async {
                let _ = stamped_tx.send(());
                let _ = proceed_rx.await;
            })
            .await
        });
        within("the session stamp to be read", stamped_rx)
            .await
            .unwrap();

        account.clear().await;
        api.refresh_response(relay_protocol::http::RefreshResponse {
            access_token: "access-a2".into(),
            refresh_token: "refresh-a2-rotated".into(),
            access_expires_at: "2099-01-01T00:00:00Z".into(),
        });
        account.restore(stored("refresh-a2")).await.unwrap();
        let calls_before = api.calls().len();
        proceed_tx.send(()).unwrap();

        let result = within("the fetch", task).await.unwrap();
        assert_eq!(result, Err(CoreError::NotSignedIn));
        assert!(
            !api.calls()[calls_before..]
                .iter()
                .any(|call| call.starts_with("me:")),
            "expected no /me request after same-user relogin, got {:?}",
            &api.calls()[calls_before..]
        );
    }

    mod resume_races {
        use super::*;
        use crate::{chat::sync_driver::SyncHandle, runtime::ResumeGate};
        use loopback::{LoopbackServer, WS_CLOSE_4012, WS_LIVE};
        use std::sync::atomic::Ordering;

        fn run_on(engine: &Arc<EngineRuntime>, f: impl Future<Output = ()> + Send + 'static) {
            let (done, rx) = std::sync::mpsc::channel();
            engine.spawn(async move {
                f.await;
                let _ = done.send(());
            });
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap();
        }

        fn wait_state(engine: &Arc<EngineRuntime>, want: SyncState) {
            let runner = engine.clone();
            run_on(engine, async move {
                let mut state = runner.chat_state();
                within("chat state", async {
                    while *state.borrow_and_update() != want {
                        state.changed().await.unwrap();
                    }
                })
                .await;
            });
        }

        fn wait_retired(engine: &Arc<EngineRuntime>, want: SyncState) {
            wait_state(engine, want);
            let runner = engine.clone();
            run_on(engine, async move {
                let forwarder = runner.chat_supervisor.take_forwarder().unwrap();
                within("driver forwarder retirement", forwarder)
                    .await
                    .unwrap();
            });
        }

        fn push_resume_gate(
            engine: &EngineRuntime,
        ) -> (
            oneshot::Receiver<u64>,
            oneshot::Sender<()>,
            oneshot::Receiver<()>,
        ) {
            let (entered_tx, entered_rx) = oneshot::channel();
            let (release_tx, release_rx) = oneshot::channel();
            let (finished_tx, finished_rx) = oneshot::channel();
            engine.resume_gates.lock().unwrap().push_back(ResumeGate {
                entered: entered_tx,
                release: release_rx,
                finished: finished_tx,
            });
            (entered_rx, release_tx, finished_rx)
        }

        fn setup_signed_in_engine(
            server: &LoopbackServer,
            dir: &std::path::Path,
        ) -> Arc<EngineRuntime> {
            let engine = EngineRuntime::start_isolated(crate::EngineConfig {
                server_url: server.url.clone(),
                platform: "android".into(),
                device_name: None,
            })
            .unwrap();
            let runner = engine.clone();
            let data = dir.to_path_buf();
            run_on(&engine, async move {
                runner.chat_configure(data, vec![1; 32]).await.unwrap();
                runner
                    .account()
                    .unwrap()
                    .restore(stored("refresh-1"))
                    .await
                    .unwrap();
                runner.chat().await.unwrap();
            });
            engine
        }

        #[test]
        fn late_resume_after_newer_pair_does_not_restart_4012_driver_and_reconnect_still_works() {
            let server = LoopbackServer::spawn();
            let dir = tempfile::tempdir().unwrap();
            let engine = setup_signed_in_engine(&server, dir.path());
            wait_state(&engine, SyncState::Live);

            // Pair 1: hold the first resume task before it runs `resume_chat`.
            let (entered_rx, release_tx, finished_rx) = push_resume_gate(&engine);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("first resume to reach gate", entered_rx)
                    .await
                    .unwrap();
            });

            // Pair 2: latest resume takes effect, starts driver 2, and hits 4012.
            server.ws_mode.store(WS_CLOSE_4012, Ordering::SeqCst);
            engine.pause().unwrap();
            engine.resume().unwrap();
            wait_retired(&engine, SyncState::Replaced);
            assert!(!engine.chat_supervisor.is_live());
            let upgrades_before_late_resume = server.ws.load(Ordering::SeqCst);
            assert_eq!(upgrades_before_late_resume, 2);

            // Releasing the stale first task must neither retire nor start a driver.
            release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("stale resume task to finish", finished_rx)
                    .await
                    .unwrap();
            });
            assert_eq!(
                server.ws.load(Ordering::SeqCst),
                upgrades_before_late_resume
            );
            assert_eq!(*engine.chat_state().borrow(), SyncState::Replaced);
            assert!(!engine.chat_supervisor.is_live());

            // Explicit user reconnect still restarts after 4012.
            server.ws_mode.store(WS_LIVE, Ordering::SeqCst);
            let runner = engine.clone();
            run_on(&engine, async move {
                runner.chat_reconnect().await.unwrap();
            });
            wait_state(&engine, SyncState::Live);
            assert_eq!(server.ws.load(Ordering::SeqCst), 3);

            engine.shutdown().unwrap();
        }

        #[test]
        fn late_resume_after_second_pause_does_not_retire_or_start_driver() {
            let server = LoopbackServer::spawn();
            server.ws_mode.store(WS_CLOSE_4012, Ordering::SeqCst);
            let dir = tempfile::tempdir().unwrap();
            let engine = setup_signed_in_engine(&server, dir.path());
            wait_retired(&engine, SyncState::Replaced);
            assert!(!engine.chat_supervisor.is_live());
            assert_eq!(server.ws.load(Ordering::SeqCst), 1);

            let (entered_rx, release_tx, finished_rx) = push_resume_gate(&engine);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("resume task to reach gate", entered_rx)
                    .await
                    .unwrap();
            });

            // A second pause happens before the resume task executes.
            engine.pause().unwrap();
            assert_eq!(engine.state().unwrap(), crate::EngineState::Paused);

            release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("stale resume task to finish", finished_rx)
                    .await
                    .unwrap();
            });
            assert_eq!(engine.state().unwrap(), crate::EngineState::Paused);
            assert_eq!(server.ws.load(Ordering::SeqCst), 1);
            assert_eq!(*engine.chat_state().borrow(), SyncState::Replaced);
            assert!(!engine.chat_supervisor.is_live());

            // A subsequent resume becomes the latest and starts the driver.
            server.ws_mode.store(WS_LIVE, Ordering::SeqCst);
            engine.resume().unwrap();
            wait_state(&engine, SyncState::Live);
            assert_eq!(server.ws.load(Ordering::SeqCst), 2);

            engine.shutdown().unwrap();
        }

        #[test]
        fn late_resume_after_second_pause_leaves_pending_forwarder_untouched() {
            let server = LoopbackServer::spawn();
            let dir = tempfile::tempdir().unwrap();
            let engine = EngineRuntime::start_isolated(crate::EngineConfig {
                server_url: server.url.clone(),
                platform: "android".into(),
                device_name: None,
            })
            .unwrap();
            let runner = engine.clone();
            let data = dir.path().to_path_buf();
            let (fwd_changes_tx, fwd_changes_rx) = tokio::sync::broadcast::channel(4);
            let (fwd_state_tx, fwd_state_rx) = tokio::sync::watch::channel(SyncState::Connecting);
            run_on(&engine, async move {
                runner.chat_configure(data, vec![1; 32]).await.unwrap();
                runner
                    .account()
                    .unwrap()
                    .restore(stored("refresh-1"))
                    .await
                    .unwrap();
                runner.chat_service().await.unwrap();
                runner
                    .chat_supervisor
                    .start_explicit(
                        tokio_util::sync::CancellationToken::new(),
                        move |_| Some(SyncHandle::from_channels(fwd_changes_rx, fwd_state_rx)),
                        |f| runner.spawn(f),
                    )
                    .unwrap();
            });
            fwd_state_tx.send_replace(SyncState::Replaced);
            wait_state(&engine, SyncState::Replaced);

            let (entered_rx, release_tx, finished_rx) = push_resume_gate(&engine);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("resume task to reach gate", entered_rx)
                    .await
                    .unwrap();
            });
            engine.pause().unwrap();

            // Releasing the stale resume task must exit without taking/awaiting the forwarder.
            release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("stale resume task to finish", finished_rx)
                    .await
                    .unwrap();
            });
            let forwarder = engine.chat_supervisor.take_forwarder();
            assert!(forwarder.is_some());
            drop(fwd_changes_tx);
            drop(fwd_state_tx);
            if let Some(task) = forwarder {
                run_on(&engine, async move {
                    within("forwarder exit", task).await.unwrap();
                });
            }
            assert_eq!(server.ws.load(Ordering::SeqCst), 0);

            engine.shutdown().unwrap();
        }

        #[test]
        fn late_resume_blocked_on_forwarder_does_not_start_after_newer_pair() {
            let server = LoopbackServer::spawn();
            let dir = tempfile::tempdir().unwrap();
            let engine = EngineRuntime::start_isolated(crate::EngineConfig {
                server_url: server.url.clone(),
                platform: "android".into(),
                device_name: None,
            })
            .unwrap();
            let runner = engine.clone();
            let data = dir.path().to_path_buf();
            let (fwd_changes_tx, fwd_changes_rx) = tokio::sync::broadcast::channel(4);
            let (fwd_state_tx, fwd_state_rx) = tokio::sync::watch::channel(SyncState::Connecting);
            run_on(&engine, async move {
                runner.chat_configure(data, vec![1; 32]).await.unwrap();
                runner
                    .account()
                    .unwrap()
                    .restore(stored("refresh-1"))
                    .await
                    .unwrap();
                // Open the service without starting a live network driver yet.
                runner.chat_service().await.unwrap();
                runner
                    .chat_supervisor
                    .start_explicit(
                        tokio_util::sync::CancellationToken::new(),
                        move |_| Some(SyncHandle::from_channels(fwd_changes_rx, fwd_state_rx)),
                        |f| runner.spawn(f),
                    )
                    .unwrap();
            });
            fwd_state_tx.send_replace(SyncState::Replaced);
            wait_state(&engine, SyncState::Replaced);

            let (awaiting_tx, awaiting_rx) = oneshot::channel();
            *engine.awaiting_forwarder.lock().unwrap() = Some(awaiting_tx);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("first resume to await forwarder", awaiting_rx)
                    .await
                    .unwrap();
            });

            // While the first resume awaits the old forwarder, a newer pause/resume runs.
            // Hold the second resume at its gate so we can verify the first resume starts nothing.
            let (second_entered_rx, second_release_tx, second_finished_rx) =
                push_resume_gate(&engine);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("second resume to reach gate", second_entered_rx)
                    .await
                    .unwrap();
            });
            // Let the old forwarder exit; once `chat` lock is acquirable, the first resume exited.
            drop(fwd_changes_tx);
            drop(fwd_state_tx);
            let runner = engine.clone();
            run_on(&engine, async move {
                let _guard = runner.chat.lock().await;
            });
            assert_eq!(server.ws.load(Ordering::SeqCst), 0);
            assert_eq!(*engine.chat_state().borrow(), SyncState::Replaced);

            // Releasing the latest resume starts the driver.
            second_release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("second resume to finish", second_finished_rx)
                    .await
                    .unwrap();
            });
            wait_state(&engine, SyncState::Live);
            assert_eq!(server.ws.load(Ordering::SeqCst), 1);

            engine.shutdown().unwrap();
        }

        #[test]
        fn late_resume_while_signed_out_respects_pause_and_latest_publishes_signed_out() {
            let server = LoopbackServer::spawn();
            let dir = tempfile::tempdir().unwrap();
            let engine = setup_signed_in_engine(&server, dir.path());
            wait_state(&engine, SyncState::Live);

            let runner = engine.clone();
            run_on(&engine, async move {
                runner.account().unwrap().logout().await.unwrap();
            });
            wait_retired(&engine, SyncState::SignedOut);

            // Second pause before the first resume runs must keep the paused state.
            let (entered_rx, release_tx, finished_rx) = push_resume_gate(&engine);
            engine.pause().unwrap();
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("resume task to reach gate", entered_rx)
                    .await
                    .unwrap();
            });
            engine.pause().unwrap();
            assert_eq!(
                *engine.chat_state().borrow(),
                SyncState::Offline { retry_in_ms: 0 }
            );
            release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("stale resume task to finish", finished_rx)
                    .await
                    .unwrap();
            });
            assert_eq!(
                *engine.chat_state().borrow(),
                SyncState::Offline { retry_in_ms: 0 }
            );

            // Two quick pause/resume pairs while signed out: latest publishes SignedOut.
            let (entered_rx, release_tx, finished_rx) = push_resume_gate(&engine);
            engine.resume().unwrap();
            run_on(&engine, async move {
                within("first signed-out resume at gate", entered_rx)
                    .await
                    .unwrap();
            });
            engine.pause().unwrap();
            engine.resume().unwrap();
            wait_state(&engine, SyncState::SignedOut);
            release_tx.send(()).unwrap();
            run_on(&engine, async move {
                within("late signed-out resume to finish", finished_rx)
                    .await
                    .unwrap();
            });
            assert_eq!(*engine.chat_state().borrow(), SyncState::SignedOut);

            engine.shutdown().unwrap();
        }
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
        async fn conversation(
            &self,
            _: String,
            _: relay_domain::ConversationId,
        ) -> Result<relay_protocol::http::ConversationSummary, crate::CoreError> {
            Err(crate::CoreError::Network)
        }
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
