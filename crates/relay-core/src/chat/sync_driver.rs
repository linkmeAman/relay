//! Connect the sync state machine to transport and durable storage.
use super::{
    ports::{ChatApi, SyncReceiver, SyncSender, SyncTransport},
    store::StoreHandle,
};
use crate::{AccountApi, AccountService, CoreError};
use relay_domain::{ConversationId, UserId};
use relay_network::ws::ServerFrame as WireFrame;
use relay_protocol::{EventType, SyncAck, SyncHello, http::HistoryQuery};
use relay_storage::{ConfirmedMessage, ConversationRow, PendingStatus};
use relay_sync::{Action, Input, ServerFrame, SyncMachine};
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{broadcast, watch},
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
            driver.run(transport, cancel).await;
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
    async fn run<T: SyncTransport>(self, transport: T, cancel: CancellationToken) {
        let setup = async {
            let cursor = self.store.run(|s| s.cursor()).await?;
            let pending = self.store.run(|s| s.list_in_creation_order()).await?;
            let mut machine = SyncMachine::new(cursor);
            for row in pending
                .into_iter()
                .filter(|row| row.status == PendingStatus::Pending)
            {
                let body = String::from_utf8(row.body).map_err(|_| CoreError::Storage)?;
                machine.handle(Input::LocalSend {
                    client_message_id: row.client_message_id,
                    conversation_id: row.conversation_id,
                    body,
                });
            }
            let access = self.account.access_token().await?;
            let connection = transport
                .connect(access)
                .await
                .map_err(|_| CoreError::Network)?;
            Ok::<_, CoreError>((machine, connection))
        };
        let (mut machine, (sender, mut receiver)) = match tokio::select! {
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
        let work = self.connected(&mut machine, &sender, &mut receiver);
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
        sender: &S,
        receiver: &mut R,
    ) -> Result<(), CoreError> {
        let mut cache = HashMap::new();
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
                    // shortcut: outbound and reconnect stop offline; implement in CE3b slices 2 and 3.
                    Action::SendMessage { .. }
                    | Action::MarkConfirmed { .. }
                    | Action::MarkFailed { .. }
                    | Action::Reconnect { .. } => return Err(CoreError::Network),
                }
            }
            if publish_live {
                self.state.send_replace(SyncState::Live);
                publish_live = false;
            }
            let frame = receiver.recv().await.map_err(|_| CoreError::Network)?;
            let caught_up = matches!(frame, WireFrame::SyncCaughtUp { .. });
            let frame = match frame {
                WireFrame::Event(event) => {
                    let own_client_message_id = if event.event_type == EventType::MessageNew {
                        let seq = event.sequence_number.ok_or(CoreError::Internal)?;
                        let before = seq.next().map_err(|_| CoreError::Internal)?;
                        let page = self
                            .account
                            .with_access(|access| {
                                self.api.history(
                                    access,
                                    event.conversation_id,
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
                            .find(|m| m.sequence_number == seq && Some(m.id) == event.message_id)
                            .ok_or(CoreError::Internal)?;
                        let own = (m.sender_id == self.self_user_id).then_some(m.client_message_id);
                        let body = if m.parked {
                            Vec::new()
                        } else {
                            m.body.ok_or(CoreError::Internal)?.into_bytes()
                        };
                        cache.insert(
                            event.event_seq,
                            ConfirmedMessage {
                                id: m.id,
                                conversation_id: event.conversation_id,
                                sender_id: m.sender_id,
                                client_message_id: m.client_message_id,
                                sequence_number: seq,
                                body,
                                created_at: m.created_at,
                                parked: m.parked,
                            },
                        );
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
                WireFrame::Error { payload, .. } => ServerFrame::Error {
                    client_message_id: None,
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
