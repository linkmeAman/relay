#![allow(clippy::unwrap_used)]
//! Historical-schema fixtures upgrade with zero pending-send loss (CE-026, TST-014, REL-029).

use relay_storage::{PendingSend, PendingStatus, SCHEMA_VERSION, Store};

const KEY: [u8; 32] = [21; 32];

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

#[test]
fn v1_fixture_with_pending_sends_migrates_with_zero_loss() {
    const BOB: &str = "00000000-0000-0000-0000-00000000000c";
    const DAN: &str = "00000000-0000-0000-0000-00000000000d";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    fixture(&path, include_str!("fixtures/v1.sql"), 1);
    let store = Store::open(&path, &KEY).unwrap();
    let expected = vec![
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
    ];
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
