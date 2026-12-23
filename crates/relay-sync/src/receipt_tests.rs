use super::*;
use relay_domain::UserId;
use relay_protocol::EventType;

fn user(n: u64) -> UserId {
    id(n).to_string().parse().unwrap()
}

fn chat(n: u64) -> ConversationId {
    id(n).to_string().parse().unwrap()
}

fn receipt_event(
    seq: u64,
    event_type: EventType,
    conversation_id: ConversationId,
    sequence_number: Option<u64>,
    actor_id: Option<UserId>,
) -> Input {
    Input::Frame(ServerFrame::Event {
        event: Event {
            event_seq: EventSeq(seq),
            event_type,
            conversation_id,
            message_id: None,
            sequence_number: sequence_number.map(SequenceNumber),
            actor_id,
        },
        own_client_message_id: None,
    })
}

fn own_user() -> UserId {
    user(100)
}

fn peer_user() -> UserId {
    user(200)
}

#[test]
fn empty_catchup_reacknowledges_nonzero_cursor_once_before_pending_sends() {
    let mut m = SyncMachine::for_user(EventSeq(5), own_user());
    m.handle(send(1));
    assert!(m.handle(Input::Connected) == hello(5));
    let actions = m.handle(caught(5));
    assert!(
        actions
            == vec![
                Action::SendAck {
                    cursor: EventSeq(5)
                },
                Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                },
            ]
    );
    // Duplicate caught_up on the same live socket must not re-acknowledge.
    assert!(m.handle(caught(5)).is_empty());

    // Reconnecting on a new socket with an empty catch-up re-acknowledges once more
    // before resending unconfirmed pending messages.
    m.handle(Input::Disconnected);
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(5))
            == vec![
                Action::SendAck {
                    cursor: EventSeq(5)
                },
                Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                },
            ]
    );
}

#[test]
fn non_empty_catchup_acknowledges_once_in_batch_applied_not_again_on_caught_up() {
    let mut m = SyncMachine::for_user(EventSeq(5), own_user());
    m.handle(Input::Connected);
    assert!(m.handle(frame(6)).is_empty());
    assert!(matches!(
        m.handle(caught(6)).as_slice(),
        [Action::ApplyBatch {
            new_cursor: EventSeq(6),
            ..
        }]
    ));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(6) })
            == vec![Action::SendAck {
                cursor: EventSeq(6)
            }]
    );
    assert!(m.handle(caught(6)).is_empty());
}

#[test]
fn snapshot_reset_reacknowledges_head_after_empty_or_applied_catchup() {
    // Case 1: empty catch-up after snapshot re-acks head (even if a batch was acked before reset).
    let mut m = SyncMachine::for_user(EventSeq(2), own_user());
    m.handle(Input::Connected);
    m.handle(frame(3));
    m.handle(caught(3));
    m.handle(Input::BatchApplied { up_to: EventSeq(3) });
    assert!(m.handle(Input::Frame(ServerFrame::SyncResetRequired)) == vec![Action::ResetSnapshot]);
    assert!(m.handle(Input::SnapshotApplied { head: EventSeq(20) }) == hello(20));
    assert!(
        m.handle(caught(20))
            == vec![Action::SendAck {
                cursor: EventSeq(20)
            }]
    );

    // Case 2: concurrent events after snapshot ack the higher cursor once.
    let mut m = SyncMachine::for_user(EventSeq(2), own_user());
    m.handle(Input::Connected);
    m.handle(Input::Frame(ServerFrame::SyncResetRequired));
    assert!(m.handle(Input::SnapshotApplied { head: EventSeq(20) }) == hello(20));
    assert!(m.handle(frame(21)).is_empty());
    assert!(matches!(
        m.handle(caught(21)).as_slice(),
        [Action::ApplyBatch {
            new_cursor: EventSeq(21),
            ..
        }]
    ));
    assert!(
        m.handle(Input::BatchApplied {
            up_to: EventSeq(21)
        }) == vec![Action::SendAck {
            cursor: EventSeq(21)
        }]
    );
    assert!(m.handle(caught(21)).is_empty());
}

#[test]
fn receipt_events_with_actor_id_update_cursors_monotonically_on_batch_commit() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let conv = chat(10);
    m.handle(Input::Connected);
    m.handle(caught(0));

    // Peer delivered (5), peer read (4), own read on another device (7).
    assert_eq!(
        m.handle(receipt_event(
            1,
            EventType::MessageDelivered,
            conv,
            Some(5),
            Some(peer_user()),
        ))
        .len(),
        1
    );
    // Must not apply before BatchApplied.
    assert_eq!(m.receipt_state(conv), ReceiptState::default());

    // Simulate rollback before commit: state remains unchanged.
    m.handle(Input::BatchFailed);
    assert_eq!(m.receipt_state(conv), ReceiptState::default());

    // Reconnect and replay all three receipt events in one catch-up batch.
    m.handle(Input::Connected);
    m.handle(receipt_event(
        1,
        EventType::MessageDelivered,
        conv,
        Some(5),
        Some(peer_user()),
    ));
    m.handle(receipt_event(
        2,
        EventType::MessageRead,
        conv,
        Some(4),
        Some(peer_user()),
    ));
    m.handle(receipt_event(
        3,
        EventType::MessageRead,
        conv,
        Some(7),
        Some(own_user()),
    ));
    // Self-actor MessageDelivered is ignored.
    m.handle(receipt_event(
        4,
        EventType::MessageDelivered,
        conv,
        Some(99),
        Some(own_user()),
    ));
    assert!(matches!(
        m.handle(caught(4)).as_slice(),
        [Action::ApplyBatch { events, new_cursor: EventSeq(4) }] if events.len() == 4
    ));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(4) })
            == vec![Action::SendAck {
                cursor: EventSeq(4)
            }]
    );
    assert_eq!(
        m.receipt_state(conv),
        ReceiptState {
            peer_delivered_sequence: SequenceNumber(5),
            peer_read_sequence: SequenceNumber(4),
            synced_read_sequence: SequenceNumber(7),
            target_read_sequence: SequenceNumber(7),
        }
    );

    // Regressive events never move cursors backwards.
    m.handle(receipt_event(
        5,
        EventType::MessageDelivered,
        conv,
        Some(2),
        Some(peer_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(5) });
    m.handle(receipt_event(
        6,
        EventType::MessageRead,
        conv,
        Some(1),
        Some(peer_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(6) });
    m.handle(receipt_event(
        7,
        EventType::MessageRead,
        conv,
        Some(3),
        Some(own_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(7) });
    assert_eq!(
        m.receipt_state(conv),
        ReceiptState {
            peer_delivered_sequence: SequenceNumber(5),
            peer_read_sequence: SequenceNumber(4),
            synced_read_sequence: SequenceNumber(7),
            target_read_sequence: SequenceNumber(7),
        }
    );
}

#[test]
fn server_read_cursor_equal_or_above_requested_counts_as_confirmed() {
    let conv = chat(11);

    // 1. Seeded equal or above via SyncedRead before LocalRead.
    for (server_read, local_read) in [(5, 5), (8, 5)] {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::SyncedRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(server_read),
        });
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(local_read),
        });
        m.handle(Input::Connected);
        assert!(m.handle(caught(0)).is_empty());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(local_read),
            })
            .is_empty()
        );
        assert_eq!(
            m.receipt_state(conv).synced_read_sequence,
            SequenceNumber(server_read)
        );
        assert_eq!(
            m.receipt_state(conv).target_read_sequence,
            SequenceNumber(server_read)
        );
    }

    // 2. Own MessageRead event >= requested confirms pending read without retry.
    for server_read in [5, 8] {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        });
        m.handle(Input::Connected);
        assert!(
            m.handle(caught(0))
                == vec![Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                }]
        );
        m.handle(receipt_event(
            1,
            EventType::MessageRead,
            conv,
            Some(server_read),
            Some(own_user()),
        ));
        m.handle(Input::BatchApplied { up_to: EventSeq(1) });
        m.handle(Input::Disconnected);
        m.handle(Input::Connected);
        assert!(
            m.handle(caught(1))
                == vec![Action::SendAck {
                    cursor: EventSeq(1)
                }]
        );
    }

    // 3. Upgrade seeding: local=5, synced=0 sends conversation.read without reset,
    // and retries across reconnect until own MessageRead >= 5 arrives.
    let mut m = SyncMachine::for_user(EventSeq(1), own_user());
    m.handle(Input::SyncedRead {
        conversation_id: conv,
        last_read_sequence: SequenceNumber(0),
    });
    m.handle(Input::LocalRead {
        conversation_id: conv,
        last_read_sequence: SequenceNumber(5),
    });
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(1))
            == vec![
                Action::SendAck {
                    cursor: EventSeq(1)
                },
                Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                },
            ]
    );
    // Partial own read (3 < 5) keeps SendRead(5) pending on reconnect.
    m.handle(receipt_event(
        2,
        EventType::MessageRead,
        conv,
        Some(3),
        Some(own_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(2) });
    m.handle(Input::Disconnected);
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(2))
            == vec![
                Action::SendAck {
                    cursor: EventSeq(2)
                },
                Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                },
            ]
    );
}

#[test]
fn missing_actor_id_or_unknown_event_never_breaks_cursor_or_receipts() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let conv = chat(12);
    m.handle(Input::Connected);
    m.handle(receipt_event(
        1,
        EventType::MessageDelivered,
        conv,
        Some(4),
        None,
    ));
    m.handle(receipt_event(
        2,
        EventType::MessageRead,
        conv,
        Some(4),
        None,
    ));
    m.handle(receipt_event(
        3,
        EventType::MessageRead,
        conv,
        None,
        Some(peer_user()),
    ));
    m.handle(receipt_event(
        4,
        EventType::Unknown,
        conv,
        Some(9),
        Some(peer_user()),
    ));
    assert!(matches!(
        m.handle(caught(4)).as_slice(),
        [Action::ApplyBatch { events, new_cursor: EventSeq(4) }] if events.len() == 4
    ));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(4) })
            == vec![Action::SendAck {
                cursor: EventSeq(4)
            }]
    );
    assert_eq!(m.cursor(), EventSeq(4));
    assert_eq!(m.receipt_state(conv), ReceiptState::default());
}

#[test]
fn read_error_honors_retryable_rate_limit_and_terminal_rules() {
    let conv = chat(13);

    // RateLimited pauses and retries on SendsResumed.
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    m.handle(Input::Connected);
    m.handle(caught(0));
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        }) == vec![Action::SendRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        }]
    );
    assert!(
        m.handle(Input::Frame(ServerFrame::ReadError {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
            payload: ErrorFrame::rate_limited("slow down", 250),
        })) == vec![Action::PauseSends {
            retry_after_ms: 250
        }]
    );
    // New read while paused waits for SendsResumed.
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(6),
        })
        .is_empty()
    );
    assert!(
        m.handle(Input::SendsResumed)
            == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(6),
            }]
    );

    // Retryable Internal/Unavailable reconnects and retries on next go_live.
    for code in [ErrorCode::Internal, ErrorCode::Unavailable] {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::Connected);
        m.handle(caught(0));
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        });
        assert!(
            m.handle(Input::Frame(ServerFrame::ReadError {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(5),
                payload: ErrorFrame::new(code, "retry"),
            })) == vec![Action::Reconnect {
                retry_after_ms: None
            }]
        );
        m.handle(Input::Connected);
        assert!(
            m.handle(caught(0))
                == vec![Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                }]
        );
    }

    // Non-retryable errors stop retrying that sequence; higher sequence may still try.
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::InvalidFrame,
        ErrorCode::IdempotencyConflict,
    ] {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::Connected);
        m.handle(caught(0));
        m.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        });
        assert!(
            m.handle(Input::Frame(ServerFrame::ReadError {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(5),
                payload: ErrorFrame::new(code, "permanent"),
            }))
            .is_empty()
        );
        m.handle(Input::Disconnected);
        m.handle(Input::Connected);
        assert!(m.handle(caught(0)).is_empty());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(6),
            }) == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(6),
            }]
        );
    }
}
