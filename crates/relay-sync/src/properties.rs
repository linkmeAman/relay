use super::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet};

// This adapter models an atomic store, including commit-before-callback crashes.
struct Client {
    machine: SyncMachine,
    cursor: EventSeq,
    events: BTreeMap<EventSeq, Event>,
    pending: BTreeSet<u64>,
    confirmations: BTreeMap<u64, usize>,
    transaction: Option<(Vec<Event>, EventSeq)>,
    // The adapter's retry_after_ms timer is running; it outlives the socket (PRO-018).
    paused: bool,
}

impl Client {
    fn new(head: u64) -> Self {
        let mut client = Self {
            machine: SyncMachine::new(EventSeq(0)),
            cursor: EventSeq(0),
            events: BTreeMap::new(),
            pending: (1..=head).collect(),
            confirmations: BTreeMap::new(),
            transaction: None,
            paused: false,
        };
        client.restart();
        client
    }

    fn restart(&mut self) {
        self.transaction = None;
        self.machine = SyncMachine::new(self.cursor);
        if self.paused {
            self.input(Input::SendsPaused);
        }
        for n in self.pending.clone() {
            self.input(send(n));
        }
    }

    fn input(&mut self, input: Input) {
        for action in self.machine.handle(input) {
            match action {
                Action::ApplyBatch { events, new_cursor } => {
                    assert!(self.transaction.is_none(), "overlapping transactions");
                    assert_eq!(
                        events.first().unwrap().event_seq,
                        self.cursor.next().unwrap()
                    );
                    assert_eq!(events.last().unwrap().event_seq, new_cursor);
                    self.transaction = Some((events, new_cursor));
                }
                Action::SendAck { cursor } => assert_eq!(cursor, self.cursor),
                Action::SendMessage { .. } => {
                    assert!(!self.paused, "sent before retry_after_ms elapsed");
                }
                Action::PauseSends { .. } => self.paused = true,
                Action::Reconnect { .. } => {}
                Action::MarkConfirmed {
                    client_message_id,
                    message_id,
                    sequence_number,
                } => {
                    let n = sequence_number.0;
                    assert_eq!(client_message_id, id(n));
                    assert_eq!(message_id, message(n));
                    assert!(self.pending.remove(&n), "duplicate confirmation");
                    *self.confirmations.entry(n).or_default() += 1;
                }
                Action::MarkFailed { .. } => unreachable!("no terminal errors supplied"),
                _ => {}
            }
        }
        assert!(self.machine.cursor() <= self.cursor);
    }

    fn commit(&mut self, report: bool) {
        if let Some((events, up_to)) = self.transaction.take() {
            for event in events {
                assert!(self.events.insert(event.event_seq, event).is_none());
            }
            self.cursor = up_to;
            if report {
                self.input(Input::BatchApplied { up_to });
            }
        }
    }

    fn deliver(&mut self, n: u64) {
        self.input(Input::Frame(ServerFrame::Event {
            event: event(n),
            own_client_message_id: Some(id(n)),
        }));
    }

    fn resume(&mut self) {
        self.paused = false;
        self.input(Input::SendsResumed);
    }

    fn rate_limited(&mut self, n: Option<u64>) {
        let mut payload = ErrorFrame::new(ErrorCode::RateLimited, "ignored");
        payload.retry_after_ms = Some(200);
        self.input(Input::Frame(ServerFrame::Error {
            client_message_id: n.map(id),
            payload,
        }));
    }

    fn finish(&mut self, head: u64) {
        self.resume();
        self.commit(true);
        self.input(Input::Disconnected);
        // An old transaction must complete before the next hello.
        self.commit(true);
        self.input(Input::Connected);
        for n in self.cursor.0 + 1..=head {
            self.deliver(n);
        }
        self.input(caught(head));
        while self.transaction.is_some() {
            self.commit(true);
        }
        // Pending rows surviving a crash after commit are repaired by resend/acceptance.
        for n in 1..=head {
            self.input(accepted(n, n));
        }
    }
}

proptest! {
    #[test]
    fn proptest_sync_snapshot_reset_resends_pending_in_creation_order_after_caught_up(
        head in any::<u64>(),
        sends in prop::collection::vec(1u64..100, 1..20),
    ) {
        let mut m = SyncMachine::new(EventSeq(4));
        let mut creation_order = Vec::new();
        for &n in &sends {
            prop_assert!(m.handle(send(n)).is_empty());
            if !creation_order.contains(&n) {
                creation_order.push(n);
            }
        }
        prop_assert!(m.handle(Input::Connected) == hello(4));
        prop_assert!(m.handle(caught(4)).len() == creation_order.len());
        prop_assert!(m.handle(Input::Frame(ServerFrame::SyncResetRequired)) == vec![Action::ResetSnapshot]);
        prop_assert!(m.handle(frame(5)).is_empty());
        prop_assert!(m.handle(caught(4)).is_empty());
        prop_assert!(m.handle(send(100)).is_empty());
        creation_order.push(100);
        prop_assert!(m.handle(Input::SnapshotApplied { head: EventSeq(head) }) == hello(head), "hello must use the snapshot head");
        prop_assert_eq!(m.cursor(), EventSeq(head));
        let expected = creation_order.into_iter().map(|n| Action::SendMessage {
            client_message_id: id(n),
            conversation_id: conversation(),
            body: "test body".into(),
        }).collect::<Vec<_>>();
        prop_assert!(m.handle(caught(head)) == expected);
        prop_assert!(m.handle(caught(head)).is_empty());
    }

    #[test]
    fn proptest_arbitrary_transport_and_apply_crashes_converge(
        head in 1u64..40,
        operations in prop::collection::vec((0u8..16, any::<u16>()), 0..160),
    ) {
        let mut client = Client::new(head);
        client.input(Input::Connected);
        for (kind, value) in operations {
            let n = u64::from(value) % head + 1;
            match kind {
                0 => client.input(Input::Disconnected),
                1 => client.input(Input::Connected),
                2 | 3 => client.deliver(n), // arbitrary order and duplicates
                4 => client.input(caught(head)),
                5 => client.commit(true),
                6 => { client.transaction = None; client.input(Input::BatchFailed); }
                7 => client.restart(), // crash before commit
                8 => { client.commit(false); client.restart(); } // crash after commit, before callback/ack
                9 => client.input(accepted(n, n)),
                10 if client.pending.contains(&n) => client.input(send(n)),
                11 => client.rate_limited(Some(n)),
                12 => client.rate_limited(None), // frame flood
                13 => client.resume(),
                14 => client.input(Input::PacedSendTimedOut { client_message_id: id(n) }),
                _ => {} // dropped frame
            }
        }
        client.finish(head);
        prop_assert_eq!(client.machine.cursor(), EventSeq(head));
        prop_assert_eq!(client.cursor, EventSeq(head));
        let server = (1..=head).map(|n| (EventSeq(n), event(n))).collect::<BTreeMap<_, _>>();
        prop_assert_eq!(client.events, server);
        prop_assert!(client.pending.is_empty());
        prop_assert_eq!(client.confirmations.len(), head as usize);
        prop_assert!(client.confirmations.values().all(|count| *count == 1));
    }
}
