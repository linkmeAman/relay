#![allow(clippy::unwrap_used)]
//! Contact-state persistence and summary fetch marks (ADR-063).
use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use relay_storage::{ContactState, ConversationRow, ReportedCursors, Snapshot, Store};

fn id(n: u64) -> ConversationId {
    format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
}
fn row(n: u64) -> ConversationRow {
    ConversationRow {
        id: id(n),
        peer_user_id: "00000000-0000-0000-0000-000000000011"
            .parse::<UserId>()
            .unwrap(),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-01".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}
fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "1f".repeat(32)))
        .unwrap();
    conn
}

#[test]
fn cursor_and_mark_commit_or_rollback_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    raw(&path).execute_batch("CREATE TRIGGER reject_cursor BEFORE UPDATE OF event_cursor ON sync_state BEGIN SELECT RAISE(ABORT, 'reject'); END;").unwrap();
    assert!(store.mark_contact_changed(id(1), EventSeq(1)).is_err());
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.due_contact_summaries(10).unwrap().is_empty());
    raw(&path)
        .execute_batch("DROP TRIGGER reject_cursor")
        .unwrap();
    store.mark_contact_changed(id(1), EventSeq(1)).unwrap();
    store.mark_contact_changed(id(2), EventSeq(2)).unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(2));
    assert_eq!(store.due_contact_summaries(10).unwrap(), vec![(id(1), 1)]);
}

#[test]
fn overlapping_fetches_keep_new_marks_and_absent_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let mut chat = row(1);
    store.upsert_conversation(&chat).unwrap();
    store.upsert_conversation(&row(2)).unwrap();
    store.mark_contact_changed(id(2), EventSeq(1)).unwrap();
    store.mark_contact_changed(id(1), EventSeq(2)).unwrap();
    assert_eq!(store.due_contact_summaries(1).unwrap(), vec![(id(1), 1)]);
    store.mark_contact_changed(id(1), EventSeq(3)).unwrap();
    let state = ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: false,
    };
    chat.contact_state = Some(state);
    store.apply_contact_summary(&chat, 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(10).unwrap(),
        vec![(id(1), 2), (id(2), 1)]
    );
    store.apply_contact_summary(&chat, 2).unwrap();
    store.mark_contact_changed(id(1), EventSeq(4)).unwrap();
    chat.contact_state = None;
    store.apply_contact_summary(&chat, 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(10).unwrap(),
        vec![(id(1), 3), (id(2), 1)]
    );
    assert_eq!(
        store
            .conversations()
            .unwrap()
            .iter()
            .find(|c| c.id == id(1))
            .unwrap()
            .contact_state,
        Some(state)
    );
    chat.contact_state = Some(ContactState {
        can_block: true,
        ..state
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(
        store
            .conversations()
            .unwrap()
            .iter()
            .find(|c| c.id == id(1))
            .unwrap()
            .contact_state,
        chat.contact_state
    );
    chat.contact_state = None;
    store.upsert_conversation(&chat).unwrap();
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat.clone()],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        Some(ContactState {
            can_block: true,
            ..state
        })
    );
    assert_eq!(store.due_contact_summaries(10).unwrap(), vec![(id(1), 3)]);
    chat.contact_state = Some(ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: false,
    });
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat.clone()],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        chat.contact_state
    );
}

#[test]
fn database_rejects_partial_or_invalid_contact_states() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    let conn = raw(&path);
    for values in [
        "1, NULL, NULL",
        "NULL, 1, NULL",
        "NULL, NULL, 1",
        "1, 1, NULL",
        "1, NULL, 1",
        "NULL, 1, 1",
        "2, 1, 1",
    ] {
        assert!(
            conn.execute_batch(&format!(
                "UPDATE conversations SET (blocked_by_me, ended_by_me, can_block) = ({values})"
            ))
            .is_err(),
            "{values}"
        );
    }
}
