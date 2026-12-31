use crate::CoreError;
use relay_storage::{OpenOutcome, StorageError, Store};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, Weak},
};

impl From<StorageError> for CoreError {
    fn from(value: StorageError) -> Self {
        match value {
            StorageError::Unreadable => Self::StorageUnreadable,
            StorageError::NewerSchema => Self::StorageNewerSchema,
            StorageError::Corrupt => Self::StorageCorrupt,
            StorageError::Migration => Self::StorageMigration,
            StorageError::Database | StorageError::Retryable => Self::Storage,
        }
    }
}

/// Where a test can hold, watch or break a command that queues or keeps text.
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StorePoint {
    BeforeWrite,
    /// The write is committed; an error here is one that comes too late.
    AfterWrite,
    Lookup,
    /// Before the stored draft is read for the next send.
    ReadDraft,
    /// Before a stored draft is saved under a new id.
    NewId,
}

#[cfg(test)]
pub(crate) type StoreHook =
    Arc<dyn Fn(StorePoint, &mut Store) -> Result<(), StorageError> + Send + Sync>;

/// Shared by all clones of a store, so it can be set at any time.
#[cfg(test)]
#[derive(Clone, Default)]
pub(crate) struct StoreHooks(Arc<Mutex<Option<StoreHook>>>);

#[cfg(test)]
impl StoreHooks {
    pub(crate) fn set(
        &self,
        hook: impl Fn(StorePoint, &mut Store) -> Result<(), StorageError> + Send + Sync + 'static,
    ) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(hook));
    }

    pub(crate) fn at(&self, point: StorePoint, store: &mut Store) -> Result<(), StorageError> {
        // Not held during the call: a hook may wait while the test sets the next one.
        let hook = self.0.lock().unwrap_or_else(|e| e.into_inner()).clone();
        hook.map_or(Ok(()), |hook| hook(point, store))
    }
}

/// Encrypted SQLite store, with every operation off the async worker threads.
#[derive(Clone)]
pub struct StoreHandle {
    store: Arc<Mutex<Store>>,
    outcome: OpenOutcome,
    pub(crate) contact_wake: Arc<tokio::sync::Notify>,
    pub(crate) taste_gate: Arc<tokio::sync::Mutex<()>>,
    pub(crate) taste_send: Arc<tokio::sync::Mutex<()>>,
    pub(crate) taste_epoch: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) saved_loads: Arc<
        Mutex<
            std::collections::HashMap<relay_domain::ConversationId, Weak<tokio::sync::Mutex<()>>>,
        >,
    >,
    #[cfg(test)]
    pub(crate) hooks: StoreHooks,
}

/// The store of a dropped service. Weak, so it does not keep the database open.
pub(crate) struct RetiredStore(Weak<Mutex<Store>>);

impl RetiredStore {
    /// Waits for the operation holding the store. `run_if` asks `current` under this lock, so
    /// every later one sees the newer state and refuses. A poisoned lock's operation is over.
    pub(crate) async fn settle(
        &self,
        #[cfg(test)] blocked: Option<tokio::sync::mpsc::UnboundedSender<()>>,
    ) -> Result<(), CoreError> {
        let Some(store) = self.0.upgrade() else {
            return Ok(());
        };
        tokio::task::spawn_blocking(move || {
            #[cfg(test)]
            if matches!(store.try_lock(), Err(std::sync::TryLockError::WouldBlock))
                && let Some(blocked) = &blocked
            {
                let _ = blocked.send(());
            }
            drop(store.lock());
        })
        .await
        .map_err(|_| CoreError::Internal)
    }
}

impl StoreHandle {
    pub(crate) fn retire(&self) -> RetiredStore {
        RetiredStore(Arc::downgrade(&self.store))
    }

    /// Opens the encrypted database, running blocking SQLite work off the async pool.
    pub async fn open(path: PathBuf, key: [u8; 32]) -> Result<Self, CoreError> {
        let store = tokio::task::spawn_blocking(move || Store::open(path, &key))
            .await
            .map_err(|_| CoreError::Internal)??;
        Ok(Self::from_opened(store, OpenOutcome::Opened))
    }

    pub(crate) fn from_opened(store: Store, outcome: OpenOutcome) -> Self {
        Self {
            store: Arc::new(Mutex::new(store)),
            outcome,
            contact_wake: Arc::new(tokio::sync::Notify::new()),
            taste_gate: Arc::new(tokio::sync::Mutex::new(())),
            taste_send: Arc::new(tokio::sync::Mutex::new(())),
            taste_epoch: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            saved_loads: Arc::new(Mutex::new(std::collections::HashMap::new())),
            #[cfg(test)]
            hooks: StoreHooks::default(),
        }
    }

    /// Recovery result for this open, including any rows retained in encrypted originals.
    pub fn open_outcome(&self) -> &OpenOutcome {
        &self.outcome
    }

    /// `run`, asking `current` on the store thread directly before `op`: a queued job can
    /// outlive its session, and the next one shares the database file. `None`: nothing ran.
    pub(crate) async fn run_if<T: Send + 'static>(
        &self,
        current: impl FnOnce() -> bool + Send + 'static,
        op: impl FnOnce(&mut Store) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<Option<T>, CoreError> {
        #[cfg(test)]
        let hooks = self.hooks.clone();
        self.run(move |s| {
            if current() {
                #[cfg(test)]
                hooks.at(StorePoint::BeforeWrite, s)?;
                op(s).map(Some)
            } else {
                Ok(None)
            }
        })
        .await
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Store) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, CoreError> {
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || {
            let mut store = store.lock().map_err(|_| CoreError::Internal)?;
            op(&mut store).map_err(CoreError::from)
        })
        .await
        .map_err(|_| CoreError::Internal)?
    }
}
