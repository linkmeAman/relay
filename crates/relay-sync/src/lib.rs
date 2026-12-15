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
    // shortcut: completed IDs live until drop; use durable lookups if long sessions need bounded caches.
    completed_clients: Vec<ClientMessageId>,
    failed_clients: Vec<ClientMessageId>,
    confirmed_messages: Vec<MessageId>,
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
            completed_clients: Vec::new(),
            failed_clients: Vec::new(),
            confirmed_messages: Vec::new(),
        }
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
                let actions = if self.live {
                    vec![pending.action()]
                } else {
                    Vec::new()
                };
                self.pending.push(pending);
                actions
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
            } => self.confirm(
                client_message_id,
                payload.conversation_id,
                payload.message_id,
                payload.sequence_number,
            ),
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
        self.pending.iter().map(PendingSend::action).collect()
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
        vec![Action::MarkConfirmed {
            client_message_id: id,
            message_id: message,
            sequence_number: sequence,
        }]
    }

    fn error(&mut self, id: Option<ClientMessageId>, error: ErrorFrame) -> Vec<Action> {
        if error.code.retryable() {
            return self.reconnect(if error.code == ErrorCode::RateLimited {
                error.retry_after_ms
            } else {
                None
            });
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
            return vec![Action::MarkFailed {
                client_message_id: pending.client_message_id,
                code: error.code,
            }];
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
