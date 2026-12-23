//! Connect the sync state machine to transport and durable storage.
use super::{
    conversation_row,
    ports::{ChatApi, SyncReceiver, SyncSender, SyncTransport},
    store::StoreHandle,
};
use crate::{
    AccountApi, AccountService, CoreError, SessionIdentity,
    account::session::{SessionSnapshot, SessionStamp},
};
use relay_domain::{ClientMessageId, ConversationId, MessageId, SequenceNumber};
use relay_network::ws::{DEAD_CONNECTION_TIMEOUT, Reconnector, ServerFrame as WireFrame, WsError};
use relay_protocol::{
    ConversationRead, ErrorCode, ErrorFrame, EventType, MessageSend, SyncAck, SyncHello,
    http::HistoryQuery,
};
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
    /// The server closed with `4012`: a newer connection of this device replaced
    /// this one. The driver stops without refreshing or reconnecting and keeps the
    /// credentials, cursor and pending sends; only an explicit reconnect or a
    /// lifecycle resume starts the next one (`CE-043`, `PRO-020`, ADR-040).
    Replaced,
    /// The server rejected three connection attempts in a row that used a token
    /// from a completed HTTPS refresh. The driver stops without signing out and
    /// keeps the credentials, cursor and pending sends; only an explicit retry or
    /// a lifecycle resume starts the next one (ADR-042, `CE-043`, `PRO-020`,
    /// `UID-023`).
    ConnectionFailed,
    /// Signed out; no sync runs and credentials are cleared. Pending rows remain.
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
        let mut identities = account.identity_stream();
        let Some(session) = (*identities.borrow_and_update())
            .active()
            .filter(|s| s.identity == identity)
        else {
            return Self::stopped_handle(transport, api, store, outbound, cancel);
        };
        Self::spawn_with_stream(
            transport, api, account, store, session, identities, outbound, cancel,
        )
    }

    pub(crate) fn spawn_stamped<T: SyncTransport, A: ChatApi, B: AccountApi>(
        transport: T,
        api: A,
        account: Arc<AccountService<B>>,
        store: StoreHandle,
        session: SessionStamp,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) -> Option<SyncHandle> {
        let mut identities = account.identity_stream();
        if *identities.borrow_and_update() != SessionSnapshot::Active(session) {
            return None;
        }
        Some(Self::spawn_with_stream(
            transport, api, account, store, session, identities, outbound, cancel,
        ))
    }

    fn stopped_handle<T, A>(
        transport: T,
        api: A,
        store: StoreHandle,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) -> SyncHandle {
        let _ = (transport, api, store, outbound, cancel);
        let (_, changes_rx) = broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (_, state_rx) = watch::channel(SyncState::SignedOut);
        SyncHandle {
            changes: changes_rx,
            state: state_rx,
            _tasks: JoinSet::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn spawn_with_stream<T: SyncTransport, A: ChatApi, B: AccountApi>(
        transport: T,
        api: A,
        account: Arc<AccountService<B>>,
        store: StoreHandle,
        session: SessionStamp,
        mut identities: watch::Receiver<SessionSnapshot>,
        outbound: Arc<Notify>,
        cancel: CancellationToken,
    ) -> SyncHandle {
        let (changes, changes_rx) = broadcast::channel(CHAT_CHANGE_CAPACITY);
        let (state, state_rx) = watch::channel(SyncState::Connecting);
        let mut tasks = JoinSet::new();
        tasks.spawn(async move {
            if *identities.borrow() != SessionSnapshot::Active(session) {
                state.send_replace(SyncState::SignedOut);
                return;
            }
            let driver = Driver {
                api,
                account,
                store,
                session,
                changes,
                state,
                cancel,
            };
            let state = driver.state.clone();
            let run = driver.run(transport, outbound);
            tokio::pin!(run);
            loop {
                tokio::select! {
                    biased;
                    result = identities.changed() => {
                        if result.is_err()
                            || *identities.borrow_and_update() != SessionSnapshot::Active(session)
                        {
                            state.send_replace(SyncState::SignedOut);
                            return;
                        }
                    }
                    _ = &mut run => return,
                }
            }
        });
        SyncHandle {
            changes: changes_rx,
            state: state_rx,
            _tasks: tasks,
        }
    }
}

/// Whether the driver bound to `session` may still write; asked on the store thread.
pub(super) fn still_current<B: AccountApi>(
    account: Arc<AccountService<B>>,
    session: SessionStamp,
    cancel: CancellationToken,
) -> impl FnOnce() -> bool + Send + 'static {
    move || !cancel.is_cancelled() && account.session_snapshot() == SessionSnapshot::Active(session)
}

/// Waits for a scheduled deadline; no deadline waits forever.
async fn sleep_until_deadline(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// End of a `rate_limited` wait. A deadline too far to represent never ends on its own,
/// so the wait is never shorter than the server's hint (PRO-018).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum PauseUntil {
    At(tokio::time::Instant),
    Indefinite,
}

impl PauseUntil {
    fn after(now: tokio::time::Instant, wait: Duration) -> Self {
        // Keep 1 ms of headroom: the timer rounds a deadline up to the next millisecond.
        now.checked_add(wait)
            .filter(|at| at.checked_add(Duration::from_millis(1)).is_some())
            .map_or(Self::Indefinite, Self::At)
    }
}

/// Waits out a send pause; no pause, or an indefinite one, waits forever.
async fn sleep_until_resume(pause: Option<PauseUntil>) {
    match pause {
        Some(PauseUntil::At(deadline)) => tokio::time::sleep_until(deadline).await,
        _ => std::future::pending().await,
    }
}

/// Runs a cancellable future, returning `None` if `cancel` fires first.
async fn cancellable<T, F: std::future::Future<Output = T>>(
    cancel: &CancellationToken,
    future: F,
) -> Option<T> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        value = future => Some(value),
    }
}

/// Runs a cancellable socket send, returning `Ok(None)` if cancelled first.
async fn send_cancellable<T, F: std::future::Future<Output = Result<T, WsError>>>(
    cancel: &CancellationToken,
    send: F,
) -> Result<Option<T>, WsError> {
    cancellable(cancel, send).await.transpose()
}

enum Disconnect {
    /// Local credentials are gone or were rejected over HTTPS.
    Revoked,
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

/// Rejected connection attempts after which automatic attempts stop (ADR-042).
const AUTH_FAILURE_LIMIT: u8 = 3;

/// The ADR-042 count of one driver. A new driver (explicit retry or lifecycle
/// resume) starts from zero, so a stale count can never stop a successor.
#[derive(Default)]
struct AuthFailures {
    /// An earlier `4001` or upgrade Unauthorized already asked for a refresh. Every
    /// later attempt then uses a token from a completed HTTPS refresh: the driver's
    /// own, or an in-band or external rotation that made a refresh unnecessary.
    refresh_requested: bool,
    /// Rejected attempts that used such a token.
    count: u8,
}

impl AuthFailures {
    /// Records one rejected attempt. The first only asks for a refresh; returns
    /// whether the bound is reached.
    fn reject(&mut self) -> bool {
        if self.refresh_requested {
            self.count = self.count.saturating_add(1);
        } else {
            self.refresh_requested = true;
        }
        self.count >= AUTH_FAILURE_LIMIT
    }
}

/// Local wake-ups for a connected loop, besides inbound frames.
struct Wakeups<'a> {
    /// Signalled when a pending send is queued or requeued.
    outbound: &'a Notify,
    /// End of the current `rate_limited` wait. It outlives the socket so a reconnect
    /// cannot cut it short (PRO-018).
    send_pause: Option<PauseUntil>,
    /// The last socket was still pacing sends; the next one keeps pacing until the
    /// queue drains instead of bursting it again after catch-up.
    paced: bool,
    /// The socket received `sync.caught_up`, which resets the ADR-042 count. An
    /// upgrade, a refresh, a send or a timer never does.
    caught_up: bool,
}

struct Driver<A, B: AccountApi> {
    api: A,
    account: Arc<AccountService<B>>,
    store: StoreHandle,
    session: SessionStamp,
    changes: broadcast::Sender<ChatChange>,
    state: watch::Sender<SyncState>,
    cancel: CancellationToken,
}

impl<A: ChatApi, B: AccountApi> Driver<A, B> {
    /// A storage write of this session; `None` once it ended, and nothing was written.
    async fn write<T: Send + 'static>(
        &self,
        op: impl FnOnce(&mut relay_storage::Store) -> Result<T, relay_storage::StorageError>
        + Send
        + 'static,
    ) -> Result<Option<T>, CoreError> {
        let current = still_current(self.account.clone(), self.session, self.cancel.clone());
        self.store.run_if(current, op).await
    }

    async fn run<T: SyncTransport>(self, transport: T, outbound: Arc<Notify>) {
        let mut reconnect = Reconnector::default();
        let clock = tokio::time::Instant::now();
        let random = RandomState::new();
        let mut refresh_required = false;
        let mut used_access = None;
        let mut sample = 0_u64;
        let mut auth = AuthFailures::default();
        let mut wakeups = Wakeups {
            outbound: &outbound,
            send_pause: None,
            paced: false,
            caught_up: false,
        };
        loop {
            self.state.send_replace(SyncState::Connecting);
            let setup = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return,
                result = async {
                    let cursor = self.store.run(|s| s.cursor()).await?;
                    let mut machine = SyncMachine::for_user(cursor, self.session.identity.user_id);
                    let mut conversations = HashMap::new();
                    let Some(_) = self
                        .load_pending(&mut machine, &mut conversations)
                        .await?
                    else {
                        return Ok((machine, conversations));
                    };
                    Ok::<_, CoreError>((machine, conversations))
                } => result,
            };
            let setup = match setup {
                Ok((machine, conversations)) => {
                    if self.cancel.is_cancelled() {
                        return;
                    }
                    if !refresh_required {
                        match cancellable(&self.cancel, self.account.access_token(self.session))
                            .await
                        {
                            Some(Ok(access)) if access.is_empty() => {
                                // Offline provisional restore has no access token: refresh
                                // under backoff before any WebSocket upgrade attempt.
                                refresh_required = true;
                                used_access = Some(access);
                                Ok((machine, conversations, String::new()))
                            }
                            Some(Ok(access)) => Ok((machine, conversations, access)),
                            Some(Err(error)) => Err(error),
                            None => return,
                        }
                    } else {
                        Ok((machine, conversations, String::new()))
                    }
                }
                Err(error) => Err(error),
            };
            let setup = match setup {
                Ok((machine, conversations, _)) if refresh_required => {
                    // Complete an already-started HTTPS rotation so the single-use
                    // replacement token is committed and published before pause exits,
                    // unless another task already rotated since `used_access` was tried.
                    match self
                        .account
                        .refresh_if_access_unchanged(
                            self.session,
                            used_access.as_deref(),
                            &self.cancel,
                        )
                        .await
                    {
                        Ok(Some(access)) => {
                            refresh_required = false;
                            // Any token produced by a completed HTTPS refresh (including
                            // pre-connect refresh of an offline provisional session) starts
                            // the ADR-042 post-refresh rejection sequence.
                            auth.refresh_requested = true;
                            if self.cancel.is_cancelled() {
                                return;
                            }
                            Ok((machine, conversations, access))
                        }
                        Ok(None) => return,
                        Err(error) => {
                            if self.cancel.is_cancelled() {
                                return;
                            }
                            Err(error)
                        }
                    }
                }
                other => other,
            };
            if self.cancel.is_cancelled() {
                return;
            }
            let result = match setup {
                Ok((mut machine, mut conversations, access)) => {
                    used_access = Some(access.clone());
                    let connection = tokio::select! {
                        biased;
                        _ = self.cancel.cancelled() => return,
                        result = transport.connect(access.clone()) => result,
                    };
                    match connection {
                        Ok((sender, mut receiver)) => {
                            reconnect.on_connected(clock.elapsed());
                            self.state.send_replace(SyncState::CatchingUp);
                            let result = self
                                .connected(
                                    &mut machine,
                                    &mut conversations,
                                    &sender,
                                    &mut receiver,
                                    &mut wakeups,
                                    &access,
                                )
                                .await;
                            if std::mem::take(&mut wakeups.caught_up) {
                                auth = AuthFailures::default();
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
                Err(error) if error.is_credential_rejection() => Disconnect::Revoked,
                Err(_) => Disconnect::Retry(None),
            };
            let retry_after = match result {
                Disconnect::Stop => return,
                Disconnect::Revoked | Disconnect::Socket(WsError::SessionRevoked) => {
                    // 4002 clears the local session, stops reconnecting and signals
                    // sign-out, with no further check (`CE-043`, `PRO-020`).
                    self.account.clear_if(self.session).await;
                    self.state.send_replace(SyncState::SignedOut);
                    return;
                }
                Disconnect::Socket(WsError::UnsupportedVersion) => {
                    // An app update, not a sign-out: keep the stored session and
                    // stop reconnecting (`CE-043`, `PRO-020`, `UID-022`).
                    self.state.send_replace(SyncState::UpdateRequired);
                    return;
                }
                Disconnect::Socket(WsError::Replaced) => {
                    // Not a sign-out and not a retry: keep the stored session, cursor
                    // and pending sends, and stop without a refresh (`CE-043`,
                    // `PRO-020`, ADR-040).
                    self.state.send_replace(SyncState::Replaced);
                    return;
                }
                _ if self.cancel.is_cancelled() => return,
                Disconnect::Socket(WsError::Unauthorized) => {
                    let current = self.account.access_token(self.session).await.ok();
                    // ADR-042: stop at the third rejected attempt that used a refreshed
                    // token, keeping the session, cursor and pending sends. Transport
                    // errors never reach this arm. A session that is gone or replaced
                    // takes the sign-out path below instead.
                    if current.is_some() && auth.reject() {
                        self.state.send_replace(SyncState::ConnectionFailed);
                        return;
                    }
                    // A token rotated during this connection (in-band refresh) is
                    // tried on reconnect before spending another single-use refresh.
                    refresh_required = current.is_none() || current == used_access;
                    None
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
                _ = self.cancel.cancelled() => return,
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
        wakeups: &mut Wakeups<'_>,
        access: &str,
    ) -> Disconnect {
        let result = self
            .connected_inner(machine, conversations, sender, receiver, wakeups, access)
            .await;
        wakeups.paced = machine.is_pacing();
        match result {
            Ok(result) => result,
            Err(
                error @ (Disconnect::Revoked
                | Disconnect::Socket(
                    WsError::SessionRevoked | WsError::UnsupportedVersion | WsError::Replaced,
                )),
            ) => error,
            Err(_) if self.cancel.is_cancelled() => Disconnect::Stop,
            Err(error) => error,
        }
    }

    async fn connected_inner<S: SyncSender, R: SyncReceiver>(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
        sender: &S,
        receiver: &mut R,
        wakeups: &mut Wakeups<'_>,
        access: &str,
    ) -> Result<Disconnect, Disconnect> {
        if self.cancel.is_cancelled() {
            return Ok(Disconnect::Stop);
        }
        let mut sessions = self.account.session_stream();
        sessions.borrow_and_update();
        let Some(current) =
            cancellable(&self.cancel, self.account.access_token(self.session)).await
        else {
            return Ok(Disconnect::Stop);
        };
        let current = current?;
        if current != access
            && send_cancellable(
                &self.cancel,
                sender.send_auth_refresh(relay_protocol::AuthRefresh {
                    access_token: current,
                }),
            )
            .await?
            .is_none()
        {
            return Ok(Disconnect::Stop);
        }
        let Some(refresh_at) =
            cancellable(&self.cancel, self.account.refresh_at(self.session)).await
        else {
            return Ok(Disconnect::Stop);
        };
        let mut refresh_at = refresh_at?;
        let mut cache = HashMap::new();
        let mut requests = HashMap::new();
        let mut read_requests = ReadRequests::default();
        if wakeups.send_pause.is_some() {
            // The previous socket failed mid-wait; this one still owes the rest of it.
            machine.handle(Input::SendsPaused);
        } else if wakeups.paced {
            // Nothing can be in flight before catch-up, so this emits no send yet.
            machine.handle(Input::PaceSends);
        }
        let mut actions: VecDeque<_> = machine.handle(Input::Connected).into();
        let mut publish_live = false;
        let mut snapshot_head = None;
        // Answer deadline for the paced send in flight, keyed by its attempt (PRO-027's
        // dead-connection bound; no rule sets a separate send timeout).
        let mut answer_deadline: Option<((ClientMessageId, u64), tokio::time::Instant)> = None;
        loop {
            while let Some(action) = actions.pop_front() {
                if self.cancel.is_cancelled() {
                    return Ok(Disconnect::Stop);
                }
                match action {
                    Action::SendHello { cursor } => {
                        if send_cancellable(&self.cancel, sender.send_hello(SyncHello { cursor }))
                            .await?
                            .is_none()
                        {
                            return Ok(Disconnect::Stop);
                        }
                    }
                    Action::SendAck { cursor } => {
                        if send_cancellable(&self.cancel, sender.send_ack(SyncAck { cursor }))
                            .await?
                            .is_none()
                        {
                            return Ok(Disconnect::Stop);
                        }
                    }
                    Action::SendRead {
                        conversation_id,
                        last_read_sequence,
                    } => {
                        if !send_read_action(
                            &self.cancel,
                            sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await?
                        {
                            return Ok(Disconnect::Stop);
                        }
                    }
                    Action::ApplyBatch { events, new_cursor } => {
                        let required: Vec<_> = events
                            .iter()
                            .filter(|e| {
                                matches!(
                                    e.event_type,
                                    EventType::MessageNew | EventType::ConversationCreated
                                )
                            })
                            .map(|e| e.conversation_id)
                            .collect();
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
                        let rows = match self.ensure_conversations(&required, &conversations).await
                        {
                            Ok(Some(rows)) => Some(rows),
                            Ok(None) => return Ok(Disconnect::Stop),
                            Err(_) if self.cancel.is_cancelled() => {
                                return Ok(Disconnect::Stop);
                            }
                            Err(_) => None,
                        };
                        let applied = match rows {
                            Some(rows) => {
                                if self.cancel.is_cancelled() {
                                    return Ok(Disconnect::Stop);
                                }
                                let own = self.session.identity.user_id;
                                let written = self
                                    .write(move |s| {
                                        s.apply_batch_with_conversations(
                                            &rows, &messages, new_cursor, own,
                                        )
                                    })
                                    .await;
                                match written {
                                    Ok(None) => return Ok(Disconnect::Stop),
                                    written => written.map(|_| ()),
                                }
                            }
                            None => Err(CoreError::Internal),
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
                        read_requests.prune_confirmed(machine);
                    }
                    Action::ResetSnapshot => {
                        let head = snapshot_head.take().ok_or(CoreError::Internal)?;
                        self.state.send_replace(SyncState::CatchingUp);
                        let Some(()) = super::snapshot::reset(
                            &self.api,
                            &self.account,
                            self.session,
                            &self.cancel,
                            &self.store,
                            head,
                            &self.changes,
                        )
                        .await?
                        else {
                            return Ok(Disconnect::Stop);
                        };
                        read_requests.clear();
                        actions.extend(machine.handle(Input::SnapshotApplied { head }));
                    }
                    Action::SendMessage {
                        client_message_id,
                        conversation_id,
                        body,
                    } => {
                        let Some(request) = send_cancellable(
                            &self.cancel,
                            sender.send_message(MessageSend {
                                client_message_id,
                                conversation_id,
                                content_type: "text/plain".into(),
                                body,
                            }),
                        )
                        .await?
                        else {
                            return Ok(Disconnect::Stop);
                        };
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
                        let Some(row) = self
                            .fetch_message(conversation, message_id, sequence_number)
                            .await?
                        else {
                            return Ok(Disconnect::Stop);
                        };
                        if row.sender_id != self.session.identity.user_id
                            || row.client_message_id != client_message_id
                        {
                            return Err(CoreError::Internal.into());
                        }
                        if self.cancel.is_cancelled() {
                            return Ok(Disconnect::Stop);
                        }
                        let own = self.session.identity.user_id;
                        if self
                            .write(move |s| s.upsert_confirmed(&row, own))
                            .await?
                            .is_none()
                        {
                            return Ok(Disconnect::Stop);
                        }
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
                        let written = self
                            .write(move |s| match s.mark_failed(client_message_id, code) {
                                Err(relay_storage::StorageError::Retryable) => Ok(()),
                                result => result,
                            })
                            .await?;
                        if written.is_none() {
                            return Ok(Disconnect::Stop);
                        }
                        let conversation = conversations.remove(&client_message_id);
                        let _ = self.changes.send(ChatChange::PendingChanged(conversation));
                    }
                    Action::PauseSends { retry_after_ms } => {
                        // Wait out the limit on this socket instead of reconnecting;
                        // overlapping limits keep the latest deadline (PRO-018).
                        let until = PauseUntil::after(
                            tokio::time::Instant::now(),
                            Duration::from_millis(retry_after_ms),
                        );
                        wakeups.send_pause =
                            Some(wakeups.send_pause.map_or(until, |at| at.max(until)));
                    }
                    Action::Reconnect { retry_after_ms } => {
                        return Ok(Disconnect::Retry(retry_after_ms));
                    }
                }
            }
            if self.cancel.is_cancelled() {
                return Ok(Disconnect::Stop);
            }
            if publish_live {
                self.state.send_replace(SyncState::Live);
                publish_live = false;
            }
            let watched = machine.paced_send_in_flight();
            if watched != answer_deadline.map(|(attempt, _)| attempt) {
                answer_deadline = watched.map(|attempt| {
                    (
                        attempt,
                        tokio::time::Instant::now() + DEAD_CONNECTION_TIMEOUT,
                    )
                });
            }
            let frame = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return Ok(Disconnect::Stop),
                _ = sleep_until_deadline(refresh_at) => {
                    // Complete an already-started HTTPS rotation so the single-use
                    // replacement token is committed and published before exit.
                    let refreshed = self.account.force_refresh(self.session).await;
                    if self.cancel.is_cancelled() {
                        return Ok(Disconnect::Stop);
                    }
                    if refreshed.is_err() {
                        // Credential rejection already signed out; a transient failure
                        // keeps this socket and falls back to the 4001 refresh path.
                        refresh_at = None;
                        continue;
                    }
                    sessions.borrow_and_update();
                    let Some(next) = self.forward_auth_refresh(sender).await? else {
                        return Ok(Disconnect::Stop);
                    };
                    refresh_at = next;
                    continue;
                }
                changed = sessions.changed() => {
                    changed.map_err(|_| CoreError::NotSignedIn)?;
                    sessions.borrow_and_update();
                    if self.cancel.is_cancelled() {
                        return Ok(Disconnect::Stop);
                    }
                    let Some(next) = self.forward_auth_refresh(sender).await? else {
                        return Ok(Disconnect::Stop);
                    };
                    refresh_at = next;
                    continue;
                }
                _ = sleep_until_resume(wakeups.send_pause) => {
                    wakeups.send_pause = None;
                    actions.extend(machine.handle(Input::SendsResumed));
                    continue;
                }
                _ = sleep_until_deadline(answer_deadline.map(|(_, at)| at)) => {
                    if let Some(((client_message_id, _), _)) = answer_deadline.take() {
                        actions.extend(
                            machine.handle(Input::PacedSendTimedOut { client_message_id }),
                        );
                    }
                    continue;
                }
                result = receiver.recv() => result?,
                _ = wakeups.outbound.notified() => {
                    let Some(loaded) = self.load_pending(machine, conversations).await? else {
                        return Ok(Disconnect::Stop);
                    };
                    actions.extend(loaded);
                    continue;
                }
            };
            if self.cancel.is_cancelled() {
                return Ok(Disconnect::Stop);
            }
            let caught_up = matches!(frame, WireFrame::SyncCaughtUp { .. });
            let frame = match frame {
                WireFrame::Event(event) => {
                    let own_client_message_id = if event.event_type == EventType::MessageNew {
                        let seq = event.sequence_number.ok_or(CoreError::Internal)?;
                        let Some(m) = self
                            .fetch_message(
                                event.conversation_id,
                                event.message_id.ok_or(CoreError::Internal)?,
                                seq,
                            )
                            .await?
                        else {
                            return Ok(Disconnect::Stop);
                        };
                        let own = (m.sender_id == self.session.identity.user_id)
                            .then_some(m.client_message_id);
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
                } => map_wire_error(
                    request_id.map(|id| id.to_string()),
                    payload,
                    &mut requests,
                    &mut read_requests,
                ),
                _ => ServerFrame::Unknown,
            };
            actions.extend(machine.handle(Input::Frame(frame)));
            if caught_up {
                publish_live = true;
                wakeups.caught_up = true;
            }
        }
    }

    async fn forward_auth_refresh<S: SyncSender>(
        &self,
        sender: &S,
    ) -> Result<Option<Option<tokio::time::Instant>>, Disconnect> {
        let Some(access_token) =
            cancellable(&self.cancel, self.account.access_token(self.session)).await
        else {
            return Ok(None);
        };
        let access_token = access_token?;
        if send_cancellable(
            &self.cancel,
            sender.send_auth_refresh(relay_protocol::AuthRefresh { access_token }),
        )
        .await?
        .is_none()
        {
            return Ok(None);
        }
        let Some(next) = cancellable(&self.cancel, self.account.refresh_at(self.session)).await
        else {
            return Ok(None);
        };
        Ok(Some(next?))
    }

    async fn load_pending(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
    ) -> Result<Option<Vec<Action>>, CoreError> {
        let Some(rows) =
            cancellable(&self.cancel, self.store.run(|s| s.list_in_creation_order())).await
        else {
            return Ok(None);
        };
        let mut actions = Vec::new();
        for row in rows?
            .into_iter()
            .filter(|row| row.status == PendingStatus::Pending)
        {
            conversations.insert(row.client_message_id, row.conversation_id);
            let body = String::from_utf8(row.body).map_err(|_| CoreError::Storage)?;
            // Only an explicit persisted requeue makes a failed row pending again.
            actions.extend(machine.handle(Input::UserRetry {
                client_message_id: row.client_message_id,
            }));
            actions.extend(machine.handle(Input::LocalSend {
                client_message_id: row.client_message_id,
                conversation_id: row.conversation_id,
                body,
            }));
        }
        Ok(Some(actions))
    }

    async fn fetch_message(
        &self,
        conversation: ConversationId,
        id: MessageId,
        seq: SequenceNumber,
    ) -> Result<Option<ConfirmedMessage>, CoreError> {
        let before = seq.next().map_err(|_| CoreError::Internal)?;
        let Some(page) = self
            .account
            .with_session_access_cancellable(self.session, Some(&self.cancel), |access| {
                self.api.history(
                    access,
                    conversation,
                    HistoryQuery {
                        before: Some(before),
                        limit: Some(1),
                    },
                )
            })
            .await?
        else {
            return Ok(None);
        };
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
        Ok(Some(ConfirmedMessage {
            id: m.id,
            conversation_id: conversation,
            sender_id: m.sender_id,
            client_message_id: m.client_message_id,
            sequence_number: seq,
            body,
            created_at: m.created_at,
            parked: m.parked,
        }))
    }

    /// Fetches summaries missing locally for `ids`. Message conversations must
    /// exist (messages reference them); a `conversation.created` ID absent from
    /// the server list is skipped rather than stalling the event stream.
    async fn ensure_conversations(
        &self,
        ids: &[ConversationId],
        with_messages: &[ConversationId],
    ) -> Result<Option<Vec<ConversationRow>>, CoreError> {
        if self.cancel.is_cancelled() {
            return Ok(None);
        }
        if ids.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let Some(local) = cancellable(&self.cancel, self.store.run(|s| s.conversations())).await
        else {
            return Ok(None);
        };
        let local = local?;
        let missing: Vec<_> = ids
            .iter()
            .filter(|id| !local.iter().any(|c| c.id == **id))
            .copied()
            .collect();
        if missing.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let mut rows: Vec<ConversationRow> = Vec::new();
        let mut cursor = None;
        loop {
            let Some(page) = self
                .account
                .with_session_access_cancellable(self.session, Some(&self.cancel), |access| {
                    self.api.list_conversations(access, cursor.clone())
                })
                .await?
            else {
                return Ok(None);
            };
            for summary in page.conversations {
                let row = conversation_row(summary);
                if missing.contains(&row.id) && !rows.iter().any(|r| r.id == row.id) {
                    rows.push(row);
                }
            }
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => {
                    let found = |id: &ConversationId| {
                        local.iter().any(|c| c.id == *id) || rows.iter().any(|r| r.id == *id)
                    };
                    if !with_messages.iter().all(found) {
                        return Err(CoreError::Internal);
                    }
                    return Ok(Some(rows));
                }
            }
        }
    }
}

#[derive(Default)]
struct ReadRequests {
    by_conv: HashMap<ConversationId, (String, SequenceNumber)>,
    by_req: HashMap<String, ConversationId>,
}

impl ReadRequests {
    fn insert(
        &mut self,
        request_id: String,
        conversation_id: ConversationId,
        last_read_sequence: SequenceNumber,
    ) {
        if let Some((old_request_id, _)) = self
            .by_conv
            .insert(conversation_id, (request_id.clone(), last_read_sequence))
        {
            self.by_req.remove(&old_request_id);
        }
        if let Some(prev_conv) = self.by_req.insert(request_id, conversation_id)
            && prev_conv != conversation_id
        {
            self.by_conv.remove(&prev_conv);
        }
    }

    fn take_by_request(&mut self, request_id: &str) -> Option<(ConversationId, SequenceNumber)> {
        let conversation_id = self.by_req.remove(request_id)?;
        let (_, last_read_sequence) = self.by_conv.remove(&conversation_id)?;
        Some((conversation_id, last_read_sequence))
    }

    fn prune_confirmed(&mut self, machine: &SyncMachine) {
        let confirmed: Vec<_> = self
            .by_conv
            .iter()
            .filter_map(|(conversation_id, (_, seq))| {
                (machine.receipt_state(*conversation_id).synced_read_sequence >= *seq)
                    .then_some(*conversation_id)
            })
            .collect();
        for conversation_id in confirmed {
            if let Some((request_id, _)) = self.by_conv.remove(&conversation_id) {
                self.by_req.remove(&request_id);
            }
        }
    }

    fn clear(&mut self) {
        self.by_conv.clear();
        self.by_req.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        debug_assert_eq!(self.by_conv.len(), self.by_req.len());
        self.by_conv.len()
    }
}

async fn send_read_action<S: SyncSender>(
    cancel: &CancellationToken,
    sender: &S,
    conversation_id: ConversationId,
    last_read_sequence: SequenceNumber,
    read_requests: &mut ReadRequests,
) -> Result<bool, Disconnect> {
    let Some(request) = send_cancellable(
        cancel,
        sender.send_conversation_read(ConversationRead {
            conversation_id,
            last_read_sequence,
        }),
    )
    .await?
    else {
        return Ok(false);
    };
    read_requests.insert(request, conversation_id, last_read_sequence);
    Ok(true)
}

fn map_wire_error(
    request_id: Option<String>,
    payload: ErrorFrame,
    requests: &mut HashMap<String, ClientMessageId>,
    read_requests: &mut ReadRequests,
) -> ServerFrame {
    if let Some(client_message_id) = request_id.as_deref().and_then(|id| requests.remove(id)) {
        ServerFrame::Error {
            client_message_id: Some(client_message_id),
            payload,
        }
    } else if let Some((conversation_id, last_read_sequence)) = request_id
        .as_deref()
        .and_then(|id| read_requests.take_by_request(id))
    {
        ServerFrame::ReadError {
            conversation_id,
            last_read_sequence,
            payload,
        }
    } else {
        ServerFrame::Error {
            client_message_id: None,
            payload,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::{PauseUntil, ReadRequests, map_wire_error, send_read_action};
    use crate::chat::ports::SyncSender;
    use relay_domain::{ConversationId, EventSeq, SequenceNumber, UserId};
    use relay_network::ws::WsError;
    use relay_protocol::{
        AuthRefresh, ConversationRead, ErrorCode, ErrorFrame, Event, EventType, MessageSend,
        SyncAck, SyncCaughtUp, SyncHello,
    };
    use relay_sync::{Action, Input, ServerFrame, SyncMachine};
    use std::{collections::HashMap, sync::Mutex, time::Duration};
    use tokio_util::sync::CancellationToken;

    struct ReadRecordingSender {
        reads: Mutex<Vec<ConversationRead>>,
    }

    impl SyncSender for ReadRecordingSender {
        async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
            unreachable!()
        }
        async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_conversation_read(&self, read: ConversationRead) -> Result<String, WsError> {
            let id = format!("read-{}", self.reads.lock().unwrap().len() + 1);
            self.reads.lock().unwrap().push(read);
            Ok(id)
        }
        async fn send_auth_refresh(&self, _: AuthRefresh) -> Result<(), WsError> {
            Ok(())
        }
        async fn close(&self) -> Result<(), WsError> {
            Ok(())
        }
    }

    #[tokio::test]
    async fn send_read_action_transmits_and_correlates_read_errors() {
        let own: UserId = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let conv: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        let mut machine = SyncMachine::for_user(EventSeq(0), own);
        machine.handle(Input::Connected);
        machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));
        let actions = machine.handle(Input::LocalRead {
            conversation_id: conv,
            last_read_sequence: SequenceNumber(5),
        });
        assert!(
            actions
                == vec![Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                }]
        );

        let sender = ReadRecordingSender {
            reads: Mutex::new(Vec::new()),
        };
        let cancel = CancellationToken::new();
        let mut requests = HashMap::new();
        let mut read_requests = ReadRequests::default();
        for action in actions {
            if let Action::SendRead {
                conversation_id,
                last_read_sequence,
            } = action
            {
                assert!(matches!(
                    send_read_action(
                        &cancel,
                        &sender,
                        conversation_id,
                        last_read_sequence,
                        &mut read_requests,
                    )
                    .await,
                    Ok(true)
                ));
            }
        }
        assert_eq!(
            sender.reads.lock().unwrap().as_slice(),
            &[ConversationRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(5),
            }]
        );

        let frame = map_wire_error(
            Some("read-1".into()),
            ErrorFrame::rate_limited("slow down", 150),
            &mut requests,
            &mut read_requests,
        );
        assert!(
            machine.handle(Input::Frame(frame))
                == vec![Action::PauseSends {
                    retry_after_ms: 150
                }]
        );
        let resumed = machine.handle(Input::SendsResumed);
        assert!(
            resumed
                == vec![Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                }]
        );
        assert!(matches!(
            send_read_action(
                &cancel,
                &sender,
                conv,
                SequenceNumber(5),
                &mut read_requests
            )
            .await,
            Ok(true)
        ));
        let forbidden = map_wire_error(
            Some("read-2".into()),
            ErrorFrame::new(ErrorCode::Forbidden, "not a member"),
            &mut requests,
            &mut read_requests,
        );
        assert!(machine.handle(Input::Frame(forbidden)).is_empty());
    }

    #[test]
    fn unrepresentable_pause_never_ends_before_the_hint() {
        let now = tokio::time::Instant::now();
        let wait = Duration::from_millis(200);
        assert_eq!(PauseUntil::after(now, wait), PauseUntil::At(now + wait));
        // PRO-018: an overflowing deadline must not shrink to a shorter fallback.
        assert_eq!(
            PauseUntil::after(now, Duration::MAX),
            PauseUntil::Indefinite
        );
        assert!(PauseUntil::Indefinite > PauseUntil::At(now + Duration::from_secs(1 << 40)));
        match PauseUntil::after(now, Duration::from_millis(u64::MAX)) {
            PauseUntil::At(at) => assert!(at - now >= Duration::from_millis(u64::MAX)),
            PauseUntil::Indefinite => {}
        }
    }

    #[tokio::test]
    async fn read_requests_stay_bounded_after_1000_unanswered_reads_and_confirmations() {
        let own: UserId = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let conv1: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        let conv2: ConversationId = "00000000-0000-0000-0000-000000000011".parse().unwrap();
        let sender = ReadRecordingSender {
            reads: Mutex::new(Vec::new()),
        };
        let cancel = CancellationToken::new();
        let mut requests = HashMap::new();
        let mut read_requests = ReadRequests::default();
        let mut machine = SyncMachine::for_user(EventSeq(0), own);
        machine.handle(Input::Connected);
        machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));

        // 1000 reads in one chat with no server answers keep at most one tracked entry.
        for seq in 1..=1000 {
            for action in machine.handle(Input::LocalRead {
                conversation_id: conv1,
                last_read_sequence: SequenceNumber(seq),
            }) {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = action
                {
                    assert!(matches!(
                        send_read_action(
                            &cancel,
                            &sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await,
                        Ok(true)
                    ));
                }
            }
            assert_eq!(read_requests.len(), 1);
        }

        // A second chat with unanswered reads adds at most one more entry.
        for seq in 1..=10 {
            for action in machine.handle(Input::LocalRead {
                conversation_id: conv2,
                last_read_sequence: SequenceNumber(seq),
            }) {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = action
                {
                    assert!(matches!(
                        send_read_action(
                            &cancel,
                            &sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await,
                        Ok(true)
                    ));
                }
            }
        }
        assert_eq!(read_requests.len(), 2);

        // Confirmation via own MessageRead event removes conv1's tracked entry.
        assert!(matches!(
            machine
                .handle(Input::Frame(ServerFrame::Event {
                    event: Event {
                        event_seq: EventSeq(1),
                        event_type: EventType::MessageRead,
                        conversation_id: conv1,
                        message_id: None,
                        sequence_number: Some(SequenceNumber(1000)),
                        actor_id: Some(own),
                    },
                    own_client_message_id: None,
                }))
                .as_slice(),
            [Action::ApplyBatch { .. }]
        ));
        machine.handle(Input::BatchApplied { up_to: EventSeq(1) });
        read_requests.prune_confirmed(&machine);
        assert_eq!(read_requests.len(), 1);

        // Lower server cursor does not remove conv2 (tracked at 10).
        machine.handle(Input::SyncedRead {
            conversation_id: conv2,
            last_read_sequence: SequenceNumber(5),
        });
        read_requests.prune_confirmed(&machine);
        assert_eq!(read_requests.len(), 1);

        // Server cursor >= tracked removes conv2.
        machine.handle(Input::SyncedRead {
            conversation_id: conv2,
            last_read_sequence: SequenceNumber(12),
        });
        read_requests.prune_confirmed(&machine);
        assert_eq!(read_requests.len(), 0);

        // Replaced old request id ("read-1") is no longer tracked; only "read-1010" was tracked for conv2.
        let stale = map_wire_error(
            Some("read-1".into()),
            ErrorFrame::new(ErrorCode::Forbidden, "stale"),
            &mut requests,
            &mut read_requests,
        );
        assert!(matches!(
            stale,
            ServerFrame::Error {
                client_message_id: None,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn read_requests_late_error_for_replaced_request_does_not_touch_newer_intent() {
        let own: UserId = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let conv: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        let sender = ReadRecordingSender {
            reads: Mutex::new(Vec::new()),
        };
        let cancel = CancellationToken::new();
        let mut requests = HashMap::new();
        let mut read_requests = ReadRequests::default();
        let mut machine = SyncMachine::for_user(EventSeq(0), own);
        machine.handle(Input::Connected);
        machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));

        // Send seq=5 ("read-1"), then replace with seq=10 ("read-2").
        for seq in [5, 10] {
            for action in machine.handle(Input::LocalRead {
                conversation_id: conv,
                last_read_sequence: SequenceNumber(seq),
            }) {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = action
                {
                    assert!(matches!(
                        send_read_action(
                            &cancel,
                            &sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await,
                        Ok(true)
                    ));
                }
            }
        }
        assert_eq!(read_requests.len(), 1);

        // Late error for "read-1" must not produce ReadError or touch seq=10 or remove "read-2".
        let late = map_wire_error(
            Some("read-1".into()),
            ErrorFrame::new(ErrorCode::Forbidden, "late error"),
            &mut requests,
            &mut read_requests,
        );
        assert!(matches!(
            late,
            ServerFrame::Error {
                client_message_id: None,
                ..
            }
        ));
        assert!(machine.handle(Input::Frame(late)).is_empty());
        assert_eq!(
            machine.receipt_state(conv).target_read_sequence,
            SequenceNumber(10)
        );
        assert_eq!(read_requests.len(), 1);

        // Reconnect still retries seq=10, and a fresh connection starts with empty ReadRequests.
        machine.handle(Input::Disconnected);
        let mut fresh_read_requests = ReadRequests::default();
        assert_eq!(fresh_read_requests.len(), 0);
        machine.handle(Input::Connected);
        let actions = machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));
        assert!(
            actions
                == vec![Action::SendRead {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(10),
                }]
        );
        assert!(matches!(
            send_read_action(
                &cancel,
                &sender,
                conv,
                SequenceNumber(10),
                &mut fresh_read_requests
            )
            .await,
            Ok(true)
        ));
        assert_eq!(fresh_read_requests.len(), 1);
    }

    #[tokio::test]
    async fn read_requests_replaced_rate_limit_rotates_and_delivers_all_reads_within_bound() {
        let own: UserId = "00000000-0000-0000-0000-000000000001".parse().unwrap();
        let chat_count = 25usize;
        let bucket = 7usize;
        let chats: Vec<ConversationId> = (10..10 + chat_count as u64)
            .map(|n| format!("00000000-0000-0000-0000-{n:012}").parse().unwrap())
            .collect();
        let sender = ReadRecordingSender {
            reads: Mutex::new(Vec::new()),
        };
        let cancel = CancellationToken::new();
        let mut requests = HashMap::new();
        let mut read_requests = ReadRequests::default();
        let mut machine = SyncMachine::for_user(EventSeq(0), own);
        let mut expected = HashMap::new();
        for (idx, &cid) in chats.iter().enumerate() {
            let seq = SequenceNumber((idx + 1) as u64);
            expected.insert(cid, seq);
            machine.handle(Input::LocalRead {
                conversation_id: cid,
                last_read_sequence: seq,
            });
        }
        machine.handle(Input::Connected);

        let mut received: HashMap<ConversationId, SequenceNumber> = HashMap::new();
        let mut actions = machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));
        let mut pauses = 0usize;

        loop {
            let mut wave = Vec::new();
            for action in actions {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = action
                {
                    assert!(matches!(
                        send_read_action(
                            &cancel,
                            &sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await,
                        Ok(true)
                    ));
                    let req_id = format!("read-{}", sender.reads.lock().unwrap().len());
                    wave.push((req_id, conversation_id, last_read_sequence));
                }
            }
            if wave.is_empty() {
                break;
            }
            let admitted = bucket.min(wave.len());
            for &(_, cid, seq) in &wave[..admitted] {
                let entry = received.entry(cid).or_insert(SequenceNumber(0));
                *entry = (*entry).max(seq);
            }
            if received == expected || wave.len() <= bucket {
                break;
            }

            // A1 is rejected by the server, then A2 replaces A1 in ReadRequests before the error arrives.
            let (a1_req_id, rej_cid, rej_seq) = wave[bucket].clone();
            let a2_seq = SequenceNumber(rej_seq.0 + 100);
            expected.insert(rej_cid, a2_seq);
            for action in machine.handle(Input::LocalRead {
                conversation_id: rej_cid,
                last_read_sequence: a2_seq,
            }) {
                if let Action::SendRead {
                    conversation_id,
                    last_read_sequence,
                } = action
                {
                    assert!(matches!(
                        send_read_action(
                            &cancel,
                            &sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await,
                        Ok(true)
                    ));
                }
            }

            let frame = map_wire_error(
                Some(a1_req_id),
                ErrorFrame::rate_limited("frame limit", 50),
                &mut requests,
                &mut read_requests,
            );
            assert!(matches!(
                frame,
                ServerFrame::Error {
                    client_message_id: None,
                    ..
                }
            ));
            assert!(
                machine.handle(Input::Frame(frame))
                    == vec![Action::PauseSends { retry_after_ms: 50 }]
            );
            assert_eq!(machine.receipt_state(rej_cid).target_read_sequence, a2_seq);
            assert!(read_requests.len() <= chat_count);

            pauses += 1;
            assert!(pauses <= chat_count, "starved after {pauses} pauses");
            actions = machine.handle(Input::SendsResumed);
        }

        assert_eq!(received, expected);
        assert!(pauses <= chat_count);
    }
}
