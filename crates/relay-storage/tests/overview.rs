#![allow(clippy::unwrap_used)]
//! Chat-list summary rows: preview, kind, state and unread count (ADR-032 §2, §3).

use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use relay_storage::{
    ConfirmedMessage, ConversationRow, PREVIEW_SCALARS, PendingSend, PendingStatus, PreviewKind,
    PreviewState, ReportedCursors, Snapshot, Store, UNREAD_CAP, preview_text,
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
            id: conversation_id(),
            peer_user_id: peer(),
            peer_handle: "bob".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-01T00:00:00Z".into(),
            created_at: None,
            reported: ReportedCursors::default(),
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
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.preview, None);
    assert_eq!(row.kind, PreviewKind::None);
    assert_eq!(row.state, PreviewState::None);
    assert_eq!(row.unread_count, 0);
    assert_eq!(row.last_read_sequence, SequenceNumber(0));
    assert_eq!(
        store.overview(own(), id(0xdead).parse().unwrap()).unwrap(),
        None
    );
    assert_eq!(store.overviews(own()).unwrap(), vec![row]);
}

#[test]
fn newest_confirmed_message_sets_kind_and_parked_hides_the_body() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = store(&dir);
    store
        .upsert_confirmed(&confirmed(1, peer(), "from bob"), own())
        .unwrap();
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.preview.as_deref(), Some("from bob"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Peer, PreviewState::Sent)
    );
    store
        .upsert_confirmed(&confirmed(2, own(), "from me"), own())
        .unwrap();
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.preview.as_deref(), Some("from me"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Own, PreviewState::Sent)
    );
    let mut parked = confirmed(3, peer(), "");
    parked.parked = true;
    store.upsert_confirmed(&parked, own()).unwrap();
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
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
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.preview.as_deref(), Some("newer pending"));
    assert_eq!(
        (row.kind, row.state),
        (PreviewKind::Own, PreviewState::Pending)
    );
    store
        .mark_failed(pending(2, "").client_message_id, "forbidden")
        .unwrap();
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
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
        let row = store.overview(own(), conversation_id()).unwrap().unwrap();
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
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.unread_count, UNREAD_CAP);
    assert!(
        store
            .mark_read(conversation_id(), SequenceNumber(10))
            .unwrap()
    );
    let row = store.overview(own(), conversation_id()).unwrap().unwrap();
    assert_eq!(row.unread_count, UNREAD_CAP - 5);
}

fn row(n: u64, last_sequence: u64) -> ConversationRow {
    ConversationRow {
        id: id(n).parse().unwrap(),
        peer_user_id: peer(),
        peer_handle: format!("peer{n}"),
        last_sequence: SequenceNumber(last_sequence),
        last_activity: "2026-12-01T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors::default(),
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
            .overview(own(), id(n).parse().unwrap())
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
    let mut list = store.overviews(own()).unwrap();
    list.sort_by_key(|o| o.conversation.id != conversation_id());
    assert_eq!(
        list.iter()
            .map(|o| (o.conversation.id, o.conversation.created_at.clone()))
            .collect::<Vec<_>>(),
        expected
    );
    for overview in list {
        let single = store
            .overview(own(), overview.conversation.id)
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
