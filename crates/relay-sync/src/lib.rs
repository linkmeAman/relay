//! Deterministic client synchronization; the caller executes actions in order (CE-028).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_protocol::{ErrorCode, ErrorFrame, Event};
use std::collections::BTreeMap;

mod types;
pub use types::{Action, Input, ReceiptState, ServerFrame};

#[derive(Clone, Copy)]
struct ConversationReadEntry {
    conversation_id: ConversationId,
    peer_user_id: Option<UserId>,
    state: ReceiptState,
    sent_read: SequenceNumber,
    failed_read: SequenceNumber,
}

impl ConversationReadEntry {
    fn new(conversation_id: ConversationId) -> Self {
        Self {
            conversation_id,
            peer_user_id: None,
            state: ReceiptState::default(),
            sent_read: SequenceNumber(0),
            failed_read: SequenceNumber(0),
        }
    }
}

#[derive(Clone, Copy)]
struct SentRead {
    key: [u8; 16],
    seq: SequenceNumber,
    prev_sent: SequenceNumber,
    tx_seq: u64,
    rewound: bool,
}

/// One account's sync session, initialized with its durable event cursor.
pub struct SyncMachine {
    cursor: EventSeq,
    own_user_id: Option<UserId>,
    connected: bool,
    hello_sent: bool,
    live: bool,
    acked_on_socket: bool,
    resetting: bool,
    caught_up: Option<EventSeq>,
    buffered: Vec<(Event, Option<ClientMessageId>)>,
    applying: Vec<(Event, Option<ClientMessageId>)>,
    pending: Vec<PendingSend>,
    pacing: Pacing,
    receipts: BTreeMap<[u8; 16], ConversationReadEntry>,
    read_cursor: Option<[u8; 16]>,
    wave_start: Option<[u8; 16]>,
    sent_reads_wave: Vec<SentRead>,
    tx_seq: u64,
    // shortcut: completed IDs live until drop; use durable lookups if long sessions need bounded caches.
    completed_clients: Vec<ClientMessageId>,
    failed_clients: Vec<ClientMessageId>,
    confirmed_messages: Vec<MessageId>,
}

/// Send pacing after `rate_limited` (PRO-018): the connection stays open, sends wait out
/// `retry_after_ms`, then go one at a time in creation order until the queue drains.
#[derive(Default)]
struct Pacing {
    /// A rate limit was seen; send stop-and-wait until no pending send remains.
    paced: bool,
    /// The caller is waiting out `retry_after_ms`; no send may leave until resumed.
    paused: bool,
    /// The paced send awaiting its acceptance, failure or own-event echo.
    in_flight: Option<ClientMessageId>,
    /// Transmissions emitted while paced, so each attempt gets its own answer deadline.
    attempts: u64,
}

struct PendingSend {
    client_message_id: ClientMessageId,
    conversation_id: ConversationId,
    body: String,
    last_tx_seq: u64,
}

impl PendingSend {
    fn action(&self) -> Action {
        Action::SendMessage {
            client_message_id: self.client_message_id,
            conversation_id: self.conversation_id,
            body: self.body.clone(),
        }
    }
}

impl SyncMachine {
    /// Create a disconnected machine; restore persisted pending rows via LocalSend.
    pub fn new(cursor: EventSeq) -> Self {
        Self {
            cursor,
            own_user_id: None,
            connected: false,
            hello_sent: false,
            live: false,
            acked_on_socket: false,
            resetting: false,
            caught_up: None,
            buffered: Vec::new(),
            applying: Vec::new(),
            pending: Vec::new(),
            pacing: Pacing::default(),
            receipts: BTreeMap::new(),
            read_cursor: None,
            wave_start: None,
            sent_reads_wave: Vec::new(),
            tx_seq: 0,
            completed_clients: Vec::new(),
            failed_clients: Vec::new(),
            confirmed_messages: Vec::new(),
        }
    }
    /// Create a disconnected machine bound to `own_user_id` for receipt attribution.
    pub fn for_user(cursor: EventSeq, own_user_id: UserId) -> Self {
        Self::new(cursor).with_user_id(own_user_id)
    }
    /// Bind the signed-in user id so receipt events distinguish own actions from peer actions.
    pub fn with_user_id(mut self, own_user_id: UserId) -> Self {
        self.own_user_id = Some(own_user_id);
        self
    }
    /// Current server-confirmed and locally requested receipt cursors for `conversation_id`.
    pub fn receipt_state(&self, conversation_id: ConversationId) -> ReceiptState {
        self.receipts
            .get(&conversation_id.0.into_bytes())
            .map_or_else(ReceiptState::default, |entry| entry.state)
    }
    fn receipt_entry(&mut self, conversation_id: ConversationId) -> &mut ConversationReadEntry {
        self.receipts
            .entry(conversation_id.0.into_bytes())
            .or_insert_with(|| ConversationReadEntry::new(conversation_id))
    }
    /// The paced send awaiting an answer and its attempt number. The caller bounds the
    /// wait and reports [`Input::PacedSendTimedOut`] if nothing resolves it in time.
    pub fn paced_send_in_flight(&self) -> Option<(ClientMessageId, u64)> {
        self.pacing.in_flight.map(|id| (id, self.pacing.attempts))
    }
    /// Whether sends still go one at a time after a rate limit; the caller carries this
    /// to the next socket with [`Input::PaceSends`] until the queue drains.
    pub fn is_pacing(&self) -> bool {
        self.pacing.paced
    }
    /// Last cursor acknowledged by the persistence adapter.
    pub fn cursor(&self) -> EventSeq {
        self.cursor
    }
    /// Consume one input and return ordered effects for the caller to execute.
    pub fn handle(&mut self, input: Input) -> Vec<Action> {
        match input {
            Input::Connected => {
                self.connected = true;
                self.hello()
            }
            Input::Disconnected => self.reconnect(None),
            Input::UserRetry { client_message_id } => {
                self.failed_clients.retain(|id| *id != client_message_id);
                Vec::new()
            }
            Input::LocalSend {
                client_message_id,
                conversation_id,
                body,
            } => {
                if self.completed_clients.contains(&client_message_id)
                    || self.failed_clients.contains(&client_message_id)
                    || self
                        .pending
                        .iter()
                        .any(|p| p.client_message_id == client_message_id)
                {
                    return Vec::new();
                }
                let pending = PendingSend {
                    client_message_id,
                    conversation_id,
                    body,
                    last_tx_seq: 0,
                };
                self.pending.push(pending);
                if self.pacing.paced {
                    self.pump()
                } else if self.live {
                    let idx = self.pending.len() - 1;
                    vec![self.emit_send(idx)]
                } else {
                    Vec::new()
                }
            }
            Input::SendsPaused => {
                self.pacing.paced = true;
                self.pacing.paused = true;
                Vec::new()
            }
            Input::PaceSends => {
                self.pacing.paced = true;
                self.pump()
            }
            Input::SendsResumed => {
                self.pacing.paused = false;
                self.sent_reads_wave.retain(|r| !r.rewound);
                if self.pacing.paced {
                    self.pump()
                } else {
                    self.pump_reads()
                }
            }
            Input::LocalRead {
                conversation_id,
                last_read_sequence,
            } => {
                let entry = self.receipt_entry(conversation_id);
                entry.state.target_read_sequence =
                    entry.state.target_read_sequence.max(last_read_sequence);
                self.emit_read(conversation_id).into_iter().collect()
            }
            Input::SyncedRead {
                conversation_id,
                last_read_sequence,
            } => {
                let entry = self.receipt_entry(conversation_id);
                entry.state.synced_read_sequence =
                    entry.state.synced_read_sequence.max(last_read_sequence);
                entry.state.target_read_sequence =
                    entry.state.target_read_sequence.max(last_read_sequence);
                self.prune_sent_reads(conversation_id, last_read_sequence);
                Vec::new()
            }
            Input::ConversationKnown {
                conversation_id,
                peer_user_id,
                peer_delivered_sequence,
                peer_read_sequence,
                synced_read_sequence,
            } => {
                let entry = self.receipt_entry(conversation_id);
                entry.peer_user_id = Some(peer_user_id);
                entry.state.peer_delivered_sequence = entry
                    .state
                    .peer_delivered_sequence
                    .max(peer_delivered_sequence);
                entry.state.peer_read_sequence =
                    entry.state.peer_read_sequence.max(peer_read_sequence);
                entry.state.synced_read_sequence =
                    entry.state.synced_read_sequence.max(synced_read_sequence);
                entry.state.target_read_sequence =
                    entry.state.target_read_sequence.max(synced_read_sequence);
                self.prune_sent_reads(conversation_id, synced_read_sequence);
                Vec::new()
            }
            Input::PacedSendTimedOut { client_message_id }
                if self.live && self.pacing.in_flight == Some(client_message_id) =>
            {
                // The server may have dropped it silently (SEC-022 streaks); resync on a
                // fresh socket, which resends it after catch-up (CE-034).
                self.reconnect(None)
            }
            Input::BatchApplied { up_to } => self.applied(up_to),
            Input::BatchFailed if !self.applying.is_empty() => {
                self.applying.clear();
                if self.resetting {
                    vec![Action::ResetSnapshot]
                } else {
                    self.reconnect(None)
                }
            }
            Input::SnapshotApplied { head } if self.resetting && self.applying.is_empty() => {
                self.cursor = head;
                self.resetting = false;
                self.hello_sent = false;
                self.acked_on_socket = false;
                // The snapshot can hold lower positions than those seen before it (the server
                // lost data), so the maxima must not survive it.
                self.receipts.clear();
                self.read_cursor = None;
                self.wave_start = None;
                self.sent_reads_wave.clear();
                self.hello()
            }
            Input::Frame(frame) if self.connected && self.hello_sent && !self.resetting => {
                self.frame(frame)
            }
            _ => Vec::new(),
        }
    }

    fn hello(&mut self) -> Vec<Action> {
        if !self.connected || self.hello_sent || self.resetting || !self.applying.is_empty() {
            return Vec::new();
        }
        self.hello_sent = true;
        vec![Action::SendHello {
            cursor: self.cursor,
        }]
    }

    fn reconnect(&mut self, retry_after_ms: Option<u64>) -> Vec<Action> {
        self.connected = false;
        self.hello_sent = false;
        self.live = false;
        self.acked_on_socket = false;
        self.caught_up = None;
        self.buffered.clear();
        for entry in self.receipts.values_mut() {
            entry.sent_read = SequenceNumber(0);
        }
        self.read_cursor = None;
        self.wave_start = None;
        self.sent_reads_wave.clear();
        // A pause outlives the socket: the caller still owes the full retry_after_ms.
        self.pacing.in_flight = None;
        vec![Action::Reconnect { retry_after_ms }]
    }

    fn tail(&self) -> EventSeq {
        self.buffered
            .last()
            .or(self.applying.last())
            .map_or(self.cursor, |(e, _)| e.event_seq)
    }

    fn frame(&mut self, frame: ServerFrame) -> Vec<Action> {
        match frame {
            ServerFrame::Event {
                event,
                own_client_message_id,
            } => {
                if self.tail().next().ok() != Some(event.event_seq)
                    || self.buffered.len() >= relay_protocol::limits::SYNC_PAGE_SIZE
                {
                    return self.reconnect(None);
                }
                self.buffered.push((event, own_client_message_id));
                self.flush()
            }
            ServerFrame::SyncCaughtUp(payload) => {
                if payload.head != self.tail() {
                    return self.reconnect(None);
                }
                self.caught_up = Some(payload.head);
                let mut actions = self.flush();
                actions.extend(self.go_live());
                actions
            }
            ServerFrame::MessageAccepted {
                client_message_id,
                payload,
            } => {
                let mut actions = self.confirm(
                    client_message_id,
                    payload.conversation_id,
                    payload.message_id,
                    payload.sequence_number,
                );
                actions.extend(self.pump());
                actions
            }
            ServerFrame::Error {
                client_message_id,
                payload,
            } => self.error(client_message_id, payload),
            ServerFrame::ReadError {
                conversation_id,
                last_read_sequence,
                payload,
            } => self.read_error(conversation_id, last_read_sequence, payload),
            ServerFrame::SyncResetRequired => {
                self.resetting = true;
                self.live = false;
                self.buffered.clear();
                self.caught_up = None;
                if self.applying.is_empty() {
                    vec![Action::ResetSnapshot]
                } else {
                    Vec::new()
                }
            }
            ServerFrame::Unknown => Vec::new(),
        }
    }

    fn flush(&mut self) -> Vec<Action> {
        if !self.applying.is_empty()
            || self.buffered.is_empty()
            || (!self.live
                && self.caught_up.is_none()
                && self.buffered.len() < relay_protocol::limits::SYNC_PAGE_SIZE)
        {
            return Vec::new();
        }
        self.applying = std::mem::take(&mut self.buffered);
        vec![Action::ApplyBatch {
            events: self.applying.iter().map(|(e, _)| e.clone()).collect(),
            new_cursor: self.tail(),
        }]
    }

    fn applied(&mut self, up_to: EventSeq) -> Vec<Action> {
        if self.applying.last().map(|(e, _)| e.event_seq) != Some(up_to) {
            return Vec::new();
        }
        self.cursor = up_to;
        self.acked_on_socket = true;
        let mut actions = Vec::new();
        for (event, own_id) in std::mem::take(&mut self.applying) {
            match event.event_type {
                relay_protocol::EventType::MessageNew => {
                    if let (Some(id), Some(message), Some(sequence)) =
                        (own_id, event.message_id, event.sequence_number)
                    {
                        actions.extend(self.confirm(id, event.conversation_id, message, sequence));
                    }
                }
                relay_protocol::EventType::MessageDelivered => {
                    self.apply_delivered(&event);
                }
                relay_protocol::EventType::MessageRead => {
                    self.apply_read(&event);
                }
                _ => {}
            }
        }
        // Settle the whole batch first, so nothing it confirmed is sent again.
        actions.extend(self.pump());
        if self.resetting {
            actions.push(Action::ResetSnapshot);
            return actions;
        }
        if !self.hello_sent {
            actions.extend(self.hello());
            return actions;
        }
        actions.push(Action::SendAck {
            cursor: self.cursor,
        });
        actions.extend(self.flush());
        actions.extend(self.go_live());
        actions
    }

    fn prune_sent_reads(&mut self, conversation_id: ConversationId, up_to: SequenceNumber) {
        let key = conversation_id.0.into_bytes();
        self.sent_reads_wave
            .retain(|r| !(r.key == key && r.seq <= up_to));
        if self.sent_reads_wave.is_empty() {
            self.wave_start = None;
        }
    }

    fn apply_delivered(&mut self, event: &Event) {
        let (Some(actor), Some(seq)) = (event.actor_id, event.sequence_number) else {
            return;
        };
        let Some(own) = self.own_user_id else {
            return;
        };
        if actor == own {
            return;
        }
        let Some(entry) = self.receipts.get_mut(&event.conversation_id.0.into_bytes()) else {
            return;
        };
        if entry.peer_user_id != Some(actor) {
            return;
        }
        entry.state.peer_delivered_sequence = entry.state.peer_delivered_sequence.max(seq);
    }

    fn apply_read(&mut self, event: &Event) {
        let (Some(actor), Some(seq)) = (event.actor_id, event.sequence_number) else {
            return;
        };
        let Some(own) = self.own_user_id else {
            return;
        };
        let Some(entry) = self.receipts.get_mut(&event.conversation_id.0.into_bytes()) else {
            return;
        };
        if actor == own {
            entry.state.synced_read_sequence = entry.state.synced_read_sequence.max(seq);
            entry.state.target_read_sequence = entry.state.target_read_sequence.max(seq);
            self.prune_sent_reads(event.conversation_id, seq);
        } else if entry.peer_user_id == Some(actor) {
            entry.state.peer_read_sequence = entry.state.peer_read_sequence.max(seq);
        }
    }

    fn go_live(&mut self) -> Vec<Action> {
        if self.live
            || !self.caught_up.is_some_and(|head| self.cursor >= head)
            || !self.applying.is_empty()
            || !self.buffered.is_empty()
        {
            return Vec::new();
        }
        self.live = true;
        let mut actions = Vec::new();
        if !self.acked_on_socket && self.cursor > EventSeq(0) {
            self.acked_on_socket = true;
            actions.push(Action::SendAck {
                cursor: self.cursor,
            });
        }
        if self.pacing.paced {
            // Sends from before catch-up are resent here (CE-034), so none is in flight.
            self.pacing.in_flight = None;
            actions.extend(self.pump());
        } else {
            for idx in 0..self.pending.len() {
                actions.push(self.emit_send(idx));
            }
            actions.extend(self.pump_reads());
        }
        actions
    }

    fn emit_send(&mut self, index: usize) -> Action {
        self.tx_seq = self.tx_seq.saturating_add(1);
        self.pending[index].last_tx_seq = self.tx_seq;
        self.pending[index].action()
    }

    fn emit_read(&mut self, conversation_id: ConversationId) -> Option<Action> {
        if !self.live || self.pacing.paused || self.pacing.paced {
            return None;
        }
        let key = conversation_id.0.into_bytes();
        let entry = self.receipts.get_mut(&key)?;
        if entry.state.target_read_sequence <= entry.state.synced_read_sequence
            || entry.state.target_read_sequence <= entry.failed_read
            || entry.state.target_read_sequence <= entry.sent_read
        {
            return None;
        }
        let seq = entry.state.target_read_sequence;
        let prev_sent = entry.sent_read;
        entry.sent_read = seq;
        self.tx_seq = self.tx_seq.saturating_add(1);
        let tx_seq = self.tx_seq;
        let preserved_prev =
            if let Some(pos) = self.sent_reads_wave.iter().position(|r| r.key == key) {
                let old = self.sent_reads_wave.remove(pos);
                if old.rewound {
                    prev_sent
                } else {
                    old.prev_sent
                }
            } else {
                prev_sent
            };
        if self.wave_start.is_none() {
            self.wave_start = Some(key);
        }
        self.sent_reads_wave.push(SentRead {
            key,
            seq,
            prev_sent: preserved_prev,
            tx_seq,
            rewound: false,
        });
        Some(Action::SendRead {
            conversation_id,
            last_read_sequence: seq,
        })
    }

    fn pump_reads(&mut self) -> Vec<Action> {
        if !self.live || self.pacing.paused || self.pacing.paced {
            return Vec::new();
        }
        let ids: Vec<ConversationId> = match self.read_cursor {
            Some(start) => self
                .receipts
                .range(start..)
                .chain(self.receipts.range(..start))
                .map(|(_, entry)| entry.conversation_id)
                .collect(),
            None => self
                .receipts
                .values()
                .map(|entry| entry.conversation_id)
                .collect(),
        };
        let mut actions = Vec::new();
        let mut first_key = None;
        for id in ids {
            if let Some(action) = self.emit_read(id) {
                if first_key.is_none() {
                    first_key = Some(id.0.into_bytes());
                }
                actions.push(action);
            }
        }
        if first_key.is_some() {
            self.wave_start = first_key;
        } else if self.sent_reads_wave.is_empty() {
            self.wave_start = None;
        }
        actions
    }

    fn next_receipt_key_after(&self, key: [u8; 16]) -> Option<[u8; 16]> {
        use std::ops::Bound;
        self.receipts
            .range((Bound::Excluded(key), Bound::Unbounded))
            .next()
            .or_else(|| self.receipts.iter().next())
            .map(|(next, _)| *next)
    }

    fn advance_read_cursor_after_unknown_cutoff(&mut self) {
        if let Some(start) = self.wave_start.take() {
            self.read_cursor = self.next_receipt_key_after(start);
        }
    }

    /// Emits the oldest pending send while paced, or releases waiting reads once drained.
    fn pump(&mut self) -> Vec<Action> {
        if !self.pacing.paced || self.pacing.paused || !self.live || self.pacing.in_flight.is_some()
        {
            return Vec::new();
        }
        if self.pending.is_empty() {
            self.pacing.paced = false;
            return self.pump_reads();
        }
        self.pacing.in_flight = Some(self.pending[0].client_message_id);
        self.pacing.attempts += 1;
        vec![self.emit_send(0)]
    }

    /// Frees the paced slot if `id` held it; callers pump once their batch is settled.
    fn settled(&mut self, id: ClientMessageId) {
        if self.pacing.in_flight == Some(id) {
            self.pacing.in_flight = None;
        }
    }

    fn confirm(
        &mut self,
        id: ClientMessageId,
        conversation: ConversationId,
        message: MessageId,
        sequence: SequenceNumber,
    ) -> Vec<Action> {
        let Some(index) = self
            .pending
            .iter()
            .position(|p| p.client_message_id == id && p.conversation_id == conversation)
        else {
            return Vec::new();
        };
        if self.confirmed_messages.contains(&message) {
            return Vec::new();
        }
        self.confirmed_messages.push(message);
        self.pending.remove(index);
        self.completed_clients.push(id);
        self.settled(id);
        vec![Action::MarkConfirmed {
            client_message_id: id,
            message_id: message,
            sequence_number: sequence,
        }]
    }

    fn pause_for_rate_limit(
        &mut self,
        id: Option<ClientMessageId>,
        retry_after_ms: u64,
    ) -> Vec<Action> {
        if !self.live {
            // Before catch-up completes the refused frame may be sync.hello or a
            // catch-up sync.ack, which nothing would retry on this socket (CE-031):
            // resync on a fresh one after at least retry_after_ms (PRO-018).
            return self.reconnect(Some(retry_after_ms));
        }
        let cutoff = id.and_then(|msg_id| {
            self.pending
                .iter()
                .find(|p| p.client_message_id == msg_id)
                .map(|p| p.last_tx_seq)
        });
        for r in &mut self.sent_reads_wave {
            if cutoff.is_none_or(|seq| r.tx_seq > seq) {
                if let Some(entry) = self.receipts.get_mut(&r.key)
                    && entry.sent_read <= r.seq
                {
                    entry.sent_read = r.prev_sent;
                }
                r.rewound = true;
            }
        }
        if cutoff.is_none() {
            self.sent_reads_wave.clear();
            self.advance_read_cursor_after_unknown_cutoff();
        }
        self.pause_pacing(retry_after_ms)
    }

    fn read_rate_limited(
        &mut self,
        conversation_id: ConversationId,
        last_read_sequence: SequenceNumber,
        retry_after_ms: u64,
    ) -> Vec<Action> {
        if !self.live {
            return self.reconnect(Some(retry_after_ms));
        }
        let key = conversation_id.0.into_bytes();
        if let Some(pos) = self
            .sent_reads_wave
            .iter()
            .position(|r| r.key == key && r.seq == last_read_sequence)
        {
            for r in &self.sent_reads_wave[..pos] {
                if let Some(entry) = self.receipts.get_mut(&r.key) {
                    entry.sent_read = entry.sent_read.max(r.seq);
                }
            }
            for r in &self.sent_reads_wave[pos..] {
                if let Some(entry) = self.receipts.get_mut(&r.key)
                    && entry.sent_read <= r.seq
                {
                    entry.sent_read = r.prev_sent;
                }
            }
            self.wave_start = None;
            self.read_cursor = Some(key);
        } else {
            for r in &self.sent_reads_wave {
                if let Some(entry) = self.receipts.get_mut(&r.key)
                    && entry.sent_read <= r.seq
                {
                    entry.sent_read = r.prev_sent;
                }
            }
            self.advance_read_cursor_after_unknown_cutoff();
        }
        self.sent_reads_wave.clear();
        self.pause_pacing(retry_after_ms)
    }

    fn pause_pacing(&mut self, retry_after_ms: u64) -> Vec<Action> {
        // Keep the socket (PRO-018, CE-037): the rejected request and any frame the
        // server dropped in the same streak stay pending and go again after the wait.
        self.pacing.paced = true;
        self.pacing.paused = true;
        self.pacing.in_flight = None;
        vec![Action::PauseSends { retry_after_ms }]
    }

    fn halt_auth(&mut self) {
        self.connected = false;
        self.live = false;
        self.hello_sent = false;
        self.buffered.clear();
        self.caught_up = None;
    }

    fn error(&mut self, id: Option<ClientMessageId>, error: ErrorFrame) -> Vec<Action> {
        if error.code == ErrorCode::RateLimited
            && let Some(retry_after_ms) = error.retry_after_ms
        {
            return self.pause_for_rate_limit(id, retry_after_ms);
        }
        if error.code.retryable() {
            // `unavailable`, `internal`, and a `rate_limited` frame missing its required
            // hint (PRO-017) resync on a fresh socket after the default backoff.
            return self.reconnect(None);
        }
        if matches!(
            error.code,
            ErrorCode::Forbidden | ErrorCode::InvalidFrame | ErrorCode::IdempotencyConflict
        ) && let Some(index) = self
            .pending
            .iter()
            .position(|p| Some(p.client_message_id) == id)
        {
            let pending = self.pending.remove(index);
            self.failed_clients.push(pending.client_message_id);
            let mut actions = vec![Action::MarkFailed {
                client_message_id: pending.client_message_id,
                code: error.code,
            }];
            self.settled(pending.client_message_id);
            actions.extend(self.pump());
            return actions;
        }
        if matches!(
            error.code,
            ErrorCode::Unauthorized | ErrorCode::UnsupportedVersion
        ) {
            self.halt_auth();
        }
        Vec::new()
    }

    fn read_error(
        &mut self,
        conversation_id: ConversationId,
        last_read_sequence: SequenceNumber,
        error: ErrorFrame,
    ) -> Vec<Action> {
        if error.code == ErrorCode::RateLimited
            && let Some(retry_after_ms) = error.retry_after_ms
        {
            return self.read_rate_limited(conversation_id, last_read_sequence, retry_after_ms);
        }
        if error.code.retryable() {
            return self.reconnect(None);
        }
        if matches!(
            error.code,
            ErrorCode::Forbidden | ErrorCode::InvalidFrame | ErrorCode::IdempotencyConflict
        ) {
            let entry = self.receipt_entry(conversation_id);
            if last_read_sequence >= entry.sent_read {
                entry.failed_read = entry.failed_read.max(last_read_sequence);
                return vec![Action::MarkReadFailed {
                    conversation_id,
                    last_read_sequence,
                }];
            }
            return Vec::new();
        }
        if matches!(
            error.code,
            ErrorCode::Unauthorized | ErrorCode::UnsupportedVersion
        ) {
            self.halt_auth();
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
