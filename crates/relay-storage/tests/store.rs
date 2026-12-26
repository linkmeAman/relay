#![allow(clippy::unwrap_used)]

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_storage::{PendingStatus, Snapshot, StorageError, Store};

fn self_id() -> UserId {
    "00000000-0000-0000-0000-000000000001".parse().unwrap()
}

#[test]
fn storage_encryption_open_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [1; 32];
    drop(Store::open(&path, &key).unwrap());
    assert_ne!(&std::fs::read(&path).unwrap()[..16], b"SQLite format 3\0");
    assert!(matches!(
        Store::open(&path, &[2; 32]),
        Err(StorageError::Unreadable)
    ));
    Store::open(&path, &key).unwrap();
}

fn uuid(name: &str) -> String {
    let value = [
        "c",
        "u",
        "one",
        "two",
        "three",
        "bad",
        "missing",
        "old",
        "new",
        "duplicate",
        "different",
        "other",
    ]
    .iter()
    .position(|value| *value == name)
    .unwrap()
        + 1;
    format!("00000000-0000-0000-0000-{value:012x}")
}
fn conversation_id(name: &str) -> ConversationId {
    uuid(name).parse().unwrap()
}
fn client_id(name: &str) -> ClientMessageId {
    uuid(name).parse().unwrap()
}

fn conversation() -> relay_storage::ConversationRow {
    relay_storage::ConversationRow {
        peer_deleted: false,
        id: conversation_id("c"),
        peer_user_id: uuid("u").parse().unwrap(),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(2),
        last_activity: "2026-01-01".into(),
        created_at: None,
        reported: relay_storage::ReportedCursors::default(),
        contact_state: None,
    }
}
fn message(id: &str, sequence: i64) -> relay_storage::ConfirmedMessage {
    relay_storage::ConfirmedMessage {
        id: uuid(id).parse::<MessageId>().unwrap(),
        conversation_id: conversation_id("c"),
        sender_id: uuid("u").parse().unwrap(),
        client_message_id: client_id(id),
        sequence_number: SequenceNumber(sequence as u64),
        body: b"body".to_vec(),
        created_at: (10 - sequence).to_string(),
        parked: false,
    }
}
fn pending() -> relay_storage::PendingSend {
    relay_storage::PendingSend {
        client_message_id: client_id("one"),
        conversation_id: conversation_id("c"),
        body: b"body".to_vec(),
        created_at: "1".into(),
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    }
}

#[test]
fn right_key_reopens_existing_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [8; 32];
    let store = Store::open(&path, &key).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    drop(store);
    assert_eq!(
        Store::open(&path, &key).unwrap().conversations().unwrap(),
        vec![conversation()]
    );
}

#[test]
fn damaged_encrypted_header_is_unreadable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [9; 32];
    drop(Store::open(&path, &key).unwrap());
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[0] ^= 1;
    std::fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        Store::open(&path, &key),
        Err(StorageError::Unreadable)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
}

#[test]
fn repositories_are_atomic_and_persistent() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [3; 32];
    let mut store = Store::open(&path, &key).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.enqueue(&pending()).unwrap();
    let mut own = message("one", 1);
    own.sender_id = self_id();
    let batch = [own.clone(), message("two", 2)];
    store.apply_batch(&batch, EventSeq(3), self_id()).unwrap();
    store.apply_batch(&batch, EventSeq(3), self_id()).unwrap();
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.page(conversation_id("c"), None, 10).unwrap(),
        vec![message("two", 2), own]
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(3));
    let mut bad = message("bad", 4);
    bad.conversation_id = conversation_id("missing");
    assert!(
        store
            .apply_batch(&[message("three", 3), bad], EventSeq(4), self_id())
            .is_err()
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(3));
    assert_eq!(store.page(conversation_id("c"), None, 10).unwrap().len(), 2);
    store.enqueue(&pending()).unwrap();
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![],
                messages: vec![],
            },
            EventSeq(7),
        )
        .unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), vec![pending()]);
    drop(store);
    let reopened = Store::open(&path, &key).unwrap();
    assert_eq!(reopened.list_in_creation_order().unwrap(), vec![pending()]);
    assert_eq!(reopened.cursor().unwrap(), EventSeq(7));
}

/// The same with released code, checked by hand on 2026-12-25, because the old code is not
/// part of this repository. To repeat it for a new schema version:
/// 1. `git archive v0.2.0` into an empty folder. Give its `relay-domain` and `relay-storage`
///    another version (`0.0.9`), so that they can stand next to today's crates.
/// 2. Add today's `relay-storage` to the old one's dev-dependencies, by path and with
///    another name.
/// 3. In a test there: create a database with a queued send with the old code, open it with
///    today's code, save a draft and close it. Keep the bytes of every file in the folder.
/// 4. Open it with the old `Store::open` and `open_or_recover`, compare the bytes, then open
///    it with today's code again.
///
/// Result for v0.2.0 (schema 3) and schema 4: both old functions returned `NewerSchema`, no
/// file changed, and today's code still read the queued send and the draft.
#[test]
fn newer_schema_is_refused_without_modifying_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [4; 32];
    drop(Store::open(&path, &key).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let key_value = format!("x'{}'", "04".repeat(32));
    conn.pragma_update(None, "key", key_value).unwrap();
    conn.pragma_update(None, "user_version", relay_storage::SCHEMA_VERSION + 1)
        .unwrap();
    drop(conn);
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        Store::open(&path, &key),
        Err(StorageError::NewerSchema)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn retryable_errors_do_not_fail_pending_sends() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db"), &[5; 32]).unwrap();
    store.enqueue(&pending()).unwrap();
    assert!(matches!(
        store.mark_failed(client_id("one"), "unavailable"),
        Err(StorageError::Retryable)
    ));
    store.bump_attempt(client_id("one")).unwrap();
    assert_eq!(
        store.list_in_creation_order().unwrap()[0].status,
        PendingStatus::Pending
    );
    assert_eq!(store.list_in_creation_order().unwrap()[0].attempts, 1);
    store.mark_failed(client_id("one"), "forbidden").unwrap();
    assert_eq!(
        store.list_in_creation_order().unwrap()[0].status,
        PendingStatus::Failed
    );
}

#[test]
fn snapshot_replacement_is_atomic_and_preserves_pending() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[6; 32]).unwrap();
    store.enqueue(&pending()).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store
        .upsert_confirmed(&message("old", 1), self_id())
        .unwrap();
    let mut bad = message("bad", 1);
    bad.conversation_id = conversation_id("missing");
    assert!(
        store
            .reset_snapshot(
                &Snapshot {
                    conversations: vec![conversation()],
                    messages: vec![message("new", 2), bad]
                },
                EventSeq(7)
            )
            .is_err()
    );
    assert_eq!(
        store.page(conversation_id("c"), None, 10).unwrap(),
        vec![message("old", 1)]
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![message("new", 2)],
            },
            EventSeq(7),
        )
        .unwrap();
    assert_eq!(
        store.page(conversation_id("c"), None, 10).unwrap(),
        vec![message("new", 2)]
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(7));
    assert_eq!(store.list_in_creation_order().unwrap(), vec![pending()]);
}

#[test]
fn replayed_older_batch_does_not_revert_state_or_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[7; 32]).unwrap();
    let mut conv = conversation();
    conv.last_sequence = SequenceNumber(0);
    store.upsert_conversation(&conv).unwrap();
    store
        .apply_batch(
            &[message("one", 1), message("two", 2)],
            EventSeq(2),
            self_id(),
        )
        .unwrap();
    store
        .apply_batch(
            &[message("two", 2), message("three", 3)],
            EventSeq(3),
            self_id(),
        )
        .unwrap();
    store
        .apply_batch(&[message("one", 1)], EventSeq(1), self_id())
        .unwrap();
    let mut same_client = message("duplicate", 0);
    same_client.client_message_id = client_id("two");
    store
        .apply_batch(
            &[message("different", 2), same_client],
            EventSeq(3),
            self_id(),
        )
        .unwrap();
    assert_eq!(store.page(conversation_id("c"), None, 10).unwrap().len(), 3);
    assert_eq!(
        store.conversations().unwrap()[0].last_sequence,
        SequenceNumber(3)
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(3));
}

#[test]
fn peer_confirmation_does_not_clear_our_pending() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[10; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.enqueue(&pending()).unwrap();
    store
        .upsert_confirmed(&message("one", 1), self_id())
        .unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), vec![pending()]);
}

#[test]
fn invalid_stored_values_are_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &[11; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.enqueue(&pending()).unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "0b".repeat(32)))
        .unwrap();
    conn.execute("UPDATE conversations SET peer_user_id = 'invalid'", [])
        .unwrap();
    assert!(matches!(store.conversations(), Err(StorageError::Corrupt)));
    conn.execute(
        "UPDATE conversations SET peer_user_id = ?1, last_sequence = -1",
        [uuid("u")],
    )
    .unwrap();
    assert!(matches!(store.conversations(), Err(StorageError::Corrupt)));
    conn.execute("UPDATE sync_state SET event_cursor = -1", [])
        .unwrap();
    assert!(matches!(store.cursor(), Err(StorageError::Corrupt)));
    conn.pragma_update(None, "ignore_check_constraints", true)
        .unwrap();
    conn.execute("UPDATE pending_sends SET status = 'invalid'", [])
        .unwrap();
    assert!(matches!(
        store.list_in_creation_order(),
        Err(StorageError::Corrupt)
    ));
}

#[test]
fn server_message_activity_only_moves_forward() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[12; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let mut newer = message("one", 1);
    newer.created_at = "2026-02-01T00:00:00Z".into();
    store.upsert_confirmed(&newer, self_id()).unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].last_activity,
        newer.created_at
    );
    let mut older = message("two", 2);
    older.created_at = "2026-01-02T00:00:00Z".into();
    store.upsert_confirmed(&older, self_id()).unwrap();
    store.upsert_confirmed(&newer, self_id()).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].last_activity,
        newer.created_at
    );
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![newer.clone()],
            },
            EventSeq(0),
        )
        .unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].last_activity,
        newer.created_at
    );
}

#[test]
fn older_conversation_summary_does_not_lower_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db"), &[3; 32]).unwrap();
    let mut summary = conversation();
    summary.last_sequence = SequenceNumber(60);
    store.upsert_conversation(&summary).unwrap();
    summary.last_sequence = SequenceNumber(5);
    store.upsert_conversation(&summary).unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].last_sequence,
        SequenceNumber(60)
    );
}

#[test]
fn requeue_only_resets_failed_sends() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db"), &[5; 32]).unwrap();
    store.enqueue(&pending()).unwrap();
    store.bump_attempt(client_id("one")).unwrap();
    let before = store.list_in_creation_order().unwrap();
    assert_eq!(store.requeue(client_id("one")).unwrap(), None);
    assert_eq!(store.list_in_creation_order().unwrap(), before);
    store.mark_failed(client_id("one"), "forbidden").unwrap();
    assert_eq!(
        store.requeue(client_id("one")).unwrap(),
        Some(conversation_id("c"))
    );
    let row = &store.list_in_creation_order().unwrap()[0];
    assert_eq!(row.status, PendingStatus::Pending);
    assert_eq!(row.attempts, 0);
    assert_eq!(row.last_error, None);
}

#[test]
fn settings_report_real_changes_and_persist() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &[13; 32]).unwrap();
    assert_eq!(store.setting("me").unwrap(), None);
    assert!(store.put_setting("me", "first").unwrap());
    assert!(!store.put_setting("me", "first").unwrap());
    assert!(store.put_setting("me", "second").unwrap());
    drop(store);
    let store = Store::open(&path, &[13; 32]).unwrap();
    assert_eq!(store.setting("me").unwrap().as_deref(), Some("second"));
    assert!(store.delete_setting("me").unwrap());
    assert!(!store.delete_setting("me").unwrap());
    assert_eq!(store.setting("me").unwrap(), None);
}

#[test]
fn pending_order_follows_insertion_not_created_at_text() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[13; 32]).unwrap();
    // The device clock went back between the two sends; FIFO order still holds
    // and survives a delete of the newest row followed by another insert.
    let first = relay_storage::PendingSend {
        client_message_id: client_id("one"),
        created_at: "2026-12-09T10:00:00.000Z".into(),
        ..pending()
    };
    let second = relay_storage::PendingSend {
        client_message_id: client_id("two"),
        created_at: "2026-12-09T09:00:00.000Z".into(),
        ..pending()
    };
    let third = relay_storage::PendingSend {
        client_message_id: client_id("three"),
        created_at: "2026-12-09T08:00:00.000Z".into(),
        ..pending()
    };
    store.enqueue(&first).unwrap();
    store.enqueue(&second).unwrap();
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![first.clone(), second.clone()]
    );
    // Confirming our own message removes its pending row.
    store.upsert_conversation(&conversation()).unwrap();
    let confirmed = relay_storage::ConfirmedMessage {
        sender_id: self_id(),
        ..message("two", 1)
    };
    store.upsert_confirmed(&confirmed, self_id()).unwrap();
    store.enqueue(&third).unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), vec![first, third]);
}

#[test]
fn discard_deletes_only_failed_sends_of_that_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[14; 32]).unwrap();
    store.enqueue(&pending()).unwrap();
    // Queued: never discarded.
    assert!(
        !store
            .discard_failed(conversation_id("c"), client_id("one"))
            .unwrap()
    );
    store.mark_failed(client_id("one"), "forbidden").unwrap();
    // Failed, but named under another conversation: untouched.
    assert!(
        !store
            .discard_failed(conversation_id("other"), client_id("one"))
            .unwrap()
    );
    assert_eq!(store.list_in_creation_order().unwrap().len(), 1);
    assert!(
        store
            .discard_failed(conversation_id("c"), client_id("one"))
            .unwrap()
    );
    assert!(store.list_in_creation_order().unwrap().is_empty());
    // Confirmed messages are not pending rows, so discard can't reach them.
    store.upsert_conversation(&conversation()).unwrap();
    store
        .upsert_confirmed(&message("two", 1), self_id())
        .unwrap();
    assert!(
        !store
            .discard_failed(conversation_id("c"), client_id("two"))
            .unwrap()
    );
    assert_eq!(store.page(conversation_id("c"), None, 10).unwrap().len(), 1);
}

#[test]
fn conversation_batch_rolls_back_with_cursor_and_messages() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[1; 32]).unwrap();
    let mut bad = message("bad", 1);
    bad.conversation_id = conversation_id("missing");
    assert!(
        store
            .apply_batch_with_effects(
                &[conversation()],
                &[bad],
                &[],
                &[],
                &[],
                EventSeq(1),
                self_id()
            )
            .is_err()
    );
    assert!(store.conversations().unwrap().is_empty());
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    for _ in 0..2 {
        store
            .apply_batch_with_effects(
                &[conversation()],
                &[],
                &[],
                &[],
                &[],
                EventSeq(1),
                self_id(),
            )
            .unwrap();
        assert_eq!(store.conversations().unwrap(), vec![conversation()]);
        assert_eq!(store.cursor().unwrap(), EventSeq(1));
    }
}

/// [`conversation`] as a summary that says when the chat was created.
fn started(at: Option<&str>) -> relay_storage::ConversationRow {
    relay_storage::ConversationRow {
        created_at: at.map(Into::into),
        ..conversation()
    }
}

fn start(store: &Store) -> Option<String> {
    let [row] = store.conversations().unwrap().try_into().unwrap();
    row.created_at
}

const START: &str = "2026-05-03T08:00:00Z";

#[test]
fn a_summary_without_a_start_keeps_the_stored_one() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db"), &[3; 32]).unwrap();
    store.upsert_conversation(&started(None)).unwrap();
    assert_eq!(start(&store), None);
    store.upsert_conversation(&started(Some(START))).unwrap();
    assert_eq!(start(&store).as_deref(), Some(START));
    store.upsert_conversation(&started(None)).unwrap();
    assert_eq!(start(&store).as_deref(), Some(START));
    // The server is the authority: what it says now counts.
    let corrected = "2026-05-02T08:00:00Z";
    store
        .upsert_conversation(&started(Some(corrected)))
        .unwrap();
    assert_eq!(start(&store).as_deref(), Some(corrected));
}

#[test]
fn messages_move_the_activity_and_never_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[3; 32]).unwrap();
    for at in [None, Some(START)] {
        store.upsert_conversation(&started(at)).unwrap();
        for (id, sequence) in [("one", 1), ("two", 2)] {
            let mut message = message(id, sequence);
            message.created_at = format!("2026-06-0{sequence}T00:00:00Z");
            store
                .apply_batch(&[message], EventSeq(sequence as u64), self_id())
                .unwrap();
        }
        assert_eq!(start(&store).as_deref(), at);
        assert_eq!(
            store.conversations().unwrap()[0].last_activity,
            "2026-06-02T00:00:00Z"
        );
    }
}

#[test]
fn a_reset_keeps_a_known_start_unless_the_snapshot_has_one() {
    let corrected = "2026-05-02T08:00:00Z";
    for (stored, snapshot, expected) in [
        (Some(START), vec![None], Some(START)),
        (Some(START), vec![Some(corrected)], Some(corrected)),
        (None, vec![Some(START)], Some(START)),
        (None, vec![None], None),
        // The same chat twice in one paged list.
        (None, vec![Some(START), None], Some(START)),
        (Some(START), vec![Some(corrected), None], Some(corrected)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(dir.path().join("store.db"), &[3; 32]).unwrap();
        store.upsert_conversation(&started(stored)).unwrap();
        store
            .reset_snapshot(
                &Snapshot {
                    conversations: snapshot.iter().map(|at| started(*at)).collect(),
                    messages: vec![message("one", 1)],
                },
                EventSeq(4),
            )
            .unwrap();
        assert_eq!(
            start(&store).as_deref(),
            expected,
            "{stored:?} then {snapshot:?}"
        );
    }
}
