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

/// Encrypted SQLite store, with every operation off the async worker threads.
#[derive(Clone)]
pub struct StoreHandle(Arc<Mutex<Store>>, OpenOutcome);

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
        RetiredStore(Arc::downgrade(&self.0))
    }

    /// Opens the encrypted database, running blocking SQLite work off the async pool.
    pub async fn open(path: PathBuf, key: [u8; 32]) -> Result<Self, CoreError> {
        let store = tokio::task::spawn_blocking(move || Store::open(path, &key))
            .await
            .map_err(|_| CoreError::Internal)??;
        Ok(Self::from_opened(store, OpenOutcome::Opened))
    }

    pub(crate) fn from_opened(store: Store, outcome: OpenOutcome) -> Self {
        Self(Arc::new(Mutex::new(store)), outcome)
    }

    /// Recovery result for this open, including any rows retained in encrypted originals.
    pub fn open_outcome(&self) -> &OpenOutcome {
        &self.1
    }

    /// `run`, asking `current` on the store thread directly before `op`: a queued job can
    /// outlive its session, and the next one shares the database file. `None`: nothing ran.
    pub(crate) async fn run_if<T: Send + 'static>(
        &self,
        current: impl FnOnce() -> bool + Send + 'static,
        op: impl FnOnce(&mut Store) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<Option<T>, CoreError> {
        self.run(move |s| if current() { op(s).map(Some) } else { Ok(None) })
            .await
    }

    pub(crate) async fn run<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut Store) -> Result<T, StorageError> + Send + 'static,
    ) -> Result<T, CoreError> {
        let store = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut store = store.lock().map_err(|_| CoreError::Internal)?;
            op(&mut store).map_err(CoreError::from)
        })
        .await
        .map_err(|_| CoreError::Internal)?
    }
}
