use super::*;

#[test]
fn duplicate_local_send_keeps_original_payload_and_order() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(1));
    m.handle(Input::LocalSend {
        client_message_id: id(1),
        conversation_id: conversation(),
        body: "changed".into(),
    });
    m.handle(Input::Connected);
    assert!(
        m.handle(caught(0))
            == vec![Action::SendMessage {
                client_message_id: id(1),
                conversation_id: conversation(),
                body: "test body".into()
            }]
    );
    assert!(m.handle(caught(0)).is_empty());
}

#[test]
fn errors_use_catalog_and_keep_retryable_sends_for_resync() {
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::InvalidFrame,
        ErrorCode::IdempotencyConflict,
        ErrorCode::RateLimited,
        ErrorCode::Internal,
        ErrorCode::Unavailable,
    ] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(send(1));
        m.handle(Input::Connected);
        m.handle(caught(0));
        let mut payload = ErrorFrame::new(code, "ignored text");
        payload.retryable = !code.retryable(); // Never trust the peer's redundant flag.
        payload.retry_after_ms = Some(900);
        let a = m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload,
        }));
        if code == ErrorCode::RateLimited {
            // PRO-018: wait out retry_after_ms on the open socket; the send stays queued.
            assert!(
                a == vec![Action::PauseSends {
                    retry_after_ms: 900
                }]
            );
            assert!(m.handle(send(1)).is_empty());
            assert!(matches!(
                m.handle(Input::SendsResumed).as_slice(),
                [Action::SendMessage { client_message_id, .. }] if *client_message_id == id(1)
            ));
        } else if code.retryable() {
            assert!(
                a == vec![Action::Reconnect {
                    retry_after_ms: None
                }]
            );
            m.handle(Input::Connected);
            assert!(matches!(
                m.handle(caught(0)).as_slice(),
                [Action::SendMessage { .. }]
            ));
        } else {
            assert!(
                a == vec![Action::MarkFailed {
                    client_message_id: id(1),
                    code
                }]
            );
            assert!(m.handle(accepted(1, 1)).is_empty());
        }
    }
}

#[test]
fn unknown_and_non_message_events_advance_cursor_and_never_confirm_pending() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(1));
    m.handle(Input::Connected);
    assert!(m.handle(Input::Frame(ServerFrame::Unknown)).is_empty());
    for (n, kind) in [
        (1, EventType::Unknown),
        (2, EventType::ConversationCreated),
        (3, EventType::MessageRead),
    ] {
        let mut event = event(n);
        event.event_type = kind;
        event.message_id = None;
        event.sequence_number = None;
        assert!(
            m.handle(Input::Frame(ServerFrame::Event {
                event,
                own_client_message_id: Some(id(1))
            }))
            .is_empty()
        );
    }
    assert!(
        matches!(m.handle(caught(3)).as_slice(), [Action::ApplyBatch { events, .. }] if events.len() == 3)
    );
    assert!(matches!(
        m.handle(Input::BatchApplied { up_to: EventSeq(3) })
            .as_slice(),
        [Action::SendAck { .. }, Action::SendMessage { .. }]
    ));
}

#[test]
fn disconnected_frames_stale_completions_and_overflow_cannot_advance_cursor() {
    let mut m = SyncMachine::new(EventSeq(u64::MAX));
    assert!(m.handle(frame(1)).is_empty());
    assert!(
        m.handle(Input::BatchApplied { up_to: EventSeq(1) })
            .is_empty()
    );
    assert!(m.handle(Input::BatchFailed).is_empty());
    m.handle(Input::Connected);
    assert!(
        m.handle(frame(0))
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert_eq!(m.cursor(), EventSeq(u64::MAX));
}

#[test]
fn terminal_errors_are_once_only_and_auth_errors_never_automatically_retry() {
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::Unauthorized,
        ErrorCode::UnsupportedVersion,
    ] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(send(1));
        m.handle(Input::Connected);
        m.handle(caught(0));
        let error = Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload: ErrorFrame::new(code, "ignored"),
        });
        m.handle(error.clone());
        assert!(m.handle(error).is_empty());
        assert!(m.handle(send(1)).is_empty());
        if code != ErrorCode::Forbidden {
            assert!(m.handle(send(2)).is_empty());
        }
    }
}

#[test]
fn slow_persistence_bounds_buffer_and_finishes_inflight_before_resync() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(Input::Connected);
    m.handle(caught(0));
    m.handle(frame(1));
    for n in 2..=501 {
        assert!(m.handle(frame(n)).is_empty());
    }
    assert!(
        m.handle(frame(502))
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert!(m.handle(Input::Connected).is_empty());
    assert!(m.handle(Input::BatchApplied { up_to: EventSeq(1) }) == hello(1));
}

#[test]
fn acceptance_validates_conversation_and_both_dedupe_identities() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(1));
    m.handle(send(2));
    m.handle(Input::Connected);
    let mut wrong = match accepted(1, 1) {
        Input::Frame(ServerFrame::MessageAccepted { payload, .. }) => payload,
        _ => unreachable!(),
    };
    wrong.conversation_id = id(2).to_string().parse().unwrap();
    assert!(
        m.handle(Input::Frame(ServerFrame::MessageAccepted {
            client_message_id: id(1),
            payload: wrong
        }))
        .is_empty()
    );
    assert_eq!(m.handle(accepted(1, 1)).len(), 1);
    assert!(m.handle(accepted(2, 1)).is_empty());
    assert_eq!(m.handle(accepted(2, 2)).len(), 1);
}

#[test]
fn live_events_arriving_while_catchup_is_applying_do_not_stall_pending_sends() {
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(7));
    m.handle(Input::Connected);
    m.handle(frame(1));
    m.handle(caught(1));
    assert!(m.handle(frame(2)).is_empty());
    assert!(matches!(
        m.handle(Input::BatchApplied { up_to: EventSeq(1) })
            .as_slice(),
        [Action::SendAck { .. }, Action::ApplyBatch { .. }]
    ));
    assert!(matches!(
        m.handle(Input::BatchApplied { up_to: EventSeq(2) })
            .as_slice(),
        [Action::SendAck { .. }, Action::SendMessage { .. }]
    ));
}

#[test]
fn user_retry_allows_failed_but_never_confirmed_ids() {
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::InvalidFrame,
        ErrorCode::IdempotencyConflict,
    ] {
        let mut m = SyncMachine::new(EventSeq(0));
        m.handle(send(1));
        m.handle(Input::Connected);
        m.handle(caught(0));
        m.handle(Input::Frame(ServerFrame::Error {
            client_message_id: Some(id(1)),
            payload: ErrorFrame::new(code, "ignored"),
        }));
        assert!(m.handle(send(1)).is_empty());
        m.handle(Input::UserRetry {
            client_message_id: id(1),
        });
        assert!(
            matches!(m.handle(send(1)).as_slice(), [Action::SendMessage { client_message_id, .. }] if *client_message_id == id(1))
        );
        m.handle(accepted(1, 1));
        m.handle(Input::UserRetry {
            client_message_id: id(1),
        });
        assert!(m.handle(send(1)).is_empty());
    }
}

fn rate_limited(n: Option<u64>, retry_after_ms: Option<u64>) -> Input {
    let mut payload = ErrorFrame::new(ErrorCode::RateLimited, "ignored");
    payload.retry_after_ms = retry_after_ms;
    Input::Frame(ServerFrame::Error {
        client_message_id: n.map(id),
        payload,
    })
}

fn sent(actions: &[Action]) -> Vec<ClientMessageId> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::SendMessage {
                client_message_id, ..
            } => Some(*client_message_id),
            _ => None,
        })
        .collect()
}

fn live(sends: std::ops::RangeInclusive<u64>) -> (SyncMachine, Vec<Action>) {
    let mut m = SyncMachine::new(EventSeq(0));
    for n in sends {
        m.handle(send(n));
    }
    m.handle(Input::Connected);
    let actions = m.handle(caught(0));
    (m, actions)
}

#[test]
fn rate_limit_paces_thirty_sends_on_the_open_connection_in_creation_order() {
    let (mut m, first) = live(1..=30);
    assert_eq!(sent(&first), (1..=30).map(id).collect::<Vec<_>>());
    let mut actions = Vec::new();
    for n in 1..=20 {
        actions.extend(m.handle(accepted(n, n)));
    }
    for n in 21..=30 {
        assert!(
            m.handle(rate_limited(Some(n), Some(200)))
                == vec![Action::PauseSends {
                    retry_after_ms: 200
                }]
        );
    }
    // Paused: a new local send and a late answer queue but transmit nothing.
    assert!(m.handle(send(31)).is_empty());
    assert!(sent(&actions).is_empty());
    let mut next = m.handle(Input::SendsResumed);
    let mut order = Vec::new();
    let mut limited_once = Vec::new();
    while let [
        Action::SendMessage {
            client_message_id, ..
        },
    ] = next.as_slice()
    {
        let n = (21..=32).find(|n| id(*n) == *client_message_id).unwrap();
        // The server refills one token per accept here, so every other send is refused once.
        if n % 2 == 0 && !limited_once.contains(&n) {
            limited_once.push(n);
            assert!(m.handle(rate_limited(Some(n), Some(200))).len() == 1);
            assert!(m.handle(send(32)).is_empty());
            next = m.handle(Input::SendsResumed);
            continue;
        }
        order.push(n);
        next = m.handle(accepted(n, n));
        assert!(
            matches!(next.first(), Some(Action::MarkConfirmed { client_message_id, .. }) if *client_message_id == id(n))
        );
        next.remove(0);
        assert!(!next.iter().any(|a| matches!(a, Action::Reconnect { .. })));
    }
    assert!(next.is_empty());
    assert_eq!(order, (21..=32).collect::<Vec<_>>());
    // Drained: pacing ends and a new send goes straight out again.
    assert_eq!(sent(&m.handle(send(33))), vec![id(33)]);
}

#[test]
fn rate_limit_without_request_id_pauses_and_resends_the_oldest_unanswered() {
    let (mut m, first) = live(1..=3);
    assert_eq!(sent(&first).len(), 3);
    assert_eq!(m.handle(accepted(1, 1)).len(), 1);
    assert!(
        m.handle(rate_limited(None, Some(50))) == vec![Action::PauseSends { retry_after_ms: 50 }]
    );
    // A frame flood may have dropped 2 and 3 silently; both go again, one at a time.
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(2)]);
    assert!(
        m.handle(Input::SendsResumed).is_empty(),
        "one paced send in flight"
    );
    let after = m.handle(accepted(2, 2));
    assert_eq!(sent(&after), vec![id(3)]);
    // A late duplicate answer for an already-confirmed send changes nothing.
    assert!(m.handle(accepted(2, 2)).is_empty());
    assert_eq!(m.handle(accepted(3, 3)).len(), 1);
}

#[test]
fn paced_send_whose_acceptance_is_lost_reconciles_from_its_own_event() {
    let (mut m, _) = live(1..=2);
    m.handle(rate_limited(Some(1), Some(10)));
    m.handle(rate_limited(Some(2), Some(10)));
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(1)]);
    // message.accepted for 1 never arrives; its live message.new echo does.
    assert!(matches!(
        m.handle(Input::Frame(ServerFrame::Event {
            event: event(1),
            own_client_message_id: Some(id(1)),
        }))
        .as_slice(),
        [Action::ApplyBatch { .. }]
    ));
    let applied = m.handle(Input::BatchApplied { up_to: EventSeq(1) });
    assert!(matches!(
        applied.as_slice(),
        [
            Action::MarkConfirmed { client_message_id: a, .. },
            Action::SendMessage { client_message_id: b, .. },
            Action::SendAck { cursor: EventSeq(1) },
        ] if *a == id(1) && *b == id(2)
    ));
    assert!(
        m.handle(accepted(1, 1)).is_empty(),
        "no double confirmation"
    );
}

#[test]
fn rate_limit_pause_survives_a_reconnect_until_resumed() {
    let (mut m, _) = live(1..=1);
    m.handle(rate_limited(Some(1), Some(5_000)));
    assert!(
        m.handle(Input::Disconnected)
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
    assert!(m.handle(Input::Connected) == hello(0));
    assert!(m.handle(caught(0)).is_empty(), "caught up but still paused");
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(1)]);
    // A fresh machine for the next socket is told about the outstanding wait.
    let mut fresh = SyncMachine::new(EventSeq(0));
    fresh.handle(send(1));
    assert!(fresh.handle(Input::SendsPaused).is_empty());
    fresh.handle(Input::Connected);
    assert!(fresh.handle(caught(0)).is_empty());
    assert_eq!(sent(&fresh.handle(Input::SendsResumed)), vec![id(1)]);
}

#[test]
fn paced_terminal_failure_releases_the_next_send_and_missing_hint_reconnects() {
    let (mut m, _) = live(1..=2);
    m.handle(rate_limited(Some(1), Some(1)));
    m.handle(rate_limited(Some(2), Some(1)));
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(1)]);
    let failed = m.handle(Input::Frame(ServerFrame::Error {
        client_message_id: Some(id(1)),
        payload: ErrorFrame::new(ErrorCode::Forbidden, "ignored"),
    }));
    assert!(matches!(failed.first(), Some(Action::MarkFailed { .. })));
    assert_eq!(sent(&failed), vec![id(2)]);
    // A rate_limited frame without its required hint (PRO-017) falls back to backoff.
    assert!(
        m.handle(rate_limited(Some(2), None))
            == vec![Action::Reconnect {
                retry_after_ms: None
            }]
    );
}

#[test]
fn rate_limit_before_catch_up_reconnects_after_the_hint() {
    // The refused frame may be sync.hello or a catch-up sync.ack (CE-031).
    let mut m = SyncMachine::new(EventSeq(0));
    m.handle(send(1));
    assert!(m.handle(Input::Connected) == hello(0));
    assert!(
        m.handle(rate_limited(None, Some(300)))
            == vec![Action::Reconnect {
                retry_after_ms: Some(300)
            }]
    );
    assert!(m.handle(Input::Connected) == hello(0));
    assert_eq!(sent(&m.handle(caught(0))), vec![id(1)]);
}

#[test]
fn one_batch_confirming_several_paced_sends_settles_before_sending_the_next() {
    let (mut m, _) = live(1..=3);
    for n in 1..=3 {
        m.handle(rate_limited(Some(n), Some(10)));
    }
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(1)]);
    // An unrelated event holds the apply slot so the two echoes share the next batch.
    assert!(matches!(
        m.handle(frame(1)).as_slice(),
        [Action::ApplyBatch { .. }]
    ));
    for (n, own) in [(2, 1), (3, 2)] {
        assert!(
            m.handle(Input::Frame(ServerFrame::Event {
                event: event(n),
                own_client_message_id: Some(id(own)),
            }))
            .is_empty()
        );
    }
    assert!(matches!(
        m.handle(Input::BatchApplied { up_to: EventSeq(1) }).as_slice(),
        [Action::SendAck { .. }, Action::ApplyBatch { events, .. }] if events.len() == 2
    ));
    let applied = m.handle(Input::BatchApplied { up_to: EventSeq(3) });
    let confirmed: Vec<_> = applied
        .iter()
        .filter_map(|a| match a {
            Action::MarkConfirmed {
                client_message_id, ..
            } => Some(*client_message_id),
            _ => None,
        })
        .collect();
    assert_eq!(confirmed, vec![id(1), id(2)]);
    assert_eq!(
        sent(&applied),
        vec![id(3)],
        "one send, none already confirmed"
    );
    assert_eq!(m.paced_send_in_flight().map(|(id, _)| id), Some(id(3)));
}

#[test]
fn unanswered_paced_send_times_out_into_a_reconnect() {
    let (mut m, _) = live(1..=2);
    m.handle(rate_limited(None, Some(10)));
    assert!(
        m.paced_send_in_flight().is_none(),
        "nothing in flight while paused"
    );
    assert_eq!(sent(&m.handle(Input::SendsResumed)), vec![id(1)]);
    let (_, attempt) = m.paced_send_in_flight().unwrap();
    // A stale timeout for another send changes nothing.
    assert!(
        m.handle(Input::PacedSendTimedOut {
            client_message_id: id(2)
        })
        .is_empty()
    );
    assert!(
        m.handle(Input::PacedSendTimedOut {
            client_message_id: id(1)
        }) == vec![Action::Reconnect {
            retry_after_ms: None
        }]
    );
    assert!(m.paced_send_in_flight().is_none());
    m.handle(Input::Connected);
    assert_eq!(
        sent(&m.handle(caught(0))),
        vec![id(1)],
        "resent after catch-up"
    );
    assert!(
        m.paced_send_in_flight().unwrap().1 > attempt,
        "a fresh attempt"
    );
}

#[test]
fn pacing_carried_to_a_fresh_machine_sends_one_at_a_time_after_catch_up() {
    let mut m = SyncMachine::new(EventSeq(0));
    for n in 1..=3 {
        m.handle(send(n));
    }
    assert!(
        m.handle(Input::PaceSends).is_empty(),
        "nothing before catch-up"
    );
    m.handle(Input::Connected);
    assert_eq!(sent(&m.handle(caught(0))), vec![id(1)], "no burst");
    assert!(m.is_pacing());
    assert_eq!(sent(&m.handle(accepted(1, 1))), vec![id(2)]);
    assert_eq!(sent(&m.handle(accepted(2, 2))), vec![id(3)]);
    assert!(sent(&m.handle(accepted(3, 3))).is_empty());
    assert!(!m.is_pacing(), "pacing ends once the queue drains");
}

#[test]
fn close_after_warning_or_without_warning_retries_the_same_pending_ids_in_order() {
    for warning in [false, true] {
        let (mut old, first) = live(1..=3);
        assert_eq!(sent(&first), vec![id(1), id(2), id(3)]);
        if warning {
            assert!(
                old.handle(rate_limited(Some(1), Some(200)))
                    == vec![Action::PauseSends {
                        retry_after_ms: 200
                    }]
            );
        }
        old.handle(Input::Disconnected);
        let mut fresh = SyncMachine::new(EventSeq(0));
        for n in 1..=3 {
            fresh.handle(send(n));
        }
        fresh.handle(if warning {
            Input::SendsPaused
        } else {
            Input::PaceSends
        });
        fresh.handle(Input::Connected);
        let caught_up = fresh.handle(caught(0));
        let first_retry = if warning {
            assert!(sent(&caught_up).is_empty());
            fresh.handle(Input::SendsResumed)
        } else {
            caught_up
        };
        assert_eq!(sent(&first_retry), vec![id(1)]);
        assert_eq!(sent(&fresh.handle(accepted(1, 1))), vec![id(2)]);
        assert_eq!(sent(&fresh.handle(accepted(2, 2))), vec![id(3)]);
        assert!(sent(&fresh.handle(accepted(3, 3))).is_empty());
    }
}
