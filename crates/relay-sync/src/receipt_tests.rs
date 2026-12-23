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
    m.handle(Input::ConversationKnown {
        conversation_id: conv,
        peer_user_id: peer_user(),
        peer_delivered_sequence: SequenceNumber(0),
        peer_read_sequence: SequenceNumber(0),
        synced_read_sequence: SequenceNumber(0),
    });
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
    // Unknown actor (neither own nor direct peer) is ignored.
    let unknown = user(300);
    m.handle(receipt_event(
        5,
        EventType::MessageDelivered,
        conv,
        Some(99),
        Some(unknown),
    ));
    m.handle(receipt_event(
        6,
        EventType::MessageRead,
        conv,
        Some(99),
        Some(unknown),
    ));
    assert!(matches!(
        m.handle(caught(6)).as_slice(),
        [Action::ApplyBatch { events, new_cursor: EventSeq(6) }] if events.len() == 6
    ));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(6) })
            == vec![Action::SendAck {
                cursor: EventSeq(6)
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
        7,
        EventType::MessageDelivered,
        conv,
        Some(2),
        Some(peer_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(7) });
    m.handle(receipt_event(
        8,
        EventType::MessageRead,
        conv,
        Some(1),
        Some(peer_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(8) });
    m.handle(receipt_event(
        9,
        EventType::MessageRead,
        conv,
        Some(3),
        Some(own_user()),
    ));
    m.handle(Input::BatchApplied { up_to: EventSeq(9) });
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
            })) == vec![Action::MarkReadFailed {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(5),
            }]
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

#[test]
fn late_permanent_read_error_does_not_fail_a_newer_sent_read() {
    let conv = chat(13);
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    m.handle(Input::Connected);
    m.handle(caught(0));
    for seq in [5, 6] {
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(seq),
            }) == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(seq),
            }]
        );
    }
    assert!(
        m.handle(Input::Frame(ServerFrame::ReadError {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
            payload: ErrorFrame::new(ErrorCode::Forbidden, "late"),
        }))
        .is_empty()
    );
    assert_eq!(
        m.receipt_state(conv).target_read_sequence,
        SequenceNumber(6)
    );
}

#[test]
fn read_rate_limit_rotates_from_rejected_chat_without_starvation() {
    // More pending chats (25) than the simulated server bucket allows (N = 7).
    let chat_count = 25u64;
    let bucket = 7usize;
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let chats: Vec<ConversationId> = (1..=chat_count).map(chat).collect();
    for (idx, &cid) in chats.iter().enumerate() {
        m.handle(Input::LocalRead {
            conversation_id: cid,
            last_read_sequence: SequenceNumber((idx + 1) as u64),
        });
    }
    m.handle(Input::Connected);

    let mut received: std::collections::HashMap<ConversationId, SequenceNumber> =
        std::collections::HashMap::new();
    let mut sent_per_wave: Vec<Vec<ConversationId>> = Vec::new();
    let mut actions = m.handle(caught(0));
    let mut pauses = 0usize;

    loop {
        let wave: Vec<(ConversationId, SequenceNumber)> = actions
            .iter()
            .filter_map(|a| match a {
                Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } => Some((*conversation_id, *last_read_sequence)),
                _ => None,
            })
            .collect();
        if wave.is_empty() {
            break;
        }
        sent_per_wave.push(wave.iter().map(|(c, _)| *c).collect());
        if wave.len() <= bucket {
            for (cid, seq) in wave {
                received.insert(cid, seq);
            }
            break;
        }
        // Server accepts the first `bucket` frames, rejects the next, drops the rest.
        for &(cid, seq) in &wave[..bucket] {
            received.insert(cid, seq);
        }
        let (rejected_cid, rejected_seq) = wave[bucket];
        let pause_actions = m.handle(Input::Frame(ServerFrame::ReadError {
            conversation_id: rejected_cid,
            last_read_sequence: rejected_seq,
            payload: ErrorFrame::rate_limited("slow down", 50),
        }));
        assert!(pause_actions == vec![Action::PauseSends { retry_after_ms: 50 }]);
        pauses += 1;
        assert!(
            pauses <= 10,
            "starved after {pauses} pauses: {sent_per_wave:?}"
        );
        actions = m.handle(Input::SendsResumed);
    }

    // All 25 reads arrived without waiting for confirmation events.
    assert_eq!(received.len(), chat_count as usize);
    for (idx, &cid) in chats.iter().enumerate() {
        assert_eq!(received.get(&cid), Some(&SequenceNumber((idx + 1) as u64)));
    }
    // Bounded pauses: ceil(25 / 7) - 1 = 3 pauses.
    assert_eq!(pauses, 3);
    // Wave 2 starts with chat 8 (the rejected one), never repeating chats 1..=7.
    assert_eq!(sent_per_wave[0].len(), 25);
    assert_eq!(sent_per_wave[1], chats[7..]);
    assert_eq!(sent_per_wave[2], chats[14..]);
    assert_eq!(sent_per_wave[3], chats[21..]);

    // An earlier chat updated while paused wraps around after the rejected suffix.
    m.handle(Input::LocalRead {
        conversation_id: chats[0],
        last_read_sequence: SequenceNumber(99),
    });
    m.handle(Input::LocalRead {
        conversation_id: chats[10],
        last_read_sequence: SequenceNumber(99),
    });
    // Reconnect starts a fresh socket: all unconfirmed reads repeat on the new connection.
    m.handle(Input::Disconnected);
    m.handle(Input::Connected);
    let after_reconnect: Vec<ConversationId> = m
        .handle(caught(0))
        .into_iter()
        .filter_map(|a| match a {
            Action::SendRead {
                conversation_id, ..
            } => Some(conversation_id),
            _ => None,
        })
        .collect();
    assert_eq!(after_reconnect, chats);

    // Reject chat 10, then while paused update chat 1: SendsResumed sends chat 10..25 then chat 1.
    let (rej_cid, rej_seq) = (chats[9], SequenceNumber(10));
    m.handle(Input::Frame(ServerFrame::ReadError {
        conversation_id: rej_cid,
        last_read_sequence: rej_seq,
        payload: ErrorFrame::rate_limited("slow down", 50),
    }));
    m.handle(Input::LocalRead {
        conversation_id: chats[0],
        last_read_sequence: SequenceNumber(100),
    });
    let rotated: Vec<ConversationId> = m
        .handle(Input::SendsResumed)
        .into_iter()
        .filter_map(|a| match a {
            Action::SendRead {
                conversation_id, ..
            } => Some(conversation_id),
            _ => None,
        })
        .collect();
    let mut expected_rotated = chats[9..].to_vec();
    expected_rotated.push(chats[0]);
    assert_eq!(rotated, expected_rotated);
}

#[test]
fn message_sends_keep_priority_and_pacing_alongside_rate_limited_reads() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let conv1 = chat(1);
    let conv2 = chat(2);
    let conv3 = chat(3);
    for (cid, seq) in [(conv1, 1), (conv2, 2), (conv3, 3)] {
        m.handle(Input::LocalRead {
            conversation_id: cid,
            last_read_sequence: SequenceNumber(seq),
        });
    }
    m.handle(send(1));
    m.handle(send(2));
    m.handle(Input::Connected);

    let live = m.handle(caught(0));
    // Message sends precede reads in go_live().
    assert!(matches!(
        live.as_slice(),
        [
            Action::SendMessage { client_message_id: m1, .. },
            Action::SendMessage { client_message_id: m2, .. },
            Action::SendRead { conversation_id: r1, .. },
            Action::SendRead { conversation_id: r2, .. },
            Action::SendRead { conversation_id: r3, .. },
        ] if *m1 == id(1) && *m2 == id(2) && *r1 == conv1 && *r2 == conv2 && *r3 == conv3
    ));

    // Message 1 is accepted, Message 2 hits SEC-020 rate_limited, and Read 2 hits SEC-022.
    assert!(matches!(
        m.handle(accepted(1, 1)).as_slice(),
        [Action::MarkConfirmed {
            client_message_id,
            ..
        }] if *client_message_id == id(1)
    ));
    let err_pause = m.handle(Input::Frame(ServerFrame::Error {
        client_message_id: Some(id(2)),
        payload: ErrorFrame::rate_limited("send limit", 200),
    }));
    assert!(
        err_pause
            == vec![Action::PauseSends {
                retry_after_ms: 200
            }]
    );
    let read_pause = m.handle(Input::Frame(ServerFrame::ReadError {
        conversation_id: conv2,
        last_read_sequence: SequenceNumber(2),
        payload: ErrorFrame::rate_limited("frame limit", 20),
    }));
    assert!(read_pause == vec![Action::PauseSends { retry_after_ms: 20 }]);

    // On SendsResumed: SendMessage(2) runs alone under pacing; reads wait until
    // queued messages finish so they cannot spend budget ahead of them.
    let resumed = m.handle(Input::SendsResumed);
    assert!(
        resumed
            == vec![Action::SendMessage {
                client_message_id: id(2),
                conversation_id: conversation(),
                body: "test body".into(),
            }]
    );
    assert_eq!(m.paced_send_in_flight().map(|(mid, _)| mid), Some(id(2)));
    assert!(m.is_pacing());

    // Once the last queued message is accepted, pacing ends and waiting reads go out
    // (SendRead(conv1) was admitted before conv2 and is not repeated).
    let finished = m.handle(accepted(2, 2));
    assert!(
        finished
            == vec![
                Action::MarkConfirmed {
                    client_message_id: id(2),
                    message_id: message(2),
                    sequence_number: SequenceNumber(2),
                },
                Action::SendRead {
                    conversation_id: conv2,
                    last_read_sequence: SequenceNumber(2),
                },
                Action::SendRead {
                    conversation_id: conv3,
                    last_read_sequence: SequenceNumber(3),
                },
            ]
    );
    assert!(!m.is_pacing());
}

#[test]
fn late_error_for_replaced_read_request_leaves_newer_intent_intact() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let conv = chat(42);
    m.handle(Input::Connected);
    m.handle(caught(0));

    let first = m.handle(Input::LocalRead {
        conversation_id: conv,
        last_read_sequence: SequenceNumber(5),
    });
    assert!(
        first
            == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(5),
            }]
    );
    let second = m.handle(Input::LocalRead {
        conversation_id: conv,
        last_read_sequence: SequenceNumber(10),
    });
    assert!(
        second
            == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(10),
            }]
    );

    // Late Forbidden for the superseded seq=5 must not fail or alter seq=10.
    assert!(
        m.handle(Input::Frame(ServerFrame::ReadError {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
            payload: ErrorFrame::new(ErrorCode::Forbidden, "stale"),
        }))
        .is_empty()
    );
    assert_eq!(
        m.receipt_state(conv).target_read_sequence,
        SequenceNumber(10)
    );
    m.handle(Input::Disconnected);
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(0))
            == vec![Action::SendRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(10),
            }]
    );
}

#[test]
fn replaced_rejected_read_uncorrelated_rate_limit_delivers_all_reads_within_bound() {
    // Reviewer's sequence repeated on every burst with more chats (25) than bucket (7):
    // A1 is rejected, A2 replaces A1 for the same chat before the error arrives, so the
    // rate_limited error is uncorrelated (or carries A1's superseded sequence).
    for uncorrelated_error in [true, false] {
        let chat_count = 25usize;
        let bucket = 7usize;
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        let chats: Vec<ConversationId> = (1..=chat_count as u64).map(chat).collect();
        let mut expected: std::collections::HashMap<ConversationId, SequenceNumber> =
            std::collections::HashMap::new();
        for (idx, &cid) in chats.iter().enumerate() {
            let seq = SequenceNumber((idx + 1) as u64);
            expected.insert(cid, seq);
            m.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: seq,
            });
        }
        m.handle(Input::Connected);

        let mut received: std::collections::HashMap<ConversationId, SequenceNumber> =
            std::collections::HashMap::new();
        let mut actions = m.handle(caught(0));
        let mut pauses = 0usize;

        loop {
            let wave: Vec<(ConversationId, SequenceNumber)> = actions
                .iter()
                .filter_map(|a| match a {
                    Action::SendRead {
                        conversation_id,
                        last_read_sequence,
                    } => Some((*conversation_id, *last_read_sequence)),
                    _ => None,
                })
                .collect();
            if wave.is_empty() {
                break;
            }
            if wave.len() <= bucket {
                for (cid, seq) in wave {
                    let entry = received.entry(cid).or_insert(SequenceNumber(0));
                    *entry = (*entry).max(seq);
                }
                if received == expected {
                    break;
                }
            } else {
                // Server admits the first `bucket` reads, rejects wave[bucket] (A1), drops the rest.
                for &(cid, seq) in &wave[..bucket] {
                    let entry = received.entry(cid).or_insert(SequenceNumber(0));
                    *entry = (*entry).max(seq);
                }
                if received == expected {
                    break;
                }
                let (rejected_cid, rejected_seq) = wave[bucket];
                // Before A1's error arrives, LocalRead replaces A1 with A2 (dropped by server too).
                let a2_seq = SequenceNumber(rejected_seq.0 + 100);
                expected.insert(rejected_cid, a2_seq);
                let a2_actions = m.handle(Input::LocalRead {
                    conversation_id: rejected_cid,
                    last_read_sequence: a2_seq,
                });
                assert!(
                    a2_actions
                        == vec![Action::SendRead {
                            conversation_id: rejected_cid,
                            last_read_sequence: a2_seq,
                        }]
                );

                let error_frame = if uncorrelated_error {
                    ServerFrame::Error {
                        client_message_id: None,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                } else {
                    ServerFrame::ReadError {
                        conversation_id: rejected_cid,
                        last_read_sequence: rejected_seq,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                };
                let pause_actions = m.handle(Input::Frame(error_frame));
                assert!(pause_actions == vec![Action::PauseSends { retry_after_ms: 50 }]);
                // Late error must never alter A2's newer intent.
                assert_eq!(m.receipt_state(rejected_cid).target_read_sequence, a2_seq);

                pauses += 1;
                assert!(
                    pauses <= chat_count,
                    "starved after {pauses} pauses (uncorrelated={uncorrelated_error})"
                );
                actions = m.handle(Input::SendsResumed);
            }
        }

        assert_eq!(received, expected);
        assert!(pauses <= chat_count);
    }

    // Pending MessageSend keeps priority and PRO-018 pacing on uncorrelated read rate limits.
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let c1 = chat(1);
    let c2 = chat(2);
    m.handle(Input::LocalRead {
        conversation_id: c1,
        last_read_sequence: SequenceNumber(1),
    });
    m.handle(Input::LocalRead {
        conversation_id: c2,
        last_read_sequence: SequenceNumber(2),
    });
    m.handle(send(1));
    m.handle(Input::Connected);
    let live = m.handle(caught(0));
    assert!(matches!(
        live.as_slice(),
        [
            Action::SendMessage { client_message_id: mid, .. },
            Action::SendRead { conversation_id: r1, .. },
            Action::SendRead { conversation_id: r2, .. },
        ] if *mid == id(1) && *r1 == c1 && *r2 == c2
    ));
    // Replace c1 before uncorrelated rate_limited arrives.
    m.handle(Input::LocalRead {
        conversation_id: c1,
        last_read_sequence: SequenceNumber(10),
    });
    assert!(
        m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: None,
            payload: ErrorFrame::rate_limited("frame limit", 50),
        })) == vec![Action::PauseSends { retry_after_ms: 50 }]
    );
    let resumed = m.handle(Input::SendsResumed);
    assert!(
        resumed
            == vec![Action::SendMessage {
                client_message_id: id(1),
                conversation_id: conversation(),
                body: "test body".into(),
            }]
    );
    assert_eq!(m.paced_send_in_flight().map(|(mid, _)| mid), Some(id(1)));
    let finished = m.handle(accepted(1, 1));
    assert!(
        finished
            == vec![
                Action::MarkConfirmed {
                    client_message_id: id(1),
                    message_id: message(1),
                    sequence_number: SequenceNumber(1),
                },
                Action::SendRead {
                    conversation_id: c2,
                    last_read_sequence: SequenceNumber(2),
                },
                Action::SendRead {
                    conversation_id: c1,
                    last_read_sequence: SequenceNumber(10),
                },
            ]
    );
}

#[test]
fn paced_queued_messages_all_accepted_before_any_read_is_sent_then_all_reads_arrive() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let chats: Vec<ConversationId> = (1..=10).map(chat).collect();
    for (idx, &cid) in chats.iter().enumerate() {
        m.handle(Input::LocalRead {
            conversation_id: cid,
            last_read_sequence: SequenceNumber((idx + 1) as u64),
        });
    }
    for n in 1..=5 {
        m.handle(send(n));
    }
    m.handle(Input::Connected);

    let bucket = 2usize;
    let refill = 2usize;
    let mut accepted_msgs = std::collections::BTreeSet::new();
    let mut received_reads: std::collections::HashMap<ConversationId, SequenceNumber> =
        std::collections::HashMap::new();
    let mut saw_rate_limit = false;
    let mut reads_sent_after_rate_limit = 0usize;

    let mut actions = m.handle(caught(0));
    let mut tokens = bucket;

    for step in 0..40 {
        assert!(step < 39, "did not finish within bound");
        let msgs: Vec<ClientMessageId> = actions
            .iter()
            .filter_map(|a| match a {
                Action::SendMessage {
                    client_message_id, ..
                } => Some(*client_message_id),
                _ => None,
            })
            .collect();
        let reads: Vec<(ConversationId, SequenceNumber)> = actions
            .iter()
            .filter_map(|a| match a {
                Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } => Some((*conversation_id, *last_read_sequence)),
                _ => None,
            })
            .collect();
        if saw_rate_limit {
            if accepted_msgs.len() < 5 {
                assert!(
                    reads.is_empty(),
                    "reads emitted while messages still queued: {reads:?}"
                );
            } else {
                reads_sent_after_rate_limit += reads.len();
            }
        }
        if msgs.is_empty() && reads.is_empty() {
            break;
        }

        // Collect all emitted frames in wire order.
        enum Frame {
            Msg(ClientMessageId),
            Read(ConversationId, SequenceNumber),
        }
        let frames: Vec<Frame> = actions
            .iter()
            .filter_map(|a| match a {
                Action::SendMessage {
                    client_message_id, ..
                } => Some(Frame::Msg(*client_message_id)),
                Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } => Some(Frame::Read(*conversation_id, *last_read_sequence)),
                _ => None,
            })
            .collect();

        if frames.len() <= tokens {
            tokens -= frames.len();
            let mut next_actions = Vec::new();
            for frame in frames {
                match frame {
                    Frame::Msg(cid) => {
                        let n = (1..=5).find(|n| id(*n) == cid).unwrap();
                        accepted_msgs.insert(n);
                        next_actions.extend(m.handle(accepted(n, n)));
                    }
                    Frame::Read(conv, seq) => {
                        received_reads.insert(conv, seq);
                    }
                }
            }
            if next_actions
                .iter()
                .any(|a| matches!(a, Action::SendMessage { .. } | Action::SendRead { .. }))
            {
                actions = next_actions;
                continue;
            }
            break;
        }

        // Admit `tokens` frames, rate-limit frame[tokens], drop the rest.
        let mut next_actions = Vec::new();
        for frame in &frames[..tokens] {
            match frame {
                Frame::Msg(cid) => {
                    let n = (1..=5).find(|n| id(*n) == *cid).unwrap();
                    accepted_msgs.insert(n);
                    next_actions.extend(m.handle(accepted(n, n)));
                }
                Frame::Read(conv, seq) => {
                    received_reads.insert(*conv, *seq);
                }
            }
        }
        // In unpaced initial burst, accepted() emits only MarkConfirmed.
        assert!(
            !next_actions
                .iter()
                .any(|a| matches!(a, Action::SendMessage { .. } | Action::SendRead { .. }))
        );
        saw_rate_limit = true;
        let pause = match frames[tokens] {
            Frame::Msg(cid) => m.handle(Input::Frame(ServerFrame::Error {
                client_message_id: Some(cid),
                payload: ErrorFrame::rate_limited("send limit", 50),
            })),
            Frame::Read(conv, seq) => m.handle(Input::Frame(ServerFrame::ReadError {
                conversation_id: conv,
                last_read_sequence: seq,
                payload: ErrorFrame::rate_limited("frame limit", 50),
            })),
        };
        assert!(pause == vec![Action::PauseSends { retry_after_ms: 50 }]);
        tokens = refill.min(bucket);
        actions = m.handle(Input::SendsResumed);
    }

    assert_eq!(accepted_msgs.len(), 5);
    assert!(reads_sent_after_rate_limit >= 10);
    assert_eq!(received_reads.len(), 10);
    for (idx, &cid) in chats.iter().enumerate() {
        assert_eq!(
            received_reads.get(&cid),
            Some(&SequenceNumber((idx + 1) as u64))
        );
    }
    assert!(!m.is_pacing());
}

#[test]
fn reads_start_when_last_paced_message_fails_permanently_or_empties_on_reconnect() {
    let c1 = chat(1);
    let c2 = chat(2);
    let c3 = chat(3);

    // 1. Multi-message paced queue: first accepted, last fails permanently -> reads go out.
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::InvalidFrame,
        ErrorCode::IdempotencyConflict,
    ] {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        for (cid, seq) in [(c1, 1), (c2, 2), (c3, 3)] {
            m.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: SequenceNumber(seq),
            });
        }
        m.handle(send(1));
        m.handle(send(2));
        m.handle(Input::Connected);
        m.handle(caught(0));
        m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload: ErrorFrame::rate_limited("limit", 50),
        }));
        assert!(
            m.handle(Input::SendsResumed)
                == vec![Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                }]
        );
        assert!(
            m.handle(accepted(1, 1))
                == vec![
                    Action::MarkConfirmed {
                        client_message_id: id(1),
                        message_id: message(1),
                        sequence_number: SequenceNumber(1),
                    },
                    Action::SendMessage {
                        client_message_id: id(2),
                        conversation_id: conversation(),
                        body: "test body".into(),
                    },
                ]
        );
        let failed = m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(2)),
            payload: ErrorFrame::new(code, "permanent"),
        }));
        assert!(
            failed
                == vec![
                    Action::MarkFailed {
                        client_message_id: id(2),
                        code,
                    },
                    Action::SendRead {
                        conversation_id: c1,
                        last_read_sequence: SequenceNumber(1),
                    },
                    Action::SendRead {
                        conversation_id: c2,
                        last_read_sequence: SequenceNumber(2),
                    },
                    Action::SendRead {
                        conversation_id: c3,
                        last_read_sequence: SequenceNumber(3),
                    },
                ]
        );
        assert!(!m.is_pacing());
    }

    // 2. Last paced message confirmed via live MessageNew echo (BatchApplied): reads go out.
    {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(5),
        });
        m.handle(send(1));
        m.handle(Input::Connected);
        m.handle(caught(0));
        m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload: ErrorFrame::rate_limited("limit", 50),
        }));
        assert!(
            m.handle(Input::SendsResumed)
                == vec![Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                }]
        );
        assert!(matches!(
            m.handle(Input::Frame(ServerFrame::Event {
                event: event(1),
                own_client_message_id: Some(id(1)),
            }))
            .as_slice(),
            [Action::ApplyBatch { .. }]
        ));
        let applied = m.handle(Input::BatchApplied { up_to: EventSeq(1) });
        assert!(
            applied
                == vec![
                    Action::MarkConfirmed {
                        client_message_id: id(1),
                        message_id: message(1),
                        sequence_number: SequenceNumber(1),
                    },
                    Action::SendRead {
                        conversation_id: c1,
                        last_read_sequence: SequenceNumber(5),
                    },
                    Action::SendAck {
                        cursor: EventSeq(1)
                    },
                ]
        );
        assert!(!m.is_pacing());
    }

    // 3. PacedSendTimedOut -> reconnect: queued send blocks reads until resolved either by
    // (a) resend + acceptance after empty catch-up, or (b) own MessageNew during catch-up.
    let setup_timed_out_paced_send = || {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        for (cid, seq) in [(c1, 1), (c2, 2), (c3, 3)] {
            m.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: SequenceNumber(seq),
            });
        }
        m.handle(send(1));
        assert!(m.handle(Input::Connected) == hello(0));
        let live = m.handle(caught(0));
        assert!(matches!(
            live.as_slice(),
            [
                Action::SendMessage { client_message_id: mid, .. },
                Action::SendRead { conversation_id: r1, .. },
                Action::SendRead { conversation_id: r2, .. },
                Action::SendRead { conversation_id: r3, .. },
            ] if *mid == id(1) && *r1 == c1 && *r2 == c2 && *r3 == c3
        ));
        assert!(
            m.handle(Input::Frame(ServerFrame::Error {
                client_message_id: Some(id(1)),
                payload: ErrorFrame::rate_limited("limit", 50),
            })) == vec![Action::PauseSends { retry_after_ms: 50 }]
        );
        assert!(m.is_pacing());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: c1,
                last_read_sequence: SequenceNumber(5),
            })
            .is_empty()
        );
        assert!(
            m.handle(Input::SendsResumed)
                == vec![Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                }]
        );
        assert_eq!(m.paced_send_in_flight().map(|(mid, _)| mid), Some(id(1)));
        // Newer and regressive LocalReads wait while the paced send is in flight.
        for (cid, seq) in [(c1, 4), (c1, 8), (c2, 9)] {
            assert!(
                m.handle(Input::LocalRead {
                    conversation_id: cid,
                    last_read_sequence: SequenceNumber(seq),
                })
                .is_empty()
            );
        }
        assert!(
            m.handle(Input::PacedSendTimedOut {
                client_message_id: id(1),
            }) == vec![Action::Reconnect {
                retry_after_ms: None,
            }]
        );
        assert!(m.paced_send_in_flight().is_none());
        assert!(m.is_pacing());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: c3,
                last_read_sequence: SequenceNumber(6),
            })
            .is_empty()
        );
        assert!(m.handle(Input::Connected) == hello(0));
        m
    };

    // 3a. Empty catch-up resends the queued message with no read before it; acceptance ends pacing.
    {
        let mut m = setup_timed_out_paced_send();
        assert!(
            m.handle(caught(0))
                == vec![Action::SendMessage {
                    client_message_id: id(1),
                    conversation_id: conversation(),
                    body: "test body".into(),
                }]
        );
        assert!(m.is_pacing());
        assert_eq!(m.paced_send_in_flight().map(|(mid, _)| mid), Some(id(1)));
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: c2,
                last_read_sequence: SequenceNumber(11),
            })
            .is_empty()
        );
        assert!(
            m.handle(accepted(1, 1))
                == vec![
                    Action::MarkConfirmed {
                        client_message_id: id(1),
                        message_id: message(1),
                        sequence_number: SequenceNumber(1),
                    },
                    Action::SendRead {
                        conversation_id: c1,
                        last_read_sequence: SequenceNumber(8),
                    },
                    Action::SendRead {
                        conversation_id: c2,
                        last_read_sequence: SequenceNumber(11),
                    },
                    Action::SendRead {
                        conversation_id: c3,
                        last_read_sequence: SequenceNumber(6),
                    },
                ]
        );
        assert!(!m.is_pacing());
        assert!(m.handle(caught(0)).is_empty());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: c1,
                last_read_sequence: SequenceNumber(8),
            })
            .is_empty()
        );
    }

    // 3b. Own MessageNew during catch-up confirms the message without resending; reads go out once.
    {
        let mut m = setup_timed_out_paced_send();
        assert!(
            m.handle(Input::Frame(ServerFrame::Event {
                event: event(1),
                own_client_message_id: Some(id(1)),
            }))
            .is_empty()
        );
        assert!(matches!(
            m.handle(caught(1)).as_slice(),
            [Action::ApplyBatch {
                new_cursor: EventSeq(1),
                ..
            }]
        ));
        assert!(m.is_pacing());
        assert!(
            m.handle(Input::BatchApplied { up_to: EventSeq(1) })
                == vec![
                    Action::MarkConfirmed {
                        client_message_id: id(1),
                        message_id: message(1),
                        sequence_number: SequenceNumber(1),
                    },
                    Action::SendAck {
                        cursor: EventSeq(1),
                    },
                    Action::SendRead {
                        conversation_id: c1,
                        last_read_sequence: SequenceNumber(8),
                    },
                    Action::SendRead {
                        conversation_id: c2,
                        last_read_sequence: SequenceNumber(9),
                    },
                    Action::SendRead {
                        conversation_id: c3,
                        last_read_sequence: SequenceNumber(6),
                    },
                ]
        );
        assert!(!m.is_pacing());
        assert!(m.handle(caught(1)).is_empty());
        assert!(
            m.handle(Input::LocalRead {
                conversation_id: c2,
                last_read_sequence: SequenceNumber(9),
            })
            .is_empty()
        );
    }

    // 4. PaceSends on a machine with no pending messages: reads go out immediately and pacing ends.
    {
        let mut m = SyncMachine::for_user(EventSeq(0), own_user());
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(4),
        });
        m.handle(Input::PaceSends);
        m.handle(Input::Connected);
        let live = m.handle(caught(0));
        assert!(
            live == vec![Action::SendRead {
                conversation_id: c1,
                last_read_sequence: SequenceNumber(4),
            }]
        );
        assert!(!m.is_pacing());
    }
}

#[test]
fn new_local_read_during_pacing_waits_and_sends_newest_value_once() {
    let mut m = SyncMachine::for_user(EventSeq(0), own_user());
    let c1 = chat(1);
    let c2 = chat(2);
    m.handle(send(1));
    m.handle(send(2));
    m.handle(Input::Connected);
    m.handle(caught(0));
    assert!(
        m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload: ErrorFrame::rate_limited("limit", 50),
        })) == vec![Action::PauseSends { retry_after_ms: 50 }]
    );

    // Paused: LocalRead waits.
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(3),
        })
        .is_empty()
    );

    // Resumed with message 1 in flight: LocalRead still waits and keeps newest target.
    assert!(
        m.handle(Input::SendsResumed)
            == vec![Action::SendMessage {
                client_message_id: id(1),
                conversation_id: conversation(),
                body: "test body".into(),
            }]
    );
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(5),
        })
        .is_empty()
    );
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(9),
        })
        .is_empty()
    );
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c2,
            last_read_sequence: SequenceNumber(4),
        })
        .is_empty()
    );

    // Message 1 accepted -> message 2 paced in flight; reads still wait.
    assert!(
        m.handle(accepted(1, 1))
            == vec![
                Action::MarkConfirmed {
                    client_message_id: id(1),
                    message_id: message(1),
                    sequence_number: SequenceNumber(1),
                },
                Action::SendMessage {
                    client_message_id: id(2),
                    conversation_id: conversation(),
                    body: "test body".into(),
                },
            ]
    );
    // Regressive then newer LocalRead while message 2 is in flight.
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(7),
        })
        .is_empty()
    );
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: c1,
            last_read_sequence: SequenceNumber(12),
        })
        .is_empty()
    );
    assert_eq!(m.receipt_state(c1).target_read_sequence, SequenceNumber(12));

    // Message 2 accepted -> pacing ends and each chat sends once with its newest value.
    let finished = m.handle(accepted(2, 2));
    assert!(
        finished
            == vec![
                Action::MarkConfirmed {
                    client_message_id: id(2),
                    message_id: message(2),
                    sequence_number: SequenceNumber(2),
                },
                Action::SendRead {
                    conversation_id: c1,
                    last_read_sequence: SequenceNumber(12),
                },
                Action::SendRead {
                    conversation_id: c2,
                    last_read_sequence: SequenceNumber(4),
                },
            ]
    );
    assert!(!m.is_pacing());
}

/// ADR-053 §2, CE-033: a snapshot can report less than the machine saw before the reset,
/// because the server lost data. The committed positions win over the older maxima.
#[test]
fn snapshot_replaces_receipt_maxima_and_resends_a_read_the_server_lost() {
    let known = |delivered, peer_read, synced| Input::ConversationKnown {
        conversation_id: chat(1),
        peer_user_id: peer_user(),
        peer_delivered_sequence: SequenceNumber(delivered),
        peer_read_sequence: SequenceNumber(peer_read),
        synced_read_sequence: SequenceNumber(synced),
    };
    let mut m = SyncMachine::for_user(EventSeq(5), own_user());
    m.handle(known(12, 11, 9));
    m.handle(Input::Connected);
    m.handle(caught(5));
    m.handle(Input::Frame(ServerFrame::SyncResetRequired));

    assert!(m.handle(Input::SnapshotApplied { head: EventSeq(3) }) == hello(3));
    assert!(m.receipt_state(chat(1)) == ReceiptState::default());
    assert!(m.handle(known(7, 6, 4)).is_empty());
    assert!(
        m.handle(Input::LocalRead {
            conversation_id: chat(1),
            last_read_sequence: SequenceNumber(9),
        })
        .is_empty(),
        "no read before the catch-up after the snapshot"
    );
    assert!(
        m.handle(caught(3))
            == vec![
                Action::SendAck {
                    cursor: EventSeq(3)
                },
                Action::SendRead {
                    conversation_id: chat(1),
                    last_read_sequence: SequenceNumber(9),
                },
            ]
    );
    let state = m.receipt_state(chat(1));
    assert_eq!(state.peer_delivered_sequence, SequenceNumber(7));
    assert_eq!(state.peer_read_sequence, SequenceNumber(6));
    assert_eq!(state.synced_read_sequence, SequenceNumber(4));
}
