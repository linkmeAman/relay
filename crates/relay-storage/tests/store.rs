#![allow(clippy::unwrap_used)]

use relay_storage::{StorageError, Store};

#[test]
fn encrypted_open_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [1; 32];
    drop(Store::open(&path, &key).unwrap());
    assert_ne!(&std::fs::read(&path).unwrap()[..16], b"SQLite format 3\0");
    assert!(matches!(
        Store::open(&path, &[2; 32]),
        Err(StorageError::WrongKey)
    ));
    Store::open(&path, &key).unwrap();
}

fn conversation() -> relay_storage::Conversation {
    relay_storage::Conversation {
        id: "c".into(),
        peer_user_id: "u".into(),
        peer_handle: "peer".into(),
        last_sequence: 2,
        last_activity: "2026-01-01".into(),
    }
}
fn message(id: &str, sequence: i64) -> relay_storage::Message {
    relay_storage::Message {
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
fn repositories_are_atomic_and_persistent() {
    use relay_storage::Event;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [3; 32];
    let mut store = Store::open(&path, &key).unwrap();
    store.enqueue(&pending()).unwrap();
    let batch = [
        Event::Conversation(conversation()),
        Event::Message(message("one", 1)),
        Event::Message(message("two", 2)),
    ];
    store.apply_batch(&batch, 3).unwrap();
    store.apply_batch(&batch, 3).unwrap();
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.page("c", None, 10).unwrap(),
        vec![message("two", 2), message("one", 1)]
    );
    assert_eq!(store.cursor().unwrap(), 3);
    let bad = [
        Event::Conversation(conversation()),
        Event::Message(message("bad", 1)),
    ];
    assert!(store.apply_batch(&bad, 4).is_err());
    assert_eq!(store.cursor().unwrap(), 3);
    assert_eq!(store.page("c", None, 10).unwrap().len(), 2);
    store.enqueue(&pending()).unwrap();
    store.reset_snapshot().unwrap();
    assert_eq!(store.list_in_creation_order().unwrap(), vec![pending()]);
    drop(store);
    let reopened = Store::open(&path, &key).unwrap();
    assert_eq!(reopened.list_in_creation_order().unwrap(), vec![pending()]);
    assert_eq!(reopened.cursor().unwrap(), 0);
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
