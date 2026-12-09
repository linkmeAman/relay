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
        };
        client.restart();
        client
    }

    fn restart(&mut self) {
        self.transaction = None;
        self.machine = SyncMachine::new(self.cursor);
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

    fn finish(&mut self, head: u64) {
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
    fn arbitrary_transport_and_apply_crashes_converge(
        head in 1u64..40,
        operations in prop::collection::vec((0u8..12, any::<u16>()), 0..160),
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
