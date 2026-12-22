//! Deterministic client synchronization; the caller executes actions in order (CE-028).
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use relay_protocol::{ErrorCode, ErrorFrame, Event};

mod types;
pub use types::{Action, Input, ServerFrame};

/// One account's sync session, initialized with its durable event cursor.
pub struct SyncMachine {
    cursor: EventSeq,
    connected: bool,
    hello_sent: bool,
    live: bool,
    resetting: bool,
    caught_up: Option<EventSeq>,
    buffered: Vec<(Event, Option<ClientMessageId>)>,
    applying: Vec<(Event, Option<ClientMessageId>)>,
    pending: Vec<PendingSend>,
    pacing: Pacing,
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
            connected: false,
            hello_sent: false,
            live: false,
            resetting: false,
            caught_up: None,
            buffered: Vec::new(),
            applying: Vec::new(),
            pending: Vec::new(),
            pacing: Pacing::default(),
            completed_clients: Vec::new(),
            failed_clients: Vec::new(),
            confirmed_messages: Vec::new(),
        }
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
                };
                self.pending.push(pending);
                if self.pacing.paced {
                    self.pump()
                } else if self.live {
                    self.pending
                        .last()
                        .map(PendingSend::action)
                        .into_iter()
                        .collect()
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
                self.pump()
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
        self.caught_up = None;
        self.buffered.clear();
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
        let mut actions = Vec::new();
        for (event, own_id) in std::mem::take(&mut self.applying) {
            if event.event_type == relay_protocol::EventType::MessageNew
                && let (Some(id), Some(message), Some(sequence)) =
                    (own_id, event.message_id, event.sequence_number)
            {
                actions.extend(self.confirm(id, event.conversation_id, message, sequence));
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

    fn go_live(&mut self) -> Vec<Action> {
        if self.live
            || !self.caught_up.is_some_and(|head| self.cursor >= head)
            || !self.applying.is_empty()
            || !self.buffered.is_empty()
        {
            return Vec::new();
        }
        self.live = true;
        if self.pacing.paced {
            // Sends from before catch-up are resent here (CE-034), so none is in flight.
            self.pacing.in_flight = None;
            return self.pump();
        }
        self.pending.iter().map(PendingSend::action).collect()
    }

    /// Emits the oldest pending send while paced, unless one is in flight or paused.
    fn pump(&mut self) -> Vec<Action> {
        if !self.pacing.paced || self.pacing.paused || !self.live || self.pacing.in_flight.is_some()
        {
            return Vec::new();
        }
        let Some(next) = self.pending.first() else {
            self.pacing.paced = false;
            return Vec::new();
        };
        self.pacing.in_flight = Some(next.client_message_id);
        self.pacing.attempts += 1;
        vec![next.action()]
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

    fn error(&mut self, id: Option<ClientMessageId>, error: ErrorFrame) -> Vec<Action> {
        if error.code == ErrorCode::RateLimited
            && let Some(retry_after_ms) = error.retry_after_ms
        {
            if !self.live {
                // Before catch-up completes the refused frame may be sync.hello or a
                // catch-up sync.ack, which nothing would retry on this socket (CE-031):
                // resync on a fresh one after at least retry_after_ms (PRO-018).
                return self.reconnect(Some(retry_after_ms));
            }
            // Keep the socket (PRO-018, CE-037): the rejected send and any frame the
            // server dropped in the same streak stay pending and go again after the wait,
            // reusing their client_message_id, so duplicates are idempotent.
            self.pacing.paced = true;
            self.pacing.paused = true;
            self.pacing.in_flight = None;
            return vec![Action::PauseSends { retry_after_ms }];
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
            self.connected = false;
            self.live = false;
            self.hello_sent = false;
            self.buffered.clear();
            self.caught_up = None;
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests;
