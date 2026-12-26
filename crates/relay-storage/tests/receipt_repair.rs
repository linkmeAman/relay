#![allow(clippy::unwrap_used)]
//! The repair of receipt cursors and the reads that wait for a confirmation
//! (ADR-053 §2, §3; ADR-056 §6).

use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
use relay_storage::{
    ConversationRow, RECEIPTS_APPLIED_KEY, ReceiptEvent, ReceiptKind, ReportedCursors, Snapshot,
    Store,
};

const KEY: [u8; 32] = [42; 32];
const OWN: u64 = 0xa;
const PEER: u64 = 0xb;

fn uuid(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn chat(n: u64) -> ConversationId {
    uuid(n).parse().unwrap()
}
fn user(n: u64) -> UserId {
    uuid(n).parse().unwrap()
}
/// `(last_read_sequence, peer_delivered_sequence, peer_read_sequence)` as reported.
type Report = (Option<u64>, Option<u64>, Option<u64>);
fn all(value: u64) -> Report {
    (Some(value), Some(value), Some(value))
}
fn row(n: u64, last_sequence: u64, (read, delivered, peer_read): Report) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: chat(n),
        peer_user_id: user(PEER),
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
/// The local read cursor, then the confirmed read, peer delivery and peer read cursors.
fn positions(store: &Store, n: u64) -> (u64, u64, u64, u64) {
    let states = store.conversation_receipt_states().unwrap();
    let c = states.iter().find(|c| c.id == chat(n)).unwrap();
    (
        c.last_read_sequence.0,
        c.cursors.synced_read_sequence.0,
        c.cursors.peer_delivered_sequence.0,
        c.cursors.peer_read_sequence.0,
    )
}
fn reads(store: &Store) -> Vec<(ConversationId, u64)> {
    let reads = store.unconfirmed_reads().unwrap();
    reads.into_iter().map(|(id, seq)| (id, seq.0)).collect()
}
fn own_read(seq: u64) -> ReceiptEvent {
    ReceiptEvent {
        conversation_id: chat(1),
        actor_id: Some(user(OWN)),
        kind: ReceiptKind::Read,
        sequence_number: Some(SequenceNumber(seq)),
    }
}
fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    let key: String = KEY.iter().map(|b| format!("{b:02x}")).collect();
    conn.pragma_update(None, "key", format!("x'{key}'"))
        .unwrap();
    conn
}
/// Moves the event cursor like a build that does not know receipts.
fn older_build_moves_cursor(path: &std::path::Path, to: u64) {
    let sql = "UPDATE sync_state SET event_cursor = ?1";
    let to = i64::try_from(to).unwrap();
    raw(path).execute(sql, [to]).unwrap();
}
/// Chats 1 and 2 at sequence 10 with confirmed cursors 6, 8 and 5 for chat 1. An older
/// build then moved past event 9.
fn upgraded(path: &std::path::Path) -> Store {
    let mut store = Store::open(path, &KEY).unwrap();
    let chats = [row(1, 10, (Some(6), Some(8), Some(5))), row(2, 10, all(0))];
    store
        .apply_batch_with_effects(&chats, &[], &[], &[], &[], EventSeq(0), user(OWN))
        .unwrap();
    older_build_moves_cursor(path, 9);
    store
}

#[test]
fn repair_is_due_only_for_a_store_that_may_have_skipped_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &KEY).unwrap();
    assert!(!store.receipts_need_repair().unwrap(), "empty store");
    store.upsert_conversation(&row(1, 10, all(0))).unwrap();
    assert!(!store.receipts_need_repair().unwrap(), "no event passed");
    store.apply_batch(&[], EventSeq(1), user(OWN)).unwrap();
    assert!(!store.receipts_need_repair().unwrap(), "this build only");
    for skipped in [4, 7] {
        // The older build can run at any time, also after a repair.
        older_build_moves_cursor(&path, skipped);
        assert!(store.receipts_need_repair().unwrap(), "{skipped}");
        // The next event does not hide the gap.
        let next = EventSeq(skipped + 1);
        store.apply_batch(&[], next, user(OWN)).unwrap();
        assert!(store.receipts_need_repair().unwrap(), "{skipped}");
        store.repair_receipts(&[row(1, 10, all(0))]).unwrap();
        assert!(!store.receipts_need_repair().unwrap(), "{skipped}");
        let next = EventSeq(skipped + 2);
        store.apply_batch(&[], next, user(OWN)).unwrap();
        assert!(!store.receipts_need_repair().unwrap(), "{skipped}");
    }
}

/// A snapshot replaces the skipped events, but only if the server reports the cursors.
#[test]
fn reset_makes_the_repair_due_unless_every_cursor_was_reported() {
    for (report, due) in [
        (all(4), false),
        ((Some(4), None, Some(4)), true),
        ((None, None, None), true),
    ] {
        for skipped in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            let mut store = upgraded(&path);
            if !skipped {
                let summaries = [row(1, 10, all(0)), row(2, 10, all(0))];
                store.repair_receipts(&summaries).unwrap();
            }
            let snapshot = Snapshot {
                conversations: vec![row(1, 10, all(4)), row(2, 10, report)],
                messages: vec![],
            };
            // Also at the event cursor the store had before.
            store.reset_snapshot(&snapshot, EventSeq(9)).unwrap();
            assert_eq!(store.receipts_need_repair().unwrap(), due, "{report:?}");
        }
    }
}

/// Event 0 is also where a new store starts, which has nothing to repair.
#[test]
fn incomplete_snapshot_at_event_0_stays_due_after_a_batch_and_a_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &KEY).unwrap();
    let snapshot = Snapshot {
        conversations: vec![row(1, 10, (None, None, None))],
        messages: vec![],
    };
    store.reset_snapshot(&snapshot, EventSeq(0)).unwrap();
    assert!(store.receipts_need_repair().unwrap());
    store.apply_batch(&[], EventSeq(3), user(OWN)).unwrap();
    drop(store);
    let mut store = Store::open(&path, &KEY).unwrap();
    assert!(store.receipts_need_repair().unwrap());
    // Only the server's complete answer ends it.
    store.repair_receipts(&[row(1, 10, all(4))]).unwrap();
    assert!(!store.receipts_need_repair().unwrap());
    store.apply_batch(&[], EventSeq(4), user(OWN)).unwrap();
    assert!(!store.receipts_need_repair().unwrap());
}

/// The server's own read can be ahead of this device while the confirmed cursor already
/// has it; the list still has to hear that the chat is read.
#[test]
fn reported_own_read_moves_only_the_local_cursor_and_is_announced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &KEY).unwrap();
    store.upsert_conversation(&row(1, 10, all(9))).unwrap();
    // A build that did not take the local position over.
    raw(&path)
        .execute("UPDATE conversations SET last_read_sequence = 5", [])
        .unwrap();
    assert_eq!(positions(&store, 1), (5, 9, 9, 9));
    let mut store_summary = || {
        store
            .apply_batch_with_effects(
                &[row(1, 10, all(9))],
                &[],
                &[],
                &[],
                &[],
                EventSeq(0),
                user(OWN),
            )
            .unwrap()
            .affected_conversations
    };
    assert_eq!(store_summary(), vec![chat(1)]);
    assert!(store_summary().is_empty());
    assert_eq!(positions(&store, 1), (9, 9, 9, 9));
}

#[test]
fn repair_moves_positions_only_forward_and_is_marked_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = upgraded(&path);
    store.mark_read(chat(2), SequenceNumber(4)).unwrap();
    let changed = store
        .repair_receipts(&[
            // The peer's delivery cursor is older than the stored one.
            row(1, 10, (Some(7), Some(2), Some(9))),
            row(2, 10, (Some(3), Some(4), Some(0))),
            // Not known here yet, and listed twice: the older entry does not win.
            row(3, 5, all(5)),
            row(3, 4, all(4)),
        ])
        .unwrap();
    assert_eq!(changed, vec![chat(1), chat(2), chat(3)]);
    drop(store);
    let mut store = Store::open(&path, &KEY).unwrap();
    assert_eq!(positions(&store, 1), (7, 7, 8, 9));
    // Read further here than the server knows: the local position and the read stay.
    assert_eq!(positions(&store, 2), (4, 3, 4, 0));
    assert_eq!(positions(&store, 3), (5, 5, 5, 5));
    assert_eq!(reads(&store), vec![(chat(2), 4)]);
    assert_eq!(store.cursor().unwrap(), EventSeq(9));
    assert!(!store.receipts_need_repair().unwrap());
    // Nothing moves, so no chat is announced again.
    assert!(
        store
            .repair_receipts(&[row(1, 10, all(5)), row(2, 10, all(0))])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn incomplete_repair_stays_due() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = upgraded(&path);
    // Without every cursor of every chat nothing is written.
    for report in [
        (None, Some(9), Some(9)),
        (Some(9), None, Some(9)),
        (Some(9), Some(9), None),
    ] {
        let summaries = [row(1, 10, all(9)), row(2, 10, report)];
        assert!(store.repair_receipts(&summaries).unwrap().is_empty());
        assert_eq!(positions(&store, 1), (6, 6, 8, 5), "{report:?}");
        assert!(store.receipts_need_repair().unwrap(), "{report:?}");
    }
    assert!(store.repair_receipts(&[]).unwrap().is_empty());
    assert!(store.receipts_need_repair().unwrap());

    // A stored chat that the list missed is not repaired, the others are.
    let changed = store.repair_receipts(&[row(1, 10, all(9))]).unwrap();
    assert_eq!(changed, vec![chat(1)]);
    assert_eq!(positions(&store, 1), (9, 9, 9, 9));
    assert!(store.receipts_need_repair().unwrap());
}

#[test]
fn failed_repair_rolls_back_every_position_and_the_marker() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = upgraded(&path);
    // SQLite has no value for this sequence, so the repair fails after the first row.
    let summaries = [row(1, 10, all(9)), row(2, u64::MAX, all(9))];
    assert!(store.repair_receipts(&summaries).is_err());
    drop(store);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(positions(&store, 1), (6, 6, 8, 5));
    assert_eq!(store.setting(RECEIPTS_APPLIED_KEY).unwrap().unwrap(), "0");
    assert!(store.receipts_need_repair().unwrap());
}

#[test]
fn marked_read_stays_unconfirmed_until_the_server_reports_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = upgraded(&path);
    assert!(reads(&store).is_empty());
    // Confirmed by the server already, so there is nothing to report.
    assert!(!store.mark_read(chat(1), SequenceNumber(5)).unwrap());
    assert!(reads(&store).is_empty());
    // Limited to the last sequence, like the local read cursor.
    assert!(store.mark_read(chat(1), SequenceNumber(99)).unwrap());
    assert_eq!(reads(&store), vec![(chat(1), 10)]);
    assert!(!store.mark_read(chat(1), SequenceNumber(8)).unwrap());
    drop(store);
    let mut store = Store::open(&path, &KEY).unwrap();
    assert_eq!(reads(&store), vec![(chat(1), 10)]);

    let mut confirm = |seq| {
        store
            .apply_batch_with_effects(
                &[],
                &[],
                &[own_read(seq)],
                &[],
                &[],
                EventSeq(9 + seq),
                user(OWN),
            )
            .unwrap();
        reads(&store)
    };
    assert_eq!(confirm(9), vec![(chat(1), 10)]);
    assert!(confirm(10).is_empty());
}

/// ADR-056 §6: a reset is not read evidence. It marks a chat new to this device as read
/// (ADR-032 §1), and that must not reach the peer as a read receipt.
#[test]
fn reset_keeps_marked_reads_and_never_invents_one() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = upgraded(&dir.path().join("store.db"));
    store.mark_read(chat(1), SequenceNumber(9)).unwrap();
    store.mark_read(chat(2), SequenceNumber(9)).unwrap();
    let snapshot = Snapshot {
        conversations: vec![
            row(1, 12, all(4)),
            // The server lost the messages above 3.
            row(2, 3, all(1)),
            row(3, 8, all(2)),
        ],
        messages: vec![],
    };
    store.reset_snapshot(&snapshot, EventSeq(20)).unwrap();
    assert_eq!(positions(&store, 3), (8, 2, 2, 2));
    let mut unconfirmed = reads(&store);
    unconfirmed.sort_by_key(|(id, _)| id.to_string());
    assert_eq!(unconfirmed, vec![(chat(1), 9), (chat(2), 3)]);
}

/// The local cursor can be at the position before the user opens the chat (ADR-032 §1).
#[test]
fn read_at_the_local_cursor_is_kept_and_reported_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &KEY).unwrap();
    let snapshot = Snapshot {
        conversations: vec![row(1, 8, all(2)), row(2, 8, all(8))],
        messages: vec![],
    };
    store.reset_snapshot(&snapshot, EventSeq(20)).unwrap();
    assert!(reads(&store).is_empty());
    let read = |n, up_to| {
        let read = store.record_read(chat(n), SequenceNumber(up_to)).unwrap();
        (read.cursor_moved, read.to_report)
    };
    assert_eq!(read(1, 99), (false, true));
    assert_eq!(reads(&store), vec![(chat(1), 8)]);
    // The same or an older read is nothing new.
    assert_eq!(read(1, 8), (false, false));
    assert_eq!(read(1, 3), (false, false));
    // The server has this one already.
    assert_eq!(read(2, 8), (false, false));
    assert_eq!(reads(&store), vec![(chat(1), 8)]);
    // An unknown chat keeps nothing.
    assert_eq!(read(3, 8), (false, false));
}

#[test]
fn rejected_read_ends_only_the_covered_intent() {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path().join("store.db"), &KEY).unwrap();
    store.upsert_conversation(&row(1, 10, all(0))).unwrap();
    store.record_read(chat(1), SequenceNumber(9)).unwrap();
    store.end_rejected_read(chat(1), SequenceNumber(7)).unwrap();
    assert_eq!(reads(&store), vec![(chat(1), 9)]);
    store.end_rejected_read(chat(1), SequenceNumber(9)).unwrap();
    assert!(reads(&store).is_empty());
    assert_eq!(positions(&store, 1), (9, 0, 0, 0));
}

/// ADR-056 §6: a read ends with its chat, and it never covers messages that came later.
#[test]
fn reset_drops_reads_of_missing_chats_and_limits_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = upgraded(&dir.path().join("store.db"));
    store.mark_read(chat(1), SequenceNumber(9)).unwrap();
    store.mark_read(chat(2), SequenceNumber(9)).unwrap();
    let mut reset = |conversations: Vec<ConversationRow>, head| {
        let snapshot = Snapshot {
            conversations,
            messages: vec![],
        };
        store.reset_snapshot(&snapshot, EventSeq(head)).unwrap();
        reads(&store)
    };
    // Chat 1 is gone, and chat 2 lost the messages above 5.
    assert_eq!(reset(vec![row(2, 5, all(2))], 20), vec![(chat(2), 5)]);
    // Chat 1 comes back and chat 2 has new messages; nobody read either of them.
    let back = vec![row(1, 8, all(2)), row(2, 9, all(2))];
    assert_eq!(reset(back, 30), vec![(chat(2), 5)]);
}
