//! Writes that meet another connection holding the write lock. SQLite calls the busy handler
//! only where a wait can succeed: not for a transaction that has read before its first write.
//! The handler ends the other write itself, so no test needs a second thread or a pause.
#![allow(clippy::unwrap_used)]

use super::*;
use std::sync::{Arc, atomic::AtomicUsize};

const KEY: [u8; 32] = [21; 32];

fn id<T: FromStr<Err: fmt::Debug>>(n: u64) -> T {
    format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
}

fn keyed(path: &Path) -> Connection {
    open_keyed_connection(path, None, &KEY).unwrap()
}

/// Lets another connection write `sql` and hold the lock until `conn` waits for it; it then
/// commits. Returns how many times `conn` waited.
fn busy_until_waited_for(conn: &mut Connection, path: &Path, sql: &str) -> Arc<AtomicUsize> {
    let writer = keyed(path);
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    writer.execute_batch(sql).unwrap();
    let mut writer = Some(writer);
    let waits = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&waits);
    conn.busy_handler(Some(move |_| {
        counted.fetch_add(1, Ordering::Relaxed);
        writer
            .take()
            .is_some_and(|writer| writer.execute_batch("COMMIT").is_ok())
    }))
    .unwrap();
    waits
}

fn old_database(path: &Path, journal_mode: &str) {
    let conn = keyed(path);
    conn.execute_batch(include_str!("../tests/fixtures/v9.sql"))
        .unwrap();
    conn.pragma_update(None, "user_version", 9).unwrap();
    conn.pragma_update(None, "journal_mode", journal_mode)
        .unwrap();
}

fn version(path: &Path) -> i64 {
    keyed(path)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

#[test]
fn an_upgrade_finished_by_another_connection_does_not_run_twice() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    old_database(&path, "WAL");
    let mut conn = keyed(&path);
    let upgrade = format!(
        "{} PRAGMA user_version = {SCHEMA_VERSION};",
        MIGRATIONS[9..].concat()
    );
    let waits = busy_until_waited_for(&mut conn, &path, &upgrade);
    let store = Store::prepare(conn).unwrap();
    assert_eq!(waits.load(Ordering::Relaxed), 1);
    assert_eq!(store.cursor().unwrap(), EventSeq(9));
    assert_eq!(store.list_in_creation_order().unwrap().len(), 3);
    assert_eq!(version(&path), SCHEMA_VERSION);
}

#[test]
fn a_newer_version_written_during_the_wait_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    old_database(&path, "WAL");
    let mut conn = keyed(&path);
    let newer = SCHEMA_VERSION + 1;
    let waits = busy_until_waited_for(&mut conn, &path, &format!("PRAGMA user_version = {newer}"));
    assert!(matches!(
        Store::prepare(conn),
        Err(StorageError::NewerSchema)
    ));
    assert_eq!(waits.load(Ordering::Relaxed), 1);
    assert_eq!(version(&path), newer);
}

#[test]
fn a_lock_that_stays_taken_is_no_failed_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    old_database(&path, "WAL");
    let writer = keyed(&path);
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let mut conn = keyed(&path);
    conn.busy_handler(Some(|_| false)).unwrap();
    assert!(matches!(Store::prepare(conn), Err(StorageError::Database)));
    drop(writer);
    assert_eq!(version(&path), 9);
}

fn journal_mode(conn: &Connection) -> String {
    conn.pragma_query_value(None, "journal_mode", |r| r.get(0))
        .unwrap()
}

/// Two connections open the database at once: the first has just upgraded it when the second
/// takes the write lock to read the version again, and only then the first switches to WAL.
fn switch_to_wal_while_the_other_checks_the_version(path: &Path) {
    let mut first = keyed(path);
    upgrade(&mut first).unwrap();
    assert_eq!(journal_mode(&first), "delete");
    let waits = busy_until_waited_for(&mut first, path, "PRAGMA user_version");
    use_wal(&first).unwrap();
    assert_eq!(waits.load(Ordering::Relaxed), 1);
    assert_eq!(journal_mode(&first), "wal");
    assert_eq!(version(path), SCHEMA_VERSION);
}

#[test]
fn an_old_database_without_wal_switches_after_the_other_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    old_database(&path, "DELETE");
    switch_to_wal_while_the_other_checks_the_version(&path);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap().len(), 3);
}

#[test]
fn a_new_database_switches_after_the_other_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    switch_to_wal_while_the_other_checks_the_version(&path);
}

#[test]
fn a_switch_to_wal_gives_up_when_the_lock_stays_taken() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut conn = keyed(&path);
    upgrade(&mut conn).unwrap();
    let writer = keyed(&path);
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    conn.busy_handler(Some(|_| false)).unwrap();
    assert!(matches!(use_wal(&conn), Err(StorageError::Database)));
}

#[test]
fn a_reader_that_blocks_the_commit_is_no_failed_migration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    old_database(&path, "DELETE");
    let reader = keyed(&path);
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM settings;")
        .unwrap();
    let mut conn = keyed(&path);
    conn.busy_handler(Some(|_| false)).unwrap();
    assert!(matches!(Store::prepare(conn), Err(StorageError::Database)));
    drop(reader);
    assert_eq!(version(&path), 9);
}

type Operation = fn(&mut Store) -> Result<(), StorageError>;

fn chat() -> ConversationRow {
    ConversationRow {
        id: id(10),
        peer_user_id: id(11),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(5),
        last_activity: "2026-12-31T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors {
            last_read_sequence: Some(SequenceNumber(0)),
            peer_delivered_sequence: Some(SequenceNumber(0)),
            peer_read_sequence: Some(SequenceNumber(0)),
        },
        peer_deleted: false,
        contact_state: None,
    }
}

fn message(n: u64) -> ConfirmedMessage {
    ConfirmedMessage {
        id: id(100 + n),
        conversation_id: id(10),
        sender_id: id(11),
        client_message_id: id(200 + n),
        sequence_number: SequenceNumber(n),
        body: b"text".to_vec(),
        created_at: "2026-12-31T00:00:00Z".into(),
        parked: false,
    }
}

/// Every method that writes in a transaction and had no test of its own for this.
const OPERATIONS: [(&str, Operation); 13] = [
    ("upsert_conversation", |s| {
        s.upsert_conversation(&chat()).map(drop)
    }),
    ("repair_receipts", |s| {
        s.repair_receipts(&[chat()]).map(drop)
    }),
    ("upsert_confirmed", |s| {
        s.upsert_confirmed(&message(1), id(1))
    }),
    ("apply_batch_with_effects", |s| {
        s.apply_batch_with_effects(&[chat()], &[message(2)], &[], &[], &[], EventSeq(6), id(1))
            .map(drop)
    }),
    ("apply_contact_summary", |s| {
        s.apply_contact_summary(&chat(), 1).map(drop)
    }),
    ("record_read", |s| {
        s.record_read(id(10), SequenceNumber(2)).map(drop)
    }),
    ("reset_snapshot", |s| {
        let snapshot = Snapshot {
            conversations: vec![chat()],
            messages: vec![message(3)],
        };
        s.reset_snapshot(&snapshot, EventSeq(7))
    }),
    ("set_taste_membership", |s| {
        s.set_taste_membership(id(20), "period")
    }),
    ("save_taste_cards", |s| {
        s.save_taste_cards("period", &[("card".into(), 1, "text".into())])
    }),
    ("save_taste_picture", |s| {
        s.save_taste_picture("period", "hash", b"picture")
    }),
    ("taste_picture", |s| {
        s.taste_picture("period", "hash").map(drop)
    }),
    ("clear_taste", Store::clear_taste),
    ("finish_reminder", |s| {
        s.finish_reminder("none", 1, None).map(drop)
    }),
];

#[test]
fn every_write_waits_for_the_other_writer() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &KEY).unwrap();
    let mut failed = Vec::new();
    for (name, operation) in OPERATIONS {
        let waits = busy_until_waited_for(
            &mut store.conn,
            &path,
            "INSERT INTO settings (key, value) VALUES ('other', 1) ON CONFLICT(key) DO UPDATE SET value = value + 1",
        );
        let result = operation(&mut store);
        if result.is_err() || waits.load(Ordering::Relaxed) != 1 {
            failed.push(name);
            // Ends the other write, and lets the next operations find their rows.
            store.conn.busy_handler(None::<fn(i32) -> bool>).unwrap();
            operation(&mut store).unwrap();
        }
    }
    assert!(failed.is_empty(), "did not wait: {failed:?}");
    assert_eq!(store.cursor().unwrap(), EventSeq(7));
    let others: i64 = store
        .conn
        .query_row(
            "SELECT CAST(value AS INTEGER) FROM settings WHERE key = 'other'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(others, OPERATIONS.len() as i64);
}
