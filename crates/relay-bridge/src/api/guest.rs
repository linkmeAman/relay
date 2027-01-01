//! Guest Campfire storage, independent of the account (ADR-083).
#![forbid(unsafe_code)]
use super::{
    BridgeError,
    chat::with_chat_session,
    together::{CampfireBoard, puzzle_id},
};
use flutter_rust_bridge::for_generated::futures::FutureExt;
use relay_core::{CoreError, EngineRuntime, chat::together::GuestGames};
use std::{future::Future, panic::AssertUnwindSafe, path::PathBuf, sync::Arc};
use tokio::sync::Mutex;

// Unlike `super::guard_async` this one never stops with the engine: nobody has to be signed
// in, and no engine has to be started, to play as a guest.
async fn guard_async<T>(
    future: impl Future<Output = Result<T, BridgeError>>,
) -> Result<T, BridgeError> {
    AssertUnwindSafe(future)
        .catch_unwind()
        .await
        .unwrap_or_else(|_| Err(CoreError::Internal.into()))
}

struct OpenGuest {
    directory: PathBuf,
    key: [u8; 32],
    games: Arc<GuestGames>,
}
// The one guest store of this process. Opening and clearing hold this lock until they are done,
// so there is never a second store for a file that is being deleted.
// Lock order everywhere: `ACCOUNT_SWITCH` first, then this one, then the store's own lock. Nothing
// that holds this lock waits for the account, the session or the network.
static GUEST: Mutex<Option<OpenGuest>> = Mutex::const_new(None);

/// Opens the one guest store; an existing store must match both directory and key.
pub async fn guest_open(directory: String, key: Vec<u8>) -> Result<(), BridgeError> {
    guard_async(async move {
        tokio::spawn(async move {
            let key: [u8; 32] = key.try_into().map_err(|_| CoreError::InvalidInput)?;
            let directory = PathBuf::from(directory);
            let mut slot = GUEST.lock().await;
            if let Some(open) = slot.as_ref() {
                return if open.directory == directory && open.key == key {
                    Ok(())
                } else {
                    Err(CoreError::InvalidState.into())
                };
            }
            let games = Arc::new(GuestGames::open(directory.clone(), key).await?);
            *slot = Some(OpenGuest {
                directory,
                key,
                games,
            });
            Ok(())
        })
        .await
        .map_err(|_| BridgeError::from(CoreError::Internal))?
    })
    .await
}

async fn store() -> Result<Arc<GuestGames>, BridgeError> {
    Ok(GUEST
        .lock()
        .await
        .as_ref()
        .ok_or(CoreError::InvalidState)?
        .games
        .clone())
}

/// Take the recovery notice once.
pub async fn guest_take_recovery_notice() -> Result<bool, BridgeError> {
    guard_async(async { Ok(store().await?.take_recovery_notice()) }).await
}

/// Read a puzzle.
pub async fn guest_game(puzzle_id: String) -> Result<CampfireBoard, BridgeError> {
    guard_async(async {
        Ok(store()
            .await?
            .game(self::puzzle_id(&puzzle_id)?)
            .await?
            .into())
    })
    .await
}

/// Save a puzzle.
pub async fn guest_save(
    puzzle_id: String,
    cells: String,
    active_ms: i64,
) -> Result<CampfireBoard, BridgeError> {
    guard_async(async {
        Ok(store()
            .await?
            .save_game(self::puzzle_id(&puzzle_id)?, cells, active_ms)
            .await?
            .into())
    })
    .await
}

/// Apply a hint.
pub async fn guest_hint(puzzle_id: String, active_ms: i64) -> Result<CampfireBoard, BridgeError> {
    guard_async(async {
        Ok(store()
            .await?
            .hint_game(self::puzzle_id(&puzzle_id)?, active_ms)
            .await?
            .into())
    })
    .await
}

/// List solved days in a range.
pub async fn guest_solved_days(from_id: String, to_id: String) -> Result<Vec<String>, BridgeError> {
    guard_async(async {
        Ok(store()
            .await?
            .solved_days(puzzle_id(&from_id)?, puzzle_id(&to_id)?)
            .await?
            .iter()
            .map(ToString::to_string)
            .collect())
    })
    .await
}

/// Guest progress and whether the account would gain anything.
#[derive(Debug, Clone)]
pub struct GuestProgress {
    /// Solved puzzles.
    pub solved: u32,
    /// Started puzzles.
    pub started: u32,
    /// The account would gain progress.
    pub new_for_account: bool,
}
impl From<relay_core::chat::together::GuestCopySummary> for GuestProgress {
    fn from(value: relay_core::chat::together::GuestCopySummary) -> Self {
        Self {
            solved: value.solved as u32,
            started: value.started as u32,
            new_for_account: value.gains,
        }
    }
}

/// Read progress. Nobody has to be signed in; then nothing is new for an account. With a session
/// the account's store must be open to compare: `chat_not_configured` is an error, not an answer.
pub async fn guest_progress() -> Result<GuestProgress, BridgeError> {
    guard_async(async {
        let basic = store().await?.progress().await?;
        let Ok(account) = EngineRuntime::global()?.account() else {
            return Ok(basic.into());
        };
        let compared = match account.active_stamp().await {
            Ok(_) => {
                with_chat_session(|chat, stamp| async move {
                    Ok(store().await?.copy_summary(&chat, stamp).await?.into())
                })
                .await
            }
            Err(error) => Err(error.into()),
        };
        match compared {
            Err(error) if error.code == CoreError::NotSignedIn.code() => Ok(basic.into()),
            other => other,
        }
    })
    .await
}

/// Copy only to the active account, and only in the session the person agreed in: a later
/// sign-in to the same account is refused too.
pub async fn guest_copy_to_account(
    server_url: String,
    user_id: String,
    session_id: String,
) -> Result<(), BridgeError> {
    guard_async(async move {
        // The task keeps the account switch locked through the commit, even if the caller leaves.
        tokio::spawn(async move {
            let engine = EngineRuntime::global()?;
            let account = engine.account().map_err(|_| CoreError::NotSignedIn)?;
            account.active_stamp().await?;
            with_chat_session(|chat, stamp| async move {
                let own = stamp.identity;
                let engine = EngineRuntime::global()?;
                if own.user_id.to_string() != user_id
                    || own.session_id.to_string() != session_id
                    || !engine.matches_server(&server_url)?
                {
                    return Err(CoreError::NotSignedIn.into());
                }
                Ok(store().await?.copy_to(&chat, stamp).await?)
            })
            .await
        })
        .await
        .map_err(|_| BridgeError::from(CoreError::Internal))?
    })
    .await
}

/// Close and remove the database; the caller deletes the key after success.
pub async fn guest_clear(directory: String) -> Result<(), BridgeError> {
    guard_async(async move {
        // Keep the store lock until deletion completes even if the caller leaves.
        tokio::spawn(async move {
            let directory = PathBuf::from(directory);
            let mut slot = GUEST.lock().await;
            if slot
                .as_ref()
                .is_some_and(|open| open.directory != directory)
            {
                return Err(CoreError::InvalidState.into());
            }
            if let Some(open) = slot.take() {
                open.games.clear().await?;
            } else {
                GuestGames::clear_closed(directory).await?;
            }
            Ok(())
        })
        .await
        .map_err(|_| BridgeError::from(CoreError::Internal))?
    })
    .await
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // Not `guest_progress`: another test of this process starts and stops the one engine.
    async fn started() -> usize {
        store().await.unwrap().progress().await.unwrap().started
    }

    #[tokio::test]
    #[allow(clippy::panic)]
    async fn guest_guard_catches_panics_without_account_runtime() {
        let result = guard_async::<()>(async { panic!("test panic") }).await;
        assert_eq!(result.unwrap_err(), BridgeError::from(CoreError::Internal));
    }

    #[tokio::test]
    async fn guest_opening_and_clearing_wait_for_each_other() {
        let dir = std::env::temp_dir().join(format!("relay-guest-bridge-{}", std::process::id()));
        let path = dir.to_string_lossy().to_string();
        guest_clear(path.clone()).await.unwrap();
        guest_open(path.clone(), vec![4; 32]).await.unwrap();
        guest_open(path.clone(), vec![4; 32]).await.unwrap();
        let board = guest_game("p-1-6".into()).await.unwrap();
        let mut cells = board.cells;
        cells.replace_range(0..1, "x");
        guest_save("p-1-6".into(), cells, 1).await.unwrap();
        assert_eq!(started().await, 1);
        let held = GUEST.lock().await;
        let clearing = tokio::spawn(guest_clear(path.clone()));
        tokio::task::yield_now().await;
        let clearing_again = tokio::spawn(guest_clear(path.clone()));
        tokio::task::yield_now().await;
        let reopening = tokio::spawn(guest_open(path.clone(), vec![5; 32]));
        tokio::task::yield_now().await;
        drop(held);
        clearing.await.unwrap().unwrap();
        clearing_again.await.unwrap().unwrap();
        reopening.await.unwrap().unwrap();
        assert_eq!(started().await, 0);
        let mut cells = guest_game("p-1-6".into()).await.unwrap().cells;
        cells.replace_range(0..1, "x");
        guest_save("p-1-6".into(), cells, 1).await.unwrap();
        assert_eq!(started().await, 1);
        guest_clear(path).await.unwrap();
        std::fs::remove_dir_all(dir).unwrap();
    }
}
