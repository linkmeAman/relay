use super::*;
use proptest::prelude::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};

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
        // PR5 (BE-023, ADR-053): empty catch-up at cursor 4 re-acknowledges before resending.
        let mut before_reset_expected = vec![Action::SendAck {
            cursor: EventSeq(4),
        }];
        before_reset_expected.extend(creation_order.iter().map(|n| Action::SendMessage {
            client_message_id: id(*n),
            conversation_id: conversation(),
            body: "test body".into(),
        }));
        prop_assert!(m.handle(caught(4)) == before_reset_expected);
        prop_assert!(m.handle(Input::Frame(ServerFrame::SyncResetRequired)) == vec![Action::ResetSnapshot]);
        prop_assert!(m.handle(frame(5)).is_empty());
        prop_assert!(m.handle(caught(4)).is_empty());
        prop_assert!(m.handle(send(100)).is_empty());
        creation_order.push(100);
        prop_assert!(m.handle(Input::SnapshotApplied { head: EventSeq(head) }) == hello(head), "hello must use the snapshot head");
        prop_assert_eq!(m.cursor(), EventSeq(head));
        let mut expected = Vec::new();
        // PR5 (BE-023, ADR-053): re-acknowledge after snapshot reset when head > 0 so
        // the server marks snapshot-covered messages delivered on an empty catch-up.
        if head > 0 {
            expected.push(Action::SendAck {
                cursor: EventSeq(head),
            });
        }
        expected.extend(creation_order.into_iter().map(|n| Action::SendMessage {
            client_message_id: id(n),
            conversation_id: conversation(),
            body: "test body".into(),
        }));
        prop_assert!(m.handle(caught(head)) == expected);
        prop_assert!(m.handle(caught(head)).is_empty());
    }

    #[test]
    fn proptest_receipt_events_reordering_duplicates_and_crash_replay_converge(
        raw_events in prop::collection::vec((0u8..6, 1u64..4, 1u64..25, prop::option::of(0u8..3)), 1..30),
        seeded_reads in prop::collection::vec((1u64..4, 0u64..25), 0..5),
        operations in prop::collection::vec((0u8..12, any::<u16>(), 1u64..25), 0..160),
    ) {
        let own: relay_domain::UserId = id(100).to_string().parse().unwrap();
        let peer: relay_domain::UserId = id(200).to_string().parse().unwrap();
        let other: relay_domain::UserId = id(300).to_string().parse().unwrap();
        let conv = |c: u64| -> ConversationId { id(c).to_string().parse().unwrap() };

        let server_events: Vec<Event> = raw_events
            .iter()
            .enumerate()
            .map(|(idx, (kind, c, seq, actor_sel))| {
                let event_seq = EventSeq((idx + 1) as u64);
                let event_type = match kind {
                    0 => relay_protocol::EventType::MessageNew,
                    1 | 2 => relay_protocol::EventType::MessageDelivered,
                    3 | 4 => relay_protocol::EventType::MessageRead,
                    _ => relay_protocol::EventType::Unknown,
                };
                let actor_id = actor_sel.map(|sel| match sel {
                    0 => own,
                    1 => peer,
                    _ => other,
                });
                Event {
                    event_seq,
                    event_type,
                    conversation_id: conv(*c),
                    message_id: (event_type == relay_protocol::EventType::MessageNew).then(|| message(*seq)),
                    sequence_number: Some(SequenceNumber(*seq)),
                    actor_id,
                }
            })
            .collect();
        let head = server_events.len() as u64;

        let mut expected_receipts: HashMap<ConversationId, ReceiptState> = HashMap::new();
        for (c, seq) in &seeded_reads {
            let entry = expected_receipts.entry(conv(*c)).or_default();
            entry.synced_read_sequence = entry.synced_read_sequence.max(SequenceNumber(*seq));
            entry.target_read_sequence = entry.target_read_sequence.max(SequenceNumber(*seq));
        }
        for ev in &server_events {
            let (Some(actor), Some(seq)) = (ev.actor_id, ev.sequence_number) else {
                continue;
            };
            match ev.event_type {
                relay_protocol::EventType::MessageDelivered if actor != own => {
                    let entry = expected_receipts.entry(ev.conversation_id).or_default();
                    entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                }
                relay_protocol::EventType::MessageRead if actor == own => {
                    let entry = expected_receipts.entry(ev.conversation_id).or_default();
                    entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                    entry.target_read_sequence = entry.target_read_sequence.max(seq);
                }
                relay_protocol::EventType::MessageRead if actor != own => {
                    let entry = expected_receipts.entry(ev.conversation_id).or_default();
                    entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                }
                _ => {}
            }
        }

        // Durable store state across crashes.
        let mut durable_cursor = EventSeq(0);
        let mut durable_receipts: HashMap<ConversationId, ReceiptState> = HashMap::new();
        for (c, seq) in &seeded_reads {
            let entry = durable_receipts.entry(conv(*c)).or_default();
            entry.synced_read_sequence = entry.synced_read_sequence.max(SequenceNumber(*seq));
            entry.target_read_sequence = entry.target_read_sequence.max(SequenceNumber(*seq));
        }
        let mut machine = SyncMachine::for_user(durable_cursor, own);
        for (c, state) in &durable_receipts {
            machine.handle(Input::SyncedRead {
                conversation_id: *c,
                last_read_sequence: state.synced_read_sequence,
            });
        }
        let mut tx: Option<(Vec<Event>, EventSeq)> = None;
        let mut last_durable: HashMap<ConversationId, ReceiptState> = durable_receipts.clone();
        let mut last_machine: HashMap<ConversationId, ReceiptState> = durable_receipts.clone();

        let step = |machine: &mut SyncMachine,
                    tx: &mut Option<(Vec<Event>, EventSeq)>,
                    durable_cursor: &EventSeq,
                    input: Input| {
            for action in machine.handle(input) {
                if let Action::ApplyBatch { events, new_cursor } = action {
                    assert!(tx.is_none(), "overlapping ApplyBatch transactions");
                    assert_eq!(events.first().unwrap().event_seq, durable_cursor.next().unwrap());
                    assert_eq!(events.last().unwrap().event_seq, new_cursor);
                    *tx = Some((events, new_cursor));
                }
            }
        };

        step(&mut machine, &mut tx, &durable_cursor, Input::Connected);
        for (kind, idx_raw, seq_raw) in operations {
            let idx = usize::from(idx_raw) % server_events.len();
            let c = conv((u64::from(idx_raw) % 3) + 1);
            match kind {
                0 => step(&mut machine, &mut tx, &durable_cursor, Input::Disconnected),
                1 => step(&mut machine, &mut tx, &durable_cursor, Input::Connected),
                2..=4 => {
                    // Arbitrary out-of-order / duplicate event delivery.
                    let ev = server_events[idx].clone();
                    step(
                        &mut machine,
                        &mut tx,
                        &durable_cursor,
                        Input::Frame(ServerFrame::Event {
                            event: ev,
                            own_client_message_id: None,
                        }),
                    );
                }
                5 => step(&mut machine, &mut tx, &durable_cursor, caught(head)),
                6 => {
                    if let Some((events, up_to)) = tx.take() {
                        durable_cursor = up_to;
                        for ev in events {
                            if let (Some(actor), Some(seq)) = (ev.actor_id, ev.sequence_number) {
                                let entry = durable_receipts.entry(ev.conversation_id).or_default();
                                match ev.event_type {
                                    relay_protocol::EventType::MessageDelivered if actor != own => {
                                        entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                                    }
                                    relay_protocol::EventType::MessageRead if actor == own => {
                                        entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                                        entry.target_read_sequence = entry.target_read_sequence.max(seq);
                                    }
                                    relay_protocol::EventType::MessageRead if actor != own => {
                                        entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                                    }
                                    _ => {}
                                }
                            }
                        }
                        step(
                            &mut machine,
                            &mut tx,
                            &durable_cursor,
                            Input::BatchApplied { up_to },
                        );
                    }
                }
                7 => {
                    if tx.take().is_some() {
                        step(&mut machine, &mut tx, &durable_cursor, Input::BatchFailed);
                    }
                }
                8 => {
                    // Crash before commit: lose in-flight transaction and restart from durable cursor.
                    tx = None;
                    machine = SyncMachine::for_user(durable_cursor, own);
                    last_machine.clear();
                    for (cid, st) in &durable_receipts {
                        machine.handle(Input::SyncedRead {
                            conversation_id: *cid,
                            last_read_sequence: st.synced_read_sequence,
                        });
                        if st.target_read_sequence > st.synced_read_sequence {
                            machine.handle(Input::LocalRead {
                                conversation_id: *cid,
                                last_read_sequence: st.target_read_sequence,
                            });
                        }
                        last_machine.insert(*cid, machine.receipt_state(*cid));
                    }
                }
                9 => {
                    // Crash after commit before callback/ack: advance durable store, restart without BatchApplied.
                    if let Some((events, up_to)) = tx.take() {
                        durable_cursor = up_to;
                        for ev in events {
                            if let (Some(actor), Some(seq)) = (ev.actor_id, ev.sequence_number) {
                                let entry = durable_receipts.entry(ev.conversation_id).or_default();
                                match ev.event_type {
                                    relay_protocol::EventType::MessageDelivered if actor != own => {
                                        entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                                    }
                                    relay_protocol::EventType::MessageRead if actor == own => {
                                        entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                                        entry.target_read_sequence = entry.target_read_sequence.max(seq);
                                    }
                                    relay_protocol::EventType::MessageRead if actor != own => {
                                        entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                                    }
                                    _ => {}
                                }
                            }
                        }
                    }
                    machine = SyncMachine::for_user(durable_cursor, own);
                    last_machine.clear();
                    for (cid, st) in &durable_receipts {
                        machine.handle(Input::SyncedRead {
                            conversation_id: *cid,
                            last_read_sequence: st.synced_read_sequence,
                        });
                        if st.target_read_sequence > st.synced_read_sequence {
                            machine.handle(Input::LocalRead {
                                conversation_id: *cid,
                                last_read_sequence: st.target_read_sequence,
                            });
                        }
                        last_machine.insert(*cid, machine.receipt_state(*cid));
                    }
                }
                10 => {
                    // Local read intent (may be duplicate, lower, or higher).
                    let seq = SequenceNumber(seq_raw);
                    let d = durable_receipts.entry(c).or_default();
                    d.target_read_sequence = d.target_read_sequence.max(seq);
                    let e = expected_receipts.entry(c).or_default();
                    e.target_read_sequence = e.target_read_sequence.max(seq);
                    machine.handle(Input::LocalRead {
                        conversation_id: c,
                        last_read_sequence: seq,
                    });
                }
                _ => {}
            }
            // Monotonicity invariants: durable cursors never move backwards across crashes,
            // and in-memory machine cursors never move backwards within a session.
            for c_num in 1u64..=3 {
                let cid = conv(c_num);
                let cur_d = durable_receipts.get(&cid).copied().unwrap_or_default();
                let prev_d = last_durable.entry(cid).or_default();
                prop_assert!(cur_d.peer_delivered_sequence >= prev_d.peer_delivered_sequence);
                prop_assert!(cur_d.peer_read_sequence >= prev_d.peer_read_sequence);
                prop_assert!(cur_d.synced_read_sequence >= prev_d.synced_read_sequence);
                prop_assert!(cur_d.target_read_sequence >= prev_d.target_read_sequence);
                *prev_d = cur_d;

                let cur_m = machine.receipt_state(cid);
                let prev_m = last_machine.entry(cid).or_default();
                prop_assert!(cur_m.peer_delivered_sequence >= prev_m.peer_delivered_sequence);
                prop_assert!(cur_m.peer_read_sequence >= prev_m.peer_read_sequence);
                prop_assert!(cur_m.synced_read_sequence >= prev_m.synced_read_sequence);
                prop_assert!(cur_m.target_read_sequence >= prev_m.target_read_sequence);
                *prev_m = cur_m;
            }
        }

        // Drain from durable cursor to server head cleanly.
        if let Some((events, up_to)) = tx.take() {
            durable_cursor = up_to;
            for ev in events {
                if let (Some(actor), Some(seq)) = (ev.actor_id, ev.sequence_number) {
                    let entry = durable_receipts.entry(ev.conversation_id).or_default();
                    match ev.event_type {
                        relay_protocol::EventType::MessageDelivered if actor != own => {
                            entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                        }
                        relay_protocol::EventType::MessageRead if actor == own => {
                            entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                            entry.target_read_sequence = entry.target_read_sequence.max(seq);
                        }
                        relay_protocol::EventType::MessageRead if actor != own => {
                            entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                        }
                        _ => {}
                    }
                }
            }
            machine.handle(Input::BatchApplied { up_to });
        }
        machine.handle(Input::Disconnected);
        machine.handle(Input::Connected);
        for ev in server_events.iter().skip(durable_cursor.0 as usize) {
            for action in machine.handle(Input::Frame(ServerFrame::Event {
                event: ev.clone(),
                own_client_message_id: None,
            })) {
                if let Action::ApplyBatch { events, new_cursor } = action {
                    durable_cursor = new_cursor;
                    for e in events {
                        if let (Some(actor), Some(seq)) = (e.actor_id, e.sequence_number) {
                            let entry = durable_receipts.entry(e.conversation_id).or_default();
                            match e.event_type {
                                relay_protocol::EventType::MessageDelivered if actor != own => {
                                    entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                                }
                                relay_protocol::EventType::MessageRead if actor == own => {
                                    entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                                    entry.target_read_sequence = entry.target_read_sequence.max(seq);
                                }
                                relay_protocol::EventType::MessageRead if actor != own => {
                                    entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                                }
                                _ => {}
                            }
                        }
                    }
                    machine.handle(Input::BatchApplied { up_to: new_cursor });
                }
            }
        }
        let go_live_actions = machine.handle(caught(head));
        for action in &go_live_actions {
            if let Action::ApplyBatch { events, new_cursor } = action {
                durable_cursor = *new_cursor;
                for e in events {
                    if let (Some(actor), Some(seq)) = (e.actor_id, e.sequence_number) {
                        let entry = durable_receipts.entry(e.conversation_id).or_default();
                        match e.event_type {
                            relay_protocol::EventType::MessageDelivered if actor != own => {
                                entry.peer_delivered_sequence = entry.peer_delivered_sequence.max(seq);
                            }
                            relay_protocol::EventType::MessageRead if actor == own => {
                                entry.synced_read_sequence = entry.synced_read_sequence.max(seq);
                                entry.target_read_sequence = entry.target_read_sequence.max(seq);
                            }
                            relay_protocol::EventType::MessageRead if actor != own => {
                                entry.peer_read_sequence = entry.peer_read_sequence.max(seq);
                            }
                            _ => {}
                        }
                    }
                }
                machine.handle(Input::BatchApplied { up_to: *new_cursor });
            }
        }

        prop_assert_eq!(machine.cursor(), EventSeq(head));
        prop_assert_eq!(durable_cursor, EventSeq(head));
        for c in 1u64..=3 {
            let cid = conv(c);
            let want = expected_receipts.get(&cid).copied().unwrap_or_default();
            prop_assert_eq!(durable_receipts.get(&cid).copied().unwrap_or_default(), want);
            let ms = machine.receipt_state(cid);
            prop_assert_eq!(ms.synced_read_sequence, want.synced_read_sequence);
            prop_assert_eq!(ms.target_read_sequence, want.target_read_sequence);
        }

        // Full replay from EventSeq(0) in SyncMachine converges all four receipt fields.
        let mut replay = SyncMachine::for_user(EventSeq(0), own);
        for (c, seq) in &seeded_reads {
            replay.handle(Input::SyncedRead {
                conversation_id: conv(*c),
                last_read_sequence: SequenceNumber(*seq),
            });
        }
        for c in 1u64..=3 {
            let cid = conv(c);
            let want = expected_receipts.get(&cid).copied().unwrap_or_default();
            if want.target_read_sequence > SequenceNumber(0) {
                replay.handle(Input::LocalRead {
                    conversation_id: cid,
                    last_read_sequence: want.target_read_sequence,
                });
            }
        }
        replay.handle(Input::Connected);
        for ev in &server_events {
            if let Some(Action::ApplyBatch { new_cursor, .. }) = replay
                .handle(Input::Frame(ServerFrame::Event {
                    event: ev.clone(),
                    own_client_message_id: None,
                }))
                .into_iter()
                .find(|a| matches!(a, Action::ApplyBatch { .. }))
            {
                replay.handle(Input::BatchApplied { up_to: new_cursor });
            }
        }
        for action in replay.handle(caught(head)) {
            if let Action::ApplyBatch { new_cursor, .. } = action {
                replay.handle(Input::BatchApplied { up_to: new_cursor });
            }
        }
        for c in 1u64..=3 {
            let cid = conv(c);
            let want = expected_receipts.get(&cid).copied().unwrap_or_default();
            prop_assert_eq!(replay.receipt_state(cid), want);
        }

        // Fresh reconnect from converged state emits SendRead iff target > synced.
        machine.handle(Input::Disconnected);
        machine.handle(Input::Connected);
        let live_actions = machine.handle(caught(head));
        let sent_reads: HashMap<ConversationId, SequenceNumber> = live_actions
            .iter()
            .filter_map(|a| match a {
                Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } => Some((*conversation_id, *last_read_sequence)),
                _ => None,
            })
            .collect();
        let expected_reads: HashMap<ConversationId, SequenceNumber> = (1u64..=3)
            .map(conv)
            .filter_map(|cid| {
                let st = expected_receipts.get(&cid).copied().unwrap_or_default();
                (st.target_read_sequence > st.synced_read_sequence)
                    .then_some((cid, st.target_read_sequence))
            })
            .collect();
        prop_assert_eq!(sent_reads, expected_reads);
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

    #[test]
    fn proptest_read_bursts_with_frame_bucket_deliver_every_read_without_starvation(
        chat_count in 2usize..35,
        msg_count in 0usize..12,
        fail_last_msg in any::<bool>(),
        bucket in 1usize..12,
        refill in 1usize..12,
        initial_seqs in prop::collection::vec(1u64..20, 35),
        mid_updates in prop::collection::vec((0usize..35, 1u64..40), 0..10),
    ) {
        let own: relay_domain::UserId = id(100).to_string().parse().unwrap();
        let chats: Vec<ConversationId> = (1..=chat_count as u64)
            .map(|c| id(c).to_string().parse().unwrap())
            .collect();
        let mut m = SyncMachine::for_user(EventSeq(0), own);
        let mut expected: HashMap<ConversationId, SequenceNumber> = HashMap::new();
        for (idx, &cid) in chats.iter().enumerate() {
            let seq = SequenceNumber(initial_seqs[idx]);
            expected.insert(cid, seq);
            m.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: seq,
            });
        }
        let mut remaining_msgs: BTreeSet<u64> = (1..=msg_count as u64).collect();
        for &n in &remaining_msgs {
            m.handle(send(n));
        }
        m.handle(Input::Connected);

        let mut received: HashMap<ConversationId, SequenceNumber> = HashMap::new();
        let mut actions = m.handle(caught(0));
        let mut tokens = bucket;
        let mut pauses = 0usize;
        let mut updates = mid_updates.into_iter();
        let mut saw_rate_limit = false;
        let max_pauses = chat_count + msg_count * 2 + 20;

        #[derive(Clone, Copy)]
        enum Frame {
            Msg(ClientMessageId),
            Read(ConversationId, SequenceNumber),
        }

        loop {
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

            if saw_rate_limit && !remaining_msgs.is_empty() {
                prop_assert!(
                    !frames.iter().any(|f| matches!(f, Frame::Read(..))),
                    "reads emitted while messages remained queued/in-flight"
                );
            }
            let first_read_pos = frames.iter().position(|f| matches!(f, Frame::Read(..)));
            let last_msg_pos = frames.iter().rposition(|f| matches!(f, Frame::Msg(..)));
            if let (Some(r), Some(msg)) = (first_read_pos, last_msg_pos) {
                prop_assert!(msg < r, "read emitted ahead of queued message");
            }

            if frames.is_empty() {
                prop_assert!(
                    remaining_msgs.is_empty(),
                    "stalled with remaining messages: {:?}",
                    remaining_msgs
                );
                if let Some((idx_raw, seq_raw)) = updates.next() {
                    let cid = chats[idx_raw % chat_count];
                    let seq = SequenceNumber(seq_raw);
                    let exp = expected.get_mut(&cid).unwrap();
                    *exp = (*exp).max(seq);
                    actions = m.handle(Input::LocalRead {
                        conversation_id: cid,
                        last_read_sequence: seq,
                    });
                    tokens = refill.min(bucket);
                    continue;
                }
                break;
            }

            if frames.len() <= tokens {
                tokens -= frames.len();
                let mut next_actions = Vec::new();
                for frame in frames {
                    match frame {
                        Frame::Msg(cid) => {
                            let n = remaining_msgs
                                .iter()
                                .copied()
                                .find(|n| id(*n) == cid)
                                .unwrap();
                            let is_last = remaining_msgs.len() == 1;
                            remaining_msgs.remove(&n);
                            if saw_rate_limit
                                && !remaining_msgs.is_empty()
                                && let Some((idx_raw, seq_raw)) = updates.next()
                            {
                                let ucid = chats[idx_raw % chat_count];
                                let useq = SequenceNumber(seq_raw);
                                let exp = expected.get_mut(&ucid).unwrap();
                                *exp = (*exp).max(useq);
                                let during_flight = m.handle(Input::LocalRead {
                                    conversation_id: ucid,
                                    last_read_sequence: useq,
                                });
                                prop_assert!(during_flight.is_empty());
                            }
                            if fail_last_msg && is_last {
                                next_actions.extend(m.handle(Input::Frame(ServerFrame::Error {
                                    client_message_id: Some(cid),
                                    payload: ErrorFrame::new(ErrorCode::Forbidden, "permanent"),
                                })));
                            } else {
                                next_actions.extend(m.handle(accepted(n, n)));
                            }
                        }
                        Frame::Read(cid, seq) => {
                            let entry = received.entry(cid).or_insert(SequenceNumber(0));
                            *entry = (*entry).max(seq);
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
                if let Some((idx_raw, seq_raw)) = updates.next() {
                    let cid = chats[idx_raw % chat_count];
                    let seq = SequenceNumber(seq_raw);
                    let exp = expected.get_mut(&cid).unwrap();
                    *exp = (*exp).max(seq);
                    actions = m.handle(Input::LocalRead {
                        conversation_id: cid,
                        last_read_sequence: seq,
                    });
                    tokens = refill.min(bucket);
                    continue;
                }
                break;
            }

            // Admit `tokens`, reject the next with rate_limited, drop the rest.
            let mut admit_actions = Vec::new();
            for frame in &frames[..tokens] {
                match *frame {
                    Frame::Msg(cid) => {
                        let n = remaining_msgs
                            .iter()
                            .copied()
                            .find(|n| id(*n) == cid)
                            .unwrap();
                        remaining_msgs.remove(&n);
                        admit_actions.extend(m.handle(accepted(n, n)));
                    }
                    Frame::Read(cid, seq) => {
                        let entry = received.entry(cid).or_insert(SequenceNumber(0));
                        *entry = (*entry).max(seq);
                    }
                }
            }
            let unexpected_emit = admit_actions
                .iter()
                .any(|a| matches!(a, Action::SendMessage { .. } | Action::SendRead { .. }));
            prop_assert!(!unexpected_emit);

            saw_rate_limit = true;
            let pause = match frames[tokens] {
                Frame::Msg(cid) => m.handle(Input::Frame(ServerFrame::Error {
                    client_message_id: Some(cid),
                    payload: ErrorFrame::rate_limited("send limit", 50),
                })),
                Frame::Read(rejected_cid, rejected_seq) => {
                    m.handle(Input::Frame(ServerFrame::ReadError {
                        conversation_id: rejected_cid,
                        last_read_sequence: rejected_seq,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }))
                }
            };
            let is_expected_pause = pause == vec![Action::PauseSends { retry_after_ms: 50 }];
            prop_assert!(is_expected_pause);
            pauses += 1;
            prop_assert!(pauses <= max_pauses, "starved after {} pauses", pauses);

            if let Some((idx_raw, seq_raw)) = updates.next() {
                let cid = chats[idx_raw % chat_count];
                let seq = SequenceNumber(seq_raw);
                let exp = expected.get_mut(&cid).unwrap();
                *exp = (*exp).max(seq);
                let during_pause = m.handle(Input::LocalRead {
                    conversation_id: cid,
                    last_read_sequence: seq,
                });
                prop_assert!(during_pause.is_empty());
            }

            tokens = refill.min(bucket);
            actions = m.handle(Input::SendsResumed);
        }

        prop_assert!(remaining_msgs.is_empty());
        prop_assert_eq!(received, expected);
    }

    #[test]
    fn proptest_read_bursts_with_replaced_late_uncorrelated_and_lost_answers(
        chat_count in 2usize..30,
        bucket in 1usize..12,
        refill in 1usize..12,
        initial_seqs in prop::collection::vec(1u64..20, 30),
        burst_ops in prop::collection::vec((0u8..8, 0usize..30, any::<bool>(), 0u8..4), 0..40),
    ) {
        let own: relay_domain::UserId = id(100).to_string().parse().unwrap();
        let chats: Vec<ConversationId> = (1..=chat_count as u64)
            .map(|c| id(c).to_string().parse().unwrap())
            .collect();
        let mut m = SyncMachine::for_user(EventSeq(0), own);
        let mut expected: HashMap<ConversationId, SequenceNumber> = HashMap::new();
        for (idx, &cid) in chats.iter().enumerate() {
            let seq = SequenceNumber(initial_seqs[idx]);
            expected.insert(cid, seq);
            m.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: seq,
            });
        }
        m.handle(Input::Connected);

        let mut received: HashMap<ConversationId, SequenceNumber> = HashMap::new();
        let mut server_event_seq = 0u64;
        let mut next_req_id = 0u64;
        // Mirrors ReadRequests in sync_driver: one active request_id per conversation.
        let mut active_by_conv: HashMap<ConversationId, u64> = HashMap::new();
        let mut active_by_req: HashMap<u64, (ConversationId, SequenceNumber)> = HashMap::new();
        let mut stale_requests: Vec<(u64, ConversationId, SequenceNumber)> = Vec::new();

        let track_wave = |actions: &[Action],
                          next_req_id: &mut u64,
                          active_by_conv: &mut HashMap<ConversationId, u64>,
                          active_by_req: &mut HashMap<u64, (ConversationId, SequenceNumber)>,
                          stale: &mut Vec<(u64, ConversationId, SequenceNumber)>|
         -> Vec<(u64, ConversationId, SequenceNumber)> {
            let mut wave = Vec::new();
            for a in actions {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = a
                {
                    *next_req_id += 1;
                    let req = *next_req_id;
                    if let Some(old_req) = active_by_conv.insert(*conversation_id, req)
                        && let Some((old_cid, old_seq)) = active_by_req.remove(&old_req)
                    {
                        stale.push((old_req, old_cid, old_seq));
                    }
                    active_by_req.insert(req, (*conversation_id, *last_read_sequence));
                    wave.push((req, *conversation_id, *last_read_sequence));
                }
            }
            wave
        };

        let mut actions = m.handle(caught(0));
        let mut tokens = bucket;
        let mut ops = burst_ops.into_iter();
        let mut pauses_since_reset = 0usize;
        let mut lost_error_reconnects = 0usize;

        loop {
            let wave = track_wave(
                &actions,
                &mut next_req_id,
                &mut active_by_conv,
                &mut active_by_req,
                &mut stale_requests,
            );
            if wave.is_empty() {
                break;
            }
            let admitted = tokens.min(wave.len());
            for &(_, cid, seq) in &wave[..admitted] {
                let entry = received.entry(cid).or_insert(SequenceNumber(0));
                *entry = (*entry).max(seq);
            }

            if received == expected && wave.len() <= tokens {
                break;
            }

            let op = ops.next();
            if op.is_none() && received == expected {
                break;
            }
            // Optionally confirm some admitted reads via own MessageRead events (others stay "lost" / delayed).
            if let Some((confirm_mask, _, _, _)) = op {
                for (i, &(_, cid, seq)) in wave[..admitted].iter().enumerate() {
                    if (confirm_mask >> (i % 8)) & 1 == 1 {
                        server_event_seq += 1;
                        let ev = relay_protocol::Event {
                            event_seq: EventSeq(server_event_seq),
                            event_type: relay_protocol::EventType::MessageRead,
                            conversation_id: cid,
                            message_id: None,
                            sequence_number: Some(seq),
                            actor_id: Some(own),
                        };
                        for act in m.handle(Input::Frame(ServerFrame::Event {
                            event: ev,
                            own_client_message_id: None,
                        })) {
                            if let Action::ApplyBatch { new_cursor, .. } = act {
                                m.handle(Input::BatchApplied { up_to: new_cursor });
                            }
                        }
                    }
                }
            }

            if wave.len() <= tokens {
                if received == expected {
                    break;
                }
                // All wave items fit in tokens, yet expected still has unreceived updates from earlier.
                if let Some((_, replace_idx, _, _)) = op {
                    let cid = chats[replace_idx % chat_count];
                    let seq = SequenceNumber(expected[&cid].0 + 1);
                    expected.insert(cid, seq);
                    pauses_since_reset = 0;
                    actions = m.handle(Input::LocalRead {
                        conversation_id: cid,
                        last_read_sequence: seq,
                    });
                    tokens = refill.min(bucket);
                    continue;
                }
                break;
            }

            // wave.len() > tokens: wave[tokens] is rejected (A1), wave[tokens+1..] dropped.
            let (rej_req, rej_cid, rej_seq) = wave[tokens];
            if let Some((mode, replace_idx, emit_late, late_kind)) = op {
                // Mode 0..=2: replace rejected read A1 -> A2 before error arrives (reviewer sequence).
                // Mode 3..=4: replace another chat before error arrives.
                if mode <= 4 {
                    let target_cid = if mode <= 2 {
                        rej_cid
                    } else {
                        chats[replace_idx % chat_count]
                    };
                    let new_seq = SequenceNumber(expected[&target_cid].0 + 1);
                    expected.insert(target_cid, new_seq);
                    pauses_since_reset = 0;
                    let a2_actions = m.handle(Input::LocalRead {
                        conversation_id: target_cid,
                        last_read_sequence: new_seq,
                    });
                    let _ = track_wave(
                        &a2_actions,
                        &mut next_req_id,
                        &mut active_by_conv,
                        &mut active_by_req,
                        &mut stale_requests,
                    );
                }

                // Mode 7 (bounded to 2 times): lost rate_limited answer -> dead connection reconnect.
                if mode == 7 && lost_error_reconnects < 2 {
                    lost_error_reconnects += 1;
                    pauses_since_reset = 0;
                    active_by_conv.clear();
                    active_by_req.clear();
                    stale_requests.clear();
                    m.handle(Input::Disconnected);
                    m.handle(Input::Connected);
                    tokens = refill.min(bucket);
                    actions = m.handle(caught(server_event_seq));
                    continue;
                }

                // Deliver A1's rate_limited answer (resolved via active_by_req, or uncorrelated if replaced/untracked).
                let err_frame = if mode == 6 {
                    // Server sent an uncorrelated rate_limited frame (missing request_id).
                    ServerFrame::Error {
                        client_message_id: None,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                } else if let Some((cid, seq)) = active_by_req.remove(&rej_req) {
                    active_by_conv.remove(&cid);
                    ServerFrame::ReadError {
                        conversation_id: cid,
                        last_read_sequence: seq,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                } else if late_kind % 2 == 0 {
                    // Replaced in ReadRequests -> map_wire_error yields Error { client_message_id: None }.
                    ServerFrame::Error {
                        client_message_id: None,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                } else {
                    // Stale ReadError carrying A1's superseded sequence.
                    ServerFrame::ReadError {
                        conversation_id: rej_cid,
                        last_read_sequence: rej_seq,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                };
                let pause = m.handle(Input::Frame(err_frame));
                let is_pause = pause == vec![Action::PauseSends { retry_after_ms: 50 }];
                prop_assert!(is_pause);

                // Inject late errors for stale/replaced requests during the pause.
                if emit_late && let Some((_, stale_cid, stale_seq)) = stale_requests.pop() {
                    let is_superseded = stale_seq < expected[&stale_cid];
                    let late_frame = match (late_kind, is_superseded) {
                        (1, true) => ServerFrame::ReadError {
                            conversation_id: stale_cid,
                            last_read_sequence: stale_seq,
                            payload: ErrorFrame::new(ErrorCode::Forbidden, "late"),
                        },
                        (0 | 1, _) => ServerFrame::Error {
                            client_message_id: None,
                            payload: ErrorFrame::new(ErrorCode::Forbidden, "late"),
                        },
                        (3, true) => ServerFrame::ReadError {
                            conversation_id: stale_cid,
                            last_read_sequence: stale_seq,
                            payload: ErrorFrame::rate_limited("late", 25),
                        },
                        _ => ServerFrame::Error {
                            client_message_id: None,
                            payload: ErrorFrame::rate_limited("late", 25),
                        },
                    };
                    m.handle(Input::Frame(late_frame));
                }
            } else {
                // Once ops are exhausted, finish remaining bursts cleanly with uncorrelated errors
                // when replaced or correlated otherwise.
                let err_frame = if let Some((cid, seq)) = active_by_req.remove(&rej_req) {
                    active_by_conv.remove(&cid);
                    ServerFrame::ReadError {
                        conversation_id: cid,
                        last_read_sequence: seq,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                } else {
                    ServerFrame::Error {
                        client_message_id: None,
                        payload: ErrorFrame::rate_limited("frame limit", 50),
                    }
                };
                let pause = m.handle(Input::Frame(err_frame));
                let is_pause = pause == vec![Action::PauseSends { retry_after_ms: 50 }];
                prop_assert!(is_pause);
            }

            // Newer intent must never be lowered or lost by late errors.
            for (&cid, &exp_seq) in &expected {
                prop_assert_eq!(m.receipt_state(cid).target_read_sequence, exp_seq);
            }

            pauses_since_reset += 1;
            prop_assert!(
                pauses_since_reset <= chat_count,
                "starved after {} pauses since last update/reconnect (chat_count={})",
                pauses_since_reset,
                chat_count
            );

            tokens = refill.min(bucket);
            actions = m.handle(Input::SendsResumed);
        }

        prop_assert_eq!(received, expected);
    }
}
