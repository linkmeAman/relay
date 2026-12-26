//! `relay listen`: cursor sync, live events, snapshot reset and in-band access renewal
//! (`ADR-015`, `ADR-017`, `ADR-025`, `ADR-029`, `ADR-056`, `PRO-035`–`PRO-038`).

use std::{
    collections::HashSet,
    future::{Future, poll_fn},
    pin::Pin,
    task::Poll,
    time::Duration,
};

use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber, UserId};
use relay_network::{
    ApiClient,
    ws::{ReconnectSchedule, Reconnector, ServerFrame, WsClient, WsError, WsReceiver, WsSender},
};
use relay_protocol::{
    AuthRefresh, ErrorCode, Event, EventType, SyncAck, SyncHello,
    http::{HistoryQuery, MessageSummary},
};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::time::Instant;

use crate::{
    Error,
    commands::{
        RenewOutcome, Renewal, clear_session, render_message_sender_and_body, renew_with_outcome,
    },
    live::{access_token, random_jitter_ms},
    session::{State, Store, needs_refresh},
    snapshot,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RECONNECT_ATTEMPTS: u32 = 5;
/// One history request plus three backoff retries before the event is left unacknowledged.
const HISTORY_MAX_ATTEMPTS: u32 = 4;
/// Snapshot attempts, failed ones included, allowed without durable event progress in
/// between (ADR-056 item 5).
const RESET_MAX_ATTEMPTS: u32 = 2;
/// Rejected socket attempts that used a refreshed token before `listen` stops (ADR-042).
/// The first socket rejection only asks for a refresh and does not count.
const AUTH_FAILURE_LIMIT: u32 = 3;
/// Consecutive HTTP-read (`history` or `snapshot`) `401` rejections before `listen` stops.
const HTTP_AUTH_FAILURE_LIMIT: u32 = 3;
/// Renew this long before access expiry, matching the one-shot commands' 60 s window.
const RENEW_LEAD: Duration = Duration::from_secs(60);
/// Pause after a renewal (or a transient renewal failure) before the next attempt.
const RENEW_RETRY: Duration = Duration::from_secs(5);

/// Compatibility bridge until CH10 changes `Event.sequence_number` to `Option<SequenceNumber>`.
trait OptSequence {
    fn into_opt(self) -> Option<SequenceNumber>;
}

impl OptSequence for SequenceNumber {
    fn into_opt(self) -> Option<SequenceNumber> {
        Some(self)
    }
}

impl OptSequence for Option<SequenceNumber> {
    fn into_opt(self) -> Option<SequenceNumber> {
        self
    }
}

/// How an HTTP read made on behalf of the listener failed.
pub(crate) enum FetchError {
    /// Network trouble, rate limiting or a server error: worth retrying later.
    Transient,
    /// The access token was rejected (`401`): refresh, then let the server replay.
    Unauthorized,
    /// Any other rejection (`404`, `403`, ...): stop without acknowledging.
    Permanent(relay_network::Error),
}

impl From<relay_network::Error> for FetchError {
    fn from(error: relay_network::Error) -> Self {
        match error {
            relay_network::Error::Api(api) if api.status == 401 => Self::Unauthorized,
            relay_network::Error::Api(api) if api.status == 429 || api.status >= 500 => {
                Self::Transient
            }
            relay_network::Error::Api(_) => Self::Permanent(error),
            _ => Self::Transient,
        }
    }
}

pub(crate) async fn listen(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    explicit_cursor: Option<EventSeq>,
) -> Result<(), Error> {
    listen_with_schedule(
        api,
        store,
        state,
        explicit_cursor,
        ReconnectSchedule::default(),
    )
    .await
}

/// Retry bookkeeping and snapshot deduplication state that survives reconnects.
#[derive(Default)]
struct Flags {
    /// A `4001`/WS-upgrade `401` already asked for a refresh since the last `sync.caught_up`,
    /// so every later socket attempt uses a refreshed token (ADR-042).
    refreshed_for_4001: bool,
    /// Rejected socket attempts since then that used a refreshed token (ADR-042).
    auth_failures: u32,
    /// Consecutive HTTP-read (`history` or `snapshot`) `401` rejections since the last
    /// `sync.caught_up`. Kept separate from socket rejections.
    http_auth_failures: u32,
    /// Snapshot attempts since the last event that raised the saved cursor (ADR-056 item 5).
    /// Connections, refreshes, snapshots and `sync.caught_up` never clear it.
    snapshot_attempts: u32,
    /// Messages already rendered by the active `sync.reset_required` snapshot, keyed by
    /// `(conversation_id, message_id)` so catch-up replay commits and acknowledges them without
    /// printing duplicates (`ADR-029`). Cleared once `sync.caught_up` finishes recovery.
    suppressed_snapshot_messages: HashSet<(ConversationId, MessageId)>,
    /// True after recovery reused an already-rotated token so the next connect tries that
    /// token before `ensure_fresh_listen_session` can spend another refresh.
    try_rotated_token: bool,
}

impl Flags {
    /// Counts a snapshot attempt before its first request and returns the head to resume
    /// from. A used-up budget wins over a missing head; a reset without a head has no safe
    /// resume point, so it starts and counts nothing (`ADR-029`, `ADR-056` item 5).
    fn start_snapshot(&mut self, head: Option<EventSeq>) -> Result<EventSeq, Error> {
        if self.snapshot_attempts >= RESET_MAX_ATTEMPTS {
            return Err(Error::ResetLoop);
        }
        let head = head.ok_or(Error::ResetNeedsServerUpgrade)?;
        self.snapshot_attempts += 1;
        Ok(head)
    }
}

enum ListenStep {
    CtrlC,
    /// `sync.reset_required` with the server-captured head, if the server sent one.
    Reset(Option<EventSeq>),
    /// Socket rejection (`4001` close or `ErrorCode::Unauthorized` frame).
    Unauthorized,
    /// HTTP history read returned `401` with the given access token.
    HttpUnauthorized(String),
    SessionRevoked,
    /// Close `4012`: a newer connection of this device took over (ADR-040).
    Replaced,
    TransientDrop,
}

/// Persistent Ctrl-C listener kept alive for the entire `listen` run so a `SIGINT`
/// arriving while a request (such as an in-flight token refresh) is running is never
/// dropped between `tokio::select!` calls.
pub(crate) struct Shutdown {
    triggered: bool,
    signal: Pin<Box<dyn Future<Output = std::io::Result<()>> + Send>>,
}

impl Shutdown {
    /// Creates the listener and polls it once so Tokio registers the signal receiver
    /// immediately rather than waiting for the first `select!`.
    pub(crate) async fn new() -> Self {
        let mut shutdown = Self {
            triggered: false,
            signal: Box::pin(tokio::signal::ctrl_c()),
        };
        let _ = shutdown.is_triggered().await;
        shutdown
    }

    /// Returns `true` if Ctrl-C has already arrived without blocking.
    async fn is_triggered(&mut self) -> bool {
        if self.triggered {
            return true;
        }
        poll_fn(|cx| {
            if self.signal.as_mut().poll(cx).is_ready() {
                self.triggered = true;
            }
            Poll::Ready(self.triggered)
        })
        .await
    }

    /// Waits until Ctrl-C arrives (resolving immediately if it already did).
    async fn wait(&mut self) {
        if self.triggered {
            return;
        }
        poll_fn(|cx| {
            let poll = self.signal.as_mut().poll(cx);
            if poll.is_ready() {
                self.triggered = true;
            }
            poll.map(|_| ())
        })
        .await;
    }
}

async fn listen_with_schedule(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    explicit_cursor: Option<EventSeq>,
    schedule: ReconnectSchedule,
) -> Result<(), Error> {
    let mut cursor = explicit_cursor
        .or(state.event_cursor)
        .unwrap_or(EventSeq(0));
    let mut reconnector = Reconnector::new(schedule);
    let mut flags = Flags::default();
    let mut shutdown = Shutdown::new().await;
    let started = Instant::now();

    loop {
        if shutdown.is_triggered().await {
            return Ok(());
        }
        if !std::mem::take(&mut flags.try_rotated_token)
            && !ensure_fresh_listen_session(api, store, state, &mut reconnector, &mut shutdown)
                .await?
        {
            return Ok(());
        }
        let token = access_token(state)?;

        let (sender, mut receiver) = tokio::select! {
            biased;
            () = shutdown.wait() => {
                return Ok(());
            }
            res = tokio::time::timeout(CONNECT_TIMEOUT, WsClient::connect(&state.server_url, &token)) => {
                match res {
                    Ok(Ok(pair)) => pair,
                    Ok(Err(WsError::Unauthorized)) => {
                        if !recover_auth(
                            api,
                            store,
                            state,
                            &mut flags,
                            &mut reconnector,
                            &mut shutdown,
                            &token,
                            AuthFailureKind::Socket,
                        )
                        .await?
                        {
                            return Ok(());
                        }
                        continue;
                    }
                    Ok(Err(WsError::SessionRevoked)) => {
                        clear_session(store, state).await?;
                        return Err(Error::Ws(WsError::SessionRevoked));
                    }
                    Ok(Err(WsError::InvalidUrl)) => return Err(Error::Ws(WsError::InvalidUrl)),
                    Ok(Err(_)) | Err(_) => {
                        if !sleep_reconnect(&mut reconnector, &mut shutdown).await? {
                            return Ok(());
                        }
                        continue;
                    }
                }
            }
        };

        reconnector.on_connected(started.elapsed());
        let step = if sender
            .send_sync_hello(SyncHello {
                cursor,
                // The CLI persists only session and cursor, never message text.
                whole_author_parked: Some(true),
            })
            .await
            .is_err()
        {
            Ok(ListenStep::TransientDrop)
        } else {
            let mut connection = Connection {
                api,
                store,
                sender: &sender,
                receiver: &mut receiver,
                schedule,
                shutdown: &mut shutdown,
            };
            connection.drive(state, &mut cursor, &mut flags).await
        };
        let _ = sender.close().await;
        receiver.close().await;
        reconnector.on_disconnected(started.elapsed());

        match step? {
            ListenStep::CtrlC => return Ok(()),
            ListenStep::Reset(head) => {
                let head = flags.start_snapshot(head)?;
                let snapshot_token = access_token(state)?;
                let fetched = tokio::select! {
                    biased;
                    () = shutdown.wait() => {
                        return Ok(());
                    }
                    fetched = snapshot::fetch(api, state, head) => fetched,
                };
                match fetched {
                    Ok(snapshot) => {
                        // Display the snapshot, then store exactly the pre-snapshot head and
                        // resume from it: events after the head replay through catch-up.
                        for line in snapshot.lines {
                            println!("{line}");
                        }
                        store.commit_cursor(state, head).await?;
                        cursor = head;
                        flags.suppressed_snapshot_messages = snapshot.displayed_messages;
                        println!("snapshot applied; resuming from event {}", head.0);
                    }
                    Err(FetchError::Unauthorized) => {
                        if !recover_auth(
                            api,
                            store,
                            state,
                            &mut flags,
                            &mut reconnector,
                            &mut shutdown,
                            &snapshot_token,
                            AuthFailureKind::HttpRead,
                        )
                        .await?
                        {
                            return Ok(());
                        }
                    }
                    Err(FetchError::Transient) => {
                        if !sleep_reconnect(&mut reconnector, &mut shutdown).await? {
                            return Ok(());
                        }
                    }
                    Err(FetchError::Permanent(error)) => return Err(error.into()),
                }
            }
            ListenStep::Unauthorized => {
                if !recover_auth(
                    api,
                    store,
                    state,
                    &mut flags,
                    &mut reconnector,
                    &mut shutdown,
                    &token,
                    AuthFailureKind::Socket,
                )
                .await?
                {
                    return Ok(());
                }
            }
            ListenStep::HttpUnauthorized(http_token) => {
                if !recover_auth(
                    api,
                    store,
                    state,
                    &mut flags,
                    &mut reconnector,
                    &mut shutdown,
                    &http_token,
                    AuthFailureKind::HttpRead,
                )
                .await?
                {
                    return Ok(());
                }
            }
            ListenStep::SessionRevoked => {
                clear_session(store, state).await?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            ListenStep::Replaced => {
                // Stop listening without a reconnect or refresh, and keep the saved
                // session and cursor (`CE-043`, `PRO-020`, ADR-040). The connection lock
                // is held until the process exits.
                println!("replaced");
                return Err(Error::Ws(WsError::Replaced));
            }
            ListenStep::TransientDrop => {
                if !sleep_reconnect(&mut reconnector, &mut shutdown).await? {
                    return Ok(());
                }
            }
        }
    }
}

enum AuthFailureKind {
    Socket,
    HttpRead,
}

fn is_transient_refresh_error(error: &Error) -> bool {
    matches!(error, Error::Network(relay_network::Error::Transport))
        || matches!(
            error,
            Error::Network(relay_network::Error::Api(api))
                if api.status == 429 || api.status >= 500
        )
}

/// Retries session renewal with bounded backoff on transient failures, letting any
/// in-flight single-use refresh finish and save before checking `shutdown` (`CE-042`).
async fn renew_with_backoff(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    reconnector: &mut Reconnector,
    shutdown: &mut Shutdown,
    mode: Renewal<'_>,
) -> Result<Option<RenewOutcome>, Error> {
    loop {
        if shutdown.is_triggered().await {
            return Ok(None);
        }
        match renew_with_outcome(api, store, state, mode).await {
            Ok(outcome) => {
                return Ok((!shutdown.is_triggered().await).then_some(outcome));
            }
            Err(error) if is_transient_refresh_error(&error) => {
                if !sleep_reconnect(reconnector, shutdown).await? {
                    return Ok(None);
                }
            }
            Err(error) => return Err(error),
        }
    }
}

/// Ensures the session is fresh before connecting, retrying transient refresh failures
/// with the bounded reconnect backoff without counting or resetting auth-failure state.
async fn ensure_fresh_listen_session(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    reconnector: &mut Reconnector,
    shutdown: &mut Shutdown,
) -> Result<bool, Error> {
    if shutdown.is_triggered().await {
        return Ok(false);
    }
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    if !needs_refresh(session, OffsetDateTime::now_utc())? {
        return Ok(true);
    }
    Ok(renew_with_backoff(
        api,
        store,
        state,
        reconnector,
        shutdown,
        Renewal::UnlessNewerOnDisk,
    )
    .await?
    .is_some())
}

/// Recovers from a socket (`4001`/upgrade `401`) or HTTP-read (`history`/`snapshot` `401`)
/// rejection. Socket and HTTP-read rejections use separate counters, both reset by
/// `sync.caught_up`. If the token has already rotated since `used_token` (in-band or by
/// another command), reconnects with it before refreshing while still counting under M5.
/// Transient refresh failures retry with bounded backoff and neither count nor reset.
/// Confirmed refresh rejections clear the matching session inside `renew_with_outcome`.
#[allow(clippy::too_many_arguments)]
async fn recover_auth(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    flags: &mut Flags,
    reconnector: &mut Reconnector,
    shutdown: &mut Shutdown,
    used_token: &str,
    kind: AuthFailureKind,
) -> Result<bool, Error> {
    if shutdown.is_triggered().await {
        return Ok(false);
    }
    let limit_reached = match kind {
        AuthFailureKind::Socket => {
            if flags.refreshed_for_4001 {
                flags.auth_failures += 1;
                flags.auth_failures >= AUTH_FAILURE_LIMIT
            } else {
                false
            }
        }
        AuthFailureKind::HttpRead => {
            flags.http_auth_failures += 1;
            flags.http_auth_failures >= HTTP_AUTH_FAILURE_LIMIT
        }
    };
    if limit_reached {
        println!("connection failed");
        return Err(Error::ConnectionFailed);
    }
    let Some(outcome) = renew_with_backoff(
        api,
        store,
        state,
        reconnector,
        shutdown,
        Renewal::UnlessRotatedFrom(used_token),
    )
    .await?
    else {
        return Ok(false);
    };
    if matches!(kind, AuthFailureKind::Socket) {
        flags.refreshed_for_4001 = true;
    }
    flags.try_rotated_token = outcome == RenewOutcome::ReusedExisting;
    Ok(true)
}

trait InBandRenewer {
    async fn renew_in_band(&mut self, state: &mut State) -> Result<bool, Error>;
}

struct LiveRenewer<'a> {
    api: &'a ApiClient,
    store: &'a Store,
    sender: &'a WsSender,
}

impl InBandRenewer for LiveRenewer<'_> {
    /// Rotates the access token before it expires and hands it to the live socket
    /// (`ADR-017`). Returns `false` when the socket is gone.
    async fn renew_in_band(&mut self, state: &mut State) -> Result<bool, Error> {
        match renew_with_outcome(self.api, self.store, state, Renewal::UnlessNewerOnDisk).await {
            Ok(_) => Ok(send_auth_refresh(self.sender, state).await.is_ok()),
            Err(Error::Network(error)) => match FetchError::from(error) {
                // Try again after RENEW_RETRY; the server's grace period covers the gap.
                FetchError::Transient => Ok(true),
                FetchError::Unauthorized => Err(Error::Ws(WsError::Unauthorized)),
                FetchError::Permanent(error) => Err(error.into()),
            },
            Err(error) => Err(error),
        }
    }
}

struct Connection<'a> {
    api: &'a ApiClient,
    store: &'a Store,
    sender: &'a WsSender,
    receiver: &'a mut WsReceiver,
    schedule: ReconnectSchedule,
    shutdown: &'a mut Shutdown,
}

impl Connection<'_> {
    async fn drive(
        &mut self,
        state: &mut State,
        cursor: &mut EventSeq,
        flags: &mut Flags,
    ) -> Result<ListenStep, Error> {
        let mut renewer = LiveRenewer {
            api: self.api,
            store: self.store,
            sender: self.sender,
        };
        self.drive_with(state, cursor, flags, &mut renewer).await
    }

    async fn drive_with(
        &mut self,
        state: &mut State,
        cursor: &mut EventSeq,
        flags: &mut Flags,
        renewer: &mut impl InBandRenewer,
    ) -> Result<ListenStep, Error> {
        let mut renew_not_before = Instant::now();
        loop {
            if self.shutdown.is_triggered().await {
                return Ok(ListenStep::CtrlC);
            }
            let renew_at = renewal_deadline(state)?.map(|at| at.max(renew_not_before));
            tokio::select! {
                biased;
                () = self.shutdown.wait() => {
                    return Ok(ListenStep::CtrlC);
                }
                () = sleep_until_or_never(renew_at) => {
                    let ok = renewer.renew_in_band(state).await?;
                    if self.shutdown.is_triggered().await {
                        return Ok(ListenStep::CtrlC);
                    }
                    if !ok {
                        return Ok(ListenStep::TransientDrop);
                    }
                    renew_not_before = Instant::now() + RENEW_RETRY;
                }
                frame = self.receiver.recv() => match frame {
                    Ok(ServerFrame::Event(event)) => {
                        if let Some(step) = self.apply_event(state, cursor, flags, &event).await? {
                            return Ok(step);
                        }
                    }
                    Ok(ServerFrame::SyncCaughtUp { payload, .. }) => {
                        // Only caught-up resets the ADR-042 and HTTP-read counts, never an
                        // upgrade, an acknowledged event or a refresh.
                        flags.refreshed_for_4001 = false;
                        flags.auth_failures = 0;
                        flags.http_auth_failures = 0;
                        flags.suppressed_snapshot_messages.clear();
                        println!("caught up at {}", payload.head.0);
                    }
                    Ok(ServerFrame::SyncResetRequired { payload, .. }) => {
                        return Ok(ListenStep::Reset(payload.head));
                    }
                    Ok(ServerFrame::Error { payload, .. }) => {
                        if payload.code == ErrorCode::Unauthorized {
                            return Ok(ListenStep::Unauthorized);
                        }
                        if !payload.retryable {
                            return Err(Error::WsFrame {
                                code: payload.code,
                                retry_after_ms: payload.retry_after_ms,
                            });
                        }
                        return Ok(ListenStep::TransientDrop);
                    }
                    Ok(_) => {}
                    Err(WsError::Unauthorized) => return Ok(ListenStep::Unauthorized),
                    Err(WsError::SessionRevoked) => return Ok(ListenStep::SessionRevoked),
                    Err(WsError::Replaced) => return Ok(ListenStep::Replaced),
                    Err(WsError::UnsupportedVersion) => {
                        return Err(Error::Ws(WsError::UnsupportedVersion));
                    }
                    Err(_) => return Ok(ListenStep::TransientDrop),
                }
            }
        }
    }

    /// Displays one event (fetching its body first), then persists and acknowledges it.
    /// Returns a step when the event must stay unacknowledged so the server replays it. An
    /// event that does not directly follow the cursor (a gap, a duplicate or a lower one) is
    /// discarded unseen, and the next `sync.hello` resyncs from the cursor (`PRO-037`).
    async fn apply_event(
        &mut self,
        state: &mut State,
        cursor: &mut EventSeq,
        flags: &mut Flags,
        event: &Event,
    ) -> Result<Option<ListenStep>, Error> {
        if cursor.next() != Ok(event.event_seq) {
            return Ok(Some(ListenStep::TransientDrop));
        }
        let already_shown_in_snapshot = event.event_type == EventType::MessageNew
            && event.message_id.is_some_and(|id| {
                flags
                    .suppressed_snapshot_messages
                    .contains(&(event.conversation_id, id))
            });
        if !already_shown_in_snapshot {
            let mut body_line = None;
            if event.event_type == EventType::MessageNew
                && let Some(seq) = event.sequence_number.into_opt()
            {
                let http_token = access_token(state)?;
                let fetched = tokio::select! {
                    biased;
                    () = self.shutdown.wait() => {
                        return Ok(Some(ListenStep::CtrlC));
                    }
                    line = fetch_body_with_retry(self.api, state, event, seq, self.schedule) => line,
                };
                match fetched {
                    Ok(line) => body_line = Some(line),
                    Err(FetchError::Transient) => return Ok(Some(ListenStep::TransientDrop)),
                    Err(FetchError::Unauthorized) => {
                        return Ok(Some(ListenStep::HttpUnauthorized(http_token)));
                    }
                    Err(FetchError::Permanent(error)) => return Err(error.into()),
                }
            }
            println!("{}", format_event_line(event));
            if let Some(line) = body_line {
                println!("{line}");
            }
        }
        *cursor = event.event_seq;
        let commit = self.store.commit_cursor(state, *cursor).await?;
        if commit.advanced {
            // The event is contiguous (checked above) and now durable; the ack may still fail.
            flags.snapshot_attempts = 0;
        }
        if self
            .sender
            .send_sync_ack(SyncAck { cursor: *cursor })
            .await
            .is_err()
        {
            return Ok(Some(ListenStep::TransientDrop));
        }
        // Another command rotated the session: move this socket onto the newer token.
        if commit.adopted && send_auth_refresh(self.sender, state).await.is_err() {
            return Ok(Some(ListenStep::TransientDrop));
        }
        Ok(None)
    }
}

async fn send_auth_refresh(sender: &WsSender, state: &State) -> Result<(), Error> {
    let access_token = access_token(state)?;
    sender
        .send_auth_refresh(AuthRefresh { access_token })
        .await?;
    Ok(())
}

/// When to renew the access token: `RENEW_LEAD` before expiry, or halfway through a
/// lifetime shorter than twice that lead. `None` when the instant is beyond the clock.
fn renewal_deadline(state: &State) -> Result<Option<Instant>, Error> {
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    let expiry =
        OffsetDateTime::parse(&session.access_expires_at, &Rfc3339).map_err(|_| Error::Expiry)?;
    let remaining = (expiry - OffsetDateTime::now_utc())
        .max(time::Duration::ZERO)
        .unsigned_abs();
    let delay = remaining - RENEW_LEAD.min(remaining / 2);
    Ok(Instant::now().checked_add(delay))
}

async fn sleep_until_or_never(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

async fn sleep_reconnect(
    reconnector: &mut Reconnector,
    shutdown: &mut Shutdown,
) -> Result<bool, Error> {
    if shutdown.is_triggered().await {
        return Ok(false);
    }
    if reconnector.attempt() >= MAX_RECONNECT_ATTEMPTS {
        return Err(Error::ReconnectExhausted);
    }
    let delay = reconnector.next_delay(random_jitter_ms);
    tokio::select! {
        biased;
        () = shutdown.wait() => Ok(false),
        _ = tokio::time::sleep(delay) => Ok(true),
    }
}

/// Fetches the message body with bounded backoff for transient failures (`ADR-015`,
/// `PRO-036`): the event is acknowledged only after its body line was displayed.
async fn fetch_body_with_retry(
    api: &ApiClient,
    state: &State,
    event: &Event,
    seq: SequenceNumber,
    schedule: ReconnectSchedule,
) -> Result<String, FetchError> {
    let mut backoff = Reconnector::new(schedule);
    loop {
        match fetch_message_body_line(api, state, event, seq).await {
            Err(FetchError::Transient) if backoff.attempt() + 1 < HISTORY_MAX_ATTEMPTS => {
                tokio::time::sleep(backoff.next_delay(random_jitter_ms)).await;
            }
            result => return result,
        }
    }
}

async fn fetch_message_body_line(
    api: &ApiClient,
    state: &State,
    event: &Event,
    seq: SequenceNumber,
) -> Result<String, FetchError> {
    let Some(session) = state.session.as_ref() else {
        return Ok(format_message_body_line(None, seq));
    };
    let Some(before) = seq.0.checked_add(1).map(SequenceNumber) else {
        return Ok(format_message_body_line(None, seq));
    };
    let query = HistoryQuery {
        before: Some(before),
        limit: Some(1),
    };
    let found = api
        .history(&session.access_token, event.conversation_id, &query)
        .await?
        .messages
        .into_iter()
        .find(|message| message.sequence_number == seq);
    // A successful page without the message is a definitive answer, not a retryable one.
    Ok(format_message_body_line(
        found.as_ref().map(|msg| (msg, session.user_id)),
        seq,
    ))
}

fn format_event_line(event: &Event) -> String {
    let seq = match event.sequence_number.into_opt() {
        Some(seq) => seq.0.to_string(),
        None => "-".into(),
    };
    format!(
        "event\t{}\t{}\t{}\t#{seq}",
        event.event_seq.0,
        event_type_label(event.event_type),
        event.conversation_id,
    )
}

fn format_message_body_line(
    message: Option<(&MessageSummary, UserId)>,
    seq: SequenceNumber,
) -> String {
    match message {
        Some((message, my_user_id)) => {
            let (sender, body) = render_message_sender_and_body(message, my_user_id);
            format!("  {sender}: {body}")
        }
        None => format!("  (message #{} unavailable)", seq.0),
    }
}

fn event_type_label(event_type: EventType) -> &'static str {
    match event_type {
        EventType::MessageNew => "message.new",
        EventType::MessageDelivered => "message.delivered",
        EventType::MessageRead => "message.read",
        EventType::ConversationCreated => "conversation.created",
        EventType::MessageParked => "message.parked",
        EventType::MessageRestored => "message.restored",
        EventType::ContactChanged => "contact.changed",
        _ => "unknown",
    }
}

#[cfg(test)]
#[path = "listen_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "listen_budget_tests.rs"]
mod budget_tests;
