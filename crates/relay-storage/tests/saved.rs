#![allow(clippy::unwrap_used)]
use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, SessionId, UserId};
use relay_storage::{
    ConfirmedMessage, ContactState, ConversationRow, PendingSend, PendingStatus, ReportedCursors,
    SaveMessageResult, Snapshot, Store,
};

fn id<T: std::str::FromStr<Err: std::fmt::Debug>>(n: u64) -> T {
    format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
}
fn conversation() -> ConversationRow {
    ConversationRow {
        id: id(1),
        peer_user_id: id(2),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "time".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        peer_deleted: false,
        contact_state: None,
    }
}
fn message(n: u64, text: &str) -> ConfirmedMessage {
    ConfirmedMessage {
        id: id(1000 + n),
        conversation_id: id(1),
        sender_id: id(2),
        client_message_id: id(2000 + n),
        sequence_number: SequenceNumber(n),
        body: text.as_bytes().to_vec(),
        created_at: "sent".into(),
        parked: false,
    }
}
fn entries(
    store: &Store,
    session: SessionId,
    query: Option<&str>,
) -> Vec<relay_storage::SavedMessage> {
    store
        .saved_messages(session, id::<UserId>(3), None, query)
        .unwrap()
}
fn save(store: &mut Store, session: SessionId, n: u64) -> SaveMessageResult {
    store
        .save_message(
            session,
            id::<ConversationId>(1),
            id::<MessageId>(1000 + n),
            "2026-01-01T00:00:00.000Z",
        )
        .unwrap()
}

#[test]
fn confirmed_upsert_reports_saved_readability_for_the_active_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[10; 32]).unwrap();
    let session = id(4);
    let other = id(5);
    let original = message(1, "one");
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.upsert_confirmed(&original, id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    let reset = Snapshot {
        conversations: vec![conversation()],
        messages: vec![],
    };
    store.reset_snapshot(&reset, EventSeq(1)).unwrap();
    assert!(
        store
            .upsert_confirmed_saved(&original, id(3), Some(session))
            .unwrap()
    );
    assert!(
        !store
            .upsert_confirmed_saved(&original, id(3), Some(session))
            .unwrap()
    );
    let mut parked = original.clone();
    parked.parked = true;
    assert!(
        store
            .upsert_confirmed_saved(&parked, id(3), Some(session))
            .unwrap()
    );
    assert!(
        !store
            .upsert_confirmed_saved(&parked, id(3), Some(session))
            .unwrap()
    );
    assert!(
        !store
            .upsert_confirmed_saved(&message(2, "two"), id(3), Some(session))
            .unwrap()
    );
    store.reset_snapshot(&reset, EventSeq(2)).unwrap();
    assert!(
        !store
            .upsert_confirmed_saved(&original, id(3), Some(other))
            .unwrap()
    );
    assert!(entries(&store, session, None)[0].available.is_some());
    store.reset_snapshot(&reset, EventSeq(3)).unwrap();
    assert!(
        !store
            .upsert_confirmed_saved(&original, id(3), None)
            .unwrap()
    );
    assert!(entries(&store, session, None)[0].available.is_some());

    assert!(store.end_session(session, || true).unwrap());
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "0a".repeat(32)))
        .unwrap();
    conn.execute(
        "INSERT INTO saved_messages VALUES (?1, ?2, ?3, '2026-01-01T00:00:00.000Z')",
        [
            original.id.to_string(),
            id::<ConversationId>(1).to_string(),
            session.to_string(),
        ],
    )
    .unwrap();
    drop(conn);
    store.reset_snapshot(&reset, EventSeq(4)).unwrap();
    assert!(
        !store
            .upsert_confirmed_saved(&original, id(3), Some(session))
            .unwrap()
    );
    assert!(entries(&store, session, None).is_empty());
    assert_eq!(store.page(id(1), None, 10).unwrap().len(), 1);
}

#[test]
fn confirmed_saved_upsert_rolls_back_when_the_upsert_fails() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[11; 32]).unwrap();
    let session = id(4);
    let original = message(1, "one");
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.upsert_confirmed(&original, id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![],
            },
            EventSeq(1),
        )
        .unwrap();
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "0b".repeat(32)))
        .unwrap();
    conn.execute_batch("CREATE TRIGGER fail_activity BEFORE UPDATE ON conversations BEGIN SELECT RAISE(ABORT, 'fail'); END;")
        .unwrap();
    drop(conn);
    assert!(
        store
            .upsert_confirmed_saved(&original, id(3), Some(session))
            .is_err()
    );
    assert!(store.page(id(1), None, 10).unwrap().is_empty());
    assert!(entries(&store, session, None)[0].available.is_none());
}

#[test]
fn save_search_unsave_reset_parking_and_session_fence() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[1; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    let chat = conversation();
    store.upsert_conversation(&chat).unwrap();
    let text = format!(
        "{}İSTANBUL مرحبا 🦊 e\u{301} {}",
        "é".repeat(300),
        "z".repeat(300)
    );
    let original = message(1, &text);
    store.upsert_confirmed(&original, id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    assert_eq!(
        store
            .save_message(session, id(1), original.id, "later")
            .unwrap(),
        SaveMessageResult::Saved
    );
    for query in ["i\u{307}stanbul", "مرحبا", "🦊", "e\u{301}"] {
        let rows = entries(&store, session, Some(query));
        assert_eq!(rows.len(), 1);
        let content = rows[0].available.as_ref().unwrap();
        assert!(content.text.chars().count() <= 500);
        assert!(content.text.to_lowercase().contains(&query.to_lowercase()));
        assert!(!format!("{:?}", rows).contains("İSTANBUL"));
    }
    assert_eq!(
        entries(&store, session, None)[0].saved_at,
        "2026-01-01T00:00:00.000Z"
    );
    let mut blocked = chat.clone();
    blocked.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: true,
    });
    store.upsert_conversation(&blocked).unwrap();
    assert!(entries(&store, session, None)[0].available.is_some());
    let mut parked = original.clone();
    parked.parked = true;
    store.upsert_confirmed(&parked, id(3)).unwrap();
    assert!(entries(&store, session, None)[0].available.is_none());
    assert_eq!(
        save(&mut store, session, 1),
        SaveMessageResult::NotAvailable
    );
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat.clone()],
                messages: vec![],
            },
            EventSeq(1),
        )
        .unwrap();
    assert!(entries(&store, session, None)[0].available.is_none());
    store.upsert_confirmed(&original, id(3)).unwrap();
    assert!(entries(&store, session, None)[0].available.is_some());
    assert_eq!(
        store.unsave_message(session, original.id).unwrap(),
        Some(id(1))
    );
    assert_eq!(store.unsave_message(session, original.id).unwrap(), None);
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    assert!(store.end_session(session, || true).unwrap());
    assert!(entries(&store, session, None).is_empty());
    assert_eq!(
        save(&mut store, session, 1),
        SaveMessageResult::NotAvailable
    );
    // A previous version or interrupted cleanup may have left a row behind the marker.
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "01".repeat(32)))
        .unwrap();
    conn.execute(
        "INSERT INTO saved_messages VALUES (?1, ?2, ?3, '2026-01-01T00:00:00.000Z')",
        [
            original.id.to_string(),
            id::<ConversationId>(1).to_string(),
            session.to_string(),
        ],
    )
    .unwrap();
    drop(conn);
    store.begin_session(session).unwrap();
    assert!(entries(&store, session, None).is_empty());
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    store.begin_session(id(5)).unwrap();
    assert!(entries(&store, session, None).is_empty());
}

#[test]
fn an_own_message_says_whether_the_peer_was_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[11; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    let mut chat = conversation();
    store.upsert_conversation(&chat).unwrap();
    let mut own = message(1, "own");
    own.sender_id = id(3);
    store.upsert_confirmed(&own, id(3)).unwrap();
    store
        .upsert_confirmed(&message(2, "theirs"), id(3))
        .unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    assert_eq!(save(&mut store, session, 2), SaveMessageResult::Saved);
    for row in entries(&store, session, None) {
        assert!(!row.available.unwrap().peer_deleted);
    }
    chat.peer_deleted = true;
    store.upsert_conversation(&chat).unwrap();
    let rows = entries(&store, session, None);
    assert!(rows[0].available.is_none());
    let content = rows[1].available.as_ref().unwrap();
    assert!(content.sender_is_me);
    assert!(content.peer_deleted);
    assert_eq!(content.peer_name.as_deref(), Some("peer"));
}

#[test]
fn pending_failed_and_history_window() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[2; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let session = id(4);
    for (n, status) in [(50, PendingStatus::Pending), (51, PendingStatus::Failed)] {
        store
            .enqueue(&PendingSend {
                client_message_id: id(1000 + n),
                conversation_id: id(1),
                body: b"pending".to_vec(),
                created_at: "time".into(),
                attempts: 0,
                last_error: None,
                status,
            })
            .unwrap();
        assert_eq!(
            save(&mut store, session, n),
            SaveMessageResult::NotAvailable
        );
    }
    let mut messages: Vec<_> = (1..=30).map(|n| message(n, "text")).collect();
    messages[20].parked = true;
    store.apply_batch(&messages, EventSeq(1), id(3)).unwrap();
    let rows = store.messages_back_to(id(1), id(1025)).unwrap().unwrap();
    assert_eq!(rows.len(), 26);
    assert!(rows.iter().any(|m| m.parked));
    assert_eq!(rows.last().unwrap().sequence_number, SequenceNumber(5));
    assert_eq!(
        store
            .messages_back_to(id(1), id(1001))
            .unwrap()
            .unwrap()
            .len(),
        30
    );
    assert!(store.messages_back_to(id(1), id(1021)).unwrap().is_none());
    assert!(store.messages_back_to(id(1), id(9999)).unwrap().is_none());
}

#[test]
fn history_window_rejects_a_gap_above_an_existing_target() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[8; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store
        .apply_batch(
            &[message(1, "one"), message(3, "three")],
            EventSeq(1),
            id(3),
        )
        .unwrap();
    assert!(store.messages_back_to(id(1), id(1001)).unwrap().is_none());
    store.upsert_confirmed(&message(2, "two"), id(3)).unwrap();
    assert_eq!(
        store
            .messages_back_to(id(1), id(1001))
            .unwrap()
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn server_absence_survives_reopening_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[9; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store
        .apply_batch(
            &[message(1, "one"), message(3, "three")],
            EventSeq(1),
            id(3),
        )
        .unwrap();
    store
        .record_history_absences(id(1), Some(SequenceNumber(3)), &[SequenceNumber(1)], true)
        .unwrap();
    drop(store);
    let store = Store::open(&path, &[9; 32]).unwrap();
    assert_eq!(
        store
            .messages_back_to(id(1), id(1001))
            .unwrap()
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn concurrent_connections_enforce_limit_and_ended_session() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[3; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let messages: Vec<_> = (1..=501).map(|n| message(n, "text")).collect();
    store.apply_batch(&messages, EventSeq(1), id(3)).unwrap();
    for n in 1..=499 {
        assert_eq!(save(&mut store, session, n), SaveMessageResult::Saved);
    }
    let second = Store::open(&path, &[3; 32]).unwrap();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let other = barrier.clone();
    let thread = std::thread::spawn(move || {
        let mut second = second;
        other.wait();
        (save(&mut second, session, 500), second)
    });
    barrier.wait();
    let first = save(&mut store, session, 501);
    let (second_result, mut second) = thread.join().unwrap();
    assert!(matches!(
        (first, second_result),
        (SaveMessageResult::Saved, SaveMessageResult::Full)
            | (SaveMessageResult::Full, SaveMessageResult::Saved)
    ));
    assert_eq!(entries(&store, session, None).len(), 500);
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    assert!(store.end_session(session, || true).unwrap());
    assert_eq!(
        save(&mut second, session, 1),
        SaveMessageResult::NotAvailable
    );
}

#[test]
fn sign_out_fences_a_save_waiting_on_another_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[4; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.upsert_confirmed(&message(1, "text"), id(3)).unwrap();
    let mut second = Store::open(&path, &[4; 32]).unwrap();
    let (locked, wait_for_lock) = std::sync::mpsc::channel();
    let (release, wait_for_release) = std::sync::mpsc::channel();
    let ending = std::thread::spawn(move || {
        store
            .end_session(session, || {
                locked.send(()).unwrap();
                wait_for_release.recv().unwrap();
                true
            })
            .unwrap()
    });
    wait_for_lock.recv().unwrap();
    let (started, wait_for_start) = std::sync::mpsc::channel();
    let saving = std::thread::spawn(move || {
        started.send(()).unwrap();
        save(&mut second, session, 1)
    });
    wait_for_start.recv().unwrap();
    release.send(()).unwrap();
    assert!(ending.join().unwrap());
    assert_eq!(saving.join().unwrap(), SaveMessageResult::NotAvailable);
}

#[test]
fn newest_save_is_first_even_when_the_clock_moves_back() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[5; 32]).unwrap();
    let session = id(4);
    store.upsert_conversation(&conversation()).unwrap();
    store
        .apply_batch(&[message(1, "one"), message(2, "two")], EventSeq(1), id(3))
        .unwrap();
    assert_eq!(
        store
            .save_message(session, id(1), id(1001), "2026-01-02T00:00:00.000Z")
            .unwrap(),
        SaveMessageResult::Saved
    );
    assert_eq!(
        store
            .save_message(session, id(1), id(1002), "2026-01-01T00:00:00.000Z")
            .unwrap(),
        SaveMessageResult::Saved
    );
    assert_eq!(
        entries(&store, session, None)
            .iter()
            .map(|row| row.message_id)
            .collect::<Vec<_>>(),
        vec![id(1002), id(1001)]
    );
}

#[test]
fn unavailable_entry_can_be_removed_twice() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[6; 32]).unwrap();
    let session = id(4);
    store.upsert_conversation(&conversation()).unwrap();
    let original = message(1, "hidden");
    store.upsert_confirmed(&original, id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    let mut parked = original.clone();
    parked.parked = true;
    store.upsert_confirmed(&parked, id(3)).unwrap();
    assert!(entries(&store, session, None)[0].available.is_none());
    assert_eq!(
        store.unsave_message(session, original.id).unwrap(),
        Some(id(1))
    );
    assert_eq!(store.unsave_message(session, original.id).unwrap(), None);
    assert!(entries(&store, session, None).is_empty());
}

#[test]
fn different_sessions_can_save_the_same_message_after_interrupted_cleanup() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[7; 32]).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.upsert_confirmed(&message(1, "one"), id(3)).unwrap();
    store.upsert_confirmed(&message(2, "two"), id(3)).unwrap();
    let first = id(4);
    let second = id(5);
    assert_eq!(save(&mut store, first, 1), SaveMessageResult::Saved);
    assert_eq!(save(&mut store, first, 2), SaveMessageResult::Saved);
    assert_eq!(save(&mut store, second, 1), SaveMessageResult::Saved);
    let rows = entries(&store, second, None);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].message_id, id(1001));
    assert_eq!(entries(&store, first, None).len(), 2);
}

#[test]
fn search_excludes_missing_and_parked_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[12; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    for n in 1..=3 {
        store
            .upsert_confirmed(&message(n, "matching text"), id(3))
            .unwrap();
        assert_eq!(save(&mut store, session, n), SaveMessageResult::Saved);
    }
    let mut parked = message(2, "matching text");
    parked.parked = true;
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![message(1, "matching text"), parked],
            },
            EventSeq(1),
        )
        .unwrap();

    assert_eq!(entries(&store, session, None).len(), 3);
    assert_eq!(entries(&store, session, Some("")).len(), 3);
    let found = entries(&store, session, Some("matching"));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].message_id, message(1, "").id);
    assert!(entries(&store, session, Some("missing")).is_empty());
}

#[test]
fn search_matches_both_greek_sigmas_and_keeps_the_excerpt_position() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[15; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let text = format!("{}ΟΣ{}", "İ".repeat(600), "z".repeat(600));
    store.upsert_confirmed(&message(1, &text), id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    for query in ["σ", "ς", "Σ"] {
        let rows = entries(&store, session, Some(query));
        assert_eq!(rows.len(), 1);
        let excerpt = &rows[0].available.as_ref().unwrap().text;
        assert_eq!(excerpt.chars().count(), 500);
        assert_eq!(excerpt.chars().position(|c| c == 'Σ'), Some(250));
    }
}

/// How many entries `query` finds in one saved message with `text`.
fn found(text: &str, query: &str) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[15; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    store.upsert_confirmed(&message(1, text), id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    entries(&store, session, Some(query)).len()
}

#[test]
fn search_ignores_spaces_around_the_words_only() {
    for query in ["recipe ", " recipe", "\tsoup recipe\n", "   "] {
        assert_eq!(found("Soup recipe", query), 1, "{query:?}");
    }
    assert_eq!(found("Soup recipe", "soup  recipe"), 0);
}

#[test]
fn search_finds_the_turkish_capital_i_and_the_start_of_a_greek_word() {
    for query in ["istanbul", "İSTANBUL", "i\u{307}stanbul", "ISTANBUL"] {
        assert_eq!(found("İstanbul'da", query), 1, "{query}");
    }
    assert_eq!(found("istanbul", "İstanbul"), 1);
    assert_eq!(found("I\u{307}stanbul", "istanbul"), 1);
    assert_eq!(found("istanbul", "\u{307}"), 0);
    assert_eq!(found("ΚΩΣΤΑΣ", "ΚΩΣ"), 1);
}

#[test]
fn the_excerpt_stays_around_a_hit_that_starts_with_the_turkish_capital_i() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[16; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let text = format!("{}İzmir{}", "İ".repeat(600), "z".repeat(600));
    store.upsert_confirmed(&message(1, &text), id(3)).unwrap();
    assert_eq!(save(&mut store, session, 1), SaveMessageResult::Saved);
    let rows = entries(&store, session, Some("izmir"));
    let excerpt = &rows[0].available.as_ref().unwrap().text;
    assert_eq!(excerpt.chars().count(), 500);
    assert_eq!(
        excerpt.chars().skip(250).take(5).collect::<String>(),
        "İzmir"
    );
}

#[test]
fn history_page_rolls_back_on_later_row_and_absence_failure() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("db");
    let mut store = Store::open(&path, &[13; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let rows = [message(4, "four"), message(2, "two")];
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "0d".repeat(32)))
        .unwrap();
    conn.execute_batch("CREATE TRIGGER fail_later BEFORE INSERT ON messages WHEN NEW.sequence_number = 2 BEGIN SELECT RAISE(ABORT, 'fail'); END;").unwrap();
    let apply = |store: &mut Store| {
        store.apply_saved_history_page(
            id(1),
            id(1002),
            id(3),
            session,
            Some(SequenceNumber(5)),
            &rows,
            true,
        )
    };
    assert!(apply(&mut store).is_err());
    assert!(store.page(id(1), None, 10).unwrap().is_empty());
    conn.execute_batch("DROP TRIGGER fail_later; CREATE TRIGGER fail_absence BEFORE INSERT ON settings WHEN NEW.key LIKE 'history_absent:%' BEGIN SELECT RAISE(ABORT, 'fail'); END;").unwrap();
    assert!(apply(&mut store).is_err());
    assert!(store.page(id(1), None, 10).unwrap().is_empty());
    conn.execute_batch("DROP TRIGGER fail_absence").unwrap();
    assert!(apply(&mut store).unwrap());
    assert_eq!(store.page(id(1), None, 10).unwrap().len(), 2);
    assert_eq!(
        store.saved_history_position(id(1), id(1002)).unwrap(),
        (Some(false), None)
    );
}

#[test]
fn history_page_reports_saved_readability_changes_and_the_target() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("db"), &[14; 32]).unwrap();
    let session = id(4);
    store.begin_session(session).unwrap();
    store.upsert_conversation(&conversation()).unwrap();
    let saved = message(2, "two");
    store.upsert_confirmed(&saved, id(3)).unwrap();
    assert_eq!(save(&mut store, session, 2), SaveMessageResult::Saved);
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![conversation()],
                messages: vec![],
            },
            EventSeq(1),
        )
        .unwrap();
    let apply = |store: &mut Store, row: &ConfirmedMessage, wanted| {
        store
            .apply_saved_history_page(
                id(1),
                wanted,
                id(3),
                session,
                None,
                std::slice::from_ref(row),
                false,
            )
            .unwrap()
    };
    assert!(apply(&mut store, &saved, id(1099)));
    assert!(!apply(&mut store, &saved, id(1099)));
    assert!(apply(&mut store, &saved, saved.id));
    let mut parked = saved.clone();
    parked.parked = true;
    assert!(apply(&mut store, &parked, id(1099)));
    assert!(!apply(&mut store, &parked, id(1099)));
}
