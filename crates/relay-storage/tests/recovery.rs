#![allow(clippy::unwrap_used)]

use relay_domain::EventSeq;
use relay_storage::{
    OpenOutcome, PendingSend, PendingStatus, SCHEMA_VERSION, StorageError, Store, open_or_recover,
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
    // A retained backup that scans cleanly with no pending rows may be replaced (CE-025).
    drop(Store::open(dir.path().join("store.db.corrupt"), &KEY).unwrap());
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: rows.len(),
            pending_lost: 0,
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
fn confirmed_reset_opens_fresh_store_with_wrong_key_and_preserves_other_user() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("user-a.db");
    let other = dir.path().join("user-b.db");
    let row = pending(1, PendingStatus::Pending);
    let store = Store::open(&path, &KEY).unwrap();
    store.enqueue(&row).unwrap();
    drop(store);
    let store = Store::open(&other, &KEY).unwrap();
    store.enqueue(&row).unwrap();
    drop(store);
    let other_before = std::fs::read(&other).unwrap();
    let neighbor = dir.path().join("user-a.db.recovering-other-user");
    std::fs::write(&neighbor, b"neighbor").unwrap();
    std::fs::write(dir.path().join("user-a.db.reset"), b"").unwrap();

    let (store, outcome) = open_or_recover(&path, &[18; 32]).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.list_in_creation_order().unwrap().is_empty());
    drop(store);
    assert!(!dir.path().join("user-a.db.reset").exists());
    assert_eq!(std::fs::read(&other).unwrap(), other_before);
    assert_eq!(std::fs::read(&neighbor).unwrap(), b"neighbor");
    assert_eq!(
        Store::open(&other, &KEY)
            .unwrap()
            .list_in_creation_order()
            .unwrap(),
        vec![row]
    );
}

#[test]
fn reset_marker_without_database_opens_fresh_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let marker = dir.path().join("store.db.reset");
    std::fs::write(&marker, b"").unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert!(!marker.exists());
}

#[test]
fn newer_schema_never_recovers_or_changes_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    drop(Store::open(&path, &KEY).unwrap());
    connection(&path)
        .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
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
    let original = std::fs::read(&path).unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: 1,
            pending_lost: 1,
        }
    );
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![rows[1].clone()]
    );
    let backup = dir.path().join("store.db.corrupt");
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        original,
        "partial recovery must retain encrypted originals"
    );
    assert_ne!(&original[..16], b"SQLite format 3\0");
    let raw: Vec<u8> = connection(&backup)
        .query_row(
            "SELECT body FROM pending_sends WHERE client_message_id = 'invalid'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, rows[0].body);
    drop(store);
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(std::fs::read(&backup).unwrap(), original);
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![rows[1].clone()]
    );
    drop(store);
    connection(&path)
        .pragma_update(None, "user_version", 0)
        .unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(
        std::fs::read(&backup).unwrap(),
        original,
        "another recovery must not overwrite lost rows"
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
        .pragma_update(None, "user_version", SCHEMA_VERSION)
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
            pending_restored: 0,
            pending_lost: 0,
        }
    );
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
}

#[test]
fn interrupted_recovery_restores_original_files_and_all_pending_sends() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut rows = broken_migration(&path);
    let conn = connection(&path);
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.execute("UPDATE pending_sends SET attempts = attempts + 10", [])
        .unwrap();
    for row in &mut rows {
        row.attempts += 10;
    }
    // Snapshot all three files before close to simulate a process dying with live WAL data.
    for suffix in ["", "-wal", "-shm"] {
        std::fs::copy(
            dir.path().join(format!("store.db{suffix}")),
            dir.path().join(format!("store.db.corrupt{suffix}")),
        )
        .unwrap();
    }
    drop(conn);
    std::fs::remove_file(&path).unwrap();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        std::fs::write(
            dir.path().join(format!("store.db.recovering{suffix}")),
            b"partial staging file",
        )
        .unwrap();
    }
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: rows.len(),
            pending_lost: 0,
        }
    );
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    for suffix in ["", "-wal", "-shm", "-journal"] {
        assert!(
            !dir.path()
                .join(format!("store.db.recovering{suffix}"))
                .exists()
        );
        assert!(
            !dir.path()
                .join(format!("store.db.corrupt{suffix}"))
                .exists()
        );
    }
    drop(store);
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
}

#[test]
fn healthy_database_removes_stale_staging_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let row = pending(1, PendingStatus::Pending);
    let store = Store::open(&path, &KEY).unwrap();
    store.enqueue(&row).unwrap();
    drop(store);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        std::fs::write(
            dir.path().join(format!("store.db.recovering{suffix}")),
            b"stale staging file",
        )
        .unwrap();
    }
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(outcome, OpenOutcome::Opened);
    assert_eq!(store.list_in_creation_order().unwrap(), vec![row]);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        assert!(
            !dir.path()
                .join(format!("store.db.recovering{suffix}"))
                .exists()
        );
    }
}

#[test]
fn migration_failure_removes_stale_staging_before_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    let staging = dir.path().join("store.db.recovering");
    std::fs::write(&staging, b"stale staging file").unwrap();
    let (store, _) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
    assert!(!staging.exists());
}

#[test]
fn failed_rebuild_restores_original_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    let before = std::fs::read(&path).unwrap();
    let staging = dir.path().join("store.db.recovering");
    std::fs::create_dir(&staging).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Database)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(staging.is_dir());
    assert!(!dir.path().join("store.db.corrupt").exists());
    connection(&path)
        .pragma_update(None, "user_version", SCHEMA_VERSION)
        .unwrap();
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .list_in_creation_order()
            .unwrap(),
        rows
    );
}

/// CE-025: a retained `.corrupt` original that cannot be opened or scanned may still hold
/// pending sends, so a later recovery keeps its exact bytes and refuses instead of
/// overwriting or deleting it.
#[test]
fn unreadable_retained_backup_survives_a_later_recovery_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    broken_migration(&path);
    let backup = dir.path().join("store.db.corrupt");
    let wal = dir.path().join("store.db.corrupt-wal");
    let retained = b"retained original that cannot be decrypted".to_vec();
    std::fs::write(&backup, &retained).unwrap();
    std::fs::write(&wal, b"retained wal").unwrap();
    let before = std::fs::read(&path).unwrap();
    for _ in 0..2 {
        assert!(matches!(
            open_or_recover(&path, &KEY),
            Err(StorageError::Migration)
        ));
        assert_eq!(std::fs::read(&backup).unwrap(), retained);
        assert_eq!(std::fs::read(&wal).unwrap(), b"retained wal");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    // Only the WAL of an earlier backup is left: it cannot be scanned, so it is kept too.
    std::fs::remove_file(&backup).unwrap();
    assert!(matches!(
        open_or_recover(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(std::fs::read(&wal).unwrap(), b"retained wal");
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// Drafts are not rescued (ADR-061), and they change nothing for the pending sends.
#[test]
fn recovery_with_drafts_restores_pending_sends_and_drops_the_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let rows = broken_migration(&path);
    insert_draft(&path);
    // As left by a sign-out that broke off.
    connection(&path)
        .execute(
            "INSERT INTO settings (key, value) VALUES ('signed_out_session', 's')",
            [],
        )
        .unwrap();
    let (store, outcome) = open_or_recover(&path, &KEY).unwrap();
    assert_eq!(
        outcome,
        OpenOutcome::Recovered {
            pending_restored: rows.len(),
            pending_lost: 0,
        }
    );
    assert_eq!(store.list_in_creation_order().unwrap(), rows);
    drop(store);
    assert_eq!(drafts(&path), 0);
}

/// A confirmed reset broke off after it deleted the main file: a damaged copy that was kept
/// before must not come back with its draft (ADR-043, ADR-061).
#[test]
fn interrupted_reset_leaves_no_draft() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let kept = dir.path().join("store.db.corrupt");
    drop(Store::open(&kept, &KEY).unwrap());
    insert_draft(&kept);
    std::fs::write(dir.path().join("store.db.reset"), b"").unwrap();
    drop(open_or_recover(&path, &KEY).unwrap());
    assert_eq!(drafts(&path), 0);
    assert!(!kept.exists());
}

fn insert_draft(path: &Path) {
    connection(path)
        .execute(
            "INSERT INTO drafts (conversation_id, session_id, body, send_id) VALUES ('c', 's', X'00', 'i')",
            [],
        )
        .unwrap();
}

fn drafts(path: &Path) -> i64 {
    connection(path)
        .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
        .unwrap()
}

/// A rebuilt store knows no chat, so no start either, until the server lists it again.
#[test]
fn recovery_makes_up_no_start_and_the_next_summary_brings_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let chat = relay_storage::ConversationRow {
        peer_deleted: false,
        id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
        peer_user_id: "00000000-0000-0000-0000-000000000098".parse().unwrap(),
        peer_handle: "bob".into(),
        last_sequence: relay_domain::SequenceNumber(0),
        last_activity: "2026-12-09T00:00:00Z".into(),
        created_at: Some("2026-05-03T08:00:00Z".into()),
        reported: relay_storage::ReportedCursors::default(),
        contact_state: None,
    };
    let store = Store::open(&path, &KEY).unwrap();
    store.upsert_conversation(&chat).unwrap();
    drop(store);
    broken_migration(&path);
    let (store, _) = open_or_recover(&path, &KEY).unwrap();
    assert!(store.conversations().unwrap().is_empty());
    let undated = relay_storage::ConversationRow {
        created_at: None,
        ..chat.clone()
    };
    store.upsert_conversation(&undated).unwrap();
    assert_eq!(store.conversations().unwrap(), [undated]);
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(store.conversations().unwrap(), [chat]);
}
