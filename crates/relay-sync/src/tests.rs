#![allow(clippy::unwrap_used, clippy::expect_used)]
#[path = "properties.rs"]
mod properties;
use super::*;
use relay_protocol::{EventType, MessageAccepted, SyncCaughtUp};

fn id(n: u64) -> ClientMessageId {
    format!("00000000-0000-7000-8000-{n:012}").parse().unwrap()
}
fn conversation() -> ConversationId {
    id(1).to_string().parse().unwrap()
}
fn message(n: u64) -> MessageId {
    id(n).to_string().parse().unwrap()
}
fn event(n: u64) -> Event {
    Event {
        event_seq: EventSeq(n),
        event_type: EventType::MessageNew,
        conversation_id: conversation(),
        message_id: Some(message(n)),
        sequence_number: Some(SequenceNumber(n)),
        actor_id: None,
    }
}
fn frame(n: u64) -> Input {
    Input::Frame(ServerFrame::Event {
        event: event(n),
        own_client_message_id: None,
    })
}
fn caught(n: u64) -> Input {
    Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
        head: EventSeq(n),
    }))
}
fn send(n: u64) -> Input {
    Input::LocalSend {
        client_message_id: id(n),
        conversation_id: conversation(),
        body: "test body".into(),
    }
}
fn hello(n: u64) -> Vec<Action> {
    vec![Action::SendHello {
        cursor: EventSeq(n),
    }]
}

#[test]
fn handshake_and_atomic_commit_before_ack_and_pending_resend() {
    let mut m = SyncMachine::new(EventSeq(0));
    assert!(m.handle(send(8)).is_empty());
    assert!(m.handle(send(7)).is_empty());
    assert!(m.handle(Input::Connected) == hello(0));
    assert!(m.handle(frame(1)).is_empty());
    assert!(
        m.handle(caught(1))
            == vec![Action::ApplyBatch {
                events: vec![event(1)],
                new_cursor: EventSeq(1)
            }]
    );
    assert_eq!(m.cursor(), EventSeq(0));
    let a = m.handle(Input::BatchApplied { up_to: EventSeq(1) });
    assert!(
        a == vec![
            Action::SendAck {
                cursor: EventSeq(1)
            },
            Action::SendMessage {
                client_message_id: id(8),
                conversation_id: conversation(),
                body: "test body".into()
            },
            Action::SendMessage {
                client_message_id: id(7),
                conversation_id: conversation(),
                body: "test body".into()
            }
        ]
    );
    assert_eq!(m.cursor(), EventSeq(1));
}

#[test]
fn gap_duplicate_and_wrong_head_discard_buffer_and_reconnect_from_durable_cursor() {
    for bad in [1, 3] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(Input::Connected);
        m.handle(frame(1));
        assert!(
            m.handle(frame(bad))
                == vec![Action::Reconnect {
                    retry_after_ms: None
                }]
        );
        assert!(m.handle(Input::Connected) == hello(0));
        assert_eq!(m.cursor(), EventSeq(0));
    }
    let mut m = SyncMachine::new(EventSeq(4));
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(5))
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert!(m.handle(Input::Connected) == hello(4));
}

#[test]
fn page_boundary_and_live_events_apply_without_waiting_for_another_caught_up() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(Input::Connected);
    for n in 1..relay_protocol::limits::SYNC_PAGE_SIZE as u64 {
        assert!(m.handle(frame(n)).is_empty());
    }
    let n = relay_protocol::limits::SYNC_PAGE_SIZE as u64;
    assert!(
        matches!(m.handle(frame(n)).as_slice(), [Action::ApplyBatch { new_cursor, events }] if *new_cursor == EventSeq(n) && events.len() == n as usize)
    );
    assert!(
        m.handle(Input::BatchApplied {
            up_to: EventSeq(n - 1)
        })
        .is_empty()
    );
    assert_eq!(m.cursor(), EventSeq(0));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(n) })
            == vec![Action::SendAck {
                cursor: EventSeq(n)
            }]
    );
    assert!(m.handle(caught(n)).is_empty());
    assert!(
        m.handle(frame(n + 1))
            == vec![Action::ApplyBatch {
                events: vec![event(n + 1)],
                new_cursor: EventSeq(n + 1)
            }]
    );
}

#[test]
fn disconnect_during_apply_waits_for_completion_before_new_handshake() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(Input::Connected);
    m.handle(frame(1));
    m.handle(caught(1));
    assert!(
        m.handle(Input::Disconnected)
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert!(m.handle(Input::Connected).is_empty());
    assert!(m.handle(Input::BatchApplied { up_to: EventSeq(1) }) == hello(1));
    assert!(m.handle(caught(1)).is_empty());
    assert!(m.handle(send(2)).len() == 1);
}

#[test]
fn failed_transaction_replays_without_advancing_or_confirming() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(1));
    m.handle(Input::Connected);
    m.handle(Input::Frame(ServerFrame::Event {
        event: event(1),
        own_client_message_id: Some(id(1)),
    }));
    m.handle(caught(1));
    assert!(
        m.handle(Input::BatchFailed)
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert_eq!(m.cursor(), EventSeq(0));
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(1) })
            .is_empty()
    );
    assert!(m.handle(Input::Connected) == hello(0));
}

fn accepted(n: u64, seq: u64) -> Input {
    Input::Frame(ServerFrame::MessageAccepted {
        client_message_id: id(n),
        payload: MessageAccepted {
            message_id: message(seq),
            conversation_id: conversation(),
            sequence_number: SequenceNumber(seq),
            created_at: "2026-12-09T00:00:00Z".into(),
        },
    })
}

#[test]
fn acceptance_and_own_echo_confirm_exactly_once_in_either_order() {
    for echo_first in [false, true] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(send(9));
        m.handle(Input::Connected);
        m.handle(caught(0));
        let echo = Input::Frame(ServerFrame::Event {
            event: event(1),
            own_client_message_id: Some(id(9)),
        });
        let mut effects = Vec::new();
        if !echo_first {
            effects.extend(m.handle(accepted(9, 1)));
        }
        effects.extend(m.handle(echo));
        effects.extend(m.handle(Input::BatchApplied { up_to: EventSeq(1) }));
        effects.extend(m.handle(accepted(9, 1)));
        effects.extend(m.handle(accepted(9, 1)));
        assert_eq!(effects.iter().filter(|a| matches!(a, Action::MarkConfirmed { client_message_id, message_id, sequence_number }
            if *client_message_id == id(9) && *message_id == message(1) && *sequence_number == SequenceNumber(1))).count(), 1);
        assert!(m.handle(send(9)).is_empty());
        m.handle(Input::Disconnected);
        m.handle(Input::Connected);
        // PR5 (BE-023, ADR-053): empty catch-up at cursor > 0 re-acknowledges once.
        assert!(
            m.handle(caught(1))
                == vec![Action::SendAck {
                    cursor: EventSeq(1)
                }]
        );
    }
}

#[path = "receipt_tests.rs"]
mod receipt_tests;
#[path = "send_tests.rs"]
mod send_tests;

#[test]
fn sync_snapshot_reset_waits_for_storage_and_preserves_pending_sends() {
    for applying in [false, true] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(send(9));
        m.handle(Input::Connected);
        if applying {
            m.handle(frame(1));
            m.handle(caught(1));
        }
        let actions = m.handle(Input::Frame(ServerFrame::SyncResetRequired));
        if applying {
            assert!(actions.is_empty());
            assert!(
                m.handle(Input::BatchApplied { up_to: EventSeq(1) }) == vec![Action::ResetSnapshot]
            );
        } else {
            assert!(actions == vec![Action::ResetSnapshot]);
        }
        assert!(m.handle(frame(2)).is_empty());
        assert!(m.handle(caught(2)).is_empty());
        assert!(m.handle(send(10)).is_empty());
        assert_eq!(m.pending.len(), 2);
    }
}

#[test]
fn failed_batch_during_reset_allows_snapshot_to_proceed() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(Input::Connected);
    m.handle(frame(1));
    m.handle(caught(1));
    m.handle(Input::Frame(ServerFrame::SyncResetRequired));
    assert!(m.handle(Input::BatchFailed) == vec![Action::ResetSnapshot]);
    assert_eq!(m.cursor(), EventSeq(0));
}

#[test]
fn sync_snapshot_reset_completion_drops_frames_and_handles_disconnect() {
    for disconnected in [false, true] {
        let mut m = SyncMachine::new(EventSeq(4));
        assert!(
            m.handle(Input::SnapshotApplied { head: EventSeq(9) })
                .is_empty()
        );
        assert_eq!(m.cursor(), EventSeq(4));
        assert!(m.handle(Input::Connected) == hello(4));
        assert!(m.handle(frame(5)).is_empty());
        assert!(
            m.handle(Input::Frame(ServerFrame::SyncResetRequired)) == vec![Action::ResetSnapshot]
        );
        assert!(m.handle(frame(5)).is_empty());
        assert!(m.handle(caught(5)).is_empty());
        assert!(
            m.handle(Input::Frame(ServerFrame::SyncResetRequired))
                .is_empty()
        );
        assert!(m.handle(Input::Connected).is_empty());
        assert_eq!(m.cursor(), EventSeq(4));
        if disconnected {
            m.handle(Input::Disconnected);
        }
        let actions = m.handle(Input::SnapshotApplied { head: EventSeq(9) });
        assert_eq!(m.cursor(), EventSeq(9));
        if disconnected {
            assert!(actions.is_empty());
            assert!(m.handle(Input::Connected) == hello(9));
        } else {
            assert!(actions == hello(9));
        }
        assert!(
            m.handle(Input::SnapshotApplied { head: EventSeq(1) })
                .is_empty()
        );
        assert_eq!(m.cursor(), EventSeq(9));
        // PR5 (BE-023, ADR-053): empty catch-up after snapshot re-acknowledges head > 0.
        assert!(
            m.handle(caught(9))
                == vec![Action::SendAck {
                    cursor: EventSeq(9)
                }]
        );
        assert!(matches!(
            m.handle(frame(10)).as_slice(),
            [Action::ApplyBatch {
                new_cursor: EventSeq(10),
                ..
            }]
        ));
    }
}

#[test]
fn sync_snapshot_reset_rejects_completion_until_batch_finishes() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(Input::Connected);
    m.handle(frame(1));
    m.handle(caught(1));
    assert!(
        m.handle(Input::Frame(ServerFrame::SyncResetRequired))
            .is_empty()
    );
    assert!(
        m.handle(Input::SnapshotApplied { head: EventSeq(9) })
            .is_empty()
    );
    assert_eq!(m.cursor(), EventSeq(0));
    assert!(m.handle(frame(2)).is_empty());
    assert!(m.handle(caught(2)).is_empty());
    assert!(m.handle(Input::BatchApplied { up_to: EventSeq(1) }) == vec![Action::ResetSnapshot]);
    assert!(m.handle(Input::SnapshotApplied { head: EventSeq(9) }) == hello(9));
    assert_eq!(m.cursor(), EventSeq(9));
}

#[test]
fn contact_changed_in_mixed_batch_waits_for_commit_before_ack() {
    let mut machine = SyncMachine::new(EventSeq(0));
    machine.handle(Input::Connected);
    let mut contact = event(2);
    contact.event_type = EventType::ContactChanged;
    contact.message_id = None;
    contact.sequence_number = None;
    assert!(machine.handle(frame(1)).is_empty());
    assert!(
        machine
            .handle(Input::Frame(ServerFrame::Event {
                event: contact.clone(),
                own_client_message_id: None,
            }))
            .is_empty()
    );
    assert!(machine.handle(frame(3)).is_empty());
    assert!(
        machine.handle(caught(3))
            == vec![Action::ApplyBatch {
                events: vec![event(1), contact.clone(), event(3)],
                new_cursor: EventSeq(3),
            }]
    );
    assert_eq!(machine.cursor(), EventSeq(0));
    assert!(
        machine.handle(Input::BatchFailed)
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert_eq!(machine.cursor(), EventSeq(0));
    assert!(machine.handle(Input::Connected) == hello(0));
    assert!(machine.handle(frame(1)).is_empty());
    assert!(
        machine
            .handle(Input::Frame(ServerFrame::Event {
                event: contact.clone(),
                own_client_message_id: None,
            }))
            .is_empty()
    );
    assert!(machine.handle(frame(3)).is_empty());
    assert!(
        machine.handle(caught(3))
            == vec![Action::ApplyBatch {
                events: vec![event(1), contact, event(3)],
                new_cursor: EventSeq(3),
            }]
    );
    assert_eq!(machine.cursor(), EventSeq(0));
    assert!(
        machine.handle(Input::BatchApplied { up_to: EventSeq(3) })
            == vec![Action::SendAck {
                cursor: EventSeq(3)
            }]
    );
}
