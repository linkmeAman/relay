use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Write,
    path::PathBuf,
};

#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};

use relay_domain::EventSeq;
use relay_protocol::http::LoginResponse;
use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::Error;

pub(crate) const DEFAULT_SERVER: &str = "http://127.0.0.1:8080";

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

    pub(crate) fn persist(&self, state: &State) -> Result<(), Error> {
        let contents = serde_json::to_string(state).map_err(|_| Error::Storage)?;
        self.save(&contents)
    }

    pub(crate) fn save(&self, contents: &str) -> Result<(), Error> {
        // shortcut: commands run one at a time, add process locking before concurrent CLI use.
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

    #[test]
    fn round_trips_and_rejects_insecure_files_and_symlinks() {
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
        store.persist(&state).unwrap();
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
