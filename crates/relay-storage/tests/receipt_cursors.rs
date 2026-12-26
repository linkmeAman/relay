#![allow(clippy::unwrap_used)]
//! Server-confirmed receipt cursors: summary upserts, event batches and snapshot resets
//! (ADR-053 §2, §3; ADR-032 §1).

use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use relay_storage::{
    ConfirmedMessage, ConversationRow, ReceiptCursors, ReceiptEvent, ReceiptKind, ReportedCursors,
    Snapshot, Store,
};

const CHAT: u64 = 0xc;

fn uuid(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn chat() -> ConversationId {
    uuid(CHAT).parse().unwrap()
}
fn own() -> UserId {
    uuid(0xa).parse().unwrap()
}
fn peer() -> UserId {
    uuid(0xb).parse().unwrap()
}
fn unknown_actor() -> UserId {
    uuid(0xeee).parse().unwrap()
}
fn receipt(actor: Option<UserId>, kind: ReceiptKind, seq: Option<u64>) -> ReceiptEvent {
    ReceiptEvent {
        conversation_id: chat(),
        actor_id: actor,
        kind,
        sequence_number: seq.map(SequenceNumber),
    }
}
fn new_store(dir: &tempfile::TempDir) -> Store {
    Store::open(dir.path().join("store.db"), &[41; 32]).unwrap()
}
/// `(last_read_sequence, peer_delivered_sequence, peer_read_sequence)` as reported.
type Report = (Option<u64>, Option<u64>, Option<u64>);
const ABSENT: Report = (None, None, None);

fn all(value: u64) -> Report {
    (Some(value), Some(value), Some(value))
}
fn row(last_sequence: u64, (read, delivered, peer_read): Report) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: chat(),
        peer_user_id: uuid(0xb).parse().unwrap(),
        peer_handle: "bob".into(),
        last_sequence: SequenceNumber(last_sequence),
        last_activity: "2026-12-01T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors {
            last_read_sequence: read.map(SequenceNumber),
            peer_delivered_sequence: delivered.map(SequenceNumber),
            peer_read_sequence: peer_read.map(SequenceNumber),
        },
        contact_state: None,
    }
}
/// `(synced_read_sequence, peer_delivered_sequence, peer_read_sequence)` as stored.
fn confirmed(store: &Store) -> (u64, u64, u64) {
    let ReceiptCursors {
        synced_read_sequence,
        peer_delivered_sequence,
        peer_read_sequence,
    } = store.receipt_cursors(chat()).unwrap().unwrap();
    (
        synced_read_sequence.0,
        peer_delivered_sequence.0,
        peer_read_sequence.0,
    )
}
fn local_read(store: &Store) -> u64 {
    let overview = store.overview(own(), None, chat()).unwrap().unwrap();
    overview.last_read_sequence.0
}
/// A chat at sequence 10, read locally up to `read`, with confirmed cursors 6, 8 and 5.
fn known_chat(dir: &tempfile::TempDir, read: u64) -> Store {
    let store = new_store(dir);
    store
        .upsert_conversation(&row(10, (Some(6), Some(8), Some(5))))
        .unwrap();
    // Builds before this one could leave the local position below the confirmed one.
    let conn = rusqlite::Connection::open(dir.path().join("store.db")).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "29".repeat(32)))
        .unwrap();
    let sql = "UPDATE conversations SET last_read_sequence = ?1";
    conn.execute(sql, [i64::try_from(read).unwrap()]).unwrap();
    assert_eq!(confirmed(&store), (6, 8, 5));
    assert_eq!(local_read(&store), read);
    store
}
fn reset(store: &mut Store, conversation: ConversationRow) {
    let snapshot = Snapshot {
        conversations: vec![conversation],
        messages: vec![],
    };
    store.reset_snapshot(&snapshot, EventSeq(20)).unwrap();
}

#[test]
fn unknown_conversation_has_no_receipt_cursors() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(new_store(&dir).receipt_cursors(chat()).unwrap(), None);
}

// Ordinary summary upsert.

#[test]
fn upsert_of_a_new_chat_stores_reported_cursors_up_to_last_sequence() {
    for (report, expected) in [
        ((Some(3), Some(4), Some(2)), (3, 4, 2)),
        (all(10), (10, 10, 10)),
        (all(11), (10, 10, 10)),
        (all(u64::MAX), (10, 10, 10)),
        (all(0), (0, 0, 0)),
        (ABSENT, (0, 0, 0)),
        ((None, Some(4), None), (0, 4, 0)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = new_store(&dir);
        // A new chat has no messages here, so there are no ticks to announce.
        assert!(!store.upsert_conversation(&row(10, report)).unwrap());
        assert_eq!(confirmed(&store), expected, "{report:?}");
        // What this user read on another device is read here too.
        assert_eq!(local_read(&store), expected.0, "{report:?}");
    }
}

#[test]
fn upsert_of_a_known_chat_never_moves_a_confirmed_cursor_backwards() {
    for (last_sequence, report, expected) in [
        // Higher values advance, each cursor on its own.
        (10, (Some(7), Some(9), Some(8)), (7, 9, 8)),
        (10, (Some(7), None, None), (7, 8, 5)),
        // An answer older than the applied events changes nothing.
        (10, all(1), (6, 8, 5)),
        (4, all(4), (6, 8, 5)),
        (10, ABSENT, (6, 8, 5)),
        // Values above the sequence the row has after the upsert are cut to it.
        (10, all(11), (10, 10, 10)),
        (12, all(u64::MAX), (12, 12, 12)),
        // An older summary keeps the row at 10, and 10 is the limit, not 9.
        (9, all(11), (10, 10, 10)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = known_chat(&dir, 7);
        let peer_moved = store
            .upsert_conversation(&row(last_sequence, report))
            .unwrap();
        assert_eq!(confirmed(&store), expected, "{last_sequence} {report:?}");
        assert_eq!(
            peer_moved,
            (expected.1, expected.2) != (8, 5),
            "{last_sequence} {report:?}"
        );
        let overview = store.overview(own(), None, chat()).unwrap().unwrap();
        assert_eq!(
            (
                overview.peer_delivered_sequence.0,
                overview.peer_read_sequence.0
            ),
            (expected.1, expected.2)
        );
        // This device read up to 7; only a higher own read moves that, never back.
        let local = expected.0.max(7);
        assert_eq!(local_read(&store), local, "{last_sequence} {report:?}");
    }
}

#[test]
fn upsert_keeps_a_confirmed_cursor_above_last_sequence() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = known_chat(&dir, 7);
    // The server lost messages and does not report cursors: kept exactly, above 3.
    reset(&mut store, row(3, ABSENT));
    assert_eq!(confirmed(&store), (6, 8, 5));
    store.upsert_conversation(&row(3, all(3))).unwrap();
    assert_eq!(confirmed(&store), (6, 8, 5));
}

// Event batches.

#[test]
fn batch_stores_reported_cursors_with_the_same_rules() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = new_store(&dir);
    let mut apply = |conversation, cursor| {
        store
            .apply_batch_with_effects(&[conversation], &[], &[], &[], &[], EventSeq(cursor), own())
            .unwrap();
        confirmed(&store)
    };
    let first = row(10, (Some(3), Some(4), Some(11)));
    assert_eq!(apply(first.clone(), 1), (3, 4, 10));
    // Replaying the batch gives the same state (CE-030).
    assert_eq!(apply(first, 1), (3, 4, 10));
    assert_eq!(apply(row(10, all(5)), 2), (5, 5, 10));
    assert_eq!(apply(row(10, all(2)), 3), (5, 5, 10));
    assert_eq!(apply(row(10, ABSENT), 4), (5, 5, 10));
}

#[test]
fn failed_batch_rolls_back_cursors_with_the_event_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = known_chat(&dir, 7);
    let orphan = ConfirmedMessage {
        id: uuid(0x101).parse().unwrap(),
        conversation_id: uuid(0xdead).parse().unwrap(),
        sender_id: uuid(0xb).parse().unwrap(),
        client_message_id: uuid(0x201).parse().unwrap(),
        sequence_number: SequenceNumber(1),
        body: b"hi".to_vec(),
        created_at: "2026-12-01T00:00:01Z".into(),
        parked: false,
    };
    assert!(
        store
            .apply_batch_with_effects(
                &[row(12, all(12))],
                &[orphan],
                &[],
                &[],
                &[],
                EventSeq(9),
                own()
            )
            .is_err()
    );
    assert_eq!(confirmed(&store), (6, 8, 5));
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    store
        .apply_batch_with_effects(&[row(12, all(12))], &[], &[], &[], &[], EventSeq(9), own())
        .unwrap();
    assert_eq!(confirmed(&store), (12, 12, 12));
    assert_eq!(store.cursor().unwrap(), EventSeq(9));
}

#[test]
fn batch_receipt_events_attribute_monotonically_and_persist_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[41; 32]).unwrap();
    store
        .upsert_conversation(&row(10, (Some(2), Some(3), Some(1))))
        .unwrap();
    store.mark_read(chat(), SequenceNumber(2)).unwrap();

    let receipts = [
        // Peer delivery & read advance peer cursors.
        receipt(Some(peer()), ReceiptKind::Delivered, Some(7)),
        receipt(Some(peer()), ReceiptKind::Read, Some(5)),
        // Own read advances both confirmed and local read (bounded by last_sequence = 10).
        receipt(Some(own()), ReceiptKind::Read, Some(8)),
        // Own delivery says nothing about the peer.
        receipt(Some(own()), ReceiptKind::Delivered, Some(10)),
        // Descending values never move any cursor back.
        receipt(Some(peer()), ReceiptKind::Delivered, Some(4)),
        receipt(Some(peer()), ReceiptKind::Read, Some(2)),
        receipt(Some(own()), ReceiptKind::Read, Some(3)),
        // Unknown or missing actor / missing sequence never counts for anybody.
        receipt(Some(unknown_actor()), ReceiptKind::Delivered, Some(10)),
        receipt(Some(unknown_actor()), ReceiptKind::Read, Some(10)),
        receipt(None, ReceiptKind::Delivered, Some(10)),
        receipt(None, ReceiptKind::Read, Some(10)),
        receipt(Some(peer()), ReceiptKind::Delivered, None),
        receipt(Some(own()), ReceiptKind::Read, None),
        // Missing conversation: no receipt invented, cursor still advances.
        ReceiptEvent {
            conversation_id: uuid(0xdead).parse().unwrap(),
            actor_id: Some(peer()),
            kind: ReceiptKind::Delivered,
            sequence_number: Some(SequenceNumber(9)),
        },
    ];
    let effects = store
        .apply_batch_with_effects(&[], &[], &receipts, &[], &[], EventSeq(14), own())
        .unwrap();
    assert_eq!(effects.affected_conversations, vec![chat()]);
    assert_eq!(confirmed(&store), (8, 7, 5));
    assert_eq!(local_read(&store), 8);
    assert_eq!(store.cursor().unwrap(), EventSeq(14));

    // Own read above last_sequence advances synced_read_sequence, bounds local read to last_sequence.
    store
        .apply_batch_with_effects(
            &[],
            &[],
            &[receipt(Some(own()), ReceiptKind::Read, Some(15))],
            &[],
            &[],
            EventSeq(15),
            own(),
        )
        .unwrap();
    assert_eq!(confirmed(&store), (15, 7, 5));
    assert_eq!(local_read(&store), 10);
    assert_eq!(store.cursor().unwrap(), EventSeq(15));

    // Reopen from disk confirms durability of cursors and event_cursor.
    drop(store);
    let reopened = Store::open(&path, &[41; 32]).unwrap();
    assert_eq!(confirmed(&reopened), (15, 7, 5));
    assert_eq!(local_read(&reopened), 10);
    assert_eq!(reopened.cursor().unwrap(), EventSeq(15));
    assert_eq!(
        reopened
            .receipt_cursors(uuid(0xdead).parse().unwrap())
            .unwrap(),
        None
    );
}

#[test]
fn forced_failure_mid_batch_rolls_back_messages_receipts_and_cursor_on_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    {
        let store = Store::open(&path, &[41; 32]).unwrap();
        store
            .upsert_conversation(&row(10, (Some(2), Some(3), Some(1))))
            .unwrap();
        store.mark_read(chat(), SequenceNumber(2)).unwrap();
    }
    let mut store = Store::open(&path, &[41; 32]).unwrap();
    let msg = ConfirmedMessage {
        id: uuid(0x101).parse().unwrap(),
        conversation_id: chat(),
        sender_id: peer(),
        client_message_id: uuid(0x201).parse().unwrap(),
        sequence_number: SequenceNumber(11),
        body: b"hello".to_vec(),
        created_at: "2026-12-01T00:00:01Z".into(),
        parked: false,
    };
    let mut new_conv = row(1, all(1));
    new_conv.id = uuid(0xd).parse().unwrap();
    // Valid message + valid first receipt + failing second receipt (u64::MAX > i64::MAX).
    let receipts = [
        receipt(Some(peer()), ReceiptKind::Delivered, Some(9)),
        receipt(Some(own()), ReceiptKind::Read, Some(9)),
        receipt(Some(peer()), ReceiptKind::Read, Some(u64::MAX)),
    ];
    assert!(
        store
            .apply_batch_with_effects(&[new_conv], &[msg], &receipts, &[], &[], EventSeq(9), own())
            .is_err()
    );
    assert_eq!(confirmed(&store), (2, 3, 1));
    assert_eq!(local_read(&store), 2);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.page(chat(), None, 10).unwrap().is_empty());
    assert_eq!(
        store.receipt_cursors(uuid(0xd).parse().unwrap()).unwrap(),
        None
    );

    drop(store);
    let reopened = Store::open(&path, &[41; 32]).unwrap();
    assert_eq!(confirmed(&reopened), (2, 3, 1));
    assert_eq!(local_read(&reopened), 2);
    assert_eq!(reopened.cursor().unwrap(), EventSeq(0));
    assert!(reopened.page(chat(), None, 10).unwrap().is_empty());
    assert_eq!(
        reopened
            .receipt_cursors(uuid(0xd).parse().unwrap())
            .unwrap(),
        None
    );
}

#[test]
fn out_of_range_sequence_ignored_for_unattributable_receipts_but_errors_when_applicable() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[41; 32]).unwrap();
    store
        .upsert_conversation(&row(10, (Some(2), Some(3), Some(1))))
        .unwrap();
    store.mark_read(chat(), SequenceNumber(2)).unwrap();

    let missing_chat: ConversationId = uuid(0xdead).parse().unwrap();
    let ignored = [
        // Unknown actor on existing chat with sequence above i64::MAX.
        receipt(Some(unknown_actor()), ReceiptKind::Read, Some(u64::MAX)),
        receipt(
            Some(unknown_actor()),
            ReceiptKind::Delivered,
            Some(u64::MAX),
        ),
        // Missing chat with sequence above i64::MAX.
        ReceiptEvent {
            conversation_id: missing_chat,
            actor_id: Some(peer()),
            kind: ReceiptKind::Read,
            sequence_number: Some(SequenceNumber(u64::MAX)),
        },
        ReceiptEvent {
            conversation_id: missing_chat,
            actor_id: Some(own()),
            kind: ReceiptKind::Read,
            sequence_number: Some(SequenceNumber(u64::MAX)),
        },
        // Own delivery on existing chat with sequence above i64::MAX.
        receipt(Some(own()), ReceiptKind::Delivered, Some(u64::MAX)),
    ];
    let effects = store
        .apply_batch_with_effects(&[], &[], &ignored, &[], &[], EventSeq(20), own())
        .unwrap();
    assert!(effects.affected_conversations.is_empty());
    assert_eq!(store.cursor().unwrap(), EventSeq(20));
    assert_eq!(confirmed(&store), (2, 3, 1));
    assert_eq!(local_read(&store), 2);
    assert_eq!(store.receipt_cursors(missing_chat).unwrap(), None);

    // Applicable receipts with sequence above i64::MAX still return an error.
    for applicable in [
        receipt(Some(own()), ReceiptKind::Read, Some(u64::MAX)),
        receipt(Some(peer()), ReceiptKind::Delivered, Some(u64::MAX)),
        receipt(Some(peer()), ReceiptKind::Read, Some(u64::MAX)),
    ] {
        assert!(
            store
                .apply_batch_with_effects(&[], &[], &[applicable], &[], &[], EventSeq(21), own())
                .is_err()
        );
        assert_eq!(store.cursor().unwrap(), EventSeq(20));
        assert_eq!(confirmed(&store), (2, 3, 1));
    }
}

// Snapshot reset.

#[test]
fn reset_replaces_confirmed_cursors_of_a_known_chat_with_reported_values() {
    for (last_sequence, report, expected) in [
        (12, (Some(7), Some(12), Some(9)), (7, 12, 9)),
        // Lower than stored: the server lost data, so its value wins.
        (12, (Some(1), Some(2), Some(0)), (1, 2, 0)),
        (12, all(13), (12, 12, 12)),
        (4, all(u64::MAX), (4, 4, 4)),
        // Absent: kept exactly, also above the new last_sequence.
        (12, ABSENT, (6, 8, 5)),
        (4, ABSENT, (6, 8, 5)),
        (4, (Some(3), None, Some(9)), (3, 8, 4)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = known_chat(&dir, 7);
        reset(&mut store, row(last_sequence, report));
        assert_eq!(confirmed(&store), expected, "{last_sequence} {report:?}");
    }
}

#[test]
fn reset_of_a_new_chat_starts_read_but_confirms_only_reported_values() {
    for (report, expected) in [
        ((Some(3), Some(4), Some(2)), (3, 4, 2)),
        (all(11), (10, 10, 10)),
        (all(u64::MAX), (10, 10, 10)),
        (all(0), (0, 0, 0)),
        (ABSENT, (0, 0, 0)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = new_store(&dir);
        reset(&mut store, row(10, report));
        assert_eq!(confirmed(&store), expected, "{report:?}");
        // Fully read here (ADR-032 §1), but never claimed as confirmed by the server.
        assert_eq!(local_read(&store), 10, "{report:?}");
    }
}

#[test]
fn reset_takes_the_further_read_position_up_to_last_sequence() {
    for (local, last_sequence, server, expected) in [
        // Another device read further.
        (2, 12, Some(9), 9),
        // This device read further than the server knows; the intent stays.
        (7, 12, Some(3), 7),
        (7, 12, Some(0), 7),
        (7, 12, None, 7),
        (7, 12, Some(13), 12),
        // Snapshot behind the local cursor: the server lost those messages, so keeping 7
        // would hide the next new messages as read.
        (7, 4, Some(2), 4),
        (7, 4, None, 4),
        (7, 4, Some(9), 4),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = known_chat(&dir, local);
        reset(&mut store, row(last_sequence, (server, None, None)));
        assert_eq!(
            local_read(&store),
            expected,
            "{local} {last_sequence} {server:?}"
        );
    }
}

/// A paged list can return a chat twice. The later entry builds on the row the first one
/// wrote, not on the state from before the reset.
#[test]
fn reset_with_a_repeated_chat_builds_on_its_first_entry() {
    // The local read position of a known chat is 2, with confirmed cursors 6, 8 and 5.
    for (known, first, second, expected, expected_read) in [
        // Reported, then absent: the reported values stay.
        (true, (12, all(9)), (12, ABSENT), (9, 9, 9), 9),
        (true, (12, all(1)), (12, ABSENT), (1, 1, 1), 2),
        (false, (12, all(9)), (12, ABSENT), (9, 9, 9), 12),
        // Each cursor on its own.
        (
            true,
            (12, (Some(9), None, None)),
            (12, ABSENT),
            (9, 8, 5),
            9,
        ),
        (
            true,
            (12, (None, Some(9), None)),
            (12, ABSENT),
            (6, 9, 5),
            2,
        ),
        (
            true,
            (12, (None, None, Some(9))),
            (12, ABSENT),
            (6, 8, 9),
            2,
        ),
        (
            false,
            (12, (Some(9), None, None)),
            (12, ABSENT),
            (9, 0, 0),
            12,
        ),
        (
            false,
            (12, (None, Some(9), None)),
            (12, ABSENT),
            (0, 9, 0),
            12,
        ),
        (
            false,
            (12, (None, None, Some(9))),
            (12, ABSENT),
            (0, 0, 9),
            12,
        ),
        // Absent, then reported, and a later reported value replaces an earlier one.
        (true, (12, ABSENT), (12, all(9)), (9, 9, 9), 9),
        (true, (12, all(9)), (12, all(3)), (3, 3, 3), 9),
        (false, (12, all(9)), (12, all(3)), (3, 3, 3), 12),
        // last_sequence grew between the entries: the new messages are not read yet, and
        // a value the first entry cut to its last_sequence stays cut.
        (true, (12, all(14)), (14, ABSENT), (12, 12, 12), 12),
        (false, (12, all(14)), (14, ABSENT), (12, 12, 12), 12),
        (false, (12, all(9)), (14, all(13)), (13, 13, 13), 13),
        // An older second entry does not lower last_sequence, so 12 stays the limit.
        (true, (12, all(11)), (4, ABSENT), (11, 11, 11), 11),
        (false, (12, all(11)), (4, all(14)), (12, 12, 12), 12),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let mut store = if known {
            known_chat(&dir, 2)
        } else {
            new_store(&dir)
        };
        let snapshot = Snapshot {
            conversations: vec![row(first.0, first.1), row(second.0, second.1)],
            messages: vec![],
        };
        store.reset_snapshot(&snapshot, EventSeq(20)).unwrap();
        let case = format!("known {known}: {first:?}, then {second:?}");
        assert_eq!(confirmed(&store), expected, "{case}");
        assert_eq!(local_read(&store), expected_read, "{case}");
    }
}

#[test]
fn failed_reset_rolls_back_every_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = known_chat(&dir, 7);
    let mut second = row(3, all(3));
    second.id = uuid(0xd).parse().unwrap();
    // SQLite has no value for this sequence, so the reset fails after the first row.
    second.last_sequence = SequenceNumber(u64::MAX);
    let snapshot = Snapshot {
        conversations: vec![row(12, all(1)), second],
        messages: vec![],
    };
    assert!(store.reset_snapshot(&snapshot, EventSeq(20)).is_err());
    assert_eq!(confirmed(&store), (6, 8, 5));
    assert_eq!(local_read(&store), 7);
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
}
