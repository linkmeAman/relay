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
const QUEUED: DraftSent = DraftSent::Queued { draft_kept: false };
const ALREADY_SENT: DraftSent = DraftSent::AlreadySent { draft_kept: false };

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
        created_at: None,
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
/// Sends the text as it was last saved.
fn queue(store: &mut Store, send: &PendingSend) -> DraftSent {
    store
        .queue_draft(session(1), send, Some(&send.body), own())
        .unwrap()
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
    assert_eq!(queue(&mut store, &message(1, "second session")), QUEUED);
    assert_eq!(store.draft(chat(1), session(2)).unwrap(), Some(second));
}

#[test]
fn queueing_removes_only_this_draft() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(1, "hello"));
    save(&store, &draft(2, "other"));
    assert_eq!(queue(&mut store, &message(1, "hello")), QUEUED);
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
            .queue_draft(session(1), &message(1, "quick"), None, own())
            .unwrap(),
        QUEUED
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
    assert_eq!(queue(&mut store, &message(1, &text)), QUEUED);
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
            .queue_draft(session(1), &message(1, "hello"), Some(b"hello"), own())
            .is_err()
    );
    assert!(store.delete_draft(chat(1), session(1)).is_err());
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "hello"))
    );
    raw(&path).execute_batch("DROP TRIGGER stop").unwrap();
    assert_eq!(queue(&mut store, &message(1, "hello")), QUEUED);
}

/// The answer to a send was lost, so it is repeated with the same id (CE-035).
#[test]
fn repeated_queueing_with_one_id_makes_one_message() {
    let (_dir, _path, mut store) = new_store();
    let send = message(1, "hello");
    assert_eq!(queue(&mut store, &send), QUEUED);
    // While the message is queued, also after it has failed.
    for failed in [false, true] {
        if failed {
            store.mark_failed(send_id(1), "forbidden").unwrap();
        }
        save(&store, &draft(1, "hello"));
        let before = store.list_in_creation_order().unwrap();
        assert_eq!(queue(&mut store, &send), ALREADY_SENT);
        assert_eq!(store.list_in_creation_order().unwrap(), before);
        assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    }
    // After the server has confirmed it.
    store
        .upsert_confirmed(&confirmed(own(), send_id(1), "hello"), own())
        .unwrap();
    save(&store, &draft(1, "hello"));
    assert_eq!(queue(&mut store, &send), ALREADY_SENT);
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
}

/// The text of a parked message is withheld (ADR-022), so it can't be shown to be this one.
#[test]
fn a_parked_message_with_the_id_keeps_the_draft() {
    let (_dir, _path, mut store) = new_store();
    let parked = ConfirmedMessage {
        parked: true,
        body: Vec::new(),
        ..confirmed(own(), send_id(1), "")
    };
    store.upsert_confirmed(&parked, own()).unwrap();
    for text in ["other text", ""] {
        save(&store, &draft(1, text));
        assert_eq!(queue(&mut store, &message(1, text)), DraftSent::IdTaken);
        assert_eq!(
            store.draft(chat(1), session(1)).unwrap(),
            Some(draft(1, text))
        );
    }
    assert!(store.list_in_creation_order().unwrap().is_empty());
}

/// The user typed on under the next id, perhaps the same words, before the earlier send was
/// repeated.
#[test]
fn repeating_an_earlier_send_leaves_a_newer_draft_alone() {
    for text in ["newer", "earlier"] {
        let (_dir, _path, mut store) = new_store();
        let earlier = message(1, "earlier");
        let newer = Draft {
            send_id: send_id(7),
            ..draft(1, text)
        };
        save(&store, &newer);
        assert_eq!(queue(&mut store, &earlier), QUEUED);
        assert_eq!(
            store.draft(chat(1), session(1)).unwrap(),
            Some(newer.clone())
        );
        for is_confirmed in [false, true] {
            if is_confirmed {
                store
                    .upsert_confirmed(&confirmed(own(), send_id(1), "earlier"), own())
                    .unwrap();
            }
            assert_eq!(queue(&mut store, &earlier), ALREADY_SENT);
            assert_eq!(
                store.draft(chat(1), session(1)).unwrap(),
                Some(newer.clone()),
                "confirmed: {is_confirmed}"
            );
        }
    }
}

/// A draft keeps its id while it is edited, so the id alone doesn't say which text a delayed
/// or repeated send was made from.
#[test]
fn a_send_leaves_other_text_with_the_same_id_alone() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(1, "new"));
    let old = message(1, "old");
    assert_eq!(
        queue(&mut store, &old),
        DraftSent::Queued { draft_kept: true }
    );
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "new"))
    );
    for is_confirmed in [false, true] {
        if is_confirmed {
            store
                .upsert_confirmed(&confirmed(own(), send_id(1), "old"), own())
                .unwrap();
        }
        // Also when the caller knows of no save: it can't mean the text found here.
        for saved in [Some(b"old".as_slice()), None] {
            assert_eq!(
                store.queue_draft(session(1), &old, saved, own()).unwrap(),
                DraftSent::AlreadySent { draft_kept: true }
            );
            assert_eq!(
                store.draft(chat(1), session(1)).unwrap(),
                Some(draft(1, "new"))
            );
        }
    }
}

/// The message is trimmed and can be further than the last save. The draft it was made from
/// still goes, or the user would see sent text again.
#[test]
fn a_send_removes_the_save_it_was_made_from() {
    for (saved, sent) in [("  hello \n", "hello"), ("hello wor", "hello world")] {
        let (_dir, _path, mut store) = new_store();
        for expected in [QUEUED, ALREADY_SENT] {
            save(&store, &draft(1, saved));
            assert_eq!(
                store
                    .queue_draft(session(1), &message(1, sent), Some(saved.as_bytes()), own())
                    .unwrap(),
                expected
            );
            assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
        }
        assert_eq!(
            store.list_in_creation_order().unwrap(),
            vec![message(1, sent)]
        );
    }
}

/// The operating system refuses to let the log grow, as on a full disk: saving, queueing
/// and deleting all fail, change nothing, and work once there is room again.
///
/// The test runs itself again under a file size limit. The shell ignores the signal that
/// comes with it, so SQLite gets a write error instead.
#[cfg(unix)]
#[test]
fn refused_writes_change_nothing_and_work_again_later() {
    const CHILD: &str = "RELAY_TEST_LIMITED_DB";
    let kept = |store: &Store| {
        assert!(store.list_in_creation_order().unwrap().is_empty());
        let draft = store.draft(chat(1), session(1)).unwrap().unwrap();
        assert!(draft.body.starts_with(b"text "));
        draft
    };
    if let Some(path) = std::env::var_os(CHILD) {
        let mut store = Store::open(path, &KEY).unwrap();
        // One page each, until the log may not grow any more.
        let last = (0..1_000)
            .find(|n| store.save_draft(&draft(1, &format!("text {n}"))).is_err())
            .unwrap();
        let stored = kept(&store);
        assert_eq!(stored.body, format!("text {}", last - 1).into_bytes());
        assert!(
            store
                .queue_draft(session(1), &message(1, "text"), Some(b"text"), own())
                .is_err()
        );
        assert!(store.delete_draft(chat(1), session(1)).is_err());
        assert_eq!(kept(&store), stored);
        println!("all three refused");
        return;
    }
    let (_dir, path, mut store) = new_store();
    save(&store, &draft(1, "text of the parent"));
    let child = std::process::Command::new("sh")
        .args(["-c", "trap '' XFSZ; ulimit -f 400; exec \"$0\" \"$@\""])
        .arg(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "refused_writes_change_nothing_and_work_again_later",
            "--nocapture",
        ])
        .env(CHILD, &path)
        .output()
        .unwrap();
    let output = String::from_utf8_lossy(&child.stdout);
    assert!(
        child.status.success() && output.contains("all three refused"),
        "{output}{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let stored = kept(&store);
    save(&store, &stored);
    assert!(store.delete_draft(chat(1), session(1)).unwrap());
    save(&store, &draft(1, "text"));
    assert_eq!(queue(&mut store, &message(1, "text")), QUEUED);
}

#[test]
fn an_id_used_for_something_else_queues_nothing_and_keeps_the_draft() {
    let (_dir, _path, mut store) = new_store();
    let first = message(1, "first");
    assert_eq!(queue(&mut store, &first), QUEUED);
    save(&store, &draft(1, "second"));
    let other_chat = PendingSend {
        conversation_id: chat(2),
        ..first.clone()
    };
    for send in [message(1, "second"), other_chat] {
        assert_eq!(queue(&mut store, &send), DraftSent::IdTaken);
    }
    assert_eq!(store.list_in_creation_order().unwrap(), vec![first]);
    // The same once the earlier message is confirmed.
    store
        .upsert_confirmed(&confirmed(own(), send_id(1), "first"), own())
        .unwrap();
    assert_eq!(queue(&mut store, &message(1, "second")), DraftSent::IdTaken);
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
    assert_eq!(queue(&mut store, &message(1, "hello")), QUEUED);
}

#[test]
fn a_send_is_found_while_it_waits_and_after_its_confirmation() {
    let (_dir, _path, mut store) = new_store();
    let look_up = |store: &Store, chat_number: u64, text: &str| {
        let sent = store.own_send(send_id(1), chat(chat_number), text.as_bytes(), own());
        sent.unwrap()
    };
    assert_eq!(look_up(&store, 1, "hello"), None);
    // The other person's message with the same id is not this user's send.
    let theirs = confirmed(peer(), send_id(1), "hello");
    store.apply_batch(&[theirs], EventSeq(1), own()).unwrap();
    assert_eq!(look_up(&store, 1, "hello"), None);

    store.enqueue(&message(1, "hello")).unwrap();
    assert_eq!(look_up(&store, 1, "hello"), Some(true));
    assert_eq!(look_up(&store, 1, "other"), Some(false));
    assert_eq!(look_up(&store, 2, "hello"), Some(false));

    let mut mine = confirmed(own(), send_id(1), "hello");
    mine.id = id(0x1002).parse().unwrap();
    mine.sequence_number = SequenceNumber(2);
    store.apply_batch(&[mine], EventSeq(2), own()).unwrap();
    assert!(store.list_in_creation_order().unwrap().is_empty());
    assert_eq!(look_up(&store, 1, "hello"), Some(true));
    assert_eq!(look_up(&store, 1, "other"), Some(false));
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

const ENDED_SAVE: DraftSaved = DraftSaved::SessionEnded;
const ENDED_SEND: DraftSent = DraftSent::SessionEnded;

fn of_session(n: u64, chat_number: u64, text: &str) -> Draft {
    Draft {
        session_id: session(n),
        ..draft(chat_number, text)
    }
}

/// Drafts in the file, readable or not.
fn rows(path: &Path) -> i64 {
    raw(path)
        .query_row("SELECT count(*) FROM drafts", [], |r| r.get(0))
        .unwrap()
}

/// A save or a send can wait behind the sign-out. It must not bring text back (ADR-061).
#[test]
fn ending_a_session_removes_its_drafts_and_refuses_what_comes_late() {
    let (_dir, path, mut store) = new_store();
    store.enqueue(&message(3, "waiting")).unwrap();
    save(&store, &draft(1, "one"));
    save(&store, &draft(2, "two"));
    assert!(store.end_session(session(1), || true).unwrap());
    for n in [1, 2] {
        assert_eq!(store.draft(chat(n), session(1)).unwrap(), None);
    }
    // Deleted already now, not only hidden by the mark.
    assert_eq!(rows(&path), 0);
    assert_eq!(store.save_draft(&draft(1, "late")).unwrap(), ENDED_SAVE);
    assert_eq!(queue(&mut store, &message(1, "late")), ENDED_SEND);
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    assert_eq!(
        store.list_in_creation_order().unwrap(),
        vec![message(3, "waiting")]
    );
}

#[test]
fn ending_killed_at_any_moment_keeps_the_draft_or_the_mark() {
    let (_dir, path, mut store) = new_store();
    let long = draft(1, &"hello ".repeat(2_000));
    save(&store, &long);
    let before = common::wal_len(&path);
    assert!(store.end_session(session(1), || true).unwrap());
    let (mut signed_in, mut ended) = (0, 0);
    common::each_crash(&path, before, |copy| {
        let copy = Store::open(copy, &KEY).unwrap();
        let found = copy.draft(chat(1), session(1)).unwrap();
        // A save shows whether the mark is there.
        match copy.save_draft(&draft(2, "late")).unwrap() {
            DraftSaved::Stored => {
                assert_eq!(found, Some(long.clone()));
                signed_in += 1;
            }
            other => {
                assert_eq!((other, found), (ENDED_SAVE, None));
                ended += 1;
            }
        }
    });
    assert!(signed_in > 0 && ended > 0, "{signed_in}, {ended}");
}

#[test]
fn beginning_the_ended_session_again_starts_without_a_draft() {
    let (_dir, path, mut store) = new_store();
    assert!(store.end_session(session(1), || true).unwrap());
    // As left behind when the clean-up fails: never readable, whatever the reason.
    raw(&path)
        .execute(
            "INSERT INTO drafts (conversation_id, session_id, body, send_id) VALUES (?1, ?2, X'6869', ?3)",
            rusqlite::params![
                chat(1).to_string(),
                session(1).to_string(),
                send_id(1).to_string()
            ],
        )
        .unwrap();
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    store.begin_session(session(1)).unwrap();
    assert_eq!(store.draft(chat(1), session(1)).unwrap(), None);
    save(&store, &draft(1, "new text"));
    store.begin_session(session(1)).unwrap();
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "new text"))
    );
}

#[test]
fn a_mark_does_not_matter_to_another_session() {
    let (_dir, _path, mut store) = new_store();
    assert!(store.end_session(session(1), || true).unwrap());
    store.begin_session(session(2)).unwrap();
    let second = of_session(2, 1, "second session");
    save(&store, &second);
    assert_eq!(store.draft(chat(1), session(2)).unwrap(), Some(second));
    // The first session stays ended, so its late save can't replace the new text.
    assert_eq!(store.save_draft(&draft(1, "late")).unwrap(), ENDED_SAVE);
    let sent = message(1, "second session");
    assert_eq!(
        store
            .queue_draft(session(2), &sent, Some(&sent.body), own())
            .unwrap(),
        QUEUED
    );
}

/// The step of a sign-out has a time limit and can finish after the next sign-in.
#[test]
fn a_late_end_leaves_the_drafts_of_the_next_session_alone() {
    let (_dir, _path, mut store) = new_store();
    save(&store, &draft(2, "first session"));
    let second = of_session(2, 1, "second session");
    save(&store, &second);
    assert!(store.end_session(session(1), || true).unwrap());
    assert_eq!(store.draft(chat(2), session(1)).unwrap(), None);
    assert_eq!(store.draft(chat(1), session(2)).unwrap(), Some(second));
}

/// Credentials can disappear without a sign-out, so the drafts carry no mark.
#[test]
fn beginning_a_session_deletes_the_drafts_of_every_other_one() {
    let (_dir, path, mut store) = new_store();
    store.enqueue(&message(3, "waiting")).unwrap();
    save(&store, &draft(1, "first session"));
    save(&store, &of_session(2, 2, "second session"));
    store.begin_session(session(2)).unwrap();
    assert_eq!(rows(&path), 1);
    assert!(store.draft(chat(2), session(2)).unwrap().is_some());
    assert_eq!(store.list_in_creation_order().unwrap().len(), 1);
}

#[test]
fn ending_that_fails_halfway_changes_nothing() {
    let (_dir, path, mut store) = new_store();
    save(&store, &draft(1, "hello"));
    raw(&path)
        .execute_batch(
            "CREATE TRIGGER stop BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, 'full'); END",
        )
        .unwrap();
    assert!(store.end_session(session(1), || true).is_err());
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "hello"))
    );
}

/// After its time limit the step may meet a session that was restored (ADR-061).
#[test]
fn ending_that_is_not_wanted_any_more_changes_nothing() {
    let (_dir, path, mut store) = new_store();
    save(&store, &draft(1, "hello"));
    let other = raw(&path);
    other.busy_timeout(std::time::Duration::ZERO).unwrap();
    let mut locked = false;
    let ended = store
        .end_session(session(1), || {
            // Asked under the write lock: nobody can save between the answer and the commit.
            locked = other.execute_batch("BEGIN IMMEDIATE").is_err();
            false
        })
        .unwrap();
    assert!(locked && !ended);
    assert_eq!(
        store.draft(chat(1), session(1)).unwrap(),
        Some(draft(1, "hello"))
    );
    save(&store, &draft(1, "more"));
}

#[test]
fn a_server_reset_keeps_the_mark() {
    let (_dir, _path, mut store) = new_store();
    assert!(store.end_session(session(1), || true).unwrap());
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    assert_eq!(store.save_draft(&draft(1, "late")).unwrap(), ENDED_SAVE);
}
