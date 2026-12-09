#![allow(clippy::unwrap_used)]

use relay_domain::EventSeq;
use relay_storage::{
    OpenOutcome, PendingSend, PendingStatus, StorageError, Store, open_or_recover,
};
use rusqlite::Connection;
use std::path::Path;

const KEY: [u8; 32] = [17; 32];

fn connection(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "11".repeat(32)))
        .unwrap();
    conn
}

fn pending(id: u8, status: PendingStatus) -> PendingSend {
    PendingSend {
        client_message_id: format!("00000000-0000-0000-0000-{id:012x}")
            .parse()
            .unwrap(),
        conversation_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
        body: vec![0, id, 255],
        created_at: format!("2026-12-09T01:00:0{id}Z"),
        attempts: i64::from(id),
        last_error: (status == PendingStatus::Failed).then(|| "forbidden".into()),
        status,
    }
}

fn broken_migration(path: &Path) -> Vec<PendingSend> {
    let store = Store::open(path, &KEY).unwrap();
    let rows = vec![
        pending(1, PendingStatus::Pending),
        pending(2, PendingStatus::Failed),
    ];
    for row in &rows {
        store.enqueue(row).unwrap();
    }
    drop(store);
    let conn = connection(path);
    conn.execute("UPDATE sync_state SET event_cursor = 42", [])
        .unwrap();
    // Version 0 with existing tables makes the embedded CREATE TABLE migration fail.
    conn.pragma_update(None, "user_version", 0).unwrap();
    drop(conn);
    assert!(matches!(
        Store::open(path, &KEY),
        Err(StorageError::Migration)
    ));
    rows
}

#[test]
fn healthy_database_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &KEY).unwrap();
    store.enqueue(&pending(1, PendingStatus::Pending)).unwrap();
    drop(store);
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![pending(1, PendingStatus::Pending)]
    );
}

#[test]
fn storage_recovery_preserves_pending_sends_and_resets_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    std::fs::write(dir.path().join("store.db.corrupt"), b"previous backup").unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: rows.len()
        }
    );
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.conversations().unwrap().is_empty());
    assert!(!dir.path().join("store.db.corrupt").exists());
    drop(store);
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .list_in_creation_order()
            .unwrap(),
        rows
    );
}

#[test]
fn wrong_key_never_recovers_or_changes_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    drop(Store::open(&path, &KEY).unwrap());
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        open_or_recover(&path, &[18; 32]),
        Err(StorageError::Unreadable)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!dir.path().join("store.db.corrupt").exists());
}

#[test]
fn newer_schema_never_recovers_or_changes_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    drop(Store::open(&path, &KEY).unwrap());
    connection(&path)
        .pragma_update(None, "user_version", 2)
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::NewerSchema)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn unreadable_pending_table_aborts_without_changing_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    broken_migration(&path);
    connection(&path)
        .execute("DROP TABLE pending_sends", [])
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(!dir.path().join("store.db.corrupt").exists());
}

#[test]
fn undecodable_pending_row_does_not_hide_later_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    connection(&path)
        .execute(
            "UPDATE pending_sends SET client_message_id = 'invalid' WHERE attempts = 1",
            [],
        )
        .unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: 1
        }
    );
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![rows[1].clone()]
    );
}

#[test]
fn failed_backup_move_keeps_pending_sends_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    let before = std::fs::read(&path).unwrap();
    std::fs::create_dir(dir.path().join("store.db.corrupt")).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Database)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    connection(&path)
        .pragma_update(None, "user_version", 1)
        .unwrap();
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .list_in_creation_order()
            .unwrap(),
        rows
    );
}

#[test]
fn empty_pending_table_can_be_recovered() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    broken_migration(&path);
    connection(&path)
        .execute("DELETE FROM pending_sends", [])
        .unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: 0
        }
    );
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
}

#[test]
fn interrupted_recovery_never_opens_an_empty_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    let backup = dir.path().join("store.db.corrupt");
    std::fs::rename(&path, &backup).unwrap();
    let before = std::fs::read(&backup).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Corrupt)
    ));
    assert!(!path.exists());
    assert_eq!(std::fs::read(&backup).unwrap(), before);
    // Restoring the retained original permits a subsequent recovery without losing sends.
    std::fs::rename(&backup, &path).unwrap();
    let (store, _) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
}

#[test]
fn failed_rebuild_restores_original_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    let before = std::fs::read(&path).unwrap();
    let staging = dir.path().join("store.db.recovering");
    std::fs::write(&staging, b"retained staging file").unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Database)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(std::fs::read(&staging).unwrap(), b"retained staging file");
    assert!(!dir.path().join("store.db.corrupt").exists());
    connection(&path)
        .pragma_update(None, "user_version", 1)
        .unwrap();
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .list_in_creation_order()
            .unwrap(),
        rows
    );
}
