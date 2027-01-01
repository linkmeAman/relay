//! Connect the sync state machine to transport and durable storage.
use super::{
    contact_fetch::{ContactFetch, Outcome as ContactOutcome},
    conversation_row,
    ports::{ChatApi, SyncReceiver, SyncSender, SyncTransport},
    store::StoreHandle,
};
use crate::{
    AccountApi, AccountService, CoreError, SessionIdentity,
    account::session::{SessionSnapshot, SessionStamp},
};
use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_network::ws::{DEAD_CONNECTION_TIMEOUT, Reconnector, ServerFrame as WireFrame, WsError};
use relay_protocol::{
    ConversationRead, ErrorCode, ErrorFrame, EventType, MessageSend, SyncAck, SyncHello,
    http::{ConversationListResponse, HistoryQuery},
};
use relay_storage::{
    CommittedConversation, ConfirmedMessage, ConversationRow, DeletedAuthor, PendingStatus,
    ReceiptEvent, ReceiptKind,
};
use relay_sync::{Action, Input, ServerFrame, SyncMachine};
use std::{
    collections::{HashMap, HashSet, VecDeque, hash_map::RandomState},
    future::Future,
    hash::BuildHasher,
    pin::Pin,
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
    /// `UID-023`). The driver also stops after two snapshot attempts without
    /// durable event progress (ADR-056).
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
pub(crate) enum PauseUntil {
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

    /// Time left, `None` once the wait is over.
    fn remaining(self) -> Option<Duration> {
        match self {
            Self::At(at) => at
                .checked_duration_since(tokio::time::Instant::now())
                .filter(|left| !left.is_zero()),
            Self::Indefinite => Some(Duration::from_millis(u64::MAX)),
        }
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

enum SendOutcome<T> {
    Sent(T),
    SocketEnded,
    Cancelled,
}

/// Runs a cancellable socket send, distinguishing cancellation from a closed socket.
async fn send_cancellable<T, F: std::future::Future<Output = Result<T, WsError>>>(
    cancel: &CancellationToken,
    send: F,
) -> Result<SendOutcome<T>, WsError> {
    match cancellable(cancel, send).await {
        None => Ok(SendOutcome::Cancelled),
        Some(Ok(value)) => Ok(SendOutcome::Sent(value)),
        Some(Err(WsError::ConnectionClosed)) => Ok(SendOutcome::SocketEnded),
        Some(Err(err)) => Err(err),
    }
}

fn apply_drain_delay<'a>(
    items: impl IntoIterator<Item = &'a Action>,
    wakeups: &mut Wakeups<'_>,
    delay: &mut Option<u64>,
) {
    for action in items {
        match *action {
            Action::PauseSends { retry_after_ms } => {
                wakeups.limit_sends(retry_after_ms);
            }
            Action::Reconnect {
                retry_after_ms: Some(ms),
            } => {
                wakeups.limit_connect(ms);
                *delay = Some(delay.map_or(ms, |current| current.max(ms)));
            }
            _ => {}
        }
    }
}

/// Drains inbound frames after a send reports `ConnectionClosed` until the
/// terminal close reason arrives, preserving rate limits and terminal read rejections.
#[allow(clippy::too_many_arguments)]
async fn drain_after_failed_send<R: SyncReceiver, F, Fut>(
    cancel: &CancellationToken,
    receiver: &mut R,
    machine: &mut SyncMachine,
    actions: VecDeque<Action>,
    requests: &mut HashMap<String, ClientMessageId>,
    read_requests: &mut ReadRequests,
    wakeups: &mut Wakeups<'_>,
    mut end_read: F,
) -> Result<Disconnect, Disconnect>
where
    F: FnMut(ConversationId, SequenceNumber) -> Fut,
    Fut: Future<Output = Result<Option<()>, CoreError>>,
{
    let mut delay = None;
    apply_drain_delay(&actions, wakeups, &mut delay);

    loop {
        let Some(result) = cancellable(cancel, receiver.recv()).await else {
            return Ok(Disconnect::Stop);
        };
        match result {
            Ok(WireFrame::Error {
                request_id,
                payload,
            }) if payload.code == ErrorCode::RateLimited => {
                let retry_after_ms = payload.retry_after_ms;
                let mapped = map_wire_error(
                    request_id.map(|id| id.to_string()),
                    payload,
                    requests,
                    read_requests,
                );
                let next = machine.handle(Input::Frame(mapped));
                if next.is_empty() {
                    apply_drain_delay(&[Action::Reconnect { retry_after_ms }], wakeups, &mut delay);
                } else {
                    apply_drain_delay(&next, wakeups, &mut delay);
                }
            }
            Ok(WireFrame::Error {
                request_id,
                payload,
            }) if matches!(
                payload.code,
                ErrorCode::Forbidden | ErrorCode::InvalidFrame | ErrorCode::IdempotencyConflict
            ) && request_id
                .as_ref()
                .is_some_and(|id| read_requests.by_req.contains_key(&id.to_string())) =>
            {
                let mapped = map_wire_error(
                    request_id.map(|id| id.to_string()),
                    payload,
                    requests,
                    read_requests,
                );
                for action in machine.handle(Input::Frame(mapped)) {
                    if let Action::MarkReadFailed {
                        conversation_id,
                        last_read_sequence,
                    } = action
                        && end_read(conversation_id, last_read_sequence)
                            .await?
                            .is_none()
                    {
                        return Ok(Disconnect::Stop);
                    }
                }
            }
            Ok(_) => continue,
            Err(WsError::Replaced) => return Ok(Disconnect::Socket(WsError::Replaced)),
            Err(WsError::SessionRevoked) => return Ok(Disconnect::Socket(WsError::SessionRevoked)),
            Err(WsError::UnsupportedVersion) => {
                return Ok(Disconnect::Socket(WsError::UnsupportedVersion));
            }
            Err(WsError::Unauthorized) => return Ok(Disconnect::Unauthorized(delay)),
            Err(WsError::Closed(4009)) => {
                wakeups.paced = true;
                return Ok(Disconnect::Retry(delay));
            }
            Err(_) => return Ok(Disconnect::Retry(delay)),
        }
    }
}

enum Disconnect {
    /// Local credentials are gone or were rejected over HTTPS.
    Revoked,
    Retry(Option<u64>),
    Socket(WsError),
    /// `4001` delivered after a `rate_limited` reconnect request; keeps the delay
    /// so auth recovery cannot cut the server's wait short (`PRO-018`).
    Unauthorized(Option<u64>),
    SnapshotLimit,
    Stop,
}

impl From<CoreError> for Disconnect {
    fn from(_: CoreError) -> Self {
        Self::Retry(None)
    }
}

impl From<WsError> for Disconnect {
    fn from(error: WsError) -> Self {
        match error {
            WsError::Unauthorized => Self::Unauthorized(None),
            other => Self::Socket(other),
        }
    }
}

/// Rejected connection attempts after which automatic attempts stop (ADR-042).
const AUTH_FAILURE_LIMIT: u8 = 3;
const RESET_MAX_ATTEMPTS: u8 = 2;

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
    /// Signalled when a pending send is queued or requeued, or a chat is marked read.
    outbound: &'a Notify,
    /// End of the current `rate_limited` wait. It outlives the socket so a reconnect
    /// cannot cut it short (PRO-018).
    send_pause: Option<PauseUntil>,
    /// `AccountService::send_pause` and `AccountService::connect_pause`.
    shared_pause: Arc<std::sync::Mutex<HashMap<UserId, PauseUntil>>>,
    connect_pause: Arc<std::sync::Mutex<Option<PauseUntil>>>,
    user_id: UserId,
    snapshots: u8,
    /// The last socket was still pacing sends; the next one keeps pacing until the
    /// queue drains instead of bursting it again after catch-up.
    paced: bool,
    /// The socket received `sync.caught_up`, which resets the ADR-042 count. An
    /// upgrade, a refresh, a send or a timer never does.
    caught_up: bool,
    /// The receipt repair is due and has not been tried since this connection started or
    /// last got a new access token.
    repair_due: bool,
}

impl Wakeups<'_> {
    /// Waits out a limit on sends on this socket and in this user's next drivers;
    /// overlapping limits keep the latest deadline (PRO-018).
    fn limit_sends(&mut self, ms: u64) {
        let until = PauseUntil::after(tokio::time::Instant::now(), Duration::from_millis(ms));
        let mut shared = self.shared_pause.lock().unwrap_or_else(|e| e.into_inner());
        shared
            .entry(self.user_id)
            .and_modify(|at| *at = (*at).max(until))
            .or_insert(until);
        self.send_pause = Some(self.send_pause.map_or(until, |at| at.max(until)));
    }

    /// Keeps every later connection of this engine back until the latest such deadline.
    fn limit_connect(&mut self, ms: u64) {
        let until = PauseUntil::after(tokio::time::Instant::now(), Duration::from_millis(ms));
        let mut shared = self.connect_pause.lock().unwrap_or_else(|e| e.into_inner());
        *shared = Some(shared.map_or(until, |at| at.max(until)));
    }

    /// Time left before a connection may be opened; an expired limit is removed.
    fn connect_wait(&self) -> Option<Duration> {
        let mut shared = self.connect_pause.lock().unwrap_or_else(|e| e.into_inner());
        let wait = shared.and_then(PauseUntil::remaining);
        if wait.is_none() {
            *shared = None;
        }
        wait
    }
}

/// The machine input for a conversation as storage has committed it.
fn conversation_known(conv: &CommittedConversation) -> Input {
    Input::ConversationKnown {
        conversation_id: conv.id,
        peer_user_id: conv.peer_user_id,
        peer_delivered_sequence: conv.cursors.peer_delivered_sequence,
        peer_read_sequence: conv.cursors.peer_read_sequence,
        synced_read_sequence: conv.cursors.synced_read_sequence,
    }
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
        let shared_pause = self.account.send_pause.clone();
        let user_id = self.session.identity.user_id;
        let send_pause = {
            let mut shared = shared_pause.lock().unwrap_or_else(|e| e.into_inner());
            if shared
                .get(&user_id)
                .is_some_and(|at| at.remaining().is_none())
            {
                shared.remove(&user_id);
            }
            shared.get(&user_id).copied()
        };
        let mut wakeups = Wakeups {
            outbound: &outbound,
            send_pause,
            shared_pause,
            connect_pause: self.account.connect_pause.clone(),
            user_id,
            snapshots: 0,
            paced: false,
            caught_up: false,
            repair_due: false,
        };
        loop {
            // Without this, a new driver would connect before a limit on connections ends.
            while let Some(wait) = wakeups.connect_wait() {
                self.state.send_replace(SyncState::Offline {
                    retry_in_ms: wait.as_millis() as u64,
                });
                tokio::select! {
                    _ = self.cancel.cancelled() => return,
                    _ = tokio::time::sleep(wait) => {},
                }
            }
            self.state.send_replace(SyncState::Connecting);
            let setup = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return,
                result = async {
                    let (cursor, repair_due) = self
                        .store
                        .run(|s| Ok((s.cursor()?, s.receipts_need_repair()?)))
                        .await?;
                    wakeups.repair_due = repair_due;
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
                        Err(error) => Disconnect::from(error),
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
                Disconnect::SnapshotLimit => {
                    self.state.send_replace(SyncState::ConnectionFailed);
                    return;
                }
                Disconnect::Unauthorized(delay) => {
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
                    delay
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
        wakeups.paced = machine.is_pacing()
            || wakeups.paced
            || matches!(
                &result,
                Err(Disconnect::Socket(WsError::Closed(4009)))
                    | Ok(Disconnect::Socket(WsError::Closed(4009)))
            );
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
        if current != access {
            match send_cancellable(
                &self.cancel,
                sender.send_auth_refresh(relay_protocol::AuthRefresh {
                    access_token: current,
                }),
            )
            .await?
            {
                SendOutcome::Sent(()) => {}
                SendOutcome::SocketEnded => {
                    return drain_after_failed_send(
                        &self.cancel,
                        receiver,
                        machine,
                        VecDeque::new(),
                        &mut HashMap::new(),
                        &mut ReadRequests::default(),
                        wakeups,
                        |conversation_id, last_read_sequence| {
                            self.write(move |s| {
                                s.end_rejected_read(conversation_id, last_read_sequence)
                            })
                        },
                    )
                    .await;
                }
                SendOutcome::Cancelled => return Ok(Disconnect::Stop),
            }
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
        let mut refreshed_receipts: HashSet<(ConversationId, Option<UserId>)> = HashSet::new();
        // Chats whose summary this connection already requested to confirm a read.
        let mut summary_requested: HashSet<ConversationId> = HashSet::new();
        // At most one chat-list load at a time. Its request is polled by the select below,
        // so frames, wake-ups and deadlines never wait for it. It holds no session lock:
        // other branches take that lock while the request is not polled. Both values end
        // with this connection.
        let mut list_load: Option<ListLoad> = None;
        let mut list_request: Option<ListRequest<'_>> = None;
        let mut contact_request: Option<ContactRequest<'_>> = None;
        let mut contact = ContactFetch::default();
        let paced = std::mem::take(&mut wakeups.paced);
        if wakeups.send_pause.is_some() {
            // The previous socket failed mid-wait; this one still owes the rest of it.
            machine.handle(Input::SendsPaused);
        } else if paced {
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
                        match send_cancellable(
                            &self.cancel,
                            sender.send_hello(SyncHello {
                                cursor,
                                whole_author_parked: Some(true),
                            }),
                        )
                        .await?
                        {
                            SendOutcome::Sent(()) => {}
                            SendOutcome::SocketEnded => {
                                return drain_after_failed_send(
                                    &self.cancel,
                                    receiver,
                                    machine,
                                    actions,
                                    &mut requests,
                                    &mut read_requests,
                                    wakeups,
                                    |conversation_id, last_read_sequence| {
                                        self.write(move |s| {
                                            s.end_rejected_read(conversation_id, last_read_sequence)
                                        })
                                    },
                                )
                                .await;
                            }
                            SendOutcome::Cancelled => return Ok(Disconnect::Stop),
                        }
                    }
                    Action::SendAck { cursor } => {
                        match send_cancellable(&self.cancel, sender.send_ack(SyncAck { cursor }))
                            .await?
                        {
                            SendOutcome::Sent(()) => {}
                            SendOutcome::SocketEnded => {
                                return drain_after_failed_send(
                                    &self.cancel,
                                    receiver,
                                    machine,
                                    actions,
                                    &mut requests,
                                    &mut read_requests,
                                    wakeups,
                                    |conversation_id, last_read_sequence| {
                                        self.write(move |s| {
                                            s.end_rejected_read(conversation_id, last_read_sequence)
                                        })
                                    },
                                )
                                .await;
                            }
                            SendOutcome::Cancelled => return Ok(Disconnect::Stop),
                        }
                    }
                    Action::SendRead {
                        conversation_id,
                        last_read_sequence,
                    } => {
                        match send_read_action(
                            &self.cancel,
                            sender,
                            conversation_id,
                            last_read_sequence,
                            &mut read_requests,
                        )
                        .await
                        {
                            Ok(true) => {}
                            Ok(false) => return Ok(Disconnect::Stop),
                            Err(Disconnect::Socket(WsError::ConnectionClosed)) => {
                                return drain_after_failed_send(
                                    &self.cancel,
                                    receiver,
                                    machine,
                                    actions,
                                    &mut requests,
                                    &mut read_requests,
                                    wakeups,
                                    |conversation_id, last_read_sequence| {
                                        self.write(move |s| {
                                            s.end_rejected_read(conversation_id, last_read_sequence)
                                        })
                                    },
                                )
                                .await;
                            }
                            Err(err) => return Err(err),
                        }
                    }
                    Action::ApplyBatch { events, new_cursor } => {
                        let mut required = Vec::new();
                        let mut messages = Vec::new();
                        let mut receipts = Vec::new();
                        let mut contacts = Vec::new();
                        let mut deleted_authors = Vec::new();
                        for event in events {
                            match event.event_type {
                                EventType::MessageNew => {
                                    required.push(event.conversation_id);
                                    messages.push(
                                        cache
                                            .remove(&event.event_seq)
                                            .ok_or(CoreError::Internal)?,
                                    );
                                }
                                EventType::ConversationCreated => {
                                    required.push(event.conversation_id);
                                }
                                EventType::MessageDelivered => {
                                    receipts.push(ReceiptEvent {
                                        conversation_id: event.conversation_id,
                                        actor_id: event.actor_id,
                                        kind: ReceiptKind::Delivered,
                                        sequence_number: event.sequence_number,
                                    });
                                }
                                EventType::MessageRead => {
                                    receipts.push(ReceiptEvent {
                                        conversation_id: event.conversation_id,
                                        actor_id: event.actor_id,
                                        kind: ReceiptKind::Read,
                                        sequence_number: event.sequence_number,
                                    });
                                }
                                EventType::ContactChanged => contacts.push(event.conversation_id),
                                EventType::MessageParked if event.message_id.is_none() => {
                                    // Without an actor there is nobody to mark; the sync goes on.
                                    if let Some(actor_id) = event.actor_id {
                                        deleted_authors.push(DeletedAuthor {
                                            conversation_id: event.conversation_id,
                                            actor_id,
                                        });
                                    }
                                }
                                _ => {}
                            }
                        }
                        let with_messages: Vec<_> = messages
                            .iter()
                            .map(|m: &ConfirmedMessage| m.conversation_id)
                            .collect();
                        let rows = match self
                            .ensure_conversations(
                                &required,
                                &with_messages,
                                &receipts,
                                &mut refreshed_receipts,
                            )
                            .await
                        {
                            Ok(Some(rows)) => Some(rows),
                            Ok(None) => return Ok(Disconnect::Stop),
                            Err(_) if self.cancel.is_cancelled() => {
                                return Ok(Disconnect::Stop);
                            }
                            Err(error) if error.is_credential_rejection() => {
                                return Ok(Disconnect::Revoked);
                            }
                            Err(_) => None,
                        };
                        let has_contact_changes = !contacts.is_empty()
                            || rows.as_ref().is_some_and(|rows| !rows.is_empty());
                        let applied = match rows {
                            Some(rows) => {
                                if self.cancel.is_cancelled() {
                                    return Ok(Disconnect::Stop);
                                }
                                let own = self.session.identity.user_id;
                                let written = self
                                    .write(move |s| {
                                        let previous = s.cursor()?;
                                        let effects = s.apply_batch_with_effects(
                                            &rows,
                                            &messages,
                                            &receipts,
                                            &contacts,
                                            &deleted_authors,
                                            new_cursor,
                                            own,
                                        )?;
                                        Ok((effects, new_cursor > previous))
                                    })
                                    .await;
                                match written {
                                    Ok(None) => return Ok(Disconnect::Stop),
                                    Ok(Some(effects)) => Ok(effects),
                                    Err(err) => Err(err),
                                }
                            }
                            None => Err(CoreError::Internal),
                        };
                        let mut produced = Vec::new();
                        let follow = match applied {
                            Ok((effects, advanced)) => {
                                if has_contact_changes {
                                    contact.signal();
                                }
                                if advanced {
                                    wakeups.snapshots = 0;
                                }
                                for id in effects.affected_conversations {
                                    let _ = self.changes.send(ChatChange::MessagesChanged(id));
                                }
                                let _ = self.changes.send(ChatChange::ConversationsChanged);
                                for conv in &effects.conversations {
                                    produced.extend(machine.handle(conversation_known(conv)));
                                }
                                Input::BatchApplied { up_to: new_cursor }
                            }
                            Err(_) => Input::BatchFailed,
                        };
                        produced.extend(machine.handle(follow));
                        for next in produced.into_iter().rev() {
                            actions.push_front(next);
                        }
                        read_requests.prune_confirmed(machine);
                    }
                    Action::ResetSnapshot => {
                        contact_request = None;
                        contact.reset();
                        let head = snapshot_head.take().ok_or(CoreError::Internal)?;
                        if wakeups.snapshots >= RESET_MAX_ATTEMPTS {
                            return Ok(Disconnect::SnapshotLimit);
                        }
                        wakeups.snapshots += 1;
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
                        // Pages from before the snapshot must not be applied to it, and it
                        // has just loaded the same list.
                        list_load = None;
                        list_request = None;
                        wakeups.repair_due = false;
                        actions.extend(machine.handle(Input::SnapshotApplied { head }));
                        // The machine forgot every receipt position; it takes the committed
                        // ones, which the snapshot may have lowered.
                        let Some(loaded) = self.load_pending(machine, conversations).await? else {
                            return Ok(Disconnect::Stop);
                        };
                        actions.extend(loaded);
                    }
                    Action::SendMessage {
                        client_message_id,
                        conversation_id,
                        body,
                    } => {
                        match send_cancellable(
                            &self.cancel,
                            sender.send_message(MessageSend {
                                client_message_id,
                                conversation_id,
                                content_type: "text/plain".into(),
                                body,
                            }),
                        )
                        .await?
                        {
                            SendOutcome::Sent(request) => {
                                requests.insert(request, client_message_id);
                            }
                            SendOutcome::SocketEnded => {
                                return drain_after_failed_send(
                                    &self.cancel,
                                    receiver,
                                    machine,
                                    actions,
                                    &mut requests,
                                    &mut read_requests,
                                    wakeups,
                                    |conversation_id, last_read_sequence| {
                                        self.write(move |s| {
                                            s.end_rejected_read(conversation_id, last_read_sequence)
                                        })
                                    },
                                )
                                .await;
                            }
                            SendOutcome::Cancelled => return Ok(Disconnect::Stop),
                        }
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
                    Action::MarkReadFailed {
                        conversation_id,
                        last_read_sequence,
                    } => {
                        if self
                            .write(move |s| {
                                s.end_rejected_read(conversation_id, last_read_sequence)
                            })
                            .await?
                            .is_none()
                        {
                            return Ok(Disconnect::Stop);
                        }
                    }
                    // The wait was recorded when its frame arrived, below.
                    Action::PauseSends { .. } => {}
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
            read_requests.prune_confirmed(machine);
            let unconfirmed: Vec<_> = read_requests
                .by_conv
                .keys()
                .filter(|id| !summary_requested.contains(*id))
                .copied()
                .collect();
            let next_page_due = list_request.is_none()
                && (list_load.is_some()
                    || *self.state.borrow() == SyncState::Live
                        && (wakeups.repair_due || !unconfirmed.is_empty()));
            contact.start();
            if contact.running && contact_request.is_none() && contact.in_flight.is_none() {
                let after = contact.after;
                let due = self
                    .store
                    .run(move |s| s.due_contact_summaries(after, 1))
                    .await?;
                contact.next_chat(due.into_iter().next());
                continue;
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
                    match self.forward_auth_refresh(sender).await? {
                        SendOutcome::Sent(next) => {
                            refresh_at = next;
                            let Some(due) = self.repair_due_again(list_load.as_ref()).await? else {
                                return Ok(Disconnect::Stop);
                            };
                            wakeups.repair_due |= due;
                            contact.token_renewed();
                            continue;
                        }
                        SendOutcome::SocketEnded => {
                            return drain_after_failed_send(
                                &self.cancel,
                                receiver,
                                machine,
                                actions,
                                &mut requests,
                                &mut read_requests,
                                wakeups,
                                |conversation_id, last_read_sequence| {
                                    self.write(move |s| {
                                        s.end_rejected_read(conversation_id, last_read_sequence)
                                    })
                                },
                            )
                            .await;
                        }
                        SendOutcome::Cancelled => return Ok(Disconnect::Stop),
                    }
                }
                changed = sessions.changed() => {
                    changed.map_err(|_| CoreError::NotSignedIn)?;
                    sessions.borrow_and_update();
                    if self.cancel.is_cancelled() {
                        return Ok(Disconnect::Stop);
                    }
                    match self.forward_auth_refresh(sender).await? {
                        SendOutcome::Sent(next) => {
                            refresh_at = next;
                            let Some(due) = self.repair_due_again(list_load.as_ref()).await? else {
                                return Ok(Disconnect::Stop);
                            };
                            wakeups.repair_due |= due;
                            contact.token_renewed();
                            continue;
                        }
                        SendOutcome::SocketEnded => {
                            return drain_after_failed_send(
                                &self.cancel,
                                receiver,
                                machine,
                                actions,
                                &mut requests,
                                &mut read_requests,
                                wakeups,
                                |conversation_id, last_read_sequence| {
                                    self.write(move |s| {
                                        s.end_rejected_read(conversation_id, last_read_sequence)
                                    })
                                },
                            )
                            .await;
                        }
                        SendOutcome::Cancelled => return Ok(Disconnect::Stop),
                    }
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
                _ = self.store.contact_wake.notified() => {
                    contact.signal();
                    continue;
                }
                _ = sleep_until_deadline(contact.retry) => {
                    contact.retry_due();
                    continue;
                }
                // The list branches are last, so that events and wake-ups that are already
                // here go first.
                page = list_response(&mut list_request) => {
                    list_request = None;
                    // Nothing is lost after an error. A repair is tried again after the next
                    // token refresh or on a later connection, a confirmation on a later
                    // connection. That includes a rejected token: a refresh here would stop
                    // the loop, and the timer above or the reconnect after `4001` replaces an
                    // expired one.
                    let (Some(mut load), Ok(page)) = (list_load.take(), page) else {
                        continue;
                    };
                    match load.add(page) {
                        Ok(true) => {}
                        Ok(false) => {
                            list_load = Some(load);
                            continue;
                        }
                        Err(_) => continue,
                    }
                    match self.store_list(load).await {
                        Ok(Some(())) => { contact.signal(); }
                        Ok(None) => return Ok(Disconnect::Stop),
                        Err(_) => continue,
                    }
                    let Some(loaded) = self.load_pending(machine, conversations).await? else {
                        return Ok(Disconnect::Stop);
                    };
                    actions.extend(loaded);
                    continue;
                }
                // Dropped when another branch is first, so it never keeps a place in the
                // queue for the session lock.
                access = self.account.access_token(self.session), if next_page_due => {
                    let access = match access {
                        Ok(access) => access,
                        Err(error) if error.is_credential_rejection() => {
                            return Ok(Disconnect::Revoked);
                        }
                        Err(_) => continue,
                    };
                    let load = list_load.get_or_insert_with(|| {
                        if std::mem::take(&mut wakeups.repair_due) {
                            ListLoad::new(ListPurpose::Repair)
                        } else {
                            summary_requested.extend(&unconfirmed);
                            ListLoad::new(ListPurpose::ConfirmReads(unconfirmed))
                        }
                    });
                    let page = self.api.list_conversations(access, load.cursor.clone());
                    list_request = Some(Box::pin(page));
                    continue;
                }
                result = contact_response(&mut contact_request) => {
                    contact_request = None;
                    let Some((id, mark)) = contact.in_flight else { continue; };
                    match result {
                        Ok(summary) if summary.id == id => {
                            let row = conversation_row(summary);
                            let Some(applied) = self.write(move |s| s.apply_contact_summary(&row, mark)).await? else {
                                return Ok(Disconnect::Stop);
                            };
                            if !still_current(self.account.clone(), self.session, self.cancel.clone())() {
                                return Ok(Disconnect::Stop);
                            }
                            if applied.list_changed {
                                let _ = self.changes.send(ChatChange::ConversationsChanged);
                            }
                            if applied.list_changed || applied.peer_cursors_moved {
                                let _ = self.changes.send(ChatChange::MessagesChanged(id));
                            }
                            if let Some(committed) = applied.committed {
                                actions.extend(machine.handle(conversation_known(&committed)));
                            }
                            contact.outcome(ContactOutcome::Success);
                        }
                        Err(CoreError::Api(relay_protocol::http::HttpErrorCode::NotFound)) => {
                            if self.write(move |s| s.finish_contact_fetch(id, mark)).await?.is_none() {
                                return Ok(Disconnect::Stop);
                            }
                            contact.outcome(ContactOutcome::Success);
                        }
                        Err(error) if error.is_credential_rejection() => contact.outcome(ContactOutcome::Unauthorized),
                        Err(CoreError::Api(relay_protocol::http::HttpErrorCode::RateLimited) | CoreError::Internal) => {
                            contact.outcome(ContactOutcome::Defer);
                        }
                        _ => contact.outcome(ContactOutcome::Failure),
                    }
                    continue;
                }
                access = self.account.access_token(self.session), if contact.in_flight.is_some() && contact_request.is_none() => {
                    let access = match access {
                        Ok(access) => access,
                        Err(error) if error.is_credential_rejection() => return Ok(Disconnect::Revoked),
                        Err(_) => { contact.outcome(ContactOutcome::Failure); continue; }
                    };
                    if let Some((id, _)) = contact.in_flight {
                        contact.request_started();
                        contact_request = Some(Box::pin(self.api.conversation(access, id)));
                    }
                    continue;
                }
            };
            // An error frame may carry a limit, which outlives this driver: record it first.
            if self.cancel.is_cancelled() && !matches!(frame, WireFrame::Error { .. }) {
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
                    if wakeups.snapshots >= RESET_MAX_ATTEMPTS {
                        return Ok(Disconnect::SnapshotLimit);
                    }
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
            let next = machine.handle(Input::Frame(frame));
            apply_drain_delay(&next, wakeups, &mut None);
            actions.extend(next);
            if caught_up {
                publish_live = true;
                wakeups.caught_up = true;
            }
        }
    }

    async fn forward_auth_refresh<S: SyncSender>(
        &self,
        sender: &S,
    ) -> Result<SendOutcome<Option<tokio::time::Instant>>, Disconnect> {
        let Some(access_token) =
            cancellable(&self.cancel, self.account.access_token(self.session)).await
        else {
            return Ok(SendOutcome::Cancelled);
        };
        let access_token = access_token?;
        match send_cancellable(
            &self.cancel,
            sender.send_auth_refresh(relay_protocol::AuthRefresh { access_token }),
        )
        .await?
        {
            SendOutcome::Sent(()) => {}
            SendOutcome::SocketEnded => return Ok(SendOutcome::SocketEnded),
            SendOutcome::Cancelled => return Ok(SendOutcome::Cancelled),
        }
        let Some(next) = cancellable(&self.cancel, self.account.refresh_at(self.session)).await
        else {
            return Ok(SendOutcome::Cancelled);
        };
        Ok(SendOutcome::Sent(next?))
    }

    /// Feeds the machine what storage holds: receipt positions, then queued sends, then the
    /// reads the server has not confirmed.
    async fn load_pending(
        &self,
        machine: &mut SyncMachine,
        conversations: &mut HashMap<ClientMessageId, ConversationId>,
    ) -> Result<Option<Vec<Action>>, CoreError> {
        let load = self.store.run(|s| {
            Ok((
                s.conversation_receipt_states()?,
                s.list_in_creation_order()?,
                s.unconfirmed_reads()?,
            ))
        });
        let Some(loaded) = cancellable(&self.cancel, load).await else {
            return Ok(None);
        };
        let (known, rows, reads) = loaded?;
        let mut actions = Vec::new();
        for conv in &known {
            actions.extend(machine.handle(conversation_known(conv)));
        }
        for row in rows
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
        for (conversation_id, last_read_sequence) in reads {
            actions.extend(machine.handle(Input::LocalRead {
                conversation_id,
                last_read_sequence,
            }));
        }
        Ok(Some(actions))
    }

    /// Whether a live connection that got a new access token has to try the receipt repair
    /// again, so that a failed attempt does not wait for the connection to end. One attempt
    /// per refresh is the limit. `None` once cancelled.
    async fn repair_due_again(&self, load: Option<&ListLoad>) -> Result<Option<bool>, CoreError> {
        if load.is_some_and(|load| matches!(load.purpose, ListPurpose::Repair)) {
            return Ok(Some(false));
        }
        let due = self.store.run(|s| s.receipts_need_repair());
        cancellable(&self.cancel, due).await.transpose()
    }

    /// Announces chats whose stored receipt positions changed.
    fn announce(&self, changed: Vec<ConversationId>) {
        if changed.is_empty() {
            return;
        }
        for id in changed {
            let _ = self.changes.send(ChatChange::MessagesChanged(id));
        }
        let _ = self.changes.send(ChatChange::ConversationsChanged);
    }

    /// Stores a finished list load of this session; `None` once the session ended. The
    /// pages can be older than events applied meanwhile, so no position moves back.
    async fn store_list(&self, load: ListLoad) -> Result<Option<()>, CoreError> {
        let ListLoad { purpose, rows, .. } = load;
        let own = self.session.identity.user_id;
        let stored = self
            .write(move |s| {
                let before = stored_details(s)?;
                let changed = match purpose {
                    ListPurpose::Repair => s.repair_receipts(&rows)?,
                    // No events: the stored event cursor stays, because it never moves back.
                    ListPurpose::ConfirmReads(_) => {
                        s.apply_batch_with_effects(&rows, &[], &[], &[], &[], EventSeq(0), own)?
                            .affected_conversations
                    }
                };
                Ok((changed, stored_details(s)? != before))
            })
            .await?;
        Ok(stored.map(|(changed, details_changed)| {
            // Only the summary shows a name or a start, so no message is announced for it.
            if changed.is_empty() && details_changed {
                let _ = self.changes.send(ChatChange::ConversationsChanged);
            }
            self.announce(changed);
        }))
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

    /// Fetches summaries missing locally for `ids`, and refreshes summaries on best effort
    /// when a receipt event mentions an unknown conversation, an unknown/missing actor, or
    /// a missing sequence (`ADR-053`). Optional receipt-only refreshes inspect at most one
    /// list page and ignore transient list failures; required lookups follow `next_cursor`
    /// until found (failing on repeated cursors or missing message conversations).
    async fn ensure_conversations(
        &self,
        ids: &[ConversationId],
        with_messages: &[ConversationId],
        receipts: &[ReceiptEvent],
        refreshed_receipts: &mut HashSet<(ConversationId, Option<UserId>)>,
    ) -> Result<Option<Vec<ConversationRow>>, CoreError> {
        if self.cancel.is_cancelled() {
            return Ok(None);
        }
        if ids.is_empty() && receipts.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let Some(local) = cancellable(&self.cancel, self.store.run(|s| s.conversations())).await
        else {
            return Ok(None);
        };
        let local = local?;
        let own = self.session.identity.user_id;
        let mut missing: Vec<ConversationId> = Vec::new();
        for id in ids {
            if !local.iter().any(|c| c.id == *id) && !missing.contains(id) {
                missing.push(*id);
            }
        }
        let mut refresh: Vec<ConversationId> = Vec::new();
        let mut new_receipt_keys: Vec<(ConversationId, Option<UserId>)> = Vec::new();
        for r in receipts {
            let key = (r.conversation_id, r.actor_id);
            let local_conv = local.iter().find(|c| c.id == r.conversation_id);
            let needs_refresh = match (local_conv, r.actor_id, r.sequence_number) {
                (Some(c), Some(actor), Some(_)) => actor != own && actor != c.peer_user_id,
                _ => true,
            };
            if needs_refresh && !refreshed_receipts.contains(&key) {
                if !refresh.contains(&r.conversation_id) {
                    refresh.push(r.conversation_id);
                }
                new_receipt_keys.push(key);
            }
        }
        if missing.is_empty() && refresh.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let mut rows: Vec<ConversationRow> = Vec::new();
        let mut cursor = None;
        let mut seen_cursors: HashSet<String> = HashSet::new();
        loop {
            let page = match self
                .account
                .with_session_access_cancellable(self.session, Some(&self.cancel), |access| {
                    self.api.list_conversations(access, cursor.clone())
                })
                .await
            {
                Ok(Some(page)) => page,
                Ok(None) => return Ok(None),
                Err(error) => {
                    if self.cancel.is_cancelled() {
                        return Ok(None);
                    }
                    if error.is_credential_rejection() {
                        return Err(error);
                    }
                    if missing.is_empty() {
                        // Best-effort summary refresh failed; advance contiguous cursor
                        // without inventing receipt state (ADR-053 / P4).
                        refreshed_receipts.extend(new_receipt_keys);
                        return Ok(Some(Vec::new()));
                    }
                    return Err(error);
                }
            };
            if self.cancel.is_cancelled() {
                return Ok(None);
            }
            for mut row in page.conversations.into_iter().map(conversation_row) {
                if missing.contains(&row.id) || refresh.contains(&row.id) {
                    match rows.iter_mut().find(|r| r.id == row.id) {
                        Some(earlier) => {
                            row.reported = row.reported.or(earlier.reported);
                            row.contact_state = row.contact_state.or(earlier.contact_state);
                            row.peer_deleted |= earlier.peer_deleted;
                            row.created_at = row.created_at.or(earlier.created_at.take());
                            *earlier = row;
                        }
                        None => rows.push(row),
                    }
                }
            }
            // Optional refresh reads a single page and never follows `next_cursor`;
            // required lookups stop as soon as every missing row has been found.
            if missing.iter().all(|id| rows.iter().any(|r| r.id == *id)) {
                refreshed_receipts.extend(new_receipt_keys);
                return Ok(Some(rows));
            }
            match page.next_cursor {
                Some(next) => {
                    if !seen_cursors.insert(next.clone()) {
                        return Err(CoreError::Internal);
                    }
                    cursor = Some(next);
                }
                None => {
                    let found = |id: &ConversationId| {
                        local.iter().any(|c| c.id == *id) || rows.iter().any(|r| r.id == *id)
                    };
                    if !with_messages.iter().all(found) {
                        return Err(CoreError::Internal);
                    }
                    refreshed_receipts.extend(new_receipt_keys);
                    return Ok(Some(rows));
                }
            }
        }
    }
}

type StoredDetails = HashMap<
    ConversationId,
    (
        String,
        Option<String>,
        Option<relay_storage::ContactState>,
        bool,
    ),
>;

/// The peer's name, the start, and the contact state of each stored chat: what only a
/// summary can change, to notice that a chat list brought something new.
fn stored_details(
    store: &relay_storage::Store,
) -> Result<StoredDetails, relay_storage::StorageError> {
    let rows = store.conversations()?;
    Ok(rows
        .into_iter()
        .map(|c| {
            (
                c.id,
                (c.peer_handle, c.created_at, c.contact_state, c.peer_deleted),
            )
        })
        .collect())
}

/// Why the connected loop loads the chat list.
enum ListPurpose {
    /// Restore receipt positions whose events an earlier build skipped. Needs every page.
    Repair,
    /// Ask once what the server has confirmed for these chats. A read at or below the
    /// server's position gets no event and no reply, so only a summary can confirm it.
    /// Like every optional refresh this reads one list page.
    ConfirmReads(Vec<ConversationId>),
}

/// One chat-list request in flight.
type ListRequest<'a> =
    Pin<Box<dyn Future<Output = Result<ConversationListResponse, CoreError>> + Send + 'a>>;

/// Waits for the request in flight, forever if there is none.
async fn list_response(
    request: &mut Option<ListRequest<'_>>,
) -> Result<ConversationListResponse, CoreError> {
    match request {
        Some(request) => request.await,
        None => std::future::pending().await,
    }
}

type ContactRequest<'a> = Pin<
    Box<
        dyn Future<Output = Result<relay_protocol::http::ConversationSummary, CoreError>>
            + Send
            + 'a,
    >,
>;

async fn contact_response(
    request: &mut Option<ContactRequest<'_>>,
) -> Result<relay_protocol::http::ConversationSummary, CoreError> {
    match request {
        Some(request) => request.await,
        None => std::future::pending().await,
    }
}

/// The pages of one chat-list load so far. Nothing is written before it is complete.
struct ListLoad {
    purpose: ListPurpose,
    rows: Vec<ConversationRow>,
    listed: HashSet<ConversationId>,
    seen_cursors: HashSet<String>,
    /// The page to request next.
    cursor: Option<String>,
}

impl ListLoad {
    fn new(purpose: ListPurpose) -> Self {
        Self {
            purpose,
            rows: Vec::new(),
            listed: HashSet::new(),
            seen_cursors: HashSet::new(),
            cursor: None,
        }
    }
    /// Adds one page; true when the load is complete. A repeated page cursor, or a further
    /// page announced by one without a new chat, fails the load.
    fn add(&mut self, page: ConversationListResponse) -> Result<bool, CoreError> {
        let rows = page.conversations.into_iter().map(conversation_row);
        let known = self.listed.len();
        for mut row in rows {
            if let ListPurpose::ConfirmReads(ids) = &self.purpose
                && !ids.contains(&row.id)
            {
                continue;
            }
            self.listed.insert(row.id);
            if let Some(earlier) = self.rows.iter_mut().find(|earlier| earlier.id == row.id) {
                row.reported = row.reported.or(earlier.reported);
                row.created_at = row.created_at.or(earlier.created_at.take());
                row.contact_state = row.contact_state.or(earlier.contact_state);
                row.peer_deleted |= earlier.peer_deleted;
                *earlier = row;
            } else {
                self.rows.push(row);
            }
        }
        if matches!(self.purpose, ListPurpose::ConfirmReads(_)) {
            return Ok(true);
        }
        let Some(next) = page.next_cursor else {
            return Ok(true);
        };
        if self.listed.len() == known || !self.seen_cursors.insert(next.clone()) {
            return Err(CoreError::Internal);
        }
        self.cursor = Some(next);
        Ok(false)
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
    match send_cancellable(
        cancel,
        sender.send_conversation_read(ConversationRead {
            conversation_id,
            last_read_sequence,
        }),
    )
    .await?
    {
        SendOutcome::Sent(request) => {
            read_requests.insert(request, conversation_id, last_read_sequence);
            Ok(true)
        }
        SendOutcome::SocketEnded => Err(WsError::ConnectionClosed.into()),
        SendOutcome::Cancelled => Ok(false),
    }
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
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::{
        Disconnect, PauseUntil, ReadRequests, SyncDriver, SyncState, Wakeups,
        drain_after_failed_send, map_wire_error, send_read_action,
    };
    use crate::chat::ports::{SyncReceiver, SyncSender, SyncTransport};
    use crate::{
        AccountApi, AccountService, ChatApi, CoreError, SessionIdentity, StoreHandle,
        StoredSession,
        http::{
            AccountDeletionRequest, AccountDeletionStatus, ConversationListResponse,
            ConversationMessagesResponse, ConversationSummary, DeviceListResponse, HistoryQuery,
            LoginRequest, LoginResponse, MeResponse, PasswordResetConfirm, PasswordResetRequest,
            RefreshRequest, RefreshResponse, RegisterRequest, UserLookupResponse,
            VerifyEmailRequest, VerifyEmailResendRequest,
        },
    };
    use relay_domain::{
        ClientMessageId, ConversationId, DeviceId, EventSeq, MessageId, SequenceNumber, SessionId,
        UserId,
    };
    use relay_network::ws::{ServerFrame as WireFrame, WsError};
    use relay_protocol::{
        AuthRefresh, ConversationRead, ErrorCode, ErrorFrame, Event, EventType, MessageAccepted,
        MessageSend, SyncAck, SyncCaughtUp, SyncHello,
    };
    use relay_storage::{PendingSend, PendingStatus, StorageError};
    use relay_sync::{Action, Input, ServerFrame, SyncMachine};
    use std::{
        collections::{HashMap, VecDeque},
        sync::{
            Arc, Mutex,
            atomic::{AtomicUsize, Ordering},
        },
        time::Duration,
    };
    use tokio::sync::{Notify, broadcast, mpsc, oneshot, watch};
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
        assert!(
            machine.handle(Input::Frame(forbidden))
                == vec![Action::MarkReadFailed {
                    conversation_id: conv,
                    last_read_sequence: SequenceNumber(5),
                }]
        );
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

    #[derive(Clone, Default)]
    struct DummyAccountApi;
    impl AccountApi for DummyAccountApi {
        async fn delete_account(
            &self,
            _: String,
            _: AccountDeletionRequest,
        ) -> Result<AccountDeletionStatus, CoreError> {
            unreachable!()
        }
        async fn register(&self, _: RegisterRequest) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn verify_email(&self, _: VerifyEmailRequest) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn resend_verification(&self, _: VerifyEmailResendRequest) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn me(&self, _: String) -> Result<MeResponse, CoreError> {
            unreachable!()
        }
        async fn login(&self, _: LoginRequest) -> Result<LoginResponse, CoreError> {
            unreachable!()
        }
        async fn refresh(&self, _: RefreshRequest) -> Result<RefreshResponse, CoreError> {
            Ok(RefreshResponse {
                access_token: "access-1".into(),
                refresh_token: "refresh-1".into(),
                access_expires_at: "2099-01-01T00:00:00Z".into(),
            })
        }
        async fn list_devices(&self, _: String) -> Result<DeviceListResponse, CoreError> {
            unreachable!()
        }
        async fn revoke_device(&self, _: String, _: DeviceId) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn lookup(&self, _: String, _: String) -> Result<UserLookupResponse, CoreError> {
            unreachable!()
        }
        async fn forgot_password(&self, _: PasswordResetRequest) -> Result<(), CoreError> {
            unreachable!()
        }
        async fn reset_password(&self, _: PasswordResetConfirm) -> Result<(), CoreError> {
            unreachable!()
        }
    }

    #[derive(Clone, Default)]
    struct CountingChatApi {
        history_calls: Arc<AtomicUsize>,
        list_calls: Arc<AtomicUsize>,
    }
    impl ChatApi for CountingChatApi {
        async fn conversation(
            &self,
            _: String,
            _: relay_domain::ConversationId,
        ) -> Result<relay_protocol::http::ConversationSummary, crate::CoreError> {
            Err(crate::CoreError::Network)
        }
        async fn open_direct(
            &self,
            _: String,
            _: String,
        ) -> Result<ConversationSummary, CoreError> {
            unreachable!()
        }
        async fn list_conversations(
            &self,
            _: String,
            _: Option<String>,
        ) -> Result<ConversationListResponse, CoreError> {
            self.list_calls.fetch_add(1, Ordering::SeqCst);
            Ok(ConversationListResponse {
                conversations: Vec::new(),
                next_cursor: None,
            })
        }
        async fn history(
            &self,
            _: String,
            _: ConversationId,
            _: HistoryQuery,
        ) -> Result<ConversationMessagesResponse, CoreError> {
            self.history_calls.fetch_add(1, Ordering::SeqCst);
            Ok(ConversationMessagesResponse {
                messages: Vec::new(),
                next_before: None,
            })
        }
    }

    struct QueueReceiver {
        rx: mpsc::Receiver<Result<WireFrame, WsError>>,
        recv_calls: usize,
        on_recv: Option<mpsc::UnboundedSender<usize>>,
    }
    impl SyncReceiver for QueueReceiver {
        async fn recv(&mut self) -> Result<WireFrame, WsError> {
            self.recv_calls += 1;
            if let Some(tx) = &self.on_recv {
                let _ = tx.send(self.recv_calls);
            }
            self.rx
                .recv()
                .await
                .unwrap_or(Err(WsError::ConnectionClosed))
        }
        async fn close(self) {}
    }

    struct GatedSendTransport {
        send_steps: tokio::sync::Mutex<VecDeque<SendStep>>,
        rx: tokio::sync::Mutex<Option<QueueReceiver>>,
        sent_tx: mpsc::UnboundedSender<String>,
    }

    enum SendStep {
        Ok(String),
        WaitThenClosed {
            entered: mpsc::UnboundedSender<()>,
            release: oneshot::Receiver<()>,
        },
    }

    struct GatedSendSender {
        send_steps: tokio::sync::Mutex<VecDeque<SendStep>>,
        sent_tx: mpsc::UnboundedSender<String>,
    }

    impl SyncTransport for GatedSendTransport {
        type Sender = GatedSendSender;
        type Receiver = QueueReceiver;

        async fn connect(&self, _: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
            let steps = std::mem::take(&mut *self.send_steps.lock().await);
            let rx = self.rx.lock().await.take().ok_or(WsError::Transport)?;
            Ok((
                GatedSendSender {
                    send_steps: tokio::sync::Mutex::new(steps),
                    sent_tx: self.sent_tx.clone(),
                },
                rx,
            ))
        }
    }

    impl SyncSender for GatedSendSender {
        async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
            match self.send_steps.lock().await.pop_front() {
                Some(SendStep::Ok(id)) => {
                    let _ = self.sent_tx.send(id.clone());
                    Ok(id)
                }
                Some(SendStep::WaitThenClosed { entered, release }) => {
                    let _ = entered.send(());
                    let _ = release.await;
                    Err(WsError::ConnectionClosed)
                }
                None => Err(WsError::ConnectionClosed),
            }
        }
        async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
            Ok(())
        }
        async fn send_conversation_read(&self, _: ConversationRead) -> Result<String, WsError> {
            unreachable!()
        }
        async fn send_auth_refresh(&self, _: AuthRefresh) -> Result<(), WsError> {
            Ok(())
        }
        async fn close(&self) -> Result<(), WsError> {
            Ok(())
        }
    }

    fn test_ids() -> (UserId, DeviceId, SessionId, ConversationId) {
        (
            "00000000-0000-0000-0000-000000000001".parse().unwrap(),
            "00000000-0000-0000-0000-000000000002".parse().unwrap(),
            "00000000-0000-0000-0000-000000000003".parse().unwrap(),
            "00000000-0000-0000-0000-000000000010".parse().unwrap(),
        )
    }

    async fn setup_store_and_account(
        path: &std::path::Path,
        pending_ids: &[(ClientMessageId, &str)],
    ) -> (StoreHandle, Arc<AccountService<DummyAccountApi>>) {
        let (own, device_id, session_id, conv) = test_ids();
        {
            let store = relay_storage::Store::open(path, &[3; 32]).unwrap();
            store
                .upsert_conversation(&relay_storage::ConversationRow {
                    peer_deleted: false,
                    id: conv,
                    peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                    peer_handle: "peer".into(),
                    last_sequence: SequenceNumber(0),
                    last_activity: "2026-12-09T00:00:00Z".into(),
                    created_at: None,
                    reported: relay_storage::ReportedCursors::default(),
                    contact_state: None,
                })
                .unwrap();
            for &(id, body) in pending_ids {
                store
                    .enqueue(&PendingSend {
                        client_message_id: id,
                        conversation_id: conv,
                        body: body.as_bytes().to_vec(),
                        created_at: "2026-12-23T00:00:00Z".into(),
                        attempts: 0,
                        last_error: None,
                        status: PendingStatus::Pending,
                    })
                    .unwrap();
            }
        }
        let store = StoreHandle::open(path.to_path_buf(), [3; 32])
            .await
            .unwrap();
        let account = Arc::new(AccountService::new(DummyAccountApi));
        account
            .restore(StoredSession {
                user_id: own,
                device_id,
                session_id,
                refresh_token: "refresh-0".into(),
            })
            .await
            .unwrap();
        (store, account)
    }

    #[tokio::test]
    async fn contact_batch_storage_failure_preserves_cursor_and_replays_atomically() {
        let dir = tempfile::tempdir().unwrap();
        let (store, account) = setup_store_and_account(&dir.path().join("store.db"), &[]).await;
        let session = account.session_stamp().await.unwrap();
        let (own, _, _, id) = test_ids();
        let message = |n: u64| relay_storage::ConfirmedMessage {
            id: format!("00000000-0000-7000-9000-{n:012}").parse().unwrap(),
            conversation_id: id,
            sender_id: own,
            client_message_id: format!("00000000-0000-4000-9000-{n:012}").parse().unwrap(),
            sequence_number: SequenceNumber(n),
            body: b"message".to_vec(),
            created_at: "2026-12-09T00:01:00Z".into(),
            parked: false,
        };
        let messages = vec![message(1), message(2)];
        let attempts = Arc::new(AtomicUsize::new(0));
        let count = attempts.clone();
        store.hooks.set(move |_, _| {
            if count.fetch_add(1, Ordering::SeqCst) == 0 {
                Err(StorageError::Database)
            } else {
                Ok(())
            }
        });
        for fail in [true, false] {
            let batch = messages.clone();
            let current = super::still_current(account.clone(), session, CancellationToken::new());
            let result = store
                .run_if(current, move |s| {
                    s.apply_batch_with_effects(&[], &batch, &[], &[id], &[], EventSeq(3), own)
                })
                .await;
            if fail {
                assert!(matches!(result, Err(CoreError::Storage)));
            } else {
                assert!(result.unwrap().is_some());
            }
            let (cursor, due, rows) = store
                .run(move |s| {
                    Ok((
                        s.cursor()?,
                        s.due_contact_summaries(None, 1)?,
                        s.page(id, None, 10)?,
                    ))
                })
                .await
                .unwrap();
            if fail {
                assert_eq!(cursor, EventSeq(0));
                assert!(due.is_empty());
                assert!(rows.is_empty());
            } else {
                assert_eq!(cursor, EventSeq(3));
                assert_eq!(due, vec![(id, 1)]);
                assert_eq!(rows.len(), 2);
            }
        }
    }

    #[tokio::test]
    async fn queued_contact_write_is_fenced_after_sign_out_or_account_change() {
        for switch_account in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let (store, account) = setup_store_and_account(&dir.path().join("store.db"), &[]).await;
            let session = account.session_stamp().await.unwrap();
            let (own, device_id, session_id, id) = test_ids();
            store
                .run(move |s| {
                    s.apply_batch_with_effects(&[], &[], &[], &[id], &[], EventSeq(1), own)
                })
                .await
                .unwrap();
            let mut row = store
                .run(move |s| Ok(s.conversations()?.remove(0)))
                .await
                .unwrap();
            row.contact_state = Some(relay_storage::ContactState {
                blocked_by_me: true,
                ended_by_me: false,
                can_block: true,
                can_report: false,
            });
            let (held_tx, held_rx) = oneshot::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let holder_store = store.clone();
            let holder = tokio::spawn(async move {
                holder_store
                    .run(move |_| {
                        let _ = held_tx.send(());
                        let _ = release_rx.recv_timeout(Duration::from_secs(10));
                        Ok(())
                    })
                    .await
            });
            held_rx.await.unwrap();
            let (waiting_tx, mut waiting_rx) = mpsc::unbounded_channel();
            let writer_store = store.clone();
            let current = super::still_current(account.clone(), session, CancellationToken::new());
            let writer = tokio::spawn(async move {
                crate::chat_runtime::report_if_pending(
                    writer_store.run_if(current, move |s| s.apply_contact_summary(&row, 1)),
                    Some(&waiting_tx),
                )
                .await
            });
            waiting_rx.recv().await.unwrap();
            account.clear().await;
            if switch_account {
                account
                    .restore(StoredSession {
                        user_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
                        device_id,
                        session_id,
                        refresh_token: "other".into(),
                    })
                    .await
                    .unwrap();
            }
            release_tx.send(()).unwrap();
            holder.await.unwrap().unwrap();
            assert!(writer.await.unwrap().unwrap().is_none());
            let (rows, due) = store
                .run(move |s| Ok((s.conversations()?, s.due_contact_summaries(None, 1)?)))
                .await
                .unwrap();
            assert!(rows[0].contact_state.is_none());
            assert_eq!(due, vec![(id, 1)]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn drain_after_failed_send_applies_only_delay_actions_and_keeps_latest_deadline() {
        let (own, _, _, conv) = test_ids();
        let m1 = ClientMessageId("019b0000-0000-7000-8000-000000000001".parse().unwrap());
        let m2 = ClientMessageId("019b0000-0000-7000-8000-000000000002".parse().unwrap());
        let msg_id: MessageId = "019b0000-0000-7000-8000-000000000099".parse().unwrap();

        let mut machine = SyncMachine::for_user(EventSeq(0), own);
        machine.handle(Input::Connected);
        machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
            head: EventSeq(0),
        })));
        let outbound = Notify::new();
        let mut wakeups = Wakeups {
            outbound: &outbound,
            send_pause: None,
            shared_pause: Default::default(),
            connect_pause: Default::default(),
            user_id: own,
            snapshots: 0,
            paced: false,
            caught_up: false,
            repair_due: false,
        };
        let mut requests = HashMap::from([("req-1".into(), m1)]);
        let mut read_requests = ReadRequests::default();
        let cancel = CancellationToken::new();

        let (tx, rx) = mpsc::channel(8);
        tx.send(Ok(WireFrame::MessageAccepted {
            request_id: Some("019b0000-0000-7000-8000-000000000011".parse().unwrap()),
            payload: MessageAccepted {
                message_id: msg_id,
                conversation_id: conv,
                sequence_number: SequenceNumber(1),
                created_at: "2026-12-23T00:00:00Z".into(),
            },
        }))
        .await
        .unwrap();
        tx.send(Ok(WireFrame::Error {
            request_id: None,
            payload: ErrorFrame::new(ErrorCode::Forbidden, "forbidden"),
        }))
        .await
        .unwrap();
        tx.send(Ok(WireFrame::Error {
            request_id: None,
            payload: ErrorFrame::rate_limited("slow-5s", 5_000),
        }))
        .await
        .unwrap();
        tx.send(Ok(WireFrame::Error {
            request_id: None,
            payload: ErrorFrame::rate_limited("slow-2s", 2_000),
        }))
        .await
        .unwrap();
        tx.send(Err(WsError::Closed(4010))).await.unwrap();

        let mut receiver = QueueReceiver {
            rx,
            recv_calls: 0,
            on_recv: None,
        };
        let actions = VecDeque::from([
            Action::ApplyBatch {
                events: vec![Event {
                    event_seq: EventSeq(1),
                    event_type: EventType::MessageDelivered,
                    conversation_id: conv,
                    message_id: None,
                    sequence_number: Some(SequenceNumber(1)),
                    actor_id: Some(own),
                }],
                new_cursor: EventSeq(1),
            },
            Action::ResetSnapshot,
            Action::MarkConfirmed {
                client_message_id: m1,
                message_id: msg_id,
                sequence_number: SequenceNumber(1),
            },
            Action::MarkFailed {
                client_message_id: m2,
                code: ErrorCode::Forbidden,
            },
            Action::SendMessage {
                client_message_id: m2,
                conversation_id: conv,
                body: "ignored".into(),
            },
            Action::PauseSends {
                retry_after_ms: 1_000,
            },
            Action::Reconnect {
                retry_after_ms: Some(2_000),
            },
        ]);

        let disconnect = drain_after_failed_send(
            &cancel,
            &mut receiver,
            &mut machine,
            actions,
            &mut requests,
            &mut read_requests,
            &mut wakeups,
            |_, _| async { Ok(Some(())) },
        )
        .await;
        assert!(matches!(disconnect, Ok(Disconnect::Retry(Some(2_000)))));
        let expected_pause =
            PauseUntil::after(tokio::time::Instant::now(), Duration::from_millis(5_000));
        assert_eq!(wakeups.send_pause, Some(expected_pause));
    }

    #[tokio::test(start_paused = true)]
    async fn close_4009_after_failed_send_carries_pacing_with_or_without_warning() {
        let (own, _, _, conv) = test_ids();
        let id = ClientMessageId("019b0000-0000-7000-8000-000000000001".parse().unwrap());
        for warning in [false, true] {
            let outbound = Notify::new();
            let mut wakeups = Wakeups {
                outbound: &outbound,
                send_pause: None,
                shared_pause: Default::default(),
                connect_pause: Default::default(),
                user_id: own,
                snapshots: 0,
                paced: false,
                caught_up: false,
                repair_due: false,
            };
            let mut machine = SyncMachine::for_user(EventSeq(0), own);
            machine.handle(Input::LocalSend {
                client_message_id: id,
                conversation_id: conv,
                body: "pending".into(),
            });
            machine.handle(Input::Connected);
            machine.handle(Input::Frame(ServerFrame::SyncCaughtUp(SyncCaughtUp {
                head: EventSeq(0),
            })));
            let (tx, rx) = mpsc::channel(2);
            if warning {
                tx.send(Ok(WireFrame::Error {
                    request_id: None,
                    payload: ErrorFrame::rate_limited("slow", 5_000),
                }))
                .await
                .unwrap();
            }
            tx.send(Err(WsError::Closed(4009))).await.unwrap();
            let mut receiver = QueueReceiver {
                rx,
                recv_calls: 0,
                on_recv: None,
            };
            let result = drain_after_failed_send(
                &CancellationToken::new(),
                &mut receiver,
                &mut machine,
                VecDeque::new(),
                &mut HashMap::new(),
                &mut ReadRequests::default(),
                &mut wakeups,
                |_, _| async { Ok(Some(())) },
            )
            .await;
            assert!(matches!(result, Ok(Disconnect::Retry(None))));
            assert!(wakeups.paced);
            assert_eq!(wakeups.send_pause.is_some(), warning);
            assert!(
                machine
                    .handle(Input::LocalSend {
                        client_message_id: id,
                        conversation_id: conv,
                        body: "pending".into(),
                    })
                    .is_empty()
            );
        }
    }

    /// Wall-clock deadline for tests where a held store mutex can stall Tokio's paused clock.
    const WATCHDOG_TIMEOUT: Duration = Duration::from_secs(15);

    #[derive(Default)]
    struct WatchdogCleanupState {
        released: bool,
        release_stores: Vec<std::sync::mpsc::Sender<()>>,
        cancels: Vec<CancellationToken>,
    }

    #[derive(Clone, Default)]
    struct WatchdogCleanup {
        state: Arc<Mutex<WatchdogCleanupState>>,
    }

    impl WatchdogCleanup {
        fn track_store_release(&self, tx: std::sync::mpsc::Sender<()>) {
            let pending = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.released {
                    Some(tx)
                } else {
                    state.release_stores.push(tx);
                    None
                }
            };
            if let Some(tx) = pending {
                let _ = tx.send(());
            }
        }

        fn track_cancel(&self, cancel: CancellationToken) {
            let pending = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if state.released {
                    Some(cancel)
                } else {
                    state.cancels.push(cancel);
                    None
                }
            };
            if let Some(cancel) = pending {
                cancel.cancel();
            }
        }

        fn release_all(&self) {
            let (release_stores, cancels) = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.released = true;
                (
                    std::mem::take(&mut state.release_stores),
                    std::mem::take(&mut state.cancels),
                )
            };
            for tx in release_stores {
                let _ = tx.send(());
            }
            for cancel in cancels {
                cancel.cancel();
            }
        }
    }

    fn run_with_wall_clock_watchdog<F, Fut>(name: &'static str, body: F)
    where
        F: FnOnce(WatchdogCleanup) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()>,
    {
        let cleanup = WatchdogCleanup::default();
        let cleanup_worker = cleanup.clone();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .start_paused(true)
                .build()
                .unwrap();
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                rt.block_on(body(cleanup_worker.clone()));
            }));
            cleanup_worker.release_all();
            rt.shutdown_background();
            let _ = done_tx.send(result);
        });
        let outcome: Result<(), String> = match done_rx.recv_timeout(WATCHDOG_TIMEOUT) {
            Ok(Ok(())) => {
                drop(worker);
                Ok(())
            }
            Ok(Err(payload)) => {
                drop(worker);
                std::panic::resume_unwind(payload);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                cleanup.release_all();
                let _ = done_rx.recv_timeout(Duration::from_secs(2));
                drop(worker);
                Err(format!(
                    "{name} exceeded {WATCHDOG_TIMEOUT:?} wall-clock watchdog"
                ))
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                cleanup.release_all();
                drop(worker);
                Err(format!("{name} worker exited without reporting result"))
            }
        };
        outcome.unwrap();
    }

    /// Regression (codex finding 1): a store whose `mark_failed` would return an error
    /// plus a queued `forbidden` then `4012` must still reach `Replaced` with zero store
    /// writes attempted.
    #[test]
    fn failed_send_with_failing_mark_failed_and_4012_reaches_replaced_without_store_write() {
        run_with_wall_clock_watchdog(
            "failed_send_with_failing_mark_failed_and_4012_reaches_replaced_without_store_write",
            |cleanup| async move {
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("store.db");
                let (own, device_id, session_id, _) = test_ids();
                let m1 = ClientMessageId("019b0000-0000-7000-8000-000000000001".parse().unwrap());
                let m2 = ClientMessageId("019b0000-0000-7000-8000-000000000002".parse().unwrap());
                let (store, account) =
                    setup_store_and_account(&path, &[(m1, "m1-forbidden"), (m2, "m2-fails-send")])
                        .await;

                let write_attempts = Arc::new(AtomicUsize::new(0));
                let write_attempts_hook = write_attempts.clone();
                store.hooks.set(move |_, _| {
                    write_attempts_hook.fetch_add(1, Ordering::SeqCst);
                    Err(StorageError::Database)
                });

                let req1 = "019b0000-0000-7000-8000-000000000011".to_string();
                let (tx, rx) = mpsc::channel(8);
                tx.send(Ok(WireFrame::SyncCaughtUp {
                    request_id: None,
                    payload: SyncCaughtUp { head: EventSeq(0) },
                }))
                .await
                .unwrap();

                let (m2_entered_tx, mut m2_entered_rx) = mpsc::unbounded_channel();
                let (m2_release_tx, m2_release_rx) = oneshot::channel();
                let (sent_tx, mut sent_rx) = mpsc::unbounded_channel();
                let cancel = CancellationToken::new();
                cleanup.track_cancel(cancel.clone());

                let mut handle = SyncDriver::spawn(
                    GatedSendTransport {
                        send_steps: tokio::sync::Mutex::new(
                            [
                                SendStep::Ok(req1.clone()),
                                SendStep::WaitThenClosed {
                                    entered: m2_entered_tx,
                                    release: m2_release_rx,
                                },
                            ]
                            .into(),
                        ),
                        rx: tokio::sync::Mutex::new(Some(QueueReceiver {
                            rx,
                            recv_calls: 0,
                            on_recv: None,
                        })),
                        sent_tx,
                    },
                    CountingChatApi::default(),
                    account,
                    store.clone(),
                    SessionIdentity {
                        user_id: own,
                        device_id,
                        session_id,
                    },
                    Arc::new(Notify::new()),
                    cancel,
                );

                let sent = tokio::time::timeout(Duration::from_secs(5), sent_rx.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(sent, req1);
                tokio::time::timeout(Duration::from_secs(5), m2_entered_rx.recv())
                    .await
                    .unwrap()
                    .unwrap();

                tx.send(Ok(WireFrame::Error {
                    request_id: Some(req1.parse().unwrap()),
                    payload: ErrorFrame::new(ErrorCode::Forbidden, "forbidden"),
                }))
                .await
                .unwrap();
                tx.send(Err(WsError::Replaced)).await.unwrap();
                m2_release_tx.send(()).unwrap();

                tokio::time::timeout(Duration::from_secs(5), async {
                    while *handle.state.borrow_and_update() != SyncState::Replaced {
                        handle.state.changed().await.unwrap();
                    }
                })
                .await
                .unwrap();

                assert_eq!(write_attempts.load(Ordering::SeqCst), 0);
                let rows = store.run(|s| s.list_in_creation_order()).await.unwrap();
                assert_eq!(rows.len(), 2);
                assert!(rows.iter().all(|r| r.status == PendingStatus::Pending));
            },
        );
    }

    /// Regression (codex finding 2): while the store mutex is held by another operation,
    /// a failed send followed by a queued `forbidden` and either `4012` or cancellation
    /// finishes immediately without waiting for the store.
    #[test]
    fn failed_send_with_store_held_handles_4012_and_cancel_without_waiting() {
        run_with_wall_clock_watchdog(
            "failed_send_with_store_held_handles_4012_and_cancel_without_waiting",
            |cleanup| async move {
                let guard = Duration::from_secs(5);
                for use_cancel in [false, true] {
                    let dir = tempfile::tempdir().unwrap();
                    let path = dir.path().join("store.db");
                    let (own, device_id, session_id, _) = test_ids();
                    let m1 =
                        ClientMessageId("019b0000-0000-7000-8000-000000000001".parse().unwrap());
                    let m2 =
                        ClientMessageId("019b0000-0000-7000-8000-000000000002".parse().unwrap());
                    let (store, account) = setup_store_and_account(
                        &path,
                        &[(m1, "m1-forbidden"), (m2, "m2-fails-send")],
                    )
                    .await;

                    let req1 = "019b0000-0000-7000-8000-000000000011".to_string();
                    let (tx, rx) = mpsc::channel(8);
                    tx.send(Ok(WireFrame::SyncCaughtUp {
                        request_id: None,
                        payload: SyncCaughtUp { head: EventSeq(0) },
                    }))
                    .await
                    .unwrap();

                    let (recv_tx, mut recv_rx) = mpsc::unbounded_channel();
                    let (m2_entered_tx, mut m2_entered_rx) = mpsc::unbounded_channel();
                    let (m2_release_tx, m2_release_rx) = oneshot::channel();
                    let (sent_tx, mut sent_rx) = mpsc::unbounded_channel();
                    let cancel = CancellationToken::new();
                    cleanup.track_cancel(cancel.clone());

                    let mut handle = SyncDriver::spawn(
                        GatedSendTransport {
                            send_steps: tokio::sync::Mutex::new(
                                [
                                    SendStep::Ok(req1.clone()),
                                    SendStep::WaitThenClosed {
                                        entered: m2_entered_tx,
                                        release: m2_release_rx,
                                    },
                                ]
                                .into(),
                            ),
                            rx: tokio::sync::Mutex::new(Some(QueueReceiver {
                                rx,
                                recv_calls: 0,
                                on_recv: Some(recv_tx),
                            })),
                            sent_tx,
                        },
                        CountingChatApi::default(),
                        account,
                        store.clone(),
                        SessionIdentity {
                            user_id: own,
                            device_id,
                            session_id,
                        },
                        Arc::new(Notify::new()),
                        cancel.clone(),
                    );

                    assert_eq!(
                        tokio::time::timeout(guard, sent_rx.recv())
                            .await
                            .unwrap()
                            .unwrap(),
                        req1
                    );
                    tokio::time::timeout(guard, m2_entered_rx.recv())
                        .await
                        .unwrap()
                        .unwrap();

                    // Hold the store mutex on a blocking worker until released.
                    let (locked_tx, locked_rx) = oneshot::channel();
                    let (release_store_tx, release_store_rx) = std::sync::mpsc::channel();
                    cleanup.track_store_release(release_store_tx.clone());
                    let store_bg = store.clone();
                    let holder = tokio::spawn(async move {
                        store_bg
                            .run(move |_| {
                                let _ = locked_tx.send(());
                                let _ = release_store_rx.recv();
                                Ok(())
                            })
                            .await
                    });
                    tokio::time::timeout(guard, locked_rx)
                        .await
                        .unwrap()
                        .unwrap();

                    tx.send(Ok(WireFrame::Error {
                        request_id: Some(req1.parse().unwrap()),
                        payload: ErrorFrame::new(ErrorCode::Forbidden, "forbidden"),
                    }))
                    .await
                    .unwrap();
                    if !use_cancel {
                        tx.send(Err(WsError::Replaced)).await.unwrap();
                    }

                    let started = tokio::time::Instant::now();
                    m2_release_tx.send(()).unwrap();
                    if use_cancel {
                        // Wait until drain_after_failed_send has consumed Error(Forbidden) and
                        // parked on recv() call #3 before cancelling.
                        let reached = tokio::time::timeout(guard, async {
                            while let Some(count) = recv_rx.recv().await {
                                if count >= 3 {
                                    return true;
                                }
                            }
                            false
                        })
                        .await
                        .unwrap();
                        assert!(reached, "receiver ended unexpectedly before recv #3");
                        cancel.cancel();
                        tokio::time::timeout(guard, handle._tasks.join_next())
                            .await
                            .unwrap()
                            .unwrap()
                            .unwrap();
                    } else {
                        tokio::time::timeout(guard, async {
                            while *handle.state.borrow_and_update() != SyncState::Replaced {
                                handle.state.changed().await.unwrap();
                            }
                        })
                        .await
                        .unwrap();
                    }
                    assert_eq!(started.elapsed(), Duration::ZERO);

                    release_store_tx.send(()).unwrap();
                    tokio::time::timeout(guard, holder)
                        .await
                        .unwrap()
                        .unwrap()
                        .unwrap();
                }
            },
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_send_read_handles_4012_4002_and_replays_on_plain_close() {
        struct ReadScriptSender {
            attempt: usize,
            results: tokio::sync::Mutex<VecDeque<Result<String, WsError>>>,
            sent: mpsc::UnboundedSender<(usize, ConversationRead)>,
        }
        impl SyncSender for ReadScriptSender {
            async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
                unreachable!()
            }
            async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
                Ok(())
            }
            async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
                Ok(())
            }
            async fn send_conversation_read(
                &self,
                read: ConversationRead,
            ) -> Result<String, WsError> {
                let res = self
                    .results
                    .lock()
                    .await
                    .pop_front()
                    .unwrap_or_else(|| Ok(format!("read-{}", self.attempt)));
                if res.is_ok() {
                    let _ = self.sent.send((self.attempt, read));
                }
                res
            }
            async fn send_auth_refresh(&self, _: AuthRefresh) -> Result<(), WsError> {
                Ok(())
            }
            async fn close(&self) -> Result<(), WsError> {
                Ok(())
            }
        }

        enum Expected {
            Replaced,
            SessionRevoked,
            RetryAndResend,
        }
        struct Case {
            terminal: WsError,
            expected: Expected,
        }
        let cases = [
            Case {
                terminal: WsError::Replaced,
                expected: Expected::Replaced,
            },
            Case {
                terminal: WsError::SessionRevoked,
                expected: Expected::SessionRevoked,
            },
            Case {
                terminal: WsError::Closed(4010),
                expected: Expected::RetryAndResend,
            },
        ];

        let guard = Duration::from_secs(5);
        for case in cases {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            let (own, _, _, conv) = test_ids();
            let (store, account) = setup_store_and_account(&path, &[]).await;
            let session = account.session_stamp().await.unwrap();
            let cancel = CancellationToken::new();
            let (changes, _) = broadcast::channel(super::CHAT_CHANGE_CAPACITY);
            let (state_tx, mut state_rx) = watch::channel(SyncState::CatchingUp);
            let driver = super::Driver {
                api: CountingChatApi::default(),
                account,
                store,
                session,
                changes,
                state: state_tx,
                cancel: cancel.clone(),
            };

            let mut machine = SyncMachine::for_user(EventSeq(0), own);
            assert!(
                machine
                    .handle(Input::LocalRead {
                        conversation_id: conv,
                        last_read_sequence: SequenceNumber(5),
                    })
                    .is_empty()
            );

            let outbound = Notify::new();
            let mut wakeups = Wakeups {
                outbound: &outbound,
                send_pause: None,
                shared_pause: Default::default(),
                connect_pause: Default::default(),
                user_id: own,
                snapshots: 0,
                paced: false,
                caught_up: false,
                repair_due: false,
            };
            let mut conversations = HashMap::new();

            let (tx1, rx1) = mpsc::channel(8);
            tx1.send(Ok(WireFrame::SyncCaughtUp {
                request_id: None,
                payload: SyncCaughtUp { head: EventSeq(0) },
            }))
            .await
            .unwrap();
            let (recv_tx, mut recv_rx) = mpsc::unbounded_channel();
            let (sent_tx, mut sent_rx) = mpsc::unbounded_channel();
            let sender1 = ReadScriptSender {
                attempt: 0,
                results: tokio::sync::Mutex::new([Err(WsError::ConnectionClosed)].into()),
                sent: sent_tx.clone(),
            };
            let mut receiver1 = QueueReceiver {
                rx: rx1,
                recv_calls: 0,
                on_recv: Some(recv_tx),
            };

            let disconnect = {
                let conn1 = driver.connected(
                    &mut machine,
                    &mut conversations,
                    &sender1,
                    &mut receiver1,
                    &mut wakeups,
                    "access-0",
                );
                let control = async {
                    let reached = tokio::time::timeout(guard, async {
                        while let Some(count) = recv_rx.recv().await {
                            if count >= 2 {
                                return true;
                            }
                        }
                        false
                    })
                    .await
                    .unwrap();
                    assert!(
                        reached,
                        "receiver ended before entering drain_after_failed_send"
                    );
                    assert_ne!(*state_rx.borrow_and_update(), SyncState::Live);
                    tx1.send(Err(case.terminal)).await.unwrap();
                };
                let (disconnect, ()) = tokio::join!(conn1, control);
                disconnect
            };

            match case.expected {
                Expected::Replaced => {
                    assert!(matches!(disconnect, Disconnect::Socket(WsError::Replaced)));
                }
                Expected::SessionRevoked => {
                    assert!(matches!(
                        disconnect,
                        Disconnect::Socket(WsError::SessionRevoked)
                    ));
                }
                Expected::RetryAndResend => {
                    assert!(matches!(disconnect, Disconnect::Retry(None)));
                    assert!(sent_rx.try_recv().is_err());

                    machine.handle(Input::Disconnected);
                    let (tx2, rx2) = mpsc::channel(8);
                    let sender2 = ReadScriptSender {
                        attempt: 1,
                        results: tokio::sync::Mutex::new(VecDeque::new()),
                        sent: sent_tx,
                    };
                    let mut receiver2 = QueueReceiver {
                        rx: rx2,
                        recv_calls: 0,
                        on_recv: None,
                    };
                    let conn2 = driver.connected(
                        &mut machine,
                        &mut conversations,
                        &sender2,
                        &mut receiver2,
                        &mut wakeups,
                        "access-0",
                    );
                    let control2 = async {
                        assert!(sent_rx.try_recv().is_err());
                        tx2.send(Ok(WireFrame::SyncCaughtUp {
                            request_id: None,
                            payload: SyncCaughtUp { head: EventSeq(0) },
                        }))
                        .await
                        .unwrap();
                        let (attempt, read) = tokio::time::timeout(guard, sent_rx.recv())
                            .await
                            .unwrap()
                            .unwrap();
                        assert_eq!(attempt, 1);
                        assert_eq!(
                            read,
                            ConversationRead {
                                conversation_id: conv,
                                last_read_sequence: SequenceNumber(5),
                            }
                        );
                        tokio::time::timeout(guard, async {
                            while *state_rx.borrow_and_update() != SyncState::Live {
                                state_rx.changed().await.unwrap();
                            }
                        })
                        .await
                        .unwrap();
                        cancel.cancel();
                    };
                    let (disconnect2, ()) = tokio::join!(conn2, control2);
                    assert!(matches!(disconnect2, Disconnect::Stop));
                }
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn driver_machine_and_store_receipt_positions_agree_after_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let (own, _, _, conv) = test_ids();
        let peer: UserId = "00000000-0000-0000-0000-000000000011".parse().unwrap();
        let unknown: UserId = "00000000-0000-0000-0000-000000000999".parse().unwrap();
        let (store, account) = setup_store_and_account(&path, &[]).await;
        let session = account.session_stamp().await.unwrap();
        let cancel = CancellationToken::new();
        let (changes, _) = broadcast::channel(super::CHAT_CHANGE_CAPACITY);
        let (state_tx, _) = watch::channel(SyncState::CatchingUp);
        let driver = super::Driver {
            api: CountingChatApi::default(),
            account: account.clone(),
            store: store.clone(),
            session,
            changes,
            state: state_tx,
            cancel: cancel.clone(),
        };

        let init_machine = || async {
            let (cursor, known) = store
                .run(|s| Ok((s.cursor()?, s.conversation_receipt_states()?)))
                .await
                .unwrap();
            let mut m = SyncMachine::for_user(cursor, own);
            for c in known {
                m.handle(Input::ConversationKnown {
                    conversation_id: c.id,
                    peer_user_id: c.peer_user_id,
                    peer_delivered_sequence: c.cursors.peer_delivered_sequence,
                    peer_read_sequence: c.cursors.peer_read_sequence,
                    synced_read_sequence: c.cursors.synced_read_sequence,
                });
            }
            m
        };

        let mut machine = init_machine().await;
        let outbound = Notify::new();
        let mut wakeups = Wakeups {
            outbound: &outbound,
            send_pause: None,
            shared_pause: Default::default(),
            connect_pause: Default::default(),
            user_id: own,
            snapshots: 0,
            paced: false,
            caught_up: false,
            repair_due: false,
        };
        let mut conversations = HashMap::new();
        let (tx1, rx1) = mpsc::channel(8);
        for ev in [
            Event {
                event_seq: EventSeq(1),
                event_type: EventType::MessageDelivered,
                conversation_id: conv,
                message_id: None,
                sequence_number: Some(SequenceNumber(4)),
                actor_id: Some(peer),
            },
            Event {
                event_seq: EventSeq(2),
                event_type: EventType::MessageRead,
                conversation_id: conv,
                message_id: None,
                sequence_number: Some(SequenceNumber(3)),
                actor_id: Some(own),
            },
            Event {
                event_seq: EventSeq(3),
                event_type: EventType::MessageRead,
                conversation_id: conv,
                message_id: None,
                sequence_number: Some(SequenceNumber(9)),
                actor_id: Some(unknown),
            },
        ] {
            tx1.send(Ok(WireFrame::Event(ev))).await.unwrap();
        }
        tx1.send(Ok(WireFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(3) },
        }))
        .await
        .unwrap();
        tx1.send(Err(WsError::Closed(4010))).await.unwrap();

        struct AckOkSender;
        impl SyncSender for AckOkSender {
            async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
                unreachable!()
            }
            async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
                Ok(())
            }
            async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
                Ok(())
            }
            async fn send_conversation_read(&self, _: ConversationRead) -> Result<String, WsError> {
                unreachable!()
            }
            async fn send_auth_refresh(&self, _: AuthRefresh) -> Result<(), WsError> {
                Ok(())
            }
            async fn close(&self) -> Result<(), WsError> {
                Ok(())
            }
        }

        let mut receiver1 = QueueReceiver {
            rx: rx1,
            recv_calls: 0,
            on_recv: None,
        };
        let _ = driver
            .connected(
                &mut machine,
                &mut conversations,
                &AckOkSender,
                &mut receiver1,
                &mut wakeups,
                "access-0",
            )
            .await;

        let stored = store
            .run(move |s| s.receipt_cursors(conv))
            .await
            .unwrap()
            .unwrap();
        let before_restart = machine.receipt_state(conv);
        assert_eq!(
            before_restart.peer_delivered_sequence,
            stored.peer_delivered_sequence
        );
        assert_eq!(before_restart.peer_read_sequence, stored.peer_read_sequence);
        assert_eq!(
            before_restart.synced_read_sequence,
            stored.synced_read_sequence
        );
        assert_eq!(
            (
                before_restart.peer_delivered_sequence.0,
                before_restart.peer_read_sequence.0,
                before_restart.synced_read_sequence.0,
            ),
            (4, 0, 3)
        );

        // Restart: fresh SyncMachine initialized from store agrees with pre-restart state and SQLite.
        let restarted = init_machine().await;
        assert_eq!(restarted.cursor(), EventSeq(3));
        assert_eq!(restarted.receipt_state(conv), before_restart);
    }

    #[tokio::test]
    async fn ensure_conversations_does_not_hide_cancellation_or_ended_session() {
        use relay_storage::{ConversationRow, ReceiptEvent, ReceiptKind, ReportedCursors};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let (own, _, _, conv) = test_ids();
        let peer: UserId = "00000000-0000-0000-0000-000000000011".parse().unwrap();
        let unknown: UserId = "00000000-0000-0000-0000-000000000999".parse().unwrap();
        let (store, account) = setup_store_and_account(&path, &[]).await;
        let session = account.session_stamp().await.unwrap();
        store
            .run(move |s| {
                s.upsert_conversation(&ConversationRow {
                    peer_deleted: false,
                    id: conv,
                    peer_user_id: peer,
                    peer_handle: "peer".into(),
                    last_sequence: SequenceNumber(8),
                    last_activity: "2026-12-09T00:00:00Z".into(),
                    created_at: None,
                    reported: ReportedCursors::default(),
                    contact_state: None,
                })
            })
            .await
            .unwrap();
        let receipt = [ReceiptEvent {
            conversation_id: conv,
            actor_id: Some(unknown),
            kind: ReceiptKind::Read,
            sequence_number: Some(SequenceNumber(8)),
        }];

        // Cancelled during best-effort list failure returns Ok(None), not Ok(Some(_)).
        let cancel_on_list = CancellationToken::new();
        struct CancelOnListApi(CancellationToken);
        impl ChatApi for CancelOnListApi {
            async fn conversation(
                &self,
                _: String,
                _: relay_domain::ConversationId,
            ) -> Result<relay_protocol::http::ConversationSummary, crate::CoreError> {
                Err(crate::CoreError::Network)
            }
            async fn open_direct(
                &self,
                _: String,
                _: String,
            ) -> Result<ConversationSummary, CoreError> {
                unreachable!()
            }
            async fn list_conversations(
                &self,
                _: String,
                _: Option<String>,
            ) -> Result<ConversationListResponse, CoreError> {
                self.0.cancel();
                Err(CoreError::Network)
            }
            async fn history(
                &self,
                _: String,
                _: ConversationId,
                _: HistoryQuery,
            ) -> Result<ConversationMessagesResponse, CoreError> {
                unreachable!()
            }
        }
        let (changes, _) = broadcast::channel(super::CHAT_CHANGE_CAPACITY);
        let (state_tx, _) = watch::channel(SyncState::CatchingUp);
        let driver1 = super::Driver {
            api: CancelOnListApi(cancel_on_list.clone()),
            account: account.clone(),
            store: store.clone(),
            session,
            changes: changes.clone(),
            state: state_tx.clone(),
            cancel: cancel_on_list,
        };
        let mut seen = std::collections::HashSet::new();
        assert!(matches!(
            driver1
                .ensure_conversations(&[], &[], &receipt, &mut seen)
                .await,
            Ok(None)
        ));
        assert!(seen.is_empty());

        // Ended session / credential rejection propagates Err, not Ok(Some(_)).
        account.clear().await;
        let driver2 = super::Driver {
            api: CancelOnListApi(CancellationToken::new()),
            account,
            store,
            session,
            changes,
            state: state_tx,
            cancel: CancellationToken::new(),
        };
        let mut seen2 = std::collections::HashSet::new();
        let err = driver2
            .ensure_conversations(&[], &[], &receipt, &mut seen2)
            .await
            .unwrap_err();
        assert!(err.is_credential_rejection());
        assert!(seen2.is_empty());
        let _ = own;
    }
}
