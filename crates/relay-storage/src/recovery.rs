use crate::{
    PendingSend, PendingStatus, StorageError, Store, decode_id, open_keyed_connection,
    together::Salvaged,
};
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
/// A `.reset` marker completes the confirmed reset before any recovery is attempted.
/// Stale recovery staging and its SQLite sidecars are removed before opening.
/// Partial salvage retains `.corrupt` originals; a later recovery replaces a retained
/// backup only after scanning it and finding no pending rows, and otherwise refuses.
/// Puzzle progress and reminders are carried over best effort; what is lost of them is not
/// part of the outcome and never stops a recovery.
pub fn open_or_recover(path: &Path, key: &[u8; 32]) -> Result<(Store, OpenOutcome), StorageError> {
    finish_reset(path)?;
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
    let salvaged =
        Salvaged::read(|| open_keyed_connection(path, Some(OpenFlags::SQLITE_OPEN_READ_ONLY), key));
    // Only pending sends decide whether originals are kept or replaced, here and below, never
    // puzzle progress or reminders: a backup kept for those would make the next recovery
    // refuse, and with it the pending sends of that time would be out of reach.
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
    let rebuilt = replace_store(path, key, &pending, &salvaged);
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

/// Mark a closed store for deletion and finish it, including recovery files. If interrupted,
/// the next open completes the deletion before it creates a new database.
pub fn clear_store(path: &Path) -> Result<(), StorageError> {
    let mut marker = path.as_os_str().to_os_string();
    marker.push(".reset");
    let marker = match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(marker)
    {
        Ok(marker) => marker,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return finish_reset(path);
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(StorageError::Database),
    };
    marker.sync_all().map_err(|_| StorageError::Database)?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::File::open(parent)
        .and_then(|dir| dir.sync_all())
        .map_err(|_| StorageError::Database)?;
    finish_reset(path)
}

fn finish_reset(path: &Path) -> Result<(), StorageError> {
    let mut marker = path.as_os_str().to_os_string();
    marker.push(".reset");
    let marker = PathBuf::from(marker);
    match fs::symlink_metadata(&marker) {
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(_) => return Err(StorageError::Database),
    }
    // The live database goes first: while it exists nothing was deleted yet, so the
    // app may still withdraw the marker (`BridgeChatRepository._withdrawMarker`).
    for file in database_files(path)
        .into_iter()
        .flat_map(|(live, backup)| [live, backup])
        .chain(["-journal", ".corrupt-journal"].into_iter().map(|suffix| {
            let mut file = path.as_os_str().to_os_string();
            file.push(suffix);
            PathBuf::from(file)
        }))
        .chain(staging_files(path))
    {
        match fs::remove_file(file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(StorageError::Database),
        }
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let sync_parent = || {
        fs::File::open(parent)
            .and_then(|directory| directory.sync_all())
            .map_err(|_| StorageError::Database)
    };
    sync_parent()?;
    match fs::remove_file(marker) {
        Ok(()) => {}
        // The app took the marker back meanwhile; the reset is complete anyway.
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err(StorageError::Database),
    }
    // A marker that reappears after a power loss would delete the fresh database.
    sync_parent()
}

fn discard_staging(path: &Path) -> Result<(), StorageError> {
    for file in staging_files(path) {
        match fs::remove_file(file) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) if error.kind() == std::io::ErrorKind::IsADirectory => {}
            Err(_) => return Err(StorageError::Database),
        }
    }
    Ok(())
}

fn staging_files(path: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    [
        ".recovering",
        ".recovering-wal",
        ".recovering-shm",
        ".recovering-journal",
    ]
    .into_iter()
    .map(|suffix| {
        let mut file = path.as_os_str().to_os_string();
        file.push(suffix);
        file.into()
    })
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
    salvaged: &Salvaged,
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
        salvaged.write(&store);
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
    fn connections_silence_sqlcipher_even_after_wrong_key_and_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let key = [1; 32];
        let level = |conn: &rusqlite::Connection| -> String {
            conn.pragma_query_value(None, "cipher_log_level", |row| row.get(0))
                .unwrap()
        };

        let store = Store::open(&path, &key).unwrap();
        assert_eq!(level(&store.conn), "NONE");
        let readonly =
            open_keyed_connection(&path, Some(OpenFlags::SQLITE_OPEN_READ_ONLY), &key).unwrap();
        assert_eq!(level(&readonly), "NONE");
        drop(readonly);
        assert!(matches!(
            Store::open(&path, &[2; 32]),
            Err(StorageError::Unreadable)
        ));
        assert_eq!(level(&store.conn), "NONE");
        drop(store);

        let (store, outcome) = open_or_recover(&path, &key).unwrap();
        assert_eq!(outcome, OpenOutcome::Opened);
        assert_eq!(level(&store.conn), "NONE");
        store.conn.pragma_update(None, "user_version", 0).unwrap();
        drop(store);
        let (store, outcome) = open_or_recover(&path, &key).unwrap();
        assert!(matches!(outcome, OpenOutcome::Recovered { .. }));
        assert_eq!(level(&store.conn), "NONE");
    }

    #[test]
    fn reset_removes_only_the_marked_database_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("relay-a.db");
        let other = dir.path().join("relay-b.db");
        let marker = dir.path().join("relay-a.db.reset");
        let files: Vec<_> = database_files(&path)
            .into_iter()
            .flat_map(|(live, backup)| [live, backup])
            .chain(staging_files(&path))
            .collect();
        for file in &files {
            fs::write(file, b"old").unwrap();
        }
        let other_files: Vec<_> = database_files(&other)
            .into_iter()
            .flat_map(|(live, backup)| [live, backup])
            .chain(staging_files(&other))
            .collect();
        for file in &other_files {
            fs::write(file, b"other user").unwrap();
        }
        fs::write(&marker, b"").unwrap();
        finish_reset(&path).unwrap();
        assert!(files.iter().all(|file| !file.exists()));
        assert!(!marker.exists());
        for file in other_files {
            assert_eq!(fs::read(file).unwrap(), b"other user");
        }
    }

    #[test]
    fn reset_failure_keeps_marker_and_does_not_restore_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let marker = dir.path().join("store.db.reset");
        let backup = dir.path().join("store.db.corrupt");
        fs::write(&marker, b"").unwrap();
        fs::write(&backup, b"old").unwrap();
        fs::create_dir(dir.path().join("store.db-wal")).unwrap();
        assert!(matches!(
            open_or_recover(&path, &[1; 32]),
            Err(StorageError::Database)
        ));
        assert!(marker.exists());
        assert!(!path.exists());
        fs::remove_dir(dir.path().join("store.db-wal")).unwrap();
        finish_reset(&path).unwrap();
        assert!(!marker.exists());
        assert!(!backup.exists());
    }

    #[test]
    fn reset_deletes_nothing_before_the_live_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let marker = dir.path().join("store.db.reset");
        fs::write(&marker, b"").unwrap();
        fs::create_dir(&path).unwrap();
        let others: Vec<_> = database_files(&path)
            .into_iter()
            .flat_map(|(live, backup)| [live, backup])
            .chain(staging_files(&path))
            .filter(|file| *file != path)
            .collect();
        for file in &others {
            fs::write(file, b"old").unwrap();
        }
        assert!(matches!(finish_reset(&path), Err(StorageError::Database)));
        assert!(marker.exists());
        assert!(others.iter().all(|file| file.exists()));
    }

    #[test]
    fn interrupted_reset_finishes_from_each_missing_file() {
        for removed in 0..=10 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("relay-a.db");
            let marker = dir.path().join("relay-a.db.reset");
            let files: Vec<_> = database_files(&path)
                .into_iter()
                .flat_map(|(live, backup)| [live, backup])
                .chain(staging_files(&path))
                .collect();
            for file in files.iter().skip(removed) {
                fs::write(file, b"old").unwrap();
            }
            fs::write(&marker, b"").unwrap();
            let (store, _) = open_or_recover(&path, &[1; 32]).unwrap();
            drop(store);
            assert!(!marker.exists());
            assert!(files.iter().skip(1).all(|file| !file.exists()));
        }
    }

    #[cfg(unix)]
    #[test]
    fn reset_unlinks_symlinks_without_following_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let target = dir.path().join("other.db");
        fs::write(&target, b"other user").unwrap();
        std::os::unix::fs::symlink(&target, &path).unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("store.db.recovering-journal"))
            .unwrap();
        fs::write(dir.path().join("store.db.reset"), b"").unwrap();
        finish_reset(&path).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"other user");
        assert!(!path.exists());
    }

    #[test]
    fn reset_clears_rollback_journals() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let journal = dir.path().join("store.db-journal");
        let backup_journal = dir.path().join("store.db.corrupt-journal");
        fs::write(&journal, b"old").unwrap();
        fs::write(&backup_journal, b"old").unwrap();
        clear_store(&path).unwrap();
        assert!(!journal.exists());
        assert!(!backup_journal.exists());
    }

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
