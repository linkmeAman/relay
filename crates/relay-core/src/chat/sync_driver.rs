//! Connect the sync state machine to transport and durable storage.
use super::{
    ports::{ChatApi, SyncReceiver, SyncSender, SyncTransport},
    store::StoreHandle,
};
use crate::{AccountApi, AccountService, CoreError, SessionIdentity};
use relay_domain::{ClientMessageId, ConversationId, MessageId, SequenceNumber};
use relay_network::ws::{Reconnector, ServerFrame as WireFrame, WsError};
use relay_protocol::{ErrorCode, EventType, MessageSend, SyncAck, SyncHello, http::HistoryQuery};
use relay_storage::{ConfirmedMessage, ConversationRow, PendingStatus};
use relay_sync::{Action, Input, ServerFrame, SyncMachine};
use std::{
    collections::{HashMap, VecDeque, hash_map::RandomState},
    hash::BuildHasher,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{Notify, broadcast, watch},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

/// Capacity of the bridge's change channel, so a slow UI thread coalesces instead of
/// queueing every invalidation (CE-016).
pub const CHAT_CHANGE_CAPACITY: usize = 64;

/// Coarse invalidation published to the bridge; listeners reload from local state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatChange {
    /// Chat-list order, previews or unread counts changed.
    ConversationsChanged,
    /// One conversation's confirmed messages changed.
    MessagesChanged(ConversationId),
    /// Pending sends of one conversation changed; `None` means any of them
    /// (ADR-032 §3 scoped pending changes).
    PendingChanged(Option<ConversationId>),
    /// The cached `/me` value changed (ADR-031).
    MeChanged,
    /// A listener lagged; reload all chat data instead of diffing events.
    ResyncAll,
}

/// Current sync state, surfaced so the UI can explain delivery instead of hiding it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncState {
    /// Opening a connection or authenticating.
    Connecting,
    /// Connected and replaying the backlog up to the server head.
    CatchingUp,
    /// Caught up; new events arrive live.
    Live,
    /// Disconnected; reconnects after the given delay.
    Offline {
        /// Delay before the next attempt, in milliseconds.
        retry_in_ms: u64,
    },
    /// The cursor is too old; the snapshot must be replaced before sync resumes.
    ResetRequired,
    /// The server closed with `4003`: this build is too old to talk to it, so the
    /// driver stops and the app blocks on the update screen (`CE-043`,
    /// `PRO-020`, `UID-022`).
    UpdateRequired,
    /// Signed out; no sync runs and local chat data is cleared.
    SignedOut,
}

/// Live handles to a running driver. A lagged changes receiver must refresh all
/// chat data (CE-016).
pub struct SyncHandle {
    /// Bounded change stream; lags collapse into [`ChatChange::ResyncAll`].
    pub changes: broadcast::Receiver<ChatChange>,
    /// State stream; each value supersedes the previous one.
    pub state: watch::Receiver<SyncState>,
    /// Owns the driver tasks so dropping the handle stops them.
    _tasks: JoinSet<()>,
}

#[cfg(test)]
impl SyncHandle {
    /// Builds a handle from channels the caller controls, without a driver task.
    pub(crate) fn from_channels(
        changes: broadcast::Receiver<ChatChange>,
        state: watch::Receiver<SyncState>,
    ) -> Self {
        Self {
            changes,
            state,
            _tasks: JoinSet::new(),
        }
    }
}

/// Owns the sync state machine task for one signed-in session.
pub struct SyncDriver;
impl SyncDriver {
    /// Starts the driver on the engine runtime; dropping the returned handle
    /// cancels the owned tasks.
    pub fn spawn<T: SyncTransport, A: ChatApi, B: AccountApi>(
        transport: T,
        api: A,
        account: Arc<AccountService<B>>,
        store: StoreHandle,
        identity: SessionIdentity,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) -> SyncHandle {
        let (changes, changes_rx) = broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state, state_rx) = watch::channel(SyncState::Connecting);
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            let driver = Driver {
                api,
                account,
                store,
                identity,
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

enum Disconnect {
    Retry(Option<u64>),
    Socket(WsError),
    Stop,
}

impl From<CoreError> for Disconnect {
    fn from(_: CoreError) -> Self {
        Self::Retry(None)
    }
}

impl From<WsError> for Disconnect {
    fn from(error: WsError) -> Self {
        Self::Socket(error)
    }
}

struct Driver<A, B: AccountApi> {
    api: A,
    account: Arc<AccountService<B>>,
    store: StoreHandle,
    identity: SessionIdentity,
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
        let mut reconnect = Reconnector::default();
        let clock = tokio::time::Instant::now();
        let random = RandomState::new();
        let mut refreshed = false;
        let mut sample = 0_u64;
        loop {
            self.state.send_replace(SyncState::Connecting);
            let setup = async {
                let cursor = self.store.run(|s| s.cursor()).await?;
                let mut machine = SyncMachine::new(cursor);
                let mut conversations = HashMap::new();
                self.load_pending(&mut machine, &mut conversations).await?;
                let access = self.account.access_token(self.identity).await?;
                Ok::<_, CoreError>((machine, conversations, access))
            };
            let setup = tokio::select! {
                _ = cancel.cancelled() => return,
                result = setup => result,
            };
            let result = match setup {
                Ok((mut machine, mut conversations, access)) => {
                    let connection = tokio::select! {
                        _ = cancel.cancelled() => return,
                        result = transport.connect(access) => result,
                    };
                    match connection {
                        Ok((sender, mut receiver)) => {
                            reconnect.on_connected(clock.elapsed());
                            self.state.send_replace(SyncState::CatchingUp);
                            let result = tokio::select! {
                                _ = cancel.cancelled() => Disconnect::Stop,
                                result = self.connected(&mut machine, &mut conversations, &sender, &mut receiver, &outbound) => result,
                            };
                            if *self.state.borrow() == SyncState::Live {
                                refreshed = false;
                            }
                            reconnect.maybe_reset_if_healthy(clock.elapsed());
                            reconnect.on_disconnected(clock.elapsed());
                            let _ = tokio::time::timeout(Duration::from_millis(500), async {
                                let _ = sender.close().await;
                                receiver.close().await;
                            })
                            .await;
                            result
                        }
                        Err(error) => Disconnect::Socket(error),
                    }
                }
                Err(CoreError::NotSignedIn) => Disconnect::Socket(WsError::SessionRevoked),
                Err(_) => Disconnect::Retry(None),
            };
            let retry_after = match result {
                Disconnect::Stop => return,
                Disconnect::Socket(WsError::SessionRevoked) => {
                    self.account.clear_if(self.identity).await;
                    self.state.send_replace(SyncState::SignedOut);
                    return;
                }
                Disconnect::Socket(WsError::Unauthorized) if !refreshed => {
                    let refresh_result = tokio::select! {
                        _ = cancel.cancelled() => return,
                        result = self.account.force_refresh(self.identity) => result,
                    };
                    if refresh_result.is_err() {
                        self.account.clear_if(self.identity).await;
                        self.state.send_replace(SyncState::SignedOut);
                        return;
                    }
                    refreshed = true;
                    continue;
                }
                Disconnect::Socket(WsError::Unauthorized) => {
                    self.account.clear_if(self.identity).await;
                    self.state.send_replace(SyncState::SignedOut);
                    return;
                }
                Disconnect::Socket(WsError::UnsupportedVersion) => {
                    // An app update, not a sign-out: keep the stored session and
                    // stop reconnecting (`CE-043`, `PRO-020`, `UID-022`).
                    self.state.send_replace(SyncState::UpdateRequired);
                    return;
                }
                Disconnect::Retry(delay) => delay,
                Disconnect::Socket(_) => None,
            };
            let delay = reconnect
                .next_delay(|max| {
                    sample = sample.wrapping_add(1);
                    random.hash_one(sample) % (max + 1)
                })
                .max(Duration::from_millis(retry_after.unwrap_or(0)));
            self.state.send_replace(SyncState::Offline {
                retry_in_ms: delay.as_millis() as u64,
            });
            tokio::select! {
                _ = cancel.cancelled() => return,
                _ = tokio::time::sleep(delay) => {},
            }
        }
    }

    async fn connected<S: SyncSender, R: SyncReceiver>(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
        sender: &S,
        receiver: &mut R,
        outbound: &Notify,
    ) -> Disconnect {
        match self
            .connected_inner(machine, conversations, sender, receiver, outbound)
            .await
        {
            Ok(result) => result,
            Err(error) => error,
        }
    }

    async fn connected_inner<S: SyncSender, R: SyncReceiver>(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
        sender: &S,
        receiver: &mut R,
        outbound: &Notify,
    ) -> Result<Disconnect, Disconnect> {
        let mut cache = HashMap::new();
        let mut requests = HashMap::new();
        let mut actions: VecDeque<_> = machine.handle(Input::Connected).into();
        let mut publish_live = false;
        let mut snapshot_head = None;
        loop {
            while let Some(action) = actions.pop_front() {
                match action {
                    Action::SendHello { cursor } => sender.send_hello(SyncHello { cursor }).await?,
                    Action::SendAck { cursor } => sender.send_ack(SyncAck { cursor }).await?,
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
                            let own = self.identity.user_id;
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
                    Action::ResetSnapshot => {
                        let head = snapshot_head.take().ok_or(CoreError::Internal)?;
                        self.state.send_replace(SyncState::CatchingUp);
                        super::snapshot::reset(
                            &self.api,
                            &self.account,
                            &self.store,
                            head,
                            &self.changes,
                        )
                        .await?;
                        actions.extend(machine.handle(Input::SnapshotApplied { head }));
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
                            .await?;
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
                        if row.sender_id != self.identity.user_id
                            || row.client_message_id != client_message_id
                        {
                            return Err(CoreError::Internal.into());
                        }
                        let own = self.identity.user_id;
                        self.store
                            .run(move |s| s.upsert_confirmed(&row, own))
                            .await?;
                        conversations.remove(&client_message_id);
                        let _ = self
                            .changes
                            .send(ChatChange::PendingChanged(Some(conversation)));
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
                        let conversation = conversations.remove(&client_message_id);
                        let _ = self.changes.send(ChatChange::PendingChanged(conversation));
                    }
                    Action::Reconnect { retry_after_ms } => {
                        return Ok(Disconnect::Retry(retry_after_ms));
                    }
                }
            }
            if publish_live {
                self.state.send_replace(SyncState::Live);
                publish_live = false;
            }
            let frame = tokio::select! {
                result = receiver.recv() => result?,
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
                        let own =
                            (m.sender_id == self.identity.user_id).then_some(m.client_message_id);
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
                WireFrame::SyncResetRequired { payload, .. } => {
                    let Some(head) = payload.head else {
                        self.state.send_replace(SyncState::ResetRequired);
                        return Ok(Disconnect::Stop);
                    };
                    snapshot_head = Some(head);
                    ServerFrame::SyncResetRequired
                }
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
            .with_session_access(self.identity, |access| {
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
                .with_session_access(self.identity, |access| {
                    self.api.list_conversations(access, cursor.clone())
                })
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
