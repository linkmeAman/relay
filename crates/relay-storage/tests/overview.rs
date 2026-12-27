#![allow(clippy::unwrap_used)]
//! Chat-list summary rows: preview, kind, state and unread count (ADR-032 §2, §3), and the
//! unsent text that a row shows instead of its preview (ADR-061, "Chat list").

use relay_domain::{ConversationId, EventSeq, SequenceNumber, SessionId, UserId};
use relay_storage::{
    ConfirmedMessage, ConversationOverview, ConversationRow, DRAFT_MAX_BYTES, Draft, DraftSaved,
    PREVIEW_SCALARS, PendingSend, PendingStatus, PreviewKind, PreviewState, ReportedCursors,
    Snapshot, Store, UNREAD_CAP, preview_text,
};

fn id(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn own() -> UserId {
    id(0xa).parse().unwrap()
}
fn peer() -> UserId {
    id(0xb).parse().unwrap()
}
fn conversation_id() -> ConversationId {
    id(0xc).parse().unwrap()
}
fn store(dir: &tempfile::TempDir) -> Store {
    let store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    store
        .upsert_conversation(&ConversationRow {
            peer_deleted: false,
            id: conversation_id(),
            peer_user_id: peer(),
            peer_handle: "bob".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-01T00:00:00Z".into(),
            created_at: None,
            reported: ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    store
}
fn confirmed(sequence: u64, sender: UserId, body: &str) -> ConfirmedMessage {
    ConfirmedMessage {
        id: id(0x1000 + sequence).parse().unwrap(),
        conversation_id: conversation_id(),
        sender_id: sender,
        client_message_id: id(0x2000 + sequence).parse().unwrap(),
        sequence_number: SequenceNumber(sequence),
        body: body.as_bytes().to_vec(),
        created_at: format!("2026-12-01T00:00:{:02}Z", sequence % 60),
        parked: false,
    }
}
fn pending(n: u64, body: &str) -> PendingSend {
    PendingSend {
        client_message_id: id(0x3000 + n).parse().unwrap(),
        conversation_id: conversation_id(),
        body: body.as_bytes().to_vec(),
        created_at: "2026-12-01T00:01:00.000Z".into(),
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    }
}

#[test]
fn preview_collapses_whitespace_and_truncates_to_80_scalars() {
    assert_eq!(preview_text(b"  hello \n\t world  "), "hello world");
    let exact = "é".repeat(PREVIEW_SCALARS);
    assert_eq!(preview_text(exact.as_bytes()), exact);
    let long = format!("{}🙂tail", "ü".repeat(PREVIEW_SCALARS - 1));
    let preview = preview_text(long.as_bytes());
    assert_eq!(preview.chars().count(), PREVIEW_SCALARS + 1);
    assert_eq!(preview, format!("{}🙂…", "ü".repeat(PREVIEW_SCALARS - 1)));
    let spaced = format!("{}\n\n\n{}", "a".repeat(40), "b".repeat(60));
    assert_eq!(
        preview_text(spaced.as_bytes()),
        format!("{} {}…", "a".repeat(40), "b".repeat(39))
    );
    assert_eq!(preview_text(&[b'a', 255]), "a\u{fffd}");
}

#[test]
fn empty_conversation_has_no_preview() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview, None);
    assert_eq!(row.kind, PreviewKind::None);
    assert_eq!(row.state, PreviewState::None);
    assert_eq!(row.unread_count, 0);
    assert_eq!(row.last_read_sequence, SequenceNumber(0));
    assert_eq!(
        store
            .overview(own(), None, id(0xdead).parse().unwrap())
            .unwrap(),
        None
    );
    assert_eq!(store.overviews(own(), None).unwrap(), vec![row]);
}

#[test]
fn newest_confirmed_message_sets_kind_and_parked_hides_the_body() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    store
        .upsert_confirmed(&confirmed(1, peer(), "from bob"), own())
        .unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview.as_deref(), Some("from bob"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Peer, PreviewState::Sent)
    );
    store
        .upsert_confirmed(&confirmed(2, own(), "from me"), own())
        .unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview.as_deref(), Some("from me"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Own, PreviewState::Sent)
    );
    let mut parked = confirmed(3, peer(), "");
    parked.parked = true;
    store.upsert_confirmed(&parked, own()).unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview, None);
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Parked, PreviewState::Sent)
    );
}

#[test]
fn newest_pending_send_wins_over_confirmed_and_failed_is_reported() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    store
        .upsert_confirmed(&confirmed(1, peer(), "from bob"), own())
        .unwrap();
    store.enqueue(&pending(1, "older pending")).unwrap();
    store.enqueue(&pending(2, "newer   pending")).unwrap();
    store
        .upsert_confirmed(&confirmed(2, peer(), "later bob"), own())
        .unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview.as_deref(), Some("newer pending"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Own, PreviewState::Pending)
    );
    store
        .mark_failed(pending(2, "").client_message_id, "forbidden")
        .unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.preview.as_deref(), Some("newer pending"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Own, PreviewState::Failed)
    );
}

#[test]
fn unread_counts_peer_messages_after_the_cursor_and_mark_read_only_moves_forward() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    for sequence in 1..=4 {
        let sender = if sequence == 3 { own() } else { peer() };
        store
            .upsert_confirmed(&confirmed(sequence, sender, "hi"), own())
            .unwrap();
    }
    let unread = |store: &Store| {
        let row = store
            .overview(own(), None, conversation_id())
            .unwrap()
            .unwrap();
        (row.unread_count, row.last_read_sequence.0)
    };
    assert_eq!(unread(&store), (3, 0));
    assert!(
        store
            .mark_read(conversation_id(), SequenceNumber(2))
            .unwrap()
    );
    assert_eq!(unread(&store), (1, 2));
    assert!(
        !store
            .mark_read(conversation_id(), SequenceNumber(1))
            .unwrap()
    );
    assert!(
        !store
            .mark_read(conversation_id(), SequenceNumber(2))
            .unwrap()
    );
    assert_eq!(unread(&store), (1, 2));
    // Clamped to the newest known sequence, even for a huge cursor.
    assert!(
        store
            .mark_read(conversation_id(), SequenceNumber(u64::MAX))
            .unwrap()
    );
    assert_eq!(unread(&store), (0, 4));
    assert!(
        !store
            .mark_read(id(0xdead).parse().unwrap(), SequenceNumber(9))
            .unwrap()
    );
}

#[test]
fn unread_count_is_capped_at_999() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    let batch: Vec<_> = (1..=u64::from(UNREAD_CAP) + 5)
        .map(|sequence| confirmed(sequence, peer(), "hi"))
        .collect();
    store
        .apply_batch(&batch, relay_domain::EventSeq(1), own())
        .unwrap();
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.unread_count, UNREAD_CAP);
    assert!(
        store
            .mark_read(conversation_id(), SequenceNumber(10))
            .unwrap()
    );
    let row = store
        .overview(own(), None, conversation_id())
        .unwrap()
        .unwrap();
    assert_eq!(row.unread_count, UNREAD_CAP - 5);
}

fn row(n: u64, last_sequence: u64) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: id(n).parse().unwrap(),
        peer_user_id: peer(),
        peer_handle: format!("peer{n}"),
        last_sequence: SequenceNumber(last_sequence),
        last_activity: "2026-12-01T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}

#[test]
fn reset_snapshot_and_replay_keep_read_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    for sequence in 1..=4 {
        let sender = if sequence == 3 { own() } else { peer() };
        store
            .upsert_confirmed(&confirmed(sequence, sender, "hi"), own())
            .unwrap();
    }
    assert!(
        store
            .mark_read(conversation_id(), SequenceNumber(2))
            .unwrap()
    );
    // Known locally, read to 9, but the snapshot only goes to 5.
    store.upsert_conversation(&row(0xe, 9)).unwrap();
    assert!(
        store
            .mark_read(id(0xe).parse().unwrap(), SequenceNumber(9))
            .unwrap()
    );
    let cursor = |store: &Store, n: u64| {
        let row = store
            .overview(own(), None, id(n).parse().unwrap())
            .unwrap()
            .unwrap();
        (row.unread_count, row.last_read_sequence.0)
    };

    let mut snapshot = Snapshot {
        conversations: vec![row(0xc, 6), row(0xd, 4), row(0xe, 5)],
        messages: (1..=6)
            .map(|sequence| {
                let sender = if sequence == 3 { own() } else { peer() };
                confirmed(sequence, sender, "hi")
            })
            .collect(),
    };
    snapshot.conversations[0].peer_handle = "bob".into();
    store.reset_snapshot(&snapshot, EventSeq(10)).unwrap();

    // Kept: peer messages 4, 5 and 6 are after the cursor at 2.
    assert_eq!(cursor(&store, 0xc), (3, 2));
    // New to this device: starts fully read.
    assert_eq!(cursor(&store, 0xd), (0, 4));
    // Clamped to the snapshot's newest sequence.
    assert_eq!(cursor(&store, 0xe), (0, 5));

    // Replaying a later event after the reset counts on from the kept cursor.
    store
        .upsert_confirmed(&confirmed(7, peer(), "hi"), own())
        .unwrap();
    assert_eq!(cursor(&store, 0xc), (4, 2));
}

#[test]
fn every_read_of_a_chat_has_its_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    let mut dated = row(1, 0);
    dated.created_at = Some("2026-05-03T08:00:00Z".into());
    store.upsert_conversation(&dated).unwrap();
    store
        .upsert_confirmed(&confirmed(1, peer(), "hi"), own())
        .unwrap();

    let expected = [(conversation_id(), None), (dated.id, dated.created_at)];
    let mut rows = store.conversations().unwrap();
    rows.sort_by_key(|c| c.id != conversation_id());
    assert_eq!(
        rows.into_iter()
            .map(|c| (c.id, c.created_at))
            .collect::<Vec<_>>(),
        expected
    );
    let mut list = store.overviews(own(), None).unwrap();
    list.sort_by_key(|o| o.conversation.id != conversation_id());
    assert_eq!(
        list.iter()
            .map(|o| (o.conversation.id, o.conversation.created_at.clone()))
            .collect::<Vec<_>>(),
        expected
    );
    for overview in list {
        let single = store
            .overview(own(), None, overview.conversation.id)
            .unwrap()
            .unwrap();
        // Every other column is still read from its own place.
        assert_eq!(single, overview);
        if single.conversation.id == conversation_id() {
            assert_eq!(single.preview.as_deref(), Some("hi"));
            assert_eq!((single.unread_count, single.kind), (1, PreviewKind::Peer));
        }
    }
}

// --- Unsent text ----------------------------------------------------------------------

fn session(n: u64) -> SessionId {
    id(0x500 + n).parse().unwrap()
}
/// Keeps `text` as the unsent text of session 1 in this chat.
fn save_draft(store: &Store, conversation_id: ConversationId, text: &str) {
    let draft = Draft {
        conversation_id,
        session_id: session(1),
        body: text.as_bytes().to_vec(),
        send_id: id(0x4000).parse().unwrap(),
    };
    assert_eq!(store.save_draft(&draft).unwrap(), DraftSaved::Stored);
}
/// The chat as session 1 sees it.
fn seen(store: &Store) -> ConversationOverview {
    store
        .overview(own(), Some(session(1)), conversation_id())
        .unwrap()
        .unwrap()
}
fn draft_line(store: &Store) -> Option<String> {
    seen(store).draft_preview
}

/// The newest item of a chat.
#[derive(Clone, Copy, Debug)]
enum Newest {
    Nothing,
    Own,
    Peer,
    Removed,
    Waiting,
    Failed,
    /// A failed send with a waiting one after it.
    WaitingAfterFailed,
    /// A failed send that a later message of the peer does not hide (ADR-032 §2).
    FailedThenPeer,
}

/// A chat with that newest item; everything of the peer is read or, with `unread`, nothing.
fn chat_with(store: &mut Store, newest: Newest, unread: bool) {
    let mut removed = confirmed(3, peer(), "");
    removed.parked = true;
    let peer_message = confirmed(3, peer(), "newest of peer");
    let own_message = confirmed(3, own(), "newest of mine");
    let confirmed_item = match newest {
        Newest::Nothing => None,
        Newest::Peer | Newest::FailedThenPeer => Some(peer_message),
        Newest::Removed => Some(removed),
        _ => Some(own_message),
    };
    if let Some(item) = confirmed_item {
        for message in [
            confirmed(1, peer(), "one"),
            confirmed(2, peer(), "two"),
            item,
        ] {
            store.upsert_confirmed(&message, own()).unwrap();
        }
    }
    let fail = |n| {
        store.enqueue(&pending(n, "failed")).unwrap();
        let id = pending(n, "").client_message_id;
        store.mark_failed(id, "forbidden").unwrap();
    };
    match newest {
        Newest::Failed | Newest::FailedThenPeer => fail(1),
        Newest::WaitingAfterFailed => {
            fail(1);
            store.enqueue(&pending(2, "waiting")).unwrap();
        }
        Newest::Waiting => store.enqueue(&pending(1, "waiting")).unwrap(),
        _ => {}
    }
    if !unread {
        store
            .mark_read(conversation_id(), SequenceNumber(9))
            .unwrap();
    }
}

#[test]
fn a_draft_is_shown_unless_something_is_unread_or_the_newest_send_failed() {
    for (newest, shown_when_read) in [
        (Newest::Nothing, true),
        (Newest::Own, true),
        (Newest::Peer, true),
        (Newest::Removed, true),
        (Newest::Waiting, true),
        (Newest::WaitingAfterFailed, true),
        (Newest::Failed, false),
        (Newest::FailedThenPeer, false),
    ] {
        for unread in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = store(&dir);
            chat_with(&mut store, newest, unread);
            let without = seen(&store);
            // A chat without a message has nothing unread.
            let unread = unread && !matches!(newest, Newest::Nothing);
            assert_eq!(without.unread_count > 0, unread, "{newest:?}");
            assert_eq!(without.draft_preview, None, "{newest:?}");

            save_draft(&store, conversation_id(), "not sent yet");
            let shown = (shown_when_read && !unread).then(|| "not sent yet".to_owned());
            let with = seen(&store);
            assert_eq!(with.draft_preview, shown, "{newest:?}, unread: {unread}");
            // Everything else is what the list read before there was a draft.
            let rest = ConversationOverview {
                draft_preview: None,
                ..with
            };
            assert_eq!(rest, without, "{newest:?}, unread: {unread}");

            // Read at last: from then on the draft shows.
            store
                .mark_read(conversation_id(), SequenceNumber(9))
                .unwrap();
            assert_eq!(draft_line(&store).is_some(), shown_when_read, "{newest:?}");
        }
    }
}

#[test]
fn no_clock_decides_whether_a_draft_is_shown() {
    for time in ["2026-12-01T00:00:00Z", "2026-12-01T01:00:00Z"] {
        for waiting in ["2026-11-30T23:00:00.000Z", "2026-12-01T02:00:00.000Z"] {
            let dir = tempfile::tempdir().unwrap();
            let mut store = store(&dir);
            let mut message = confirmed(1, peer(), "from bob");
            message.created_at = time.into();
            store.upsert_confirmed(&message, own()).unwrap();
            let mut send = pending(1, "waiting");
            send.created_at = waiting.into();
            store.enqueue(&send).unwrap();
            save_draft(&store, conversation_id(), "text");
            assert_eq!(draft_line(&store), None);
            assert_eq!(seen(&store).unread_count, 1);
            store
                .mark_read(conversation_id(), SequenceNumber(1))
                .unwrap();
            assert_eq!(draft_line(&store).as_deref(), Some("text"));
        }
    }
}

#[test]
fn a_draft_is_cut_like_a_message_from_its_whole_text() {
    let cut = |c: &str| format!("{}…", c.repeat(PREVIEW_SCALARS));
    let long = "é".repeat(DRAFT_MAX_BYTES / 2);
    let emoji = format!("{}👋🏽!", "a".repeat(PREVIEW_SCALARS - 1));
    let late = format!("{}the text", " ".repeat(DRAFT_MAX_BYTES - 8));
    for (typed, expected) in [
        (format!("{}hello", " ".repeat(3000)), "hello".to_owned()),
        (late, "the text".into()),
        ("\n\n one\n\ttwo\r\nthree \n".into(), "one two three".into()),
        ("x".repeat(80), "x".repeat(80)),
        ("x".repeat(81), cut("x")),
        // One long word, and as many words as fit.
        ("x".repeat(200), cut("x")),
        (
            "x ".repeat(200),
            format!("{}…", "x ".repeat(PREVIEW_SCALARS / 2)),
        ),
        (long, cut("é")),
        // Cut between the two scalars of one emoji, as in a message: still valid text.
        (emoji, format!("{}👋…", "a".repeat(PREVIEW_SCALARS - 1))),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir);
        save_draft(&store, conversation_id(), &typed);
        assert_eq!(draft_line(&store), Some(expected));
        assert_eq!(draft_line(&store), Some(preview_text(typed.as_bytes())));
    }
}

#[test]
fn only_the_draft_of_the_given_session_is_shown_and_none_after_its_end() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    save_draft(&store, conversation_id(), "text");
    let line = |store: &Store, session| {
        let list = store.overviews(own(), session).unwrap();
        let single = store.overview(own(), session, conversation_id()).unwrap();
        assert_eq!(list, [single.unwrap()]);
        list[0].draft_preview.clone()
    };
    assert_eq!(line(&store, Some(session(1))).as_deref(), Some("text"));
    assert_eq!(line(&store, Some(session(2))), None);
    assert_eq!(line(&store, None), None);
    assert!(store.end_session(session(1), || true).unwrap());
    assert_eq!(line(&store, Some(session(1))), None);
}

/// A draft that a sign-out could not delete any more. Its mark is enough to hide it.
#[test]
fn a_draft_beside_the_mark_of_its_session_is_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    save_draft(&store, conversation_id(), "text");
    assert!(store.end_session(session(1), || true).unwrap());
    let conn = rusqlite::Connection::open(dir.path().join("store.db")).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "1f".repeat(32)))
        .unwrap();
    let left = conn.execute(
        "INSERT INTO drafts (conversation_id, session_id, body, send_id) VALUES (?1, ?2, x'41', ?3)",
        [
            conversation_id().to_string(),
            session(1).to_string(),
            id(0x4000),
        ],
    );
    assert_eq!(left.unwrap(), 1);
    assert_eq!(draft_line(&store), None);
}

#[test]
fn each_chat_shows_its_own_draft_and_keeps_its_place_and_time() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    for (n, time) in [(1, "2026-12-03"), (2, "2026-12-02"), (3, "2026-11-30")] {
        let mut chat = row(n, 0);
        chat.last_activity = format!("{time}T00:00:00Z");
        store.upsert_conversation(&chat).unwrap();
    }
    let list = || store.overviews(own(), Some(session(1))).unwrap();
    let place = |row: &ConversationOverview| row.conversation.clone();
    let before: Vec<_> = list().iter().map(place).collect();
    save_draft(&store, id(3).parse().unwrap(), "in the last chat");
    save_draft(&store, id(1).parse().unwrap(), "in the first chat");
    // A text whose chat this device doesn't know adds no row.
    save_draft(&store, id(0xdead).parse().unwrap(), "nowhere");
    let after = list();
    assert_eq!(after.iter().map(place).collect::<Vec<_>>(), before);
    let lines: Vec<_> = after.iter().map(|o| o.draft_preview.as_deref()).collect();
    assert_eq!(
        lines,
        [
            Some("in the first chat"),
            None,
            None,
            Some("in the last chat")
        ]
    );
}

#[test]
fn no_text_is_in_the_debug_output_of_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    store.enqueue(&pending(1, "zebra message")).unwrap();
    save_draft(&store, conversation_id(), "zebra draft");
    let row = seen(&store);
    assert_eq!(row.preview.as_deref(), Some("zebra message"));
    assert_eq!(row.draft_preview.as_deref(), Some("zebra draft"));
    let shown = format!("{row:?} {row:#?}");
    assert!(shown.contains("unread_count"), "{shown}");
    assert!(!shown.contains("zebra"), "{shown}");
}

#[test]
fn blocked_hides_draft_until_unblocked_and_keeps_failed_state_and_debug_redacted() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    save_draft(&store, conversation_id(), "private draft");
    let mut chat = store.conversations().unwrap().remove(0);
    let blocked = relay_storage::ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    chat.contact_state = Some(blocked);
    store.upsert_conversation(&chat).unwrap();
    let overview = seen(&store);
    assert_eq!(overview.conversation.contact_state, Some(blocked));
    assert_eq!(overview.draft_preview, None);
    assert!(format!("{overview:?}").contains("blocked_by_me"));
    assert!(!format!("{overview:?}").contains("private"));
    chat.contact_state = Some(relay_storage::ContactState {
        blocked_by_me: false,
        ..blocked
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(draft_line(&store).as_deref(), Some("private draft"));
    store.enqueue(&pending(1, "private message")).unwrap();
    store
        .mark_failed(pending(1, "").client_message_id, "forbidden")
        .unwrap();
    chat.contact_state = Some(blocked);
    store.upsert_conversation(&chat).unwrap();
    let failed = seen(&store);
    assert_eq!(failed.state, PreviewState::Failed);
    assert_eq!(failed.draft_preview, None);
    assert!(!format!("{failed:?}").contains("private"));
    chat.contact_state = Some(relay_storage::ContactState {
        blocked_by_me: false,
        ..blocked
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(seen(&store).state, PreviewState::Failed);
    assert_eq!(draft_line(&store), None);
}

#[test]
fn deleted_peer_hides_but_keeps_draft() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    save_draft(&store, conversation_id(), "private draft");
    let mut chat = store.conversations().unwrap().remove(0);
    chat.peer_deleted = true;
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(draft_line(&store), None);
    assert_eq!(
        store
            .draft(conversation_id(), session(1))
            .unwrap()
            .unwrap()
            .body,
        b"private draft"
    );
}

#[test]
fn ended_by_me_alone_still_shows_unsent_text() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(&dir);
    save_draft(&store, conversation_id(), "unsent draft");
    let mut chat = store.conversations().unwrap().remove(0);
    chat.contact_state = Some(relay_storage::ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(draft_line(&store).as_deref(), Some("unsent draft"));
    chat.contact_state = Some(relay_storage::ContactState {
        blocked_by_me: true,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(draft_line(&store), None);
    chat.contact_state = Some(relay_storage::ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(draft_line(&store).as_deref(), Some("unsent draft"));
}
