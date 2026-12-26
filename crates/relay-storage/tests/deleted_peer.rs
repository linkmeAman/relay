#![allow(clippy::unwrap_used)]
use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use relay_storage::{
    ConfirmedMessage, ConversationRow, DeletedAuthor, ReportedCursors, Snapshot, Store,
};

fn uuid(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn own() -> UserId {
    uuid(1).parse().unwrap()
}
fn peer() -> UserId {
    uuid(2).parse().unwrap()
}
fn chat() -> ConversationId {
    uuid(3).parse().unwrap()
}
fn row() -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: chat(),
        peer_user_id: peer(),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(100),
        last_activity: "time".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}
fn message(n: u64, sender: UserId) -> ConfirmedMessage {
    ConfirmedMessage {
        id: uuid(1000 + n).parse().unwrap(),
        conversation_id: chat(),
        sender_id: sender,
        client_message_id: uuid(2000 + n).parse().unwrap(),
        sequence_number: SequenceNumber(n),
        body: b"text".to_vec(),
        created_at: "time".into(),
        parked: false,
    }
}
fn deleted() -> DeletedAuthor {
    DeletedAuthor {
        conversation_id: chat(),
        actor_id: peer(),
    }
}
fn apply(
    store: &mut Store,
    entries: &[DeletedAuthor],
    cursor: u64,
) -> Result<relay_storage::BatchEffects, relay_storage::StorageError> {
    store.apply_batch_with_effects(&[], &[], &[], &[], entries, EventSeq(cursor), own())
}

#[test]
fn whole_author_parks_all_and_is_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[1; 32]).unwrap();
    store.upsert_conversation(&row()).unwrap();
    let messages: Vec<_> = (1..=75).map(|n| message(n, peer())).collect();
    store.apply_batch(&messages, EventSeq(1), own()).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "01".repeat(32)))
        .unwrap();
    conn.execute_batch("CREATE TRIGGER fail_cursor BEFORE UPDATE ON sync_state BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    assert!(apply(&mut store, &[deleted()], 2).is_err());
    conn.execute_batch("DROP TRIGGER fail_cursor").unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(1));
    assert!(
        store
            .page(chat(), None, 100)
            .unwrap()
            .iter()
            .all(|m| !m.parked && !m.body.is_empty())
    );
    assert!(
        !store
            .overview(own(), None, chat())
            .unwrap()
            .unwrap()
            .conversation
            .peer_deleted
    );
    assert_eq!(
        apply(&mut store, &[deleted()], 2)
            .unwrap()
            .affected_conversations,
        vec![chat()]
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(2));
    let page = store.page(chat(), None, 100).unwrap();
    assert_eq!(page.len(), 75);
    assert!(page.iter().all(|m| m.parked && m.body.is_empty()));
}

#[test]
fn old_page_and_conflict_cannot_restore_body() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[2; 32]).unwrap();
    store.upsert_conversation(&row()).unwrap();
    let original = message(1, peer());
    let own_message = message(2, own());
    store
        .apply_batch(&[original.clone(), own_message.clone()], EventSeq(1), own())
        .unwrap();
    let mut parked = own_message.clone();
    parked.parked = true;
    store
        .apply_batch(&[parked, own_message], EventSeq(2), own())
        .unwrap();
    apply(&mut store, &[deleted()], 3).unwrap();
    store
        .apply_batch(
            &[original, message(3, peer()), message(4, peer())],
            EventSeq(4),
            own(),
        )
        .unwrap();
    assert!(
        store
            .page(chat(), None, 100)
            .unwrap()
            .iter()
            .all(|m| m.parked && m.body.is_empty())
    );
}

#[test]
fn reset_and_unknown_chat_keep_mark() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[3; 32]).unwrap();
    apply(&mut store, &[deleted()], 1).unwrap();
    let other: UserId = uuid(9).parse().unwrap();
    let snapshot = Snapshot {
        conversations: vec![row()],
        messages: vec![message(1, peer()), message(2, own()), message(3, other)],
    };
    store.reset_snapshot(&snapshot, EventSeq(2)).unwrap();
    let page = store.page(chat(), None, 10).unwrap();
    assert!(page.iter().find(|m| m.sender_id == peer()).unwrap().parked);
    assert!(
        page.iter()
            .filter(|m| m.sender_id != peer())
            .all(|m| !m.parked && m.body == b"text")
    );
    assert!(
        store
            .overview(own(), None, chat())
            .unwrap()
            .unwrap()
            .conversation
            .peer_deleted
    );
    store.reset_snapshot(&snapshot, EventSeq(3)).unwrap();
    assert!(
        store
            .page(chat(), None, 10)
            .unwrap()
            .iter()
            .find(|m| m.sender_id == peer())
            .unwrap()
            .body
            .is_empty()
    );
}

#[test]
fn stale_summary_never_clears_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[4; 32]).unwrap();
    store.upsert_conversation(&row()).unwrap();
    store
        .apply_batch(&[message(1, peer())], EventSeq(1), own())
        .unwrap();
    let mut summary = row();
    summary.peer_deleted = true;
    assert!(store.upsert_conversation(&summary).unwrap());
    for value in [false, false, true] {
        summary.peer_deleted = value;
        store.upsert_conversation(&summary).unwrap();
        store
            .apply_batch(&[message(1, peer())], EventSeq(1), own())
            .unwrap();
        assert!(
            store
                .overview(own(), None, chat())
                .unwrap()
                .unwrap()
                .conversation
                .peer_deleted
        );
        assert!(store.page(chat(), None, 10).unwrap()[0].body.is_empty());
    }
    let mut wrong = row();
    wrong.peer_user_id = own();
    wrong.peer_deleted = true;
    assert!(store.upsert_conversation(&wrong).is_err());
}

#[test]
fn deleted_summary_in_snapshot_parks_stale_history() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[5; 32]).unwrap();
    let mut deleted_row = row();
    deleted_row.peer_deleted = true;
    let snapshot = Snapshot {
        conversations: vec![deleted_row, row()],
        messages: vec![message(1, peer())],
    };
    store.reset_snapshot(&snapshot, EventSeq(1)).unwrap();
    assert!(
        store
            .overview(own(), None, chat())
            .unwrap()
            .unwrap()
            .conversation
            .peer_deleted
    );
    assert!(store.page(chat(), None, 10).unwrap()[0].body.is_empty());
}

#[test]
fn summary_paths_report_new_mark() {
    for path in 0..4 {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().join("db"), &[6; 32]).unwrap();
        store.upsert_conversation(&row()).unwrap();
        store
            .apply_batch(&[message(1, peer())], EventSeq(1), own())
            .unwrap();
        let mut summary = row();
        summary.peer_deleted = true;
        match path {
            0 => assert!(
                store
                    .apply_contact_summary(&summary, 0)
                    .unwrap()
                    .list_changed
            ),
            1 => assert_eq!(store.repair_receipts(&[summary]).unwrap(), vec![chat()]),
            2 => {
                summary.reported = ReportedCursors {
                    last_read_sequence: Some(SequenceNumber(0)),
                    peer_delivered_sequence: Some(SequenceNumber(0)),
                    peer_read_sequence: Some(SequenceNumber(0)),
                };
                assert_eq!(store.repair_receipts(&[summary]).unwrap(), vec![chat()]);
            }
            _ => assert_eq!(
                store
                    .apply_batch_with_effects(&[summary], &[], &[], &[], &[], EventSeq(2), own())
                    .unwrap()
                    .affected_conversations,
                vec![chat()]
            ),
        }
        assert!(store.conversations().unwrap()[0].peer_deleted);
        let message = &store.page(chat(), None, 10).unwrap()[0];
        assert!(message.parked && message.body.is_empty());
    }
}

#[test]
fn wrong_events_do_not_stop_batch() {
    for actor in [own(), uuid(0).parse().unwrap(), uuid(9).parse().unwrap()] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().join("db"), &[7; 32]).unwrap();
        store.upsert_conversation(&row()).unwrap();
        let wrong = DeletedAuthor {
            conversation_id: chat(),
            actor_id: actor,
        };
        let mut wrong_summary = row();
        wrong_summary.peer_deleted = true;
        wrong_summary.peer_user_id = actor;
        let effects = store
            .apply_batch_with_effects(
                &[wrong_summary],
                &[message(1, peer())],
                &[],
                &[],
                &[wrong, deleted()],
                EventSeq(2),
                own(),
            )
            .unwrap();
        assert_eq!(store.cursor().unwrap(), EventSeq(2));
        assert_eq!(effects.affected_conversations, vec![chat()]);
        assert_eq!(store.conversations().unwrap()[0].peer_user_id, peer());
        assert!(store.page(chat(), None, 10).unwrap()[0].parked);
    }
}

#[test]
fn park_event_commits_before_ack_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[8; 32]).unwrap();
    store.upsert_conversation(&row()).unwrap();
    store
        .apply_batch(&[message(1, peer())], EventSeq(1), own())
        .unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "08".repeat(32)))
        .unwrap();
    conn.execute_batch("CREATE TRIGGER fail_cursor BEFORE UPDATE ON sync_state BEGIN SELECT RAISE(ABORT, 'injected'); END;").unwrap();
    assert!(apply(&mut store, &[deleted()], 2).is_err());
    conn.execute_batch("DROP TRIGGER fail_cursor").unwrap();
    drop(conn);
    drop(store);
    let mut store = Store::open(&path, &[8; 32]).unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(1));
    assert!(!store.page(chat(), None, 10).unwrap()[0].parked);
    apply(&mut store, &[deleted()], 2).unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(2));
    assert!(store.page(chat(), None, 10).unwrap()[0].parked);
}
