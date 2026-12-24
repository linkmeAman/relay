use std::{
    env,
    fs::{self, File, OpenOptions, TryLockError},
    io::Write,
    path::PathBuf,
    time::Duration,
};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

use relay_domain::EventSeq;
use relay_protocol::http::LoginResponse;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::Error;

pub(crate) const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";
/// Longest wait for another command's session update; covers one 10 s refresh request.
const LOCK_TIMEOUT: Duration = Duration::from_secs(15);
const LOCK_POLL: Duration = Duration::from_millis(20);

/// Held advisory lock on `session.lock`; dropping it releases the lock.
pub(crate) struct SessionLock {
    _file: File,
}

/// Held advisory lock on `connection.lock`: this process owns the login's one WebSocket.
/// Dropping it (or the process exiting, even by a crash) releases the lock.
pub(crate) struct ConnectionLock {
    _file: File,
}

/// What [`Store::commit_cursor`] did besides saving the cursor.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CursorCommit {
    /// A newer on-disk token rotation was adopted, so the caller can renew its live socket.
    pub(crate) adopted: bool,
    /// The saved cursor is now higher than the one that was on disk (`ADR-056` item 5).
    pub(crate) advanced: bool,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct State {
    pub(crate) server_url: String,
    pub(crate) session: Option<LoginResponse>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) event_cursor: Option<EventSeq>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER.into(),
            session: None,
            event_cursor: None,
        }
    }
}

impl State {
    pub(crate) fn select_server(&mut self, url: String) {
        if self.server_url.trim_end_matches('/') != url.trim_end_matches('/') {
            self.session = None;
            self.event_cursor = None;
        }
        self.server_url = url;
    }
}

pub(crate) fn needs_refresh(session: &LoginResponse, now: OffsetDateTime) -> Result<bool, Error> {
    let expiry =
        OffsetDateTime::parse(&session.access_expires_at, &Rfc3339).map_err(|_| Error::Expiry)?;
    Ok(expiry <= now + time::Duration::seconds(60))
}

pub(crate) struct Store {
    pub(crate) dir: PathBuf,
}

impl Store {
    pub(crate) fn from_env() -> Result<Self, Error> {
        let dir = if let Some(dir) = env::var_os("RELAY_CONFIG_DIR").filter(|s| !s.is_empty()) {
            PathBuf::from(dir)
        } else if let Some(dir) = env::var_os("XDG_CONFIG_HOME").filter(|s| !s.is_empty()) {
            PathBuf::from(dir).join("relay")
        } else {
            PathBuf::from(
                env::var_os("HOME")
                    .filter(|s| !s.is_empty())
                    .ok_or(Error::Storage)?,
            )
            .join(".config/relay")
        };
        Ok(Self { dir })
    }

    pub(crate) fn load(&self) -> Result<State, Error> {
        match fs::symlink_metadata(&self.dir) {
            Ok(metadata) => {
                if !metadata.is_dir() {
                    return Err(Error::Storage);
                }
                #[cfg(unix)]
                if metadata.permissions().mode() & 0o777 != 0o700 {
                    return Err(Error::Storage);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
            Err(_) => return Err(Error::Storage),
        }
        let path = self.dir.join("session.json");
        let metadata = match fs::symlink_metadata(&path) {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(State::default()),
            Err(_) => return Err(Error::Storage),
        };
        if !metadata.is_file() {
            return Err(Error::Storage);
        }
        #[cfg(unix)]
        if metadata.permissions().mode() & 0o777 != 0o600 {
            return Err(Error::Storage);
        }
        let bytes = fs::read(path).map_err(|_| Error::Storage)?;
        serde_json::from_slice(&bytes).map_err(|_| Error::Storage)
    }

    /// Persists `state` while holding [`Store::lock`].
    pub(crate) fn persist(&self, _lock: &SessionLock, state: &State) -> Result<(), Error> {
        let contents = serde_json::to_string(state).map_err(|_| Error::Storage)?;
        self.save(&contents)
    }

    /// Takes the cross-process session lock (`ADR-025`, `REL-015`).
    ///
    /// Every read-compare-write of the saved state (server selection, login, token rotation,
    /// cursor commits, clearing) holds this advisory OS lock on `session.lock`, so a
    /// long-running `listen` and one-shot commands never rotate the same refresh token or
    /// overwrite each other's newer server or session (`ADR-017`: reusing a rotated refresh
    /// token revokes the whole family). The lock is released when the returned guard drops.
    pub(crate) async fn lock(&self) -> Result<SessionLock, Error> {
        let file = self.open_lock_file("session.lock")?;
        let deadline = tokio::time::Instant::now() + LOCK_TIMEOUT;
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(SessionLock { _file: file }),
                Err(TryLockError::WouldBlock) if tokio::time::Instant::now() < deadline => {
                    tokio::time::sleep(LOCK_POLL).await;
                }
                Err(_) => return Err(Error::Storage),
            }
        }
    }

    /// Claims this login's one WebSocket connection without waiting (`CE-043`, `PRO-020`).
    ///
    /// The server keeps one WebSocket per user and device and closes the older socket with
    /// `4002` when a newer one connects. `4002` signs the client out, so two commands of one
    /// login must never be connected at once: `listen` holds this advisory OS lock on
    /// `connection.lock` for as long as it runs and `send` for its one exchange. Returns
    /// `None` when another process holds it. The OS releases the lock when the holder exits,
    /// so a crashed listener never leaves a stale lock behind.
    pub(crate) fn try_lock_connection(&self) -> Result<Option<ConnectionLock>, Error> {
        let file = self.open_lock_file("connection.lock")?;
        match file.try_lock() {
            Ok(()) => Ok(Some(ConnectionLock { _file: file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(_) => Err(Error::Storage),
        }
    }

    fn open_lock_file(&self, name: &str) -> Result<File, Error> {
        self.ensure_dir()?;
        let mut options = OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        options.mode(0o600);
        options
            .open(self.dir.join(name))
            .map_err(|_| Error::Storage)
    }

    /// Re-reads the saved state while the caller holds [`Store::lock`] and reconciles it
    /// with this process's copy: the current on-disk server URL and cursor are adopted, a newer
    /// token rotation of the same session is adopted (returns `true`), an unchanged token is
    /// kept (`false`), and a session replaced, removed, or moved to another server by another
    /// command is reported as [`Error::SessionChanged`] without writing anything.
    pub(crate) fn adopt_newer(
        &self,
        _lock: &SessionLock,
        state: &mut State,
    ) -> Result<bool, Error> {
        let disk = self.load()?;
        let (Some(saved), Some(mine)) = (disk.session, state.session.as_mut()) else {
            state.session = None;
            state.event_cursor = None;
            return Err(Error::SessionChanged);
        };
        if disk.server_url.trim_end_matches('/') != state.server_url.trim_end_matches('/')
            || saved.session_id != mine.session_id
        {
            state.session = None;
            state.event_cursor = None;
            return Err(Error::SessionChanged);
        }
        state.server_url = disk.server_url;
        state.event_cursor = disk.event_cursor;
        if saved.refresh_token == mine.refresh_token {
            return Ok(false);
        }
        *mine = saved;
        Ok(true)
    }

    /// Saves `cursor` without overwriting a newer session saved by another command
    /// (compare-and-swap on the refresh token under [`Store::lock`]).
    pub(crate) async fn commit_cursor(
        &self,
        state: &mut State,
        cursor: EventSeq,
    ) -> Result<CursorCommit, Error> {
        let lock = self.lock().await?;
        let adopted = self.adopt_newer(&lock, state)?;
        // `adopt_newer` put the on-disk cursor into `state`; no saved cursor sorts lowest.
        let advanced = state.event_cursor < Some(cursor);
        state.event_cursor = Some(cursor);
        self.persist(&lock, state)?;
        Ok(CursorCommit { adopted, advanced })
    }

    fn ensure_dir(&self) -> Result<(), Error> {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        builder.mode(0o700);
        builder.create(&self.dir).map_err(|_| Error::Storage)?;
        if !fs::symlink_metadata(&self.dir)
            .map_err(|_| Error::Storage)?
            .is_dir()
        {
            return Err(Error::Storage);
        }
        #[cfg(unix)]
        fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))
            .map_err(|_| Error::Storage)?;
        Ok(())
    }

    /// Atomically replaces `session.json`; production callers go through [`Store::persist`]
    /// while holding [`Store::lock`].
    fn save(&self, contents: &str) -> Result<(), Error> {
        self.ensure_dir()?;
        let temp = self.dir.join(format!("session-{}.tmp", std::process::id()));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp).map_err(|_| Error::Storage)?;
        let result = (|| {
            #[cfg(unix)]
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
            file.write_all(contents.as_bytes())?;
            file.sync_all()?;
            fs::rename(&temp, self.dir.join("session.json"))?;
            File::open(&self.dir)?.sync_all()
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result.map_err(|_: std::io::Error| Error::Storage)
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::PermissionsExt};

    #[test]
    fn session_is_private_on_creation_and_replacement() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/n1-permissions-{}",
            std::process::id()
        ));
        let store = Store { dir: dir.clone() };
        store.save("test-only-session").unwrap();
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let path = dir.join("session.json");
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        store.save("rotated-test-session").unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(fs::read_to_string(&path).unwrap(), "rotated-test-session");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn connection_lock_is_exclusive_and_released_on_drop() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/n1-connection-lock-{}",
            std::process::id()
        ));
        let store = Store { dir: dir.clone() };
        let held = store.try_lock_connection().unwrap().unwrap();
        assert!(store.try_lock_connection().unwrap().is_none());
        assert_eq!(
            fs::metadata(dir.join("connection.lock"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        drop(held);
        assert!(store.try_lock_connection().unwrap().is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    fn login() -> LoginResponse {
        serde_json::from_str(include_str!(
            "../../../docs/protocol/fixtures/http/login_response.json"
        ))
        .unwrap()
    }

    #[test]
    fn refreshes_at_sixty_seconds_including_expired_sessions() {
        let session = login();
        let expiry = OffsetDateTime::parse(&session.access_expires_at, &Rfc3339).unwrap();
        assert!(!needs_refresh(&session, expiry - time::Duration::seconds(61)).unwrap());
        assert!(needs_refresh(&session, expiry - time::Duration::seconds(60)).unwrap());
        assert!(needs_refresh(&session, expiry + time::Duration::seconds(1)).unwrap());
        let mut invalid = session;
        invalid.access_expires_at = "secret-invalid-expiry".into();
        assert!(matches!(
            needs_refresh(&invalid, expiry),
            Err(Error::Expiry)
        ));
    }

    #[test]
    fn switching_servers_clears_credentials_but_same_origin_keeps_them() {
        let mut state = State {
            server_url: DEFAULT_SERVER.into(),
            session: Some(login()),
            event_cursor: Some(EventSeq(42)),
        };
        state.select_server(format!("{DEFAULT_SERVER}/"));
        assert!(state.session.is_some());
        assert_eq!(state.event_cursor, Some(EventSeq(42)));
        state.select_server("http://localhost:8081".into());
        assert!(state.session.is_none());
        assert!(state.event_cursor.is_none());
    }

    /// `ADR-056` item 5: progress is measured against the cursor on disk, not against this
    /// process's older copy, and a commit still adopts a newer token rotation.
    #[tokio::test]
    async fn commit_cursor_reports_an_advance_over_the_cursor_on_disk() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/sync1-cursor-advance-{}",
            std::process::id()
        ));
        let store = Store { dir: dir.clone() };
        let state = |cursor| State {
            server_url: DEFAULT_SERVER.into(),
            session: Some(login()),
            event_cursor: cursor,
        };
        let lock = store.lock().await.unwrap();
        store.persist(&lock, &state(None)).unwrap();
        drop(lock);
        let mut mine = state(None);
        for (cursor, advanced) in [(5, true), (5, false), (4, false), (5, true)] {
            assert_eq!(
                store
                    .commit_cursor(&mut mine, EventSeq(cursor))
                    .await
                    .unwrap(),
                CursorCommit {
                    adopted: false,
                    advanced
                },
                "commit of {cursor}"
            );
        }

        let mut other = state(Some(EventSeq(42)));
        other.session.as_mut().unwrap().refresh_token = "newer-refresh".into();
        let lock = store.lock().await.unwrap();
        store.persist(&lock, &other).unwrap();
        drop(lock);
        assert_eq!(
            store.commit_cursor(&mut mine, EventSeq(6)).await.unwrap(),
            CursorCommit {
                adopted: true,
                advanced: false
            }
        );
        let saved = store.load().unwrap();
        assert_eq!(saved.event_cursor, Some(EventSeq(6)));
        assert_eq!(saved.session.unwrap().refresh_token, "newer-refresh");
        fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn round_trips_and_rejects_insecure_files_and_symlinks() {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/n1-roundtrip-{}",
            std::process::id()
        ));
        let store = Store { dir: dir.clone() };
        assert_eq!(store.load().unwrap().server_url, DEFAULT_SERVER);
        assert!(store.load().unwrap().session.is_none());
        assert!(store.load().unwrap().event_cursor.is_none());
        let state = State {
            server_url: DEFAULT_SERVER.into(),
            session: Some(login()),
            event_cursor: Some(EventSeq(17)),
        };
        let lock = store.lock().await.unwrap();
        store.persist(&lock, &state).unwrap();
        drop(lock);
        let loaded = store.load().unwrap();
        assert_eq!(loaded.session, state.session);
        assert_eq!(loaded.event_cursor, Some(EventSeq(17)));

        // Legacy session.json without event_cursor deserializes cleanly.
        let legacy = serde_json::json!({
            "server_url": DEFAULT_SERVER,
            "session": login(),
        });
        store.save(&legacy.to_string()).unwrap();
        assert_eq!(store.load().unwrap().event_cursor, None);

        let path = dir.join("session.json");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(store.load(), Err(Error::Storage)));
        fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("missing", &path).unwrap();
        assert!(matches!(store.load(), Err(Error::Storage)));
        fs::remove_dir_all(dir).unwrap();
    }
}
