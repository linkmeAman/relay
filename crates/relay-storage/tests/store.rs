#![allow(clippy::unwrap_used)]

use relay_domain::{EventSeq, UserId};
use relay_storage::{Snapshot, StorageError, Store};

fn self_id() -> UserId {
    "00000000-0000-0000-0000-000000000001".parse().unwrap()
}

#[test]
fn encrypted_open_and_reopen() {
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

fn conversation() -> relay_storage::ConversationRow {
    relay_storage::ConversationRow {
        id: "c".into(),
        peer_user_id: "u".into(),
        peer_handle: "peer".into(),
        last_sequence: 2,
        last_activity: "2026-01-01".into(),
    }
}
fn message(id: &str, sequence: i64) -> relay_storage::ConfirmedMessage {
    relay_storage::ConfirmedMessage {
        id: id.into(),
        conversation_id: "c".into(),
        sender_id: "u".into(),
        client_message_id: id.into(),
        sequence_number: sequence,
        body: b"body".to_vec(),
        created_at: (10 - sequence).to_string(),
        parked: false,
    }
}
fn pending() -> relay_storage::PendingSend {
    relay_storage::PendingSend {
        client_message_id: "one".into(),
        conversation_id: "c".into(),
        body: b"body".to_vec(),
        created_at: "1".into(),
        attempts: 0,
        last_error: None,
        status: "pending".into(),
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
    own.sender_id = self_id().to_string();
    let batch = [own.clone(), message("two", 2)];
    store.apply_batch(&batch, EventSeq(3), self_id()).unwrap();
    store.apply_batch(&batch, EventSeq(3), self_id()).unwrap();
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.page("c", None, 10).unwrap(),
        vec![message("two", 2), own]
    );
    assert_eq!(store.cursor().unwrap(), 3);
    let mut bad = message("bad", 4);
    bad.conversation_id = "missing".into();
    assert!(
        store
            .apply_batch(&[message("three", 3), bad], EventSeq(4), self_id())
            .is_err()
    );
    assert_eq!(store.cursor().unwrap(), 3);
    assert_eq!(store.page("c", None, 10).unwrap().len(), 2);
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
    assert_eq!(reopened.cursor().unwrap(), 7);
}

#[test]
fn newer_schema_is_refused_without_modifying_data() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [4; 32];
    drop(Store::open(&path, &key).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    let key_value = format!("x'{}'", "04".repeat(32));
    conn.pragma_update(None, "key", key_value).unwrap();
    conn.pragma_update(None, "user_version", 2).unwrap();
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
        store.mark_failed("one", "unavailable"),
        Err(StorageError::Retryable)
    ));
    store.bump_attempt("one").unwrap();
    assert_eq!(store.list_in_creation_order().unwrap()[0].status, "pending");
    assert_eq!(store.list_in_creation_order().unwrap()[0].attempts, 1);
    store.mark_failed("one", "forbidden").unwrap();
    assert_eq!(store.list_in_creation_order().unwrap()[0].status, "failed");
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
    bad.conversation_id = "missing".into();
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
    assert_eq!(store.page("c", None, 10).unwrap(), vec![message("old", 1)]);
    assert_eq!(store.cursor().unwrap(), 0);
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![message("new", 2)],
            },
            EventSeq(7),
        )
        .unwrap();
    assert_eq!(store.page("c", None, 10).unwrap(), vec![message("new", 2)]);
    assert_eq!(store.cursor().unwrap(), 7);
    assert_eq!(store.list_in_creation_order().unwrap(), vec![pending()]);
}

#[test]
fn replayed_older_batch_does_not_revert_state_or_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[7; 32]).unwrap();
    let mut conv = conversation();
    conv.last_sequence = 0;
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
    same_client.client_message_id = "two".into();
    store
        .apply_batch(
            &[message("different", 2), same_client],
            EventSeq(3),
            self_id(),
        )
        .unwrap();
    assert_eq!(store.page("c", None, 10).unwrap().len(), 3);
    assert_eq!(store.conversations().unwrap()[0].last_sequence, 3);
    assert_eq!(store.cursor().unwrap(), 3);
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
