//! Lazy, account-scoped chat storage; the key is memory-only and never Debug.
use crate::{
    AccountApi, AccountService, ChatService, CoreError, EngineRuntime, NetworkAccountApi,
    NetworkChatApi, SessionEvent, SessionIdentity, StoreHandle,
};
use std::{path::PathBuf, sync::Arc};

pub(crate) struct DriverControl {
    token: tokio_util::sync::CancellationToken,
    publication: std::sync::Mutex<()>,
}

impl DriverControl {
    pub(crate) fn cancel(&self) {
        let _guard = self.publication.lock().unwrap_or_else(|e| e.into_inner());
        self.token.cancel();
    }

    fn publish(&self, action: impl FnOnce()) {
        let _guard = self.publication.lock().unwrap_or_else(|e| e.into_inner());
        if !self.token.is_cancelled() {
            action();
        }
    }
}

// Re-export storage values for bridge mapping without a second storage dependency (ARC-009).
pub use relay_storage::{ConfirmedMessage, ConversationRow, PendingSend, PendingStatus};

#[derive(PartialEq, Eq)]
struct ChatConfig {
    data_dir: PathBuf,
    key: [u8; 32],
}

pub(crate) struct ChatRuntime<B: AccountApi> {
    config: Option<ChatConfig>,
    service: Option<(SessionIdentity, Arc<ChatService<NetworkChatApi, B>>)>,
    recovery: Arc<tokio::sync::Mutex<()>>,
    driver: Option<Arc<DriverControl>>,
    driver_task: Option<tokio::task::JoinHandle<()>>,
}

impl<B: AccountApi> Default for ChatRuntime<B> {
    fn default() -> Self {
        Self {
            config: None,
            service: None,
            recovery: Arc::new(tokio::sync::Mutex::new(())),
            driver: None,
            driver_task: None,
        }
    }
}

impl<B: AccountApi> ChatRuntime<B> {
    pub(crate) fn clear(&mut self) {
        self.stop_driver();
        self.service = None;
        self.config = None;
    }

    fn stop_driver(&mut self) {
        if let Some(driver) = self.driver.take() {
            driver.cancel();
        }
    }

    fn session_changed(&mut self, event: &SessionEvent) {
        let identity = match event {
            SessionEvent::Rotated(session) => Some(session.identity()),
            SessionEvent::SignedOut => None,
        };
        if self
            .service
            .as_ref()
            .is_some_and(|(current, _)| Some(*current) != identity)
        {
            self.stop_driver();
            self.service = None;
        }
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
        let identity = match account.whoami().await {
            Ok(identity) => identity,
            Err(error) => {
                self.stop_driver();
                self.service = None;
                return Err(error);
            }
        };
        if let Some((current, service)) = &self.service
            && *current == identity
        {
            return Ok(service.clone());
        }
        self.stop_driver();
        let config = self.config.as_ref().ok_or(CoreError::ChatNotConfigured)?;
        self.service = None;
        let path = config
            .data_dir
            .join(format!("relay-{}.db", identity.user_id));
        let recovery_path = path.clone();
        let key = config.key;
        let exclusive = self.recovery.clone().lock_owned().await;
        tokio::task::spawn_blocking(move || {
            // Recovery cannot be aborted; retain serialization after caller cancellation.
            let _exclusive = exclusive;
            std::fs::create_dir_all(recovery_path.parent().ok_or(CoreError::InvalidInput)?)
                .map_err(|_| CoreError::Storage)?;
            // shortcut: recovery reopens the DB; use StoreHandle::open_or_recover once its owner exposes it.
            relay_storage::open_or_recover(&recovery_path, &key)
                .map(drop)
                .map_err(CoreError::from)
        })
        .await
        .map_err(|_| CoreError::Internal)??;
        let store = StoreHandle::open(path, key).await?;
        if account.whoami().await? != identity {
            return Err(CoreError::NotSignedIn);
        }
        let service = Arc::new(ChatService::new(api, account, identity.user_id, store));
        self.service = Some((identity, service.clone()));
        Ok(service)
    }
}

impl EngineRuntime {
    /// Configure memory-only SQLCipher custody; repeated identical configuration reattaches.
    pub async fn chat_configure(&self, data_dir: PathBuf, key: Vec<u8>) -> Result<(), CoreError> {
        self.account()?;
        self.chat.lock().await.configure(data_dir, key)
    }

    /// Lazily open the signed-in user's encrypted store after chat configuration.
    pub async fn chat(
        &self,
    ) -> Result<Arc<ChatService<NetworkChatApi, NetworkAccountApi>>, CoreError> {
        let account = self.account()?;
        let api = self.chat_api()?;
        let mut chat = self.chat.lock().await;
        let service = chat.get(account.clone(), api).await?;
        self.start_chat_driver(&mut chat, account).await?;
        Ok(service)
    }

    pub fn chat_changes(
        &self,
    ) -> tokio::sync::broadcast::Receiver<crate::chat::sync_driver::ChatChange> {
        self.chat_changes.subscribe()
    }

    pub fn chat_state(&self) -> tokio::sync::watch::Receiver<crate::chat::sync_driver::SyncState> {
        self.chat_state.subscribe()
    }

    pub(crate) async fn resume_chat(&self) -> Result<(), CoreError> {
        let account = self.account()?;
        let mut chat = self.chat.lock().await;
        self.start_chat_driver(&mut chat, account).await
    }

    async fn start_chat_driver(
        &self,
        chat: &mut ChatRuntime<NetworkAccountApi>,
        account: Arc<AccountService<NetworkAccountApi>>,
    ) -> Result<(), CoreError> {
        use crate::chat::{
            network::NetworkSyncTransport,
            sync_driver::{ChatChange, SyncDriver, SyncState},
        };
        if chat
            .driver
            .as_ref()
            .is_some_and(|driver| !driver.token.is_cancelled())
        {
            return Ok(());
        }
        if let Some(task) = &mut chat.driver_task {
            let _ = task.await;
        }
        chat.driver_task = None;
        let mut life = self.lifecycle.lock().map_err(|_| CoreError::Internal)?;
        if !matches!(
            life.state,
            crate::EngineState::Offline | crate::EngineState::Online
        ) {
            return Ok(());
        }
        let Some((identity, service)) = &chat.service else {
            return Ok(());
        };
        let config = life.config.as_ref().ok_or(CoreError::InvalidState)?;
        let url = config.server_url.clone();
        let api = NetworkChatApi(
            relay_network::ApiClient::new(url.clone()).map_err(|_| CoreError::InvalidInput)?,
        );
        let store = service.store.clone();
        let outbound = service.outbound_signal();
        let identity = *identity;
        let token = self.cancellation_token()?;
        let driver = Arc::new(DriverControl {
            token: token.clone(),
            publication: std::sync::Mutex::new(()),
        });
        chat.driver = Some(driver.clone());
        life.driver = Some(driver.clone());
        let changes = self.chat_changes.clone();
        let state = self.chat_state.clone();
        state.send_replace(SyncState::Connecting);
        chat.driver_task = Some(self.spawn(async move {
            let mut handle = SyncDriver::spawn(NetworkSyncTransport::new(url), api, account, store, identity, outbound, token.clone());
            loop {
                tokio::select! {
                    result = handle.changes.recv() => match result {
                        Ok(event) => driver.publish(|| { let _ = changes.send(event); }),
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => driver.publish(|| { let _ = changes.send(ChatChange::ResyncAll); }),
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => {
                            driver.publish(|| { state.send_replace(handle.state.borrow_and_update().clone()); });
                            break;
                        },
                    },
                    result = handle.state.changed() => {
                        driver.publish(|| { state.send_replace(handle.state.borrow_and_update().clone()); });
                        if result.is_err() { break; }
                    }
                }
            }
        }));
        Ok(())
    }

    pub(crate) fn watch_chat_sessions(&self) -> Result<(), CoreError> {
        let mut events = self.account()?.session_stream();
        let chat = self.chat.clone();
        let token = self.cancellation_token()?;
        let state = self.chat_state.clone();
        self.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    _ = token.cancelled() => break,
                    result = events.changed() => {
                        if result.is_err() { break; }
                        let mut chat = chat.lock().await;
                        let event = events.borrow_and_update();
                        chat.session_changed(&event);
                        if matches!(*event, SessionEvent::SignedOut) {
                            state.send_replace(crate::chat::sync_driver::SyncState::SignedOut);
                        }
                    }
                }
            }
        });
        Ok(())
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
    use relay_network::ApiClient;
    use support::{Fake, stored};

    #[tokio::test]
    async fn stale_driver_cannot_use_or_clear_replacement_session() {
        let fake = Fake::default();
        let account = AccountService::new(fake.clone());
        let first = account.restore(stored("first")).await.unwrap().identity();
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
        assert_eq!(fake.calls().len(), calls);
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
        let session = account.restore(stored("refresh")).await.unwrap();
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
        chat.session_changed(&SessionEvent::Rotated(session));
        assert!(!token.is_cancelled());
        chat.session_changed(&SessionEvent::SignedOut);
        assert!(token.is_cancelled());
        assert!(chat.service.is_none());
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
        let service = chat.get(account.clone(), api()).await.unwrap();
        assert!(
            dir.path()
                .join(format!("relay-{}.db", first.user_id))
                .exists()
        );
        assert!(Arc::ptr_eq(
            &service,
            &chat.get(account.clone(), api()).await.unwrap()
        ));
        chat.session_changed(&SessionEvent::Rotated(first.clone()));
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
        chat.session_changed(&SessionEvent::SignedOut);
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
}
