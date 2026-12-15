use crate::{PendingSend, PendingStatus, StorageError, Store, decode_id, open_keyed_connection};
use rusqlite::{OpenFlags, Row};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Whether opening required rebuilding the synced cache (CE-025).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenOutcome {
    /// The database opened without recovery.
    Opened,
    /// Pending sends were restored; cursor is 0. The caller must send sync.hello
    /// from 0 for server replay or reset_required, completing a full server resync.
    /// `pending_lost` counts undecodable rows skipped during export; the caller
    /// can report this count through structured observability.
    Recovered {
        /// Pending sends carried over from the damaged database.
        pending_restored: usize,
        /// Rows skipped because they could not be decoded; encrypted `.corrupt` originals remain.
        pending_lost: usize,
    },
}

/// Open an encrypted store, recovering only corruption and migration failures.
/// Call with exclusive access: no other connection may be using these files.
/// Unreadable/newer databases and an unreadable pending table are left in place.
/// An interrupted file swap restores the retained .corrupt file set before opening.
/// Stale .recovering* files are removed before opening or retrying recovery.
/// Partial salvage retains `.corrupt` originals; a later recovery replaces a retained
/// backup only after scanning it and finding no pending rows, and otherwise refuses.
pub fn open_or_recover(path: &Path, key: &[u8; 32]) -> Result<(Store, OpenOutcome), StorageError> {
    let backup = database_files(path).remove(0).1;
    if !path.try_exists().map_err(|_| StorageError::Database)?
        && backup.try_exists().map_err(|_| StorageError::Database)?
    {
        // Restore the main file last so another interruption remains detectable.
        for (source, backup) in database_files(path).into_iter().rev() {
            match fs::rename(backup, source) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(StorageError::Database),
            }
        }
    }
    discard_staging(path)?;
    let original = match Store::open(path, key) {
        Ok(store) => return Ok((store, OpenOutcome::Opened)),
        Err(error @ (StorageError::Corrupt | StorageError::Migration)) => error,
        Err(error) => return Err(error),
    };
    let (pending, pending_lost) = match export_pending(path, key) {
        Ok(rows) => rows,
        Err(_) => return Err(original),
    };
    // A previous partial salvage may still own retained originals. They are discarded
    // only after a successful scan proves they hold no pending rows; an unreadable or
    // unscannable backup is kept byte for byte and this recovery is refused (CE-025).
    if retained_backup_exists(path)? {
        match export_pending(&backup, key) {
            Ok((retained, 0)) if retained.is_empty() => discard_backups(path)?,
            _ => return Err(original),
        }
    }
    let files = move_aside(path)?;
    let rebuilt = replace_store(path, key, &pending);
    let store = match rebuilt {
        Ok(store) => store,
        Err(error) => {
            // The new connection has closed; restore originals, keeping backups on failure.
            for (source, backup) in files.iter().rev() {
                fs::rename(backup, source).map_err(|_| StorageError::Database)?;
            }
            return Err(error);
        }
    };
    // Undecodable rows may still contain recoverable user data in the originals.
    if pending_lost == 0 {
        for (_, backup) in database_files(path) {
            let _ = fs::remove_file(backup);
        }
    }
    Ok((
        store,
        OpenOutcome::Recovered {
            pending_restored: pending.len(),
            pending_lost,
        },
    ))
}

fn discard_staging(path: &Path) -> Result<(), StorageError> {
    let mut prefix = path
        .file_name()
        .ok_or(StorageError::Database)?
        .to_os_string();
    prefix.push(".recovering");
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    for entry in fs::read_dir(parent).map_err(|_| StorageError::Database)? {
        let entry = entry.map_err(|_| StorageError::Database)?;
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(prefix.as_encoded_bytes())
            && !entry
                .file_type()
                .map_err(|_| StorageError::Database)?
                .is_dir()
        {
            fs::remove_file(entry.path()).map_err(|_| StorageError::Database)?;
        }
    }
    Ok(())
}

fn export_pending(path: &Path, key: &[u8; 32]) -> Result<(Vec<PendingSend>, usize), StorageError> {
    let conn = open_keyed_connection(path, Some(OpenFlags::SQLITE_OPEN_READ_ONLY), key)?;
    let mut statement = conn.prepare("SELECT client_message_id, conversation_id, body, created_at, attempts, last_error, status FROM pending_sends ORDER BY rowid")?;
    let mut rows = statement.query([])?;
    let mut pending = Vec::new();
    let mut pending_lost = 0;
    // A scan error aborts before any file move; only individual decode errors are skipped.
    while let Some(row) = rows.next()? {
        match decode_pending(row) {
            Ok(row) => pending.push(row),
            Err(_) => pending_lost += 1,
        }
    }
    Ok((pending, pending_lost))
}

fn decode_pending(row: &Row<'_>) -> rusqlite::Result<PendingSend> {
    Ok(PendingSend {
        client_message_id: decode_id(row, 0)?,
        conversation_id: decode_id(row, 1)?,
        body: row.get(2)?,
        created_at: row.get(3)?,
        attempts: row.get(4)?,
        last_error: row.get(5)?,
        status: match row.get::<_, String>(6)?.as_str() {
            "pending" => PendingStatus::Pending,
            "failed" => PendingStatus::Failed,
            _ => return Err(rusqlite::Error::InvalidQuery),
        },
    })
}

fn database_files(path: &Path) -> Vec<(PathBuf, PathBuf)> {
    ["", "-wal", "-shm"]
        .into_iter()
        .map(|suffix| {
            let mut source = path.as_os_str().to_os_string();
            source.push(suffix);
            let mut backup = path.as_os_str().to_os_string();
            backup.push(".corrupt");
            backup.push(suffix);
            (source.into(), backup.into())
        })
        .collect()
}

/// Whether any retained `.corrupt` file (database, WAL or SHM) exists. Directories are
/// not backups: renaming over them fails and is reported by [`move_aside`].
fn retained_backup_exists(path: &Path) -> Result<bool, StorageError> {
    for (_, backup) in database_files(path) {
        match fs::symlink_metadata(&backup) {
            Ok(metadata) if !metadata.is_dir() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(StorageError::Database),
        }
    }
    Ok(false)
}

/// Removes retained backups that a scan proved hold no pending rows.
fn discard_backups(path: &Path) -> Result<(), StorageError> {
    for (_, backup) in database_files(path) {
        match fs::symlink_metadata(&backup) {
            Ok(metadata) if !metadata.is_dir() => {
                fs::remove_file(&backup).map_err(|_| StorageError::Database)?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(StorageError::Database),
        }
    }
    Ok(())
}

fn move_aside(path: &Path) -> Result<Vec<(PathBuf, PathBuf)>, StorageError> {
    let mut moved = Vec::new();
    for (source, backup) in database_files(path) {
        match fs::rename(&source, &backup) {
            Ok(()) => moved.push((source, backup)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => {
                for (source, backup) in moved.iter().rev() {
                    fs::rename(backup, source).map_err(|_| StorageError::Database)?;
                }
                return Err(StorageError::Database);
            }
        }
    }
    Ok(moved)
}

fn rebuild(path: &Path, key: &[u8; 32], pending: &[PendingSend]) -> Result<Store, StorageError> {
    let store = Store::open(path, key)?;
    store.conn.execute_batch("BEGIN IMMEDIATE")?;
    for row in pending {
        store.enqueue(row)?;
    }
    store.conn.execute_batch("COMMIT")?;
    Ok(store)
}

fn replace_store(
    path: &Path,
    key: &[u8; 32],
    pending: &[PendingSend],
) -> Result<Store, StorageError> {
    let mut staging = path.as_os_str().to_os_string();
    staging.push(".recovering");
    let staging = PathBuf::from(staging);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&staging)
        .map_err(|_| StorageError::Database)?;
    let result = (|| {
        let store = rebuild(&staging, key, pending)?;
        // Checkpoint and close before publishing so the main file contains every send.
        store.conn.pragma_update(None, "journal_mode", "DELETE")?;
        drop(store);
        fs::rename(&staging, path).map_err(|_| StorageError::Database)?;
        // Persist the replacement's directory entry before removing the originals.
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| StorageError::Database)?;
        Store::open(path, key)
    })();
    if result.is_err() {
        for (source, _) in database_files(&staging) {
            let _ = fs::remove_file(source);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn backup_moves_database_wal_and_shm() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        for (source, _) in database_files(&path) {
            fs::write(source, b"encrypted file").unwrap();
        }
        let moved = move_aside(&path).unwrap();
        assert_eq!(moved.len(), 3);
        for (source, backup) in moved {
            assert!(!source.exists());
            assert_eq!(fs::read(backup).unwrap(), b"encrypted file");
        }
    }

    #[test]
    fn partial_backup_move_failure_rolls_back_database_and_wal() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        for (source, _) in database_files(&path) {
            fs::write(source, b"encrypted file").unwrap();
        }
        fs::create_dir(dir.path().join("store.db.corrupt-shm")).unwrap();
        assert!(matches!(move_aside(&path), Err(StorageError::Database)));
        for (source, _) in database_files(&path) {
            assert_eq!(fs::read(source).unwrap(), b"encrypted file");
        }
        assert!(!dir.path().join("store.db.corrupt").exists());
        assert!(!dir.path().join("store.db.corrupt-wal").exists());
    }

    #[test]
    fn failed_import_does_not_commit_partial_pending_rows() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let row = PendingSend {
            client_message_id: "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            conversation_id: "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            body: vec![0, 255],
            created_at: "2026-12-09T00:00:00Z".into(),
            attempts: 2,
            last_error: None,
            status: PendingStatus::Pending,
        };
        assert!(rebuild(&path, &[19; 32], &[row.clone(), row]).is_err());
        assert!(
            Store::open(&path, &[19; 32])
                .unwrap()
                .list_in_creation_order()
                .unwrap()
                .is_empty()
        );
    }
}
