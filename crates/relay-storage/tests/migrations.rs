#![allow(clippy::panic, clippy::unwrap_used)]
//! Historical-schema fixtures upgrade with zero pending-send loss (CE-026, TST-014, REL-029).

mod common;

use relay_domain::SequenceNumber;
use relay_storage::{
    ConfirmedMessage, Draft, DraftSaved, PendingSend, PendingStatus, Reminder, ReminderAdded,
    SCHEMA_VERSION, SaveMessageResult, StorageError, Store,
};

const KEY: [u8; 32] = [21; 32];
const BOB: &str = "00000000-0000-0000-0000-00000000000c";
const DAN: &str = "00000000-0000-0000-0000-00000000000d";

fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "15".repeat(32)))
        .unwrap();
    conn
}

fn fixture(path: &std::path::Path, sql: &str, version: i64) {
    let conn = raw(path);
    conn.execute_batch(sql).unwrap();
    conn.pragma_update(None, "user_version", version).unwrap();
}

fn pending(id: u32, conversation: &str, body: &str, created: &str) -> PendingSend {
    PendingSend {
        client_message_id: format!("00000000-0000-0000-0000-{id:012x}")
            .parse()
            .unwrap(),
        conversation_id: conversation.parse().unwrap(),
        body: body.as_bytes().to_vec(),
        created_at: created.into(),
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    }
}

/// The pending sends that every fixture holds.
fn expected_pending() -> Vec<PendingSend> {
    vec![
        pending(
            0x301,
            BOB,
            "first",
            "000000000000000000001764583204000000000",
        ),
        PendingSend {
            attempts: 3,
            last_error: Some("forbidden".into()),
            status: PendingStatus::Failed,
            ..pending(
                0x302,
                BOB,
                "second",
                "000000000000000000001764583205000000000",
            )
        },
        PendingSend {
            attempts: 1,
            ..pending(
                0x303,
                DAN,
                "third",
                "000000000000000000001764583206000000000",
            )
        },
    ]
}

/// `(last_read, synced_read, peer_delivered, peer_read)` per conversation, by id.
fn cursors(path: &std::path::Path) -> Vec<(i64, i64, i64, i64)> {
    raw(path)
        .prepare("SELECT last_read_sequence, synced_read_sequence, peer_delivered_sequence, peer_read_sequence FROM conversations ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

#[test]
fn v2_upgrade_preserves_pending_and_starts_receipts_unconfirmed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v2.sql"), 2);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
    assert_eq!(store.conversations().unwrap().len(), 2);
    assert_eq!(store.page(BOB.parse().unwrap(), None, 10).unwrap().len(), 3);
    assert_eq!(store.cursor().unwrap().0, 9);
    drop(store);
    let version: i64 = raw(&path)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // The local read position stays and is never taken as confirmed (ADR-053 §3).
    assert_eq!(cursors(&path), vec![(2, 0, 0, 0), (0, 0, 0, 0)]);
}

/// The first upgrade marked history read that nobody opened, so an upgrade may load the
/// server's cursors but must not report the local position as read (ADR-056 §6).
#[test]
fn upgrade_needs_a_receipt_repair_and_reports_no_read() {
    for (sql, version) in [
        (include_str!("fixtures/v1.sql"), 1),
        (include_str!("fixtures/v2.sql"), 2),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        fixture(&path, sql, version);
        let store = Store::open(&path, &KEY).unwrap();
        assert!(store.receipts_need_repair().unwrap(), "v{version}");
        assert!(store.unconfirmed_reads().unwrap().is_empty(), "v{version}");
        // Opening the chat afterwards is a read, although the local position is there.
        let bob = BOB.parse().unwrap();
        for to_report in [true, false] {
            let read = store.record_read(bob, SequenceNumber(2)).unwrap();
            assert!(!read.cursor_moved, "v{version}");
            assert_eq!(read.to_report, to_report, "v{version}");
        }
        assert_eq!(
            store.unconfirmed_reads().unwrap(),
            vec![(bob, SequenceNumber(2))],
            "v{version}"
        );
    }
}

#[test]
fn v2_upgrade_reconciles_read_state_from_summaries_without_a_reset() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v2.sql"), 2);
    let store = Store::open(&path, &KEY).unwrap();
    let mut bob = store
        .conversations()
        .unwrap()
        .into_iter()
        .find(|c| c.id == BOB.parse().unwrap())
        .unwrap();
    // The server knows of no read yet: the local position stays ahead as unconfirmed.
    bob.reported.last_read_sequence = Some(SequenceNumber(0));
    store.upsert_conversation(&bob).unwrap();
    assert_eq!(cursors(&path)[0], (2, 0, 0, 0));
    // Once the server reports the same position, nothing is left to confirm.
    bob.reported.last_read_sequence = Some(SequenceNumber(2));
    store.upsert_conversation(&bob).unwrap();
    assert_eq!(cursors(&path)[0], (2, 2, 0, 0));
}

#[test]
fn snapshot_without_reported_cursors_keeps_confirmed_values() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v2.sql"), 2);
    drop(Store::open(&path, &KEY).unwrap());
    raw(&path).execute("UPDATE conversations SET synced_read_sequence = 8, peer_delivered_sequence = 9, peer_read_sequence = 7 WHERE id = ?1", [BOB]).unwrap();
    let mut store = Store::open(&path, &KEY).unwrap();
    let conversations = store.conversations().unwrap();
    store
        .reset_snapshot(
            &relay_storage::Snapshot {
                conversations,
                messages: vec![],
            },
            relay_domain::EventSeq(0),
        )
        .unwrap();
    drop(store);
    // Kept exactly, although the conversation only goes to sequence 3.
    assert_eq!(cursors(&path), vec![(2, 8, 9, 7), (0, 0, 0, 0)]);
}

#[test]
fn v1_fixture_with_pending_sends_migrates_with_zero_loss() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v1.sql"), 1);
    let store = Store::open(&path, &KEY).unwrap();
    let expected = expected_pending();
    assert_eq!(store.list_in_creation_order().unwrap(), expected);
    assert_eq!(store.conversations().unwrap().len(), 2);
    assert_eq!(store.page(BOB.parse().unwrap(), None, 10).unwrap().len(), 3);
    assert_eq!(store.cursor().unwrap().0, 9);
    drop(store);
    let conn = raw(&path);
    let version: i64 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, SCHEMA_VERSION);
    // The upgrade marks history read, so it never invents an unread flood (ADR-032 §1).
    let cursors: Vec<(i64, i64)> = conn
        .prepare("SELECT last_sequence, last_read_sequence FROM conversations ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(cursors, vec![(3, 3), (0, 0)]);
    let index: i64 = conn
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'pending_sends_conversation_created'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index, 1);
    drop(conn);
    // Reopening an up-to-date store runs no migration and keeps every row.
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), expected);
}

/// Every value of the five tables that existed before drafts (CE-022).
fn core_rows(path: &std::path::Path) -> Vec<String> {
    let conn = raw(path);
    let mut rows = Vec::new();
    for (table, key) in [
        ("conversations", "id"),
        ("messages", "id"),
        ("pending_sends", "rowid"),
        ("sync_state", "id"),
        ("settings", "key"),
    ] {
        let mut query = conn
            .prepare(&format!("SELECT * FROM {table} ORDER BY {key}"))
            .unwrap();
        let columns = query.column_count();
        let mut found = query.query([]).unwrap();
        while let Some(row) = found.next().unwrap() {
            let values: Vec<rusqlite::types::Value> =
                (0..columns).map(|i| row.get(i).unwrap()).collect();
            rows.push(format!("{table} {values:?}"));
        }
    }
    rows
}

/// [`core_rows`] of a schema before version 5 as they read after the upgrade: every chat
/// gains an unknown start date, absent contact state, and initial contact fetch mark `(1, 0)`.
fn with_added_conversation_columns(rows: &[String]) -> Vec<String> {
    rows.iter()
        .map(|row| match row.strip_prefix("conversations ") {
            Some(_) => format!(
                "{}, Null, Null, Null, Null, Integer(1), Integer(0), Integer(0)]",
                row.strip_suffix(']').unwrap()
            ),
            None => row.clone(),
        })
        .collect()
}

fn version(path: &std::path::Path) -> i64 {
    raw(path)
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap()
}

#[test]
fn every_released_schema_gets_an_empty_drafts_table() {
    for (sql, from) in [
        (include_str!("fixtures/v1.sql"), 1),
        (include_str!("fixtures/v2.sql"), 2),
        (include_str!("fixtures/v3.sql"), 3),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        fixture(&path, sql, from);
        let store = Store::open(&path, &KEY).unwrap();
        assert_eq!(
            store.list_in_creation_order().unwrap(),
            expected_pending(),
            "v{from}"
        );
        drop(store);
        assert_eq!(version(&path), SCHEMA_VERSION, "v{from}");
        let drafts: i64 = raw(&path)
            .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(drafts, 0, "v{from}");
    }
}

#[test]
fn v3_upgrade_keeps_every_value() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v3.sql"), 3);
    let before = core_rows(&path);
    assert_eq!(before.len(), 11);
    drop(Store::open(&path, &KEY).unwrap());
    assert_eq!(version(&path), SCHEMA_VERSION);
    assert_eq!(core_rows(&path), with_added_conversation_columns(&before));
}

#[test]
fn failed_v3_upgrade_leaves_the_old_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v3.sql"), 3);
    // A table in the way makes the step to version 4 fail.
    raw(&path)
        .execute_batch("CREATE TABLE drafts (other TEXT)")
        .unwrap();
    let before = core_rows(&path);
    assert!(matches!(
        Store::open(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(version(&path), 3);
    assert_eq!(core_rows(&path), before);
}

#[test]
fn v3_upgrade_killed_at_any_moment_is_whole_or_absent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v3.sql"), 3);
    // As on a phone: every database the app has opened is in this mode already.
    raw(&path)
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    let rows = core_rows(&path);
    let upgraded = with_added_conversation_columns(&rows);
    let before = common::wal_len(&path);
    let store = Store::open(&path, &KEY).unwrap();
    let (mut old, mut new) = (0, 0);
    common::each_crash(&path, before, |copy| {
        let tables: i64 = raw(copy)
            .query_row(
                "SELECT count(*) FROM sqlite_master WHERE name = 'drafts'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        match version(copy) {
            3 => {
                old += 1;
                assert_eq!(tables, 0);
                assert_eq!(core_rows(copy), rows);
            }
            SCHEMA_VERSION => {
                new += 1;
                assert_eq!(tables, 1);
                assert_eq!(core_rows(copy), upgraded);
            }
            other => panic!("version {other}"),
        }
        drop(Store::open(copy, &KEY).unwrap());
        assert_eq!(version(copy), SCHEMA_VERSION);
        assert_eq!(core_rows(copy), upgraded);
    });
    assert!(old > 0 && new > 0, "{old} old, {new} new");
    drop(store);
}

/// Every historical schema, with version 4 made from version 3: it was never released, so
/// it has no fixture of its own (CE-026).
fn historical() -> [(String, i64); 6] {
    let v3 = include_str!("fixtures/v3.sql");
    let draft = format!(
        "INSERT INTO drafts VALUES ('{BOB}', '{DAN}', X'6869', '00000000-0000-0000-0000-000000000401');"
    );
    [
        (include_str!("fixtures/v1.sql").into(), 1),
        (include_str!("fixtures/v2.sql").into(), 2),
        (v3.into(), 3),
        (
            [v3, include_str!("../migrations/0004_drafts.sql"), &draft].concat(),
            4,
        ),
        (include_str!("fixtures/v5.sql").into(), 5),
        (include_str!("fixtures/v9.sql").into(), 9),
    ]
}

/// The stored start of each chat, by id.
fn starts(path: &std::path::Path) -> Vec<Option<String>> {
    raw(path)
        .prepare("SELECT created_at FROM conversations ORDER BY id")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// The activity of a chat is known and is not its start: an upgrade must not guess, and a
/// start date that is known since v5 survives.
#[test]
fn an_upgrade_leaves_the_start_of_every_chat_unknown_and_keeps_the_rest() {
    for (sql, from) in historical() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        fixture(&path, &sql, from);
        let store = Store::open(&path, &KEY).unwrap();
        let bob_start = (from >= 5).then(|| "2026-05-03T08:00:00Z".to_owned());
        let chats: Vec<_> = store
            .conversations()
            .unwrap()
            .into_iter()
            .map(|c| (c.id.to_string(), c.last_activity, c.created_at))
            .collect();
        assert_eq!(
            chats,
            [
                (
                    BOB.to_owned(),
                    "2026-12-01T10:00:03Z".to_owned(),
                    bob_start.clone()
                ),
                (DAN.to_owned(), "2026-11-01T00:00:00Z".to_owned(), None),
            ],
            "v{from}"
        );
        assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
        assert_eq!(store.page(BOB.parse().unwrap(), None, 10).unwrap().len(), 3);
        assert_eq!(store.cursor().unwrap().0, 9);
        let draft = store
            .draft(BOB.parse().unwrap(), DAN.parse().unwrap())
            .unwrap();
        assert_eq!(
            draft.map(|d| d.body),
            (from >= 4).then(|| b"hi".to_vec()),
            "v{from}"
        );
        assert_eq!(
            store.due_contact_summaries(None, 10).unwrap(),
            vec![(BOB.parse().unwrap(), 1), (DAN.parse().unwrap(), 1)],
            "v{from}"
        );
        drop(store);
        assert_eq!(starts(&path), [bob_start, None], "v{from}");
        let drafts: i64 = raw(&path)
            .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(drafts, i64::from(from >= 4), "v{from}");
    }
}

/// ADR-061: an upgrade changes nothing about a sign-out that broke off before it, and a
/// sign-out can be the first to open an old database.
#[test]
fn a_sign_out_before_or_right_after_an_upgrade_still_counts() {
    let chat = BOB.parse().unwrap();
    // The session that wrote the draft of version 4.
    let session = DAN.parse().unwrap();
    let draft = Draft {
        conversation_id: chat,
        session_id: session,
        body: b"late".to_vec(),
        send_id: "00000000-0000-0000-0000-000000000402".parse().unwrap(),
    };
    for (sql, from) in historical() {
        for marked_before in [true, false] {
            let case = format!("v{from}, marked before: {marked_before}");
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            fixture(&path, &sql, from);
            if marked_before {
                raw(&path)
                    .execute(
                        "INSERT INTO settings (key, value) VALUES ('signed_out_session', ?1)",
                        [DAN],
                    )
                    .unwrap();
            }
            let mut store = Store::open(&path, &KEY).unwrap();
            if !marked_before {
                assert!(store.end_session(session, || true).unwrap(), "{case}");
            }
            assert_eq!(store.draft(chat, session).unwrap(), None, "{case}");
            assert_eq!(
                store.save_draft(&draft).unwrap(),
                DraftSaved::SessionEnded,
                "{case}"
            );
            drop(store);
            assert_eq!(version(&path), SCHEMA_VERSION, "{case}");

            // The same session is restored: it starts without the old draft.
            let mut store = Store::open(&path, &KEY).unwrap();
            store.begin_session(session).unwrap();
            assert_eq!(store.draft(chat, session).unwrap(), None, "{case}");
            assert_eq!(
                store.save_draft(&draft).unwrap(),
                DraftSaved::Stored,
                "{case}"
            );
            assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
            drop(store);
            let bob_start = (from >= 5).then(|| "2026-05-03T08:00:00Z".to_owned());
            assert_eq!(starts(&path), [bob_start, None], "{case}");
        }
    }
}

/// An upgraded phone learns the start with the next summary, although the stored activity
/// is newer than that.
#[test]
fn the_first_summary_after_an_upgrade_brings_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v3.sql"), 3);
    let store = Store::open(&path, &KEY).unwrap();
    let mut bob = store.conversations().unwrap().remove(0);
    assert_eq!(bob.created_at, None);
    bob.created_at = Some("2026-05-03T08:00:00Z".into());
    bob.last_activity = "2026-05-03T08:00:00Z".into();
    store.upsert_conversation(&bob).unwrap();
    drop(store);
    assert_eq!(starts(&path), [Some("2026-05-03T08:00:00Z".into()), None]);
    let store = Store::open(&path, &KEY).unwrap();
    let stored = store.conversations().unwrap().remove(0);
    assert_eq!(stored.last_activity, "2026-12-01T10:00:03Z");
    assert_eq!(stored.created_at.as_deref(), Some("2026-05-03T08:00:00Z"));
}

#[test]
fn a_new_store_has_the_same_schema_as_an_upgraded_one() {
    let schema = |path: &std::path::Path| -> Vec<(String, String)> {
        raw(path)
            .prepare("SELECT name, coalesce(sql, '') FROM sqlite_master ORDER BY name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    let dir = tempfile::tempdir().unwrap();
    let fresh = dir.path().join("fresh.db");
    drop(Store::open(&fresh, &KEY).unwrap());
    for (sql, from) in historical() {
        let path = dir.path().join(format!("v{from}.db"));
        fixture(&path, &sql, from);
        drop(Store::open(&path, &KEY).unwrap());
        assert_eq!(schema(&path), schema(&fresh), "v{from}");
    }
    let columns: i64 = raw(&fresh)
        .query_row(
            "SELECT count(*) FROM pragma_table_info('conversations') WHERE name = 'created_at' AND \"notnull\" = 0 AND dflt_value IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(columns, 1);
}

/// The steps before it have already run when step 0006 fails: neither may stay.
#[test]
fn a_failed_last_step_undoes_the_steps_before_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v3.sql"), 3);
    // A column in the way makes the final step to version 6 fail partway through.
    raw(&path)
        .execute_batch(
            "ALTER TABLE conversations ADD COLUMN contact_done INTEGER NOT NULL DEFAULT 0",
        )
        .unwrap();
    let before = core_rows(&path);
    assert!(matches!(
        Store::open(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(version(&path), 3);
    assert_eq!(core_rows(&path), before);
    let drafts: i64 = raw(&path)
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'drafts'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(drafts, 0);
}

#[test]
fn migration_0007_and_downgrade() {
    let dir = tempfile::tempdir().unwrap();
    let fresh = dir.path().join("fresh.db");
    drop(Store::open(&fresh, &KEY).unwrap());
    assert_eq!(version(&fresh), SCHEMA_VERSION);
    let path = dir.path().join("v6.db");
    let sql = [
        include_str!("fixtures/v5.sql"),
        include_str!("../migrations/0006_contact_state.sql"),
    ]
    .concat();
    fixture(&path, &sql, 6);
    let before = core_rows(&path);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
    drop(store);
    assert_eq!(version(&path), SCHEMA_VERSION);
    assert_eq!(core_rows(&path), with_can_report(&before));
}

fn with_can_report(rows: &[String]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            if row.starts_with("conversations ") {
                format!("{}, Integer(0)]", row.strip_suffix(']').unwrap())
            } else {
                row.clone()
            }
        })
        .collect()
}

#[test]
fn v8_upgrade_defaults_reporting_to_false() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let sql = [
        include_str!("fixtures/v5.sql"),
        include_str!("../migrations/0006_contact_state.sql"),
        include_str!("../migrations/0007_deleted_authors.sql"),
        include_str!("../migrations/0008_taste.sql"),
    ]
    .concat();
    fixture(&path, &sql, 8);
    raw(&path)
        .execute(
            "UPDATE conversations SET blocked_by_me = 0, ended_by_me = 0, can_block = 1",
            [],
        )
        .unwrap();
    let before = core_rows(&path);
    let store = Store::open(&path, &KEY).unwrap();
    assert!(
        store.conversations().unwrap().iter().all(|c| !c
            .contact_state
            .as_ref()
            .unwrap()
            .can_report)
    );
    drop(store);
    assert_eq!(core_rows(&path), with_can_report(&before));
}

#[test]
fn v7_upgrade_adds_taste_without_losing_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v5.sql"), 5);
    let conn = raw(&path);
    conn.execute_batch(include_str!("../migrations/0006_contact_state.sql"))
        .unwrap();
    conn.execute_batch(include_str!("../migrations/0007_deleted_authors.sql"))
        .unwrap();
    conn.pragma_update(None, "user_version", 7).unwrap();
    drop(conn);
    let mut store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
    store
        .set_taste_membership(DAN.parse().unwrap(), "membership")
        .unwrap();
    store
        .save_taste_answer("membership", "card", "like", None)
        .unwrap();
    assert_eq!(store.taste_answers("membership", true).unwrap().len(), 1);
}

/// Every value of every table, by table name.
fn all_rows(path: &std::path::Path) -> Vec<String> {
    let conn = raw(path);
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let mut rows = Vec::new();
    for table in tables {
        let mut query = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = query.column_count();
        let mut found = query.query([]).unwrap();
        while let Some(row) = found.next().unwrap() {
            let values: Vec<rusqlite::types::Value> =
                (0..columns).map(|i| row.get(i).unwrap()).collect();
            rows.push(format!("{table} {values:?}"));
        }
    }
    rows
}

#[test]
fn v9_upgrade_keeps_every_row_and_adds_two_empty_tables() {
    assert_eq!(SCHEMA_VERSION, 11);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v9.sql"), 9);
    let before = all_rows(&path);
    assert_eq!(before.len(), 17);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
    assert_eq!(store.reminders().unwrap(), []);
    assert_eq!(
        store.solved_days("d-2026-01-01", "d-2199-12-31").unwrap(),
        [""; 0]
    );
    drop(store);
    assert_eq!(version(&path), SCHEMA_VERSION);
    // Both tables are empty, so the rows of all tables are exactly the ones from before.
    assert_eq!(all_rows(&path), before);
    drop(Store::open(&path, &KEY).unwrap());
    assert_eq!(all_rows(&path), before);
}

#[test]
fn v9_fixture_matches_released_schema_and_populates_every_table() {
    // These nine migration files are unchanged from tag v0.3.0.
    let migrations = [
        include_str!("../migrations/0001_init.sql"),
        include_str!("../migrations/0002_read_state.sql"),
        include_str!("../migrations/0003_receipt_cursors.sql"),
        include_str!("../migrations/0004_drafts.sql"),
        include_str!("../migrations/0005_conversation_created_at.sql"),
        include_str!("../migrations/0006_contact_state.sql"),
        include_str!("../migrations/0007_deleted_authors.sql"),
        include_str!("../migrations/0008_taste.sql"),
        include_str!("../migrations/0009_can_report.sql"),
    ];
    let dir = tempfile::tempdir().unwrap();
    let released = dir.path().join("released.db");
    let historical = dir.path().join("historical.db");
    fixture(&released, &migrations.concat(), 9);
    fixture(&historical, include_str!("fixtures/v9.sql"), 9);
    let schema = |path: &std::path::Path| -> Vec<(String, String, String)> {
        raw(path)
            .prepare("SELECT type, name, coalesce(sql, '') FROM sqlite_master ORDER BY type, name")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(schema(&historical), schema(&released));
    let conn = raw(&historical);
    for (kind, table, _) in schema(&historical) {
        if kind == "table" {
            let count: i64 = conn
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap();
            assert!(count > 0, "empty table: {table}");
        }
    }
}

#[test]
fn v9_upgrade_can_use_the_store_and_sign_out() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v9.sql"), 9);
    let mut store = Store::open(&path, &KEY).unwrap();
    let chat = BOB.parse().unwrap();
    let session = DAN.parse().unwrap();
    let own = "00000000-0000-0000-0000-0000000000a0".parse().unwrap();
    let saved = "00000000-0000-0000-0000-000000000101".parse().unwrap();
    let chats = store.conversations().unwrap();
    assert_eq!(chats.len(), 2);
    let deleted = chats.iter().find(|c| c.id == DAN.parse().unwrap()).unwrap();
    assert!(deleted.peer_deleted);
    assert!(deleted.contact_state.unwrap().blocked_by_me);
    assert_eq!(store.page(chat, None, 10).unwrap().len(), 3);
    assert_eq!(cursors(&path), vec![(2, 1, 3, 2), (0, 0, 0, 0)]);
    let receipts = store.receipt_cursors(chat).unwrap().unwrap();
    assert_eq!(receipts.synced_read_sequence, SequenceNumber(1));
    assert_eq!(receipts.peer_delivered_sequence, SequenceNumber(3));
    assert_eq!(receipts.peer_read_sequence, SequenceNumber(2));
    assert_eq!(
        store.draft(chat, session).unwrap().unwrap().body,
        b"hi".to_vec()
    );
    assert_eq!(
        store.taste_membership().unwrap().as_deref(),
        Some("membership")
    );
    assert_eq!(store.taste_cards("membership").unwrap(), ["payload"]);
    assert_eq!(
        store.taste_answers("membership", true).unwrap()[0].revision,
        2
    );
    assert_eq!(
        store.taste_picture("membership", "hash").unwrap(),
        Some(vec![1, 2])
    );

    // Simulate confirmations in queue order; the failed send needs an explicit retry.
    let queued = store.list_in_creation_order().unwrap();
    assert_eq!(queued, expected_pending());
    for (index, send) in queued.iter().enumerate() {
        if send.status == PendingStatus::Failed {
            assert_eq!(store.requeue(send.client_message_id).unwrap(), Some(chat));
            let again = store.list_in_creation_order().unwrap();
            let again = again
                .iter()
                .find(|s| s.client_message_id == send.client_message_id)
                .unwrap();
            assert_eq!(again.status, PendingStatus::Pending);
            assert_eq!((again.attempts, &again.last_error), (0, &None));
        }
        let confirmed = ConfirmedMessage {
            id: format!("00000000-0000-0000-0000-{:012x}", 0x501 + index)
                .parse()
                .unwrap(),
            conversation_id: send.conversation_id,
            sender_id: own,
            client_message_id: send.client_message_id,
            sequence_number: SequenceNumber(if index == 2 { 1 } else { 4 + index as u64 }),
            body: send.body.clone(),
            created_at: "2026-12-02T00:00:00Z".into(),
            parked: false,
        };
        store.upsert_confirmed(&confirmed, own).unwrap();
        assert_eq!(store.list_in_creation_order().unwrap().len(), 2 - index);
    }
    assert_eq!(
        store
            .save_message(session, chat, saved, "2026-12-02T00:00:00.000Z")
            .unwrap(),
        SaveMessageResult::Saved
    );
    let reminder = Reminder {
        id: "aaaaaaaa22".into(),
        text: "Remember".into(),
        due_at: 1_798_700_000,
        offset_minutes: 0,
        conversation_id: None,
        shared: false,
        done_at: None,
        created_at: 1_798_699_000,
    };
    assert_eq!(
        store.add_reminder(&reminder, None).unwrap(),
        ReminderAdded::Stored
    );
    drop(store);

    let mut store = Store::open(&path, &KEY).unwrap();
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(store.page(chat, None, 10).unwrap().len(), 5);
    assert!(store.saved_ids(session).unwrap().contains(&saved));
    assert_eq!(store.reminders().unwrap(), std::slice::from_ref(&reminder));
    assert!(store.end_session(session, || true).unwrap());
    assert_eq!(store.draft(chat, session).unwrap(), None);
    assert!(store.saved_ids(session).unwrap().is_empty());
    assert_eq!(store.taste_membership().unwrap(), None);
    assert_eq!(store.reminders().unwrap(), [reminder]);
    drop(store);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.draft(chat, session).unwrap(), None);
    assert!(store.saved_ids(session).unwrap().is_empty());
    assert_eq!(store.taste_membership().unwrap(), None);
    assert_eq!(store.reminders().unwrap().len(), 1);
    drop(store);
    let conn = raw(&path);
    for table in [
        "drafts",
        "saved_messages",
        "taste_membership",
        "taste_cards",
        "taste_answers",
        "taste_pictures",
    ] {
        let count: i64 = conn
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
}

/// The first table of step 0010 is already there when its second one fails.
#[test]
fn failed_v9_upgrade_leaves_the_old_schema() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v9.sql"), 9);
    raw(&path)
        .execute_batch("CREATE TABLE reminders (other TEXT)")
        .unwrap();
    let before = all_rows(&path);
    assert!(matches!(
        Store::open(&path, &KEY),
        Err(StorageError::Migration)
    ));
    assert_eq!(version(&path), 9);
    assert_eq!(all_rows(&path), before);
    let games: i64 = raw(&path)
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'puzzle_games'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(games, 0);
}

#[test]
fn v10_upgrade_preserves_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v9.sql"), 9);
    let conn = raw(&path);
    conn.execute_batch(include_str!("../migrations/0010_together.sql"))
        .unwrap();
    conn.pragma_update(None, "user_version", 10).unwrap();
    drop(conn);
    let before = all_rows(&path);
    drop(Store::open(&path, &KEY).unwrap());
    assert_eq!(version(&path), SCHEMA_VERSION);
    assert_eq!(all_rows(&path), before);
}

#[test]
fn current_database_opens_while_another_connection_writes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    drop(Store::open(&path, &KEY).unwrap());
    let writer = raw(&path);
    writer.execute_batch("BEGIN IMMEDIATE").unwrap();
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.cursor().unwrap(), relay_domain::EventSeq(0));
}

/// Opens the database at `path` on 8 connections at once, with the real waits of
/// `Store::open`; `lock_tests` forces each order of events.
fn open_at_once(path: &std::path::Path) -> Vec<Store> {
    let barrier = std::sync::Barrier::new(8);
    let opened: Vec<_> = std::thread::scope(|scope| {
        let threads: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    barrier.wait();
                    Store::open(path, &KEY)
                })
            })
            .collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    assert_eq!(version(path), SCHEMA_VERSION);
    opened.into_iter().map(Result::unwrap).collect()
}

#[test]
fn connections_that_open_an_old_database_at_once_all_succeed() {
    for journal_mode in ["WAL", "DELETE"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        fixture(&path, include_str!("fixtures/v9.sql"), 9);
        raw(&path)
            .pragma_update(None, "journal_mode", journal_mode)
            .unwrap();
        let before = all_rows(&path);
        for store in open_at_once(&path) {
            assert_eq!(store.list_in_creation_order().unwrap(), expected_pending());
        }
        assert_eq!(all_rows(&path), before);
    }
}

#[test]
fn connections_that_create_a_database_at_once_all_succeed() {
    for _ in 0..20 {
        let dir = tempfile::tempdir().unwrap();
        for store in open_at_once(&dir.path().join("store.db")) {
            assert_eq!(store.cursor().unwrap(), relay_domain::EventSeq(0));
        }
    }
}
