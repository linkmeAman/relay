#![allow(clippy::unwrap_used)]
//! Contact-state persistence and summary fetch marks (ADR-063).
use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_storage::{
    AppliedContactSummary, CommittedConversation, ConfirmedMessage, ContactState, ConversationRow,
    ReceiptCursors, ReportedCursors, Snapshot, Store,
};

fn id(n: u64) -> ConversationId {
    format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
}
fn own() -> UserId {
    "00000000-0000-0000-0000-00000000000a"
        .parse::<UserId>()
        .unwrap()
}
fn peer() -> UserId {
    "00000000-0000-0000-0000-000000000011"
        .parse::<UserId>()
        .unwrap()
}
fn row(n: u64) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: id(n),
        peer_user_id: peer(),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-01".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}
fn msg(conv: u64, seq: u64) -> ConfirmedMessage {
    let uniq = conv * 1000 + seq;
    ConfirmedMessage {
        id: format!("00000000-0000-0000-0001-{uniq:012x}")
            .parse::<MessageId>()
            .unwrap(),
        conversation_id: id(conv),
        sender_id: peer(),
        client_message_id: format!("00000000-0000-0000-0002-{uniq:012x}")
            .parse::<ClientMessageId>()
            .unwrap(),
        sequence_number: SequenceNumber(seq),
        body: b"hi".to_vec(),
        created_at: format!("2026-12-01T00:00:{seq:02}Z"),
        parked: false,
    }
}
fn raw(path: &std::path::Path) -> rusqlite::Connection {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "key", format!("x'{}'", "1f".repeat(32)))
        .unwrap();
    conn
}

#[test]
fn cursor_and_mark_commit_or_rollback_together() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();

    // Failing at the cursor update rolls back messages and contact marks in the same batch.
    raw(&path).execute_batch("CREATE TRIGGER reject_cursor BEFORE UPDATE OF event_cursor ON sync_state BEGIN SELECT RAISE(ABORT, 'reject'); END;").unwrap();
    assert!(
        store
            .apply_batch_with_effects(&[], &[msg(1, 1)], &[], &[id(1)], &[], EventSeq(1), own())
            .is_err()
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.page(id(1), None, 10).unwrap().is_empty());
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
    raw(&path)
        .execute_batch("DROP TRIGGER reject_cursor")
        .unwrap();

    // A failing message in a mixed batch rolls back prior messages, new chats, marks, and cursor.
    assert!(
        store
            .apply_batch_with_effects(
                &[row(3)],
                &[msg(1, 1), msg(99, 1)],
                &[],
                &[id(1), id(3)],
                &[],
                EventSeq(5),
                own(),
            )
            .is_err()
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert!(store.page(id(1), None, 10).unwrap().is_empty());
    assert_eq!(store.conversations().unwrap().len(), 1);
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // One batch with message, contact change, message, a newly created+changed chat, and an unknown chat.
    store
        .apply_batch_with_effects(
            &[row(3)],
            &[msg(1, 1), msg(3, 1)],
            &[],
            &[id(1), id(2), id(3)],
            &[],
            EventSeq(2),
            own(),
        )
        .unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(2));
    assert_eq!(store.page(id(1), None, 10).unwrap().len(), 1);
    assert_eq!(store.page(id(3), None, 10).unwrap().len(), 1);
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 1), (id(3), 1)]
    );
}

#[test]
fn contact_mark_rolls_back_with_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    store
        .apply_batch_with_effects(&[], &[msg(1, 1)], &[], &[], &[], EventSeq(1), own())
        .unwrap();

    // Catches raising the mark in a second transaction after the batch.
    raw(&path).execute_batch("CREATE TRIGGER reject_wanted BEFORE UPDATE OF contact_wanted ON conversations BEGIN SELECT RAISE(ABORT, 'reject'); END;").unwrap();
    assert!(
        store
            .apply_batch_with_effects(&[], &[msg(1, 2)], &[], &[id(1)], &[], EventSeq(2), own())
            .is_err()
    );
    assert_eq!(store.cursor().unwrap(), EventSeq(1));
    assert_eq!(store.page(id(1), None, 10).unwrap().len(), 1);
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
    raw(&path)
        .execute_batch("DROP TRIGGER reject_wanted")
        .unwrap();

    // Same batch after removing the trigger works and marks the chat due.
    store
        .apply_batch_with_effects(&[], &[msg(1, 2)], &[], &[id(1)], &[], EventSeq(2), own())
        .unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(2));
    assert_eq!(store.page(id(1), None, 10).unwrap().len(), 2);
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 1)]
    );
}

#[test]
fn older_batch_cursor_and_repair_status_with_contact_change() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[], &[], EventSeq(5), own())
        .unwrap();
    assert!(!store.receipts_need_repair().unwrap());

    // Older batch cursor never moves the cursor back and keeps receipts repaired.
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(3), own())
        .unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(5));
    assert!(!store.receipts_need_repair().unwrap());
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 1)]
    );

    // An existing receipt gap stays visible across a batch with a contact change.
    raw(&path)
        .execute("UPDATE sync_state SET event_cursor = 10", [])
        .unwrap();
    assert!(store.receipts_need_repair().unwrap());
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(11), own())
        .unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(11));
    assert!(store.receipts_need_repair().unwrap());
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );
}

#[test]
fn overlapping_fetches_keep_new_marks_and_absent_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let mut chat = row(1);
    store.upsert_conversation(&chat).unwrap();
    store.upsert_conversation(&row(2)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(2)], &[], EventSeq(1), own())
        .unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(2), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 1).unwrap(),
        vec![(id(1), 1)]
    );
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(3), own())
        .unwrap();
    let state = ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: false,
        can_report: false,
    };
    chat.contact_state = Some(state);
    store.apply_contact_summary(&chat, 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2), (id(2), 1)]
    );
    store.apply_contact_summary(&chat, 2).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(4), own())
        .unwrap();
    chat.contact_state = None;
    store.apply_contact_summary(&chat, 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 3), (id(2), 1)]
    );
    assert_eq!(
        store
            .conversations()
            .unwrap()
            .iter()
            .find(|c| c.id == id(1))
            .unwrap()
            .contact_state,
        Some(state)
    );
    chat.contact_state = Some(ContactState {
        can_block: true,
        ..state
    });
    store.upsert_conversation(&chat).unwrap();
    assert_eq!(
        store
            .conversations()
            .unwrap()
            .iter()
            .find(|c| c.id == id(1))
            .unwrap()
            .contact_state,
        chat.contact_state
    );
    chat.contact_state = None;
    store.upsert_conversation(&chat).unwrap();
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat.clone()],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        Some(ContactState {
            can_block: true,
            ..state
        })
    );
    // The chat was due at mark 3 when reset ran, so reset bumped the mark to 4 so a
    // fetch started before the reset cannot win over it.
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 4)]
    );
    chat.contact_state = Some(ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    });
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat.clone()],
                messages: vec![],
            },
            EventSeq(4),
        )
        .unwrap();
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        chat.contact_state
    );
}

#[test]
fn out_of_order_answers_for_marks_1_and_2_keep_newer_state_and_stay_clear() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(2), own())
        .unwrap();

    let state1 = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let state2 = ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };

    // Answer for mark 2 arrives first.
    let mut answer2 = row(1);
    answer2.last_sequence = SequenceNumber(2);
    answer2.contact_state = Some(state2);
    let applied2 = store.apply_contact_summary(&answer2, 2).unwrap();
    assert!(applied2.list_changed);
    assert!(!applied2.peer_cursors_moved);
    assert!(applied2.committed.is_some());
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // Late answer for mark 1 arrives second: newer contact state and done mark stay, while
    // the rest of the summary still applies.
    let mut answer1 = row(1);
    answer1.last_sequence = SequenceNumber(5);
    answer1.reported.peer_delivered_sequence = Some(SequenceNumber(4));
    answer1.contact_state = Some(state1);
    let applied1 = store.apply_contact_summary(&answer1, 1).unwrap();
    assert_eq!(
        applied1,
        AppliedContactSummary {
            list_changed: true,
            peer_cursors_moved: true,
            committed: Some(CommittedConversation {
                id: id(1),
                peer_user_id: peer(),
                cursors: ReceiptCursors {
                    synced_read_sequence: SequenceNumber(0),
                    peer_delivered_sequence: SequenceNumber(4),
                    peer_read_sequence: SequenceNumber(0),
                },
                last_read_sequence: SequenceNumber(0),
            }),
        }
    );
    let stored = store.conversations().unwrap().remove(0);
    assert_eq!(stored.contact_state, Some(state2));
    assert_eq!(stored.last_sequence, SequenceNumber(5));
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
}

#[test]
fn reset_during_running_fetch_keeps_chat_due_after_late_old_answer() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let old_state = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let snap_state = ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let new_state = ContactState {
        blocked_by_me: true,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    };

    let mut initial = row(1);
    initial.contact_state = Some(old_state);
    store.upsert_conversation(&initial).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 1)]
    );

    // A reset arrives while the fetch for mark 1 is still in flight.
    let mut snap_row = row(1);
    snap_row.contact_state = Some(snap_state);
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![snap_row],
                messages: vec![],
            },
            EventSeq(5),
        )
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );

    // Late answer from the pre-reset fetch cannot overwrite snapshot state or clear due status.
    let applied_old = store.apply_contact_summary(&initial, 1).unwrap();
    assert!(!applied_old.list_changed);
    assert!(!applied_old.peer_cursors_moved);
    assert!(applied_old.committed.is_some());
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        Some(snap_state)
    );
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );

    // A fresh fetch for mark 2 applies the latest state and clears the mark.
    let mut fresh = row(1);
    fresh.contact_state = Some(new_state);
    let applied_new = store.apply_contact_summary(&fresh, 2).unwrap();
    assert!(applied_new.list_changed);
    assert_eq!(
        store.conversations().unwrap()[0].contact_state,
        Some(new_state)
    );
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
}

#[test]
fn stale_summary_changing_stop_raises_mark_once_without_looping() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let open_state = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: false,
        can_report: false,
    };
    let can_block_only = ContactState {
        can_block: true,
        ..open_state
    };
    let blocked_state = ContactState {
        blocked_by_me: true,
        ..can_block_only
    };
    let ended_state = ContactState {
        ended_by_me: true,
        ..blocked_state
    };

    // First state on a new chat or on an existing chat with unknown state raises nothing.
    let mut new_chat = row(2);
    new_chat.contact_state = Some(open_state);
    store.upsert_conversation(&new_chat).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    let mut first_on_existing = row(1);
    first_on_existing.contact_state = Some(open_state);
    store.upsert_conversation(&first_on_existing).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // Changing only can_block via open, batch, or repair raises nothing.
    let mut switched = row(1);
    switched.contact_state = Some(can_block_only);
    store.upsert_conversation(&switched).unwrap();
    switched.contact_state = Some(open_state);
    store
        .apply_batch_with_effects(&[switched.clone()], &[], &[], &[], &[], EventSeq(0), own())
        .unwrap();
    switched.contact_state = Some(can_block_only);
    switched.reported = ReportedCursors {
        last_read_sequence: Some(SequenceNumber(0)),
        peer_delivered_sequence: Some(SequenceNumber(0)),
        peer_read_sequence: Some(SequenceNumber(0)),
    };
    let mut chat2_repair = new_chat.clone();
    chat2_repair.reported = switched.reported;
    store.repair_receipts(&[switched, chat2_repair]).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // Event -> fetch applied -> stale list requested earlier arrives via batch: due again once.
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    let mut fetched = row(1);
    fetched.contact_state = Some(blocked_state);
    store.apply_contact_summary(&fetched, 1).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    let mut stale_list = row(1);
    stale_list.contact_state = Some(open_state);
    store
        .apply_batch_with_effects(&[stale_list], &[], &[], &[], &[], EventSeq(0), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );
    store.apply_contact_summary(&fetched, 2).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // A stale open or repair summary changing ended_by_me also raises once and settles after fetch.
    let mut stale_open = row(1);
    stale_open.contact_state = Some(ended_state);
    store.upsert_conversation(&stale_open).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 3)]
    );
    store.apply_contact_summary(&fetched, 3).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    stale_open.reported = ReportedCursors {
        last_read_sequence: Some(SequenceNumber(0)),
        peer_delivered_sequence: Some(SequenceNumber(0)),
        peer_read_sequence: Some(SequenceNumber(0)),
    };
    let mut chat2_full = row(2);
    chat2_full.reported = stale_open.reported;
    store.repair_receipts(&[stale_open, chat2_full]).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 4)]
    );
    store.apply_contact_summary(&fetched, 4).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
}

#[test]
fn apply_contact_summary_ignores_chat_removed_by_reset_and_reports_changes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();

    // Removing the chat by reset means a late summary answer does nothing and never recreates it.
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![],
                messages: vec![],
            },
            EventSeq(2),
        )
        .unwrap();
    let mut answer = row(1);
    answer.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    });
    assert_eq!(
        store.apply_contact_summary(&answer, 1).unwrap(),
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: false,
            committed: None,
        }
    );
    assert!(store.conversations().unwrap().is_empty());
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());

    // Stored chat reports list_changed, peer_cursors_moved, and committed accurately.
    store.upsert_conversation(&row(2)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(2)], &[], EventSeq(3), own())
        .unwrap();
    let mut summary2 = row(2);
    summary2.last_sequence = SequenceNumber(3);
    summary2.contact_state = answer.contact_state;
    let expected_committed = CommittedConversation {
        id: id(2),
        peer_user_id: peer(),
        cursors: ReceiptCursors {
            synced_read_sequence: SequenceNumber(0),
            peer_delivered_sequence: SequenceNumber(0),
            peer_read_sequence: SequenceNumber(0),
        },
        last_read_sequence: SequenceNumber(0),
    };
    assert_eq!(
        store.apply_contact_summary(&summary2, 1).unwrap(),
        AppliedContactSummary {
            list_changed: true,
            peer_cursors_moved: false,
            committed: Some(expected_committed),
        }
    );
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(2)], &[], EventSeq(4), own())
        .unwrap();
    summary2.reported.peer_delivered_sequence = Some(SequenceNumber(2));
    assert_eq!(
        store.apply_contact_summary(&summary2, 2).unwrap(),
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: true,
            committed: Some(CommittedConversation {
                cursors: ReceiptCursors {
                    peer_delivered_sequence: SequenceNumber(2),
                    ..expected_committed.cursors
                },
                ..expected_committed
            }),
        }
    );
}

#[test]
fn apply_contact_summary_reports_list_changes_and_unchanged_committed_row() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let open = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let mut summary = row(1);
    summary.contact_state = Some(open);
    store.upsert_conversation(&summary).unwrap();

    let expected_committed = CommittedConversation {
        id: id(1),
        peer_user_id: peer(),
        cursors: ReceiptCursors {
            synced_read_sequence: SequenceNumber(0),
            peer_delivered_sequence: SequenceNumber(0),
            peer_read_sequence: SequenceNumber(0),
        },
        last_read_sequence: SequenceNumber(0),
    };

    // Nothing changed gives false and false with the committed row.
    assert_eq!(
        store.apply_contact_summary(&summary, 0).unwrap(),
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: false,
            committed: Some(expected_committed),
        }
    );

    // Only the handle changed.
    summary.peer_handle = "alice".into();
    assert_eq!(
        store.apply_contact_summary(&summary, 0).unwrap(),
        AppliedContactSummary {
            list_changed: true,
            peer_cursors_moved: false,
            committed: Some(expected_committed),
        }
    );
    assert_eq!(
        store.apply_contact_summary(&summary, 0).unwrap(),
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: false,
            committed: Some(expected_committed),
        }
    );

    // Only the start changed.
    summary.created_at = Some("2026-12-01T00:00:00Z".into());
    assert!(
        store
            .apply_contact_summary(&summary, 0)
            .unwrap()
            .list_changed
    );

    // Only last_sequence changed.
    summary.last_sequence = SequenceNumber(4);
    assert!(
        store
            .apply_contact_summary(&summary, 0)
            .unwrap()
            .list_changed
    );

    // Only last_activity changed.
    summary.last_activity = "2026-12-02".into();
    assert!(
        store
            .apply_contact_summary(&summary, 0)
            .unwrap()
            .list_changed
    );

    // Only own read position changed.
    summary.reported.last_read_sequence = Some(SequenceNumber(2));
    let read_applied = store.apply_contact_summary(&summary, 0).unwrap();
    assert_eq!(
        read_applied,
        AppliedContactSummary {
            list_changed: true,
            peer_cursors_moved: false,
            committed: Some(CommittedConversation {
                cursors: ReceiptCursors {
                    synced_read_sequence: SequenceNumber(2),
                    ..expected_committed.cursors
                },
                last_read_sequence: SequenceNumber(2),
                ..expected_committed
            }),
        }
    );

    // Only synced_read_sequence advances while local read position is already ahead: list_changed is false.
    store.mark_read(id(1), SequenceNumber(3)).unwrap();
    summary.reported.last_read_sequence = Some(SequenceNumber(3));
    let synced_only = store.apply_contact_summary(&summary, 0).unwrap();
    assert_eq!(
        synced_only,
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: false,
            committed: Some(CommittedConversation {
                cursors: ReceiptCursors {
                    synced_read_sequence: SequenceNumber(3),
                    ..expected_committed.cursors
                },
                last_read_sequence: SequenceNumber(3),
                ..expected_committed
            }),
        }
    );

    // Only contact_state changed.
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    summary.contact_state = Some(ContactState {
        blocked_by_me: true,
        ..open
    });
    let contact_applied = store.apply_contact_summary(&summary, 1).unwrap();
    assert!(contact_applied.list_changed);
    assert!(!contact_applied.peer_cursors_moved);
    assert_eq!(
        store.apply_contact_summary(&summary, 1).unwrap(),
        AppliedContactSummary {
            list_changed: false,
            peer_cursors_moved: false,
            committed: contact_applied.committed,
        }
    );
}

#[test]
fn contact_only_change_is_reported_by_upsert_repair_and_batch_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let state1 = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let state2 = ContactState {
        blocked_by_me: true,
        ..state1
    };
    let state3 = ContactState {
        ended_by_me: true,
        ..state2
    };
    let state4 = ContactState {
        can_block: false,
        ..state3
    };

    // Storing a chat for the first time behaves as before even when contact_state is set.
    let mut chat1 = row(1);
    chat1.reported = ReportedCursors {
        last_read_sequence: Some(SequenceNumber(0)),
        peer_delivered_sequence: Some(SequenceNumber(0)),
        peer_read_sequence: Some(SequenceNumber(0)),
    };
    assert!(!store.upsert_conversation(&chat1).unwrap());

    let mut new_batch_chat = row(2);
    new_batch_chat.contact_state = Some(state1);
    let first_batch = store
        .apply_batch_with_effects(&[new_batch_chat], &[], &[], &[], &[], EventSeq(1), own())
        .unwrap();
    assert!(first_batch.affected_conversations.is_empty());

    let mut new_repair_chat = row(3);
    new_repair_chat.reported = chat1.reported;
    new_repair_chat.contact_state = Some(state1);
    assert_eq!(
        store.repair_receipts(&[new_repair_chat]).unwrap(),
        vec![id(3)]
    );

    // 1. upsert_conversation reports a contact-only change on a stored chat, not a repeat.
    chat1.contact_state = Some(state1);
    assert!(store.upsert_conversation(&chat1).unwrap());
    assert!(!store.upsert_conversation(&chat1).unwrap());
    chat1.contact_state = Some(state2);
    assert!(store.upsert_conversation(&chat1).unwrap());
    assert!(!store.upsert_conversation(&chat1).unwrap());

    // 2. repair_receipts reports a contact-only change on a stored chat, not a repeat.
    chat1.contact_state = Some(state3);
    assert_eq!(
        store.repair_receipts(&[chat1.clone()]).unwrap(),
        vec![id(1)]
    );
    assert!(store.repair_receipts(&[chat1.clone()]).unwrap().is_empty());

    // 3. apply_batch_with_effects reports a contact-only change on a stored chat, not a repeat.
    chat1.contact_state = Some(state4);
    let batch = store
        .apply_batch_with_effects(&[chat1.clone()], &[], &[], &[], &[], EventSeq(2), own())
        .unwrap();
    assert_eq!(batch.affected_conversations, vec![id(1)]);
    let repeat_batch = store
        .apply_batch_with_effects(&[chat1.clone()], &[], &[], &[], &[], EventSeq(3), own())
        .unwrap();
    assert!(repeat_batch.affected_conversations.is_empty());

    // Absent contact_state leaves stored contact_state unchanged and reports nothing.
    chat1.contact_state = None;
    assert!(!store.upsert_conversation(&chat1).unwrap());
    assert!(store.repair_receipts(&[chat1.clone()]).unwrap().is_empty());
    assert!(
        store
            .apply_batch_with_effects(&[chat1], &[], &[], &[], &[], EventSeq(4), own())
            .unwrap()
            .affected_conversations
            .is_empty()
    );
}

#[test]
fn finish_contact_fetch_completes_only_its_mark_and_keeps_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let state = ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    let mut chat = row(1);
    chat.contact_state = Some(state);
    store.upsert_conversation(&chat).unwrap();

    // Unknown chat produces no error.
    store.finish_contact_fetch(id(999), 1).unwrap();

    // Raise two marks (wanted = 2).
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(2), own())
        .unwrap();

    // Completing mark 1 leaves the newer mark 2 due and keeps stored contact_state.
    store.finish_contact_fetch(id(1), 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );
    assert_eq!(store.conversations().unwrap()[0].contact_state, Some(state));

    // Completing above wanted clamps to wanted (never above) and clears due status.
    store.finish_contact_fetch(id(1), 99).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
    assert_eq!(store.conversations().unwrap()[0].contact_state, Some(state));

    // A later change raises mark 3 (proving contact_done stopped at 2, not 99).
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(3), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 3)]
    );
    // An older mark is a no-op and keeps mark 3 due.
    store.finish_contact_fetch(id(1), 1).unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 3)]
    );
}

#[test]
fn finishing_mark_2_then_late_mark_1_stays_clear() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(2), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 2)]
    );

    // Catches a late answer lowering the finished mark.
    store.finish_contact_fetch(id(1), 2).unwrap();
    store.finish_contact_fetch(id(1), 1).unwrap();
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
}

#[test]
fn apply_contact_summary_without_contact_state_completes_mark_and_keeps_state() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let state = ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    };
    let mut chat = row(1);
    chat.contact_state = Some(state);
    store.upsert_conversation(&chat).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 10).unwrap(),
        vec![(id(1), 1)]
    );

    let without_state = row(1);
    let applied = store.apply_contact_summary(&without_state, 1).unwrap();
    assert!(!applied.list_changed);
    assert!(!applied.peer_cursors_moved);
    assert!(applied.committed.is_some());
    assert!(store.due_contact_summaries(None, 10).unwrap().is_empty());
    assert_eq!(store.conversations().unwrap()[0].contact_state, Some(state));
}

#[test]
fn due_contact_summaries_paginates_past_failing_chats() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    for n in [1, 2, 3] {
        store.upsert_conversation(&row(n)).unwrap();
    }
    store
        .apply_batch_with_effects(
            &[],
            &[],
            &[],
            &[id(1), id(2), id(3)],
            &[],
            EventSeq(1),
            own(),
        )
        .unwrap();
    assert_eq!(
        store.due_contact_summaries(None, 2).unwrap(),
        vec![(id(1), 1), (id(2), 1)]
    );
    // Skipping past a failing id(1) returns the remaining due chats.
    assert_eq!(
        store.due_contact_summaries(Some(id(1)), 2).unwrap(),
        vec![(id(2), 1), (id(3), 1)]
    );
    assert!(
        store
            .due_contact_summaries(Some(id(3)), 2)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn database_rejects_partial_or_invalid_contact_states() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &[31; 32]).unwrap();
    store.upsert_conversation(&row(1)).unwrap();
    let conn = raw(&path);
    for values in [
        "1, NULL, NULL",
        "NULL, 1, NULL",
        "NULL, NULL, 1",
        "1, 1, NULL",
        "1, NULL, 1",
        "NULL, 1, 1",
        "2, 1, 1",
    ] {
        assert!(
            conn.execute_batch(&format!(
                "UPDATE conversations SET (blocked_by_me, ended_by_me, can_block) = ({values})"
            ))
            .is_err(),
            "{values}"
        );
    }
}

#[test]
fn reported_block_supersedes_an_older_fetch_and_refreshes() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let mut chat = row(1);
    chat.contact_state = Some(ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: true,
    });
    store.upsert_conversation(&chat).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[id(1)], &[], EventSeq(1), own())
        .unwrap();
    let mark = store.due_contact_summaries(None, 10).unwrap()[0].1;
    store.confirm_report_block(id(1)).unwrap();
    store.apply_contact_summary(&chat, mark).unwrap();
    let contact = store.conversations().unwrap()[0].contact_state.unwrap();
    assert!(contact.blocked_by_me);
    assert!(contact.can_report);
    let next = store.due_contact_summaries(None, 10).unwrap()[0].1;
    assert!(next > mark);
    store.apply_contact_summary(&chat, next).unwrap();
    assert!(
        !store.conversations().unwrap()[0]
            .contact_state
            .unwrap()
            .blocked_by_me
    );
}

#[test]
fn snapshot_without_contact_state_preserves_reporting_capability() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[31; 32]).unwrap();
    let mut chat = row(1);
    let state = ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: true,
    };
    chat.contact_state = Some(state);
    store.upsert_conversation(&chat).unwrap();
    chat.contact_state = None;
    store
        .reset_snapshot(
            &Snapshot {
                conversations: vec![chat],
                messages: vec![],
            },
            EventSeq(1),
        )
        .unwrap();
    assert_eq!(store.conversations().unwrap()[0].contact_state, Some(state));
}
