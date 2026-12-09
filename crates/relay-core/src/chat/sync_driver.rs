//! Connect the sync state machine to transport and durable storage.
use super::{
    ports::{ChatApi, SyncReceiver, SyncSender, SyncTransport},
    store::StoreHandle,
};
use crate::{AccountApi, AccountService, CoreError};
use relay_domain::{ClientMessageId, ConversationId, MessageId, SequenceNumber, UserId};
use relay_network::ws::ServerFrame as WireFrame;
use relay_protocol::{ErrorCode, EventType, MessageSend, SyncAck, SyncHello, http::HistoryQuery};
use relay_storage::{ConfirmedMessage, ConversationRow, PendingStatus};
use relay_sync::{Action, Input, ServerFrame, SyncMachine};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatChange {
    ConversationsChanged,
    MessagesChanged(ConversationId),
    PendingChanged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncState {
    Connecting,
    CatchingUp,
    Live,
    Offline { retry_in_ms: u64 },
    ResetRequired,
    SignedOut,
}

/// A lagged changes receiver must refresh all chat data (CE-016).
pub struct SyncHandle {
    pub changes: broadcast::Receiver<ChatChange>,
    pub state: watch::Receiver<SyncState>,
    _tasks: JoinSet<()>,
}

pub struct SyncDriver;
impl SyncDriver {
    pub fn spawn<T: SyncTransport, A: ChatApi, B: AccountApi>(
        transport: T,
        api: A,
        account: Arc<AccountService<B>>,
        store: StoreHandle,
        self_user_id: UserId,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) -> SyncHandle {
        let (changes, changes_rx) = broadcast::channel(64);
        let (state, state_rx) = watch::channel(SyncState::Connecting);
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let driver = Driver {
                api,
                account,
                store,
                self_user_id,
                changes,
                state,
            };
            driver.run(transport, outbound, cancel).await;
        });
        SyncHandle {
            changes: changes_rx,
            state: state_rx,
            _tasks: tasks,
        }
    }
}

struct Driver<A, B: AccountApi> {
    api: A,
    account: Arc<AccountService<B>>,
    store: StoreHandle,
    self_user_id: UserId,
    changes: broadcast::Sender<ChatChange>,
    state: watch::Sender<SyncState>,
}

impl<A: ChatApi, B: AccountApi> Driver<A, B> {
    async fn run<T: SyncTransport>(
        self,
        transport: T,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) {
        let setup = async {
            let cursor = self.store.run(|s| s.cursor()).await?;
            let mut machine = SyncMachine::new(cursor);
            let mut conversations = HashMap::new();
            self.load_pending(&mut machine, &mut conversations).await?;
            let access = self.account.access_token().await?;
            let connection = transport
                .connect(access)
                .await
                .map_err(|_| CoreError::Network)?;
            Ok::<_, CoreError>((machine, conversations, connection))
        };
        let (mut machine, mut conversations, (sender, mut receiver)) = match tokio::select! {
            _ = cancel.cancelled() => return,
            result = setup => result,
        } {
            Ok(value) => value,
            Err(_) => {
                self.state
                    .send_replace(SyncState::Offline { retry_in_ms: 0 });
                return;
            }
        };
        self.state.send_replace(SyncState::CatchingUp);
        let work = self.connected(
            &mut machine,
            &mut conversations,
            &sender,
            &mut receiver,
            &outbound,
        );
        tokio::select! {
            _ = cancel.cancelled() => {},
            result = work => if result.is_err() { self.state.send_replace(SyncState::Offline { retry_in_ms: 0 }); },
        }
        let _ = tokio::time::timeout(Duration::from_millis(500), async {
            let _ = sender.close().await;
            receiver.close().await;
        })
        .await;
    }

    async fn connected<S: SyncSender, R: SyncReceiver>(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
        sender: &S,
        receiver: &mut R,
        outbound: &Notify,
    ) -> Result<(), CoreError> {
        let mut cache = HashMap::new();
        let mut requests = HashMap::new();
        let mut actions: VecDeque<_> = machine.handle(Input::Connected).into();
        let mut publish_live = false;
        loop {
            while let Some(action) = actions.pop_front() {
                match action {
                    Action::SendHello { cursor } => sender
                        .send_hello(SyncHello { cursor })
                        .await
                        .map_err(|_| CoreError::Network)?,
                    Action::SendAck { cursor } => sender
                        .send_ack(SyncAck { cursor })
                        .await
                        .map_err(|_| CoreError::Network)?,
                    Action::ApplyBatch { events, new_cursor } => {
                        let mut messages = Vec::new();
                        for event in events {
                            if event.event_type == EventType::MessageNew {
                                messages.push(
                                    cache.remove(&event.event_seq).ok_or(CoreError::Internal)?,
                                );
                            }
                        }
                        let conversations: Vec<_> = messages
                            .iter()
                            .map(|m: &ConfirmedMessage| m.conversation_id)
                            .collect();
                        let applied = self.ensure_conversations(&conversations).await;
                        let applied = if applied.is_ok() {
                            let own = self.self_user_id;
                            self.store
                                .run(move |s| s.apply_batch(&messages, new_cursor, own))
                                .await
                        } else {
                            applied
                        };
                        let follow = match applied {
                            Ok(()) => {
                                for id in conversations {
                                    let _ = self.changes.send(ChatChange::MessagesChanged(id));
                                }
                                let _ = self.changes.send(ChatChange::ConversationsChanged);
                                Input::BatchApplied { up_to: new_cursor }
                            }
                            Err(_) => Input::BatchFailed,
                        };
                        for next in machine.handle(follow).into_iter().rev() {
                            actions.push_front(next);
                        }
                    }
                    // Interim: CE3c implements the ADR-029 snapshot reset (ADR-029 accepted 2026-12-09).
                    Action::ResetSnapshot => {
                        self.state.send_replace(SyncState::ResetRequired);
                        return Ok(());
                    }
                    Action::SendMessage {
                        client_message_id,
                        conversation_id,
                        body,
                    } => {
                        let request = sender
                            .send_message(MessageSend {
                                client_message_id,
                                conversation_id,
                                content_type: "text/plain".into(),
                                body,
                            })
                            .await
                            .map_err(|_| CoreError::Network)?;
                        requests.insert(request, client_message_id);
                    }
                    Action::MarkConfirmed {
                        client_message_id,
                        message_id,
                        sequence_number,
                    } => {
                        let conversation = *conversations
                            .get(&client_message_id)
                            .ok_or(CoreError::Internal)?;
                        let row = self
                            .fetch_message(conversation, message_id, sequence_number)
                            .await?;
                        if row.sender_id != self.self_user_id
                            || row.client_message_id != client_message_id
                        {
                            return Err(CoreError::Internal);
                        }
                        let own = self.self_user_id;
                        self.store
                            .run(move |s| s.upsert_confirmed(&row, own))
                            .await?;
                        conversations.remove(&client_message_id);
                        let _ = self.changes.send(ChatChange::PendingChanged);
                        let _ = self.changes.send(ChatChange::MessagesChanged(conversation));
                    }
                    Action::MarkFailed {
                        client_message_id,
                        code,
                    } => {
                        let code = match code {
                            ErrorCode::Forbidden => "forbidden",
                            ErrorCode::InvalidFrame => "invalid_frame",
                            ErrorCode::IdempotencyConflict => "idempotency_conflict",
                            _ => "retryable",
                        };
                        self.store
                            .run(move |s| match s.mark_failed(client_message_id, code) {
                                Err(relay_storage::StorageError::Retryable) => Ok(()),
                                result => result,
                            })
                            .await?;
                        conversations.remove(&client_message_id);
                        let _ = self.changes.send(ChatChange::PendingChanged);
                    }
                    // shortcut: reconnect stops offline until CE3b slice 3 implements backoff.
                    Action::Reconnect { .. } => return Err(CoreError::Network),
                }
            }
            if publish_live {
                self.state.send_replace(SyncState::Live);
                publish_live = false;
            }
            let frame = tokio::select! {
                result = receiver.recv() => result.map_err(|_| CoreError::Network)?,
                _ = outbound.notified() => {
                    actions.extend(self.load_pending(machine, conversations).await?);
                    continue;
                }
            };
            let caught_up = matches!(frame, WireFrame::SyncCaughtUp { .. });
            let frame = match frame {
                WireFrame::Event(event) => {
                    let own_client_message_id = if event.event_type == EventType::MessageNew {
                        let seq = event.sequence_number.ok_or(CoreError::Internal)?;
                        let m = self
                            .fetch_message(
                                event.conversation_id,
                                event.message_id.ok_or(CoreError::Internal)?,
                                seq,
                            )
                            .await?;
                        let own = (m.sender_id == self.self_user_id).then_some(m.client_message_id);
                        cache.insert(event.event_seq, m);
                        own
                    } else {
                        None
                    };
                    ServerFrame::Event {
                        event,
                        own_client_message_id,
                    }
                }
                WireFrame::SyncCaughtUp { payload, .. } => ServerFrame::SyncCaughtUp(payload),
                WireFrame::SyncResetRequired { .. } => ServerFrame::SyncResetRequired,
                WireFrame::MessageAccepted {
                    request_id,
                    payload,
                } => match request_id.and_then(|id| requests.remove(&id.to_string())) {
                    Some(client_message_id) => ServerFrame::MessageAccepted {
                        client_message_id,
                        payload,
                    },
                    None => ServerFrame::Unknown,
                },
                WireFrame::Error {
                    request_id,
                    payload,
                } => ServerFrame::Error {
                    client_message_id: request_id.and_then(|id| requests.remove(&id.to_string())),
                    payload,
                },
                _ => ServerFrame::Unknown,
            };
            actions.extend(machine.handle(Input::Frame(frame)));
            if caught_up {
                publish_live = true;
            }
        }
    }

    async fn load_pending(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
    ) -> Result<Vec<Action>, CoreError> {
        let mut actions = Vec::new();
        for row in self
            .store
            .run(|s| s.list_in_creation_order())
            .await?
            .into_iter()
            .filter(|row| row.status == PendingStatus::Pending)
        {
            conversations.insert(row.client_message_id, row.conversation_id);
            let body = String::from_utf8(row.body).map_err(|_| CoreError::Storage)?;
            actions.extend(machine.handle(Input::LocalSend {
                client_message_id: row.client_message_id,
                conversation_id: row.conversation_id,
                body,
            }));
        }
        Ok(actions)
    }

    async fn fetch_message(
        &self,
        conversation: ConversationId,
        id: MessageId,
        seq: SequenceNumber,
    ) -> Result<ConfirmedMessage, CoreError> {
        let before = seq.next().map_err(|_| CoreError::Internal)?;
        let page = self
            .account
            .with_access(|access| {
                self.api.history(
                    access,
                    conversation,
                    HistoryQuery {
                        before: Some(before),
                        limit: Some(1),
                    },
                )
            })
            .await?;
        let m = page
            .messages
            .into_iter()
            .find(|m| m.sequence_number == seq && m.id == id)
            .ok_or(CoreError::Internal)?;
        let body = if m.parked {
            Vec::new()
        } else {
            m.body.ok_or(CoreError::Internal)?.into_bytes()
        };
        Ok(ConfirmedMessage {
            id: m.id,
            conversation_id: conversation,
            sender_id: m.sender_id,
            client_message_id: m.client_message_id,
            sequence_number: seq,
            body,
            created_at: m.created_at,
            parked: m.parked,
        })
    }

    async fn ensure_conversations(&self, ids: &[ConversationId]) -> Result<(), CoreError> {
        if ids.is_empty() {
            return Ok(());
        }
        let local = self.store.run(|s| s.conversations()).await?;
        if ids.iter().all(|id| local.iter().any(|c| c.id == *id)) {
            return Ok(());
        }
        let mut cursor = None;
        loop {
            let page = self
                .account
                .with_access(|access| self.api.list_conversations(access, cursor.clone()))
                .await?;
            for summary in page.conversations {
                let row = ConversationRow {
                    id: summary.id,
                    peer_user_id: summary.peer.user_id,
                    peer_handle: summary.peer.handle,
                    last_sequence: summary.last_sequence,
                    last_activity: summary.created_at,
                };
                self.store.run(move |s| s.upsert_conversation(&row)).await?;
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => return Ok(()),
            }
        }
    }
}
