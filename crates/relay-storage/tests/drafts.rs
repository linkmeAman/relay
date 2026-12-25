#![allow(clippy::unwrap_used)]
//! Unsent text in the encrypted database: one row per conversation, removed in the same
//! transaction that queues it (ADR-061).

mod common;

use relay_domain::{ClientMessageId, ConversationId, EventSeq, SequenceNumber, SessionId, UserId};
use relay_storage::{
    ConfirmedMessage, ConversationRow, DRAFT_MAX_BYTES, Draft, DraftSaved, DraftSent, PendingSend,
    PendingStatus, ReportedCursors, Snapshot, Store,
};
use std::path::{Path, PathBuf};

const KEY: [u8; 32] = [41; 32];

fn id(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn own() -> UserId {
    id(0xa).parse().unwrap()
}
fn peer() -> UserId {
    id(0xb).parse().unwrap()
}
fn chat(n: u64) -> ConversationId {
    id(0xc00 + n).parse().unwrap()
}
fn session(n: u64) -> SessionId {
    id(0x500 + n).parse().unwrap()
}
fn send_id(n: u64) -> ClientMessageId {
    id(0x3000 + n).parse().unwrap()
}
fn draft(chat_number: u64, text: &str) -> Draft {
    Draft {
        conversation_id: chat(chat_number),
        session_id: session(1),
        body: text.as_bytes().to_vec(),
        send_id: send_id(chat_number),
    }
}
fn message(chat_number: u64, text: &str) -> PendingSend {
    PendingSend {
        client_message_id: send_id(chat_number),
        conversation_id: chat(chat_number),
        body: text.as_bytes().to_vec(),
        created_at: "2026-12-25T10:00:00.000Z".into(),
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    }
}
fn confirmed(sender: UserId, client_message_id: ClientMessageId, text: &str) -> ConfirmedMessage {
    ConfirmedMessage {
        id: id(0x1001).parse().unwrap(),
        conversation_id: chat(1),
        sender_id: sender,
        client_message_id,
        sequence_number: SequenceNumber(1),
        body: text.as_bytes().to_vec(),
        created_at: "2026-12-25T10:00:01Z".into(),
        parked: false,
    }
}
fn conversation(n: u64) -> ConversationRow {
    ConversationRow {
        id: chat(n),
        peer_user_id: peer(),
        peer_handle: "bob".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-25T00:00:00Z".into(),
        reported: ReportedCursors::default(),
    }
}
fn open(path: &Path) -> Store {
    let store = Store::open(path, &KEY).unwrap();
    store.upsert_conversation(&conversation(1)).unwrap();
    store
}
fn new_store() -> (tempfile::TempDir, PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = open(&path);
    (dir, path, store)
}
fn save(store: &Store, draft: &Draft) {
    assert_eq!(store.save_draft(draft).unwrap(), DraftSaved::Stored);
}
fn raw(path: &Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "29".repeat(32)))
        .unwrap();
    conn
}

#[test]
fn draft_survives_reopening_byte_for_byte() {
    let (_dir, path, store) = new_store();
    let family = "👨‍👩‍👧‍👦 שלום مرحبا\n\n\t  zero:\0 e\u{301}  ";
    let longest = "ü".repeat(DRAFT_MAX_BYTES / 2);
    assert_eq!(longest.len(), 65_536);
    let saved = [draft(1, family), draft(2, &longest)];
    for draft in &saved {
        assert_eq!(store.save_draft(draft).unwrap(), DraftSaved::Stored);
    }
    drop(store);
    let store = Store::open(&path, &KEY).unwrap();
    for draft in saved {
        assert_eq!(
            store.draft(draft.conversation_id, session(1)).unwrap(),
            Some(draft)
        );
    }
}

#[test]
fn draft_text_is_not_readable_in_the_files() {
    let (_dir, path, store) = new_store();
    let marker = "zebra-crossing-marker";
    save(&store, &draft(1, marker));
    let mut log = path.clone().into_os_string();
    log.push("-wal");
    for file in [path.clone(), log.into()] {
        let bytes = std::fs::read(file).unwrap();
        assert!(!bytes.is_empty());
        assert!(
            !bytes
                .windows(marker.len())
                .any(|part| part == marker.as_bytes())
        );
    }
}

/// `SEC-001`: a draft that ends up in a log line or an assertion shows no text.
#[test]
fn debug_output_shows_no_draft_text() {
    let shown = format!("{:?}", draft(1, "zebra"));
    assert!(!shown.contains("zebra"), "{shown}");
    assert!(!shown.contains("122"), "{shown}");
    assert!(shown.contains("send_id"), "{shown}");
}

#[test]
fn text_over_the_limit_is_refused_and_the_stored_draft_stays() {
    let (_dir, _path, store) = new_store();
    save(&store, &draft(1, "stored"));
    let long = draft(1, &"a".repeat(DRAFT_MAX_BYTES + 1));
    assert_eq!(store.save_draft(&long).unwrap(), DraftSaved::TooLong);
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "stored"))
    );
}

#[test]
fn saving_replaces_and_deleting_touches_only_this_chat() {
    let (_dir, _path, store) = new_store();
    save(&store, &draft(1, "old"));
    save(&store, &draft(2, "other"));
    let newer = Draft {
        send_id: send_id(7),
        ..draft(1, "new")
    };
    save(&store, &newer);
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), Some(newer));
    assert!(store.delete_draft(chat(1), session(1)).unwrap());
    assert!(!store.delete_draft(chat(1), session(1)).unwrap());
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    assert_eq!(
        store.draft(chat(2), session(1)).unwrap(),
        Some(draft(2, "other"))
    );
}

#[test]
fn draft_belongs_to_the_session_that_wrote_it() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(1, "first session"));
    assert_eq!(store.draft(chat(1), session(2)).unwrap(), None);
    assert!(!store.delete_draft(chat(1), session(2)).unwrap());
    let second = Draft {
        session_id: session(2),
        ..draft(1, "second session")
    };
    save(&store, &second);
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    // A late send of the first session leaves the draft of the second one alone.
    let late = PendingSend {
        client_message_id: send_id(8),
        ..message(1, "late")
    };
    assert_eq!(
        store.queue_draft(session(1), &late, own()).unwrap(),
        DraftSent::Queued
    );
    assert_eq!(store.draft(chat(1), session(2)).unwrap(), Some(second));
}

#[test]
fn queueing_removes_only_this_draft() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(1, "hello"));
    save(&store, &draft(2, "other"));
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, "hello"), own())
            .unwrap(),
        DraftSent::Queued
    );
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![message(1, "hello")]
    );
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    assert_eq!(
        store.draft(chat(2), session(1)).unwrap(),
        Some(draft(2, "other"))
    );
}

#[test]
fn text_that_was_never_saved_can_be_queued() {
    let (_dir, _path, mut store) = new_store();
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, "quick"), own())
            .unwrap(),
        DraftSent::Queued
    );
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![message(1, "quick")]
    );
}

#[test]
fn queueing_killed_at_any_moment_is_a_draft_or_a_message() {
    let (_dir, path, mut store) = new_store();
    let text = "hello ".repeat(500);
    save(&store, &draft(1, &text));
    let before = common::wal_len(&path);
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, &text), own())
            .unwrap(),
        DraftSent::Queued
    );
    let (mut drafts, mut messages) = (0, 0);
    common::each_crash(&path, before, |copy| {
        let copy = Store::open(copy, &KEY).unwrap();
        let queued = copy.list_in_creation_order().unwrap();
        match copy.draft(chat(1), session(1)).unwrap() {
            Some(left) => {
                assert_eq!(left, draft(1, &text));
                assert!(queued.is_empty(), "draft and message");
                drafts += 1;
            }
            None => {
                assert_eq!(queued, vec![message(1, &text)]);
                messages += 1;
            }
        }
    });
    assert!(drafts > 0 && messages > 0, "{drafts}, {messages}");
}

#[test]
fn saving_killed_at_any_moment_keeps_the_old_or_the_new_text() {
    let (_dir, path, store) = new_store();
    let old = draft(1, &"old ".repeat(2_000));
    let new = draft(1, &"new and longer ".repeat(2_000));
    save(&store, &old);
    let before = common::wal_len(&path);
    save(&store, &new);
    let (mut kept, mut replaced) = (0, 0);
    common::each_crash(&path, before, |copy| {
        let found = Store::open(copy, &KEY)
            .unwrap()
            .draft(chat(1), session(1))
            .unwrap()
            .unwrap();
        if found == old {
            kept += 1;
        } else {
            assert!(found == new, "mixed text");
            replaced += 1;
        }
    });
    assert!(kept > 0 && replaced > 0, "{kept}, {replaced}");
}

/// The insert works and the removal after it fails: neither may stay (ADR-061).
#[test]
fn queueing_that_fails_halfway_changes_nothing() {
    let (_dir, path, mut store) = new_store();
    save(&store, &draft(1, "hello"));
    raw(&path)
        .execute_batch(
            "CREATE TRIGGER stop BEFORE DELETE ON drafts BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .unwrap();
    assert!(
        store
            .queue_draft(session(1), &message(1, "hello"), own())
            .is_err()
    );
    assert!(store.delete_draft(chat(1), session(1)).is_err());
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "hello"))
    );
    raw(&path).execute_batch("DROP TRIGGER stop").unwrap();
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, "hello"), own())
            .unwrap(),
        DraftSent::Queued
    );
}

/// The answer to a send was lost, so it is repeated with the same id (CE-035).
#[test]
fn repeated_queueing_with_one_id_makes_one_message() {
    let (_dir, _path, mut store) = new_store();
    let send = message(1, "hello");
    assert_eq!(
        store.queue_draft(session(1), &send, own()).unwrap(),
        DraftSent::Queued
    );
    // While the message is queued, also after it has failed.
    for failed in [false, true] {
        if failed {
            store.mark_failed(send_id(1), "forbidden").unwrap();
        }
        save(&store, &draft(1, "hello"));
        let before = store.list_in_creation_order().unwrap();
        assert_eq!(
            store.queue_draft(session(1), &send, own()).unwrap(),
            DraftSent::AlreadySent
        );
        assert_eq!(store.list_in_creation_order().unwrap(), before);
        assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    }
    // After the server has confirmed it, also when the text is parked (ADR-022).
    for parked in [false, true] {
        let mut row = confirmed(own(), send_id(1), "hello");
        if parked {
            store
                .reset_snapshot(
                    &Snapshot {
                        conversations: vec![conversation(1)],
                        messages: vec![],
                    },
                    EventSeq(0),
                )
                .unwrap();
            row.parked = true;
            row.body = Vec::new();
        }
        store.upsert_confirmed(&row, own()).unwrap();
        save(&store, &draft(1, "hello"));
        assert_eq!(
            store.queue_draft(session(1), &send, own()).unwrap(),
            DraftSent::AlreadySent,
            "parked: {parked}"
        );
        assert!(store.list_in_creation_order().unwrap().is_empty());
        assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    }
}

#[test]
fn an_id_used_for_something_else_queues_nothing_and_keeps_the_draft() {
    let (_dir, _path, mut store) = new_store();
    let first = message(1, "first");
    assert_eq!(
        store.queue_draft(session(1), &first, own()).unwrap(),
        DraftSent::Queued
    );
    save(&store, &draft(1, "second"));
    let other_chat = PendingSend {
        conversation_id: chat(2),
        ..first.clone()
    };
    for send in [message(1, "second"), other_chat] {
        assert_eq!(
            store.queue_draft(session(1), &send, own()).unwrap(),
            DraftSent::IdTaken
        );
    }
    assert_eq!(store.list_in_creation_order().unwrap(), vec![first]);
    // The same once the earlier message is confirmed.
    store
        .upsert_confirmed(&confirmed(own(), send_id(1), "first"), own())
        .unwrap();
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, "second"), own())
            .unwrap(),
        DraftSent::IdTaken
    );
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "second"))
    );
}

/// The server's key is sender and id, so the peer's id says nothing about ours (ADR-006).
#[test]
fn the_peers_message_with_the_same_id_does_not_count_as_sent() {
    let (_dir, _path, mut store) = new_store();
    store
        .upsert_confirmed(&confirmed(peer(), send_id(1), "hello"), own())
        .unwrap();
    assert_eq!(
        store
            .queue_draft(session(1), &message(1, "hello"), own())
            .unwrap(),
        DraftSent::Queued
    );
}

#[test]
fn server_reset_keeps_drafts_also_of_a_chat_that_is_gone() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(1, "still listed"));
    save(&store, &draft(2, "not listed"));
    store.enqueue(&message(3, "waiting")).unwrap();
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation(1)],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    for expected in [draft(1, "still listed"), draft(2, "not listed")] {
        assert_eq!(
            store.draft(expected.conversation_id, session(1)).unwrap(),
            Some(expected)
        );
    }
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![message(3, "waiting")]
    );
}
