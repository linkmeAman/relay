//! ADR-042: the driver stops after three rejected connection attempts that used a
//! token from a completed HTTPS refresh (`CE-043`, `PRO-020`, `UID-023`). Tokens here
//! expire in the past, so no proactive refresh timer runs (the `session.rs`
//! past-expiry guard) and paused time can skip every backoff.
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

mod support;

use relay_core::chat::{
    ports::{SyncReceiver, SyncSender, SyncTransport},
    sync_driver::{SyncDriver, SyncHandle, SyncState},
};
use relay_core::{
    AccountService, ChatApi, ChatService, CoreError, SessionEvent, SessionIdentity, StoreHandle,
    http::*,
};
use relay_domain::{ConversationId, EventSeq};
use relay_network::ws::{ServerFrame, WsError};
use relay_protocol::{MessageSend, SyncAck, SyncHello};
use relay_storage::PendingStatus;
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};
use tokio::sync::{Mutex, mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const CURSOR: EventSeq = EventSeq(7);

struct FakeChat;
impl ChatApi for FakeChat {
    async fn conversation(
        &self,
        _: String,
        _: relay_domain::ConversationId,
    ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError> {
        Err(relay_core::CoreError::Network)
    }
    async fn open_direct(&self, _: String, _: String) -> Result<ConversationSummary, CoreError> {
        unreachable!()
    }
    async fn list_conversations(
        &self,
        _: String,
        _: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        unreachable!()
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

fn identity() -> SessionIdentity {
    let session = support::stored("");
    SessionIdentity {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    }
}

fn conversation() -> ConversationId {
    "00000000-0000-0000-0000-000000000010".parse().unwrap()
}

/// A refresh answer whose access token is already expired, so it schedules no
/// proactive rotation.
fn expired(access: &str, refresh: &str) -> RefreshResponse {
    RefreshResponse {
        access_token: access.into(),
        refresh_token: refresh.into(),
        access_expires_at: "2000-01-01T00:00:00Z".into(),
    }
}

type Gate = (mpsc::UnboundedReceiver<String>, oneshot::Sender<()>);

/// One scripted connection attempt.
enum Attempt {
    /// The upgrade fails with this error.
    Reject(WsError),
    /// The upgrade succeeds; the socket then yields these frames in order.
    Open(mpsc::Receiver<Result<ServerFrame, WsError>>),
    /// Another task rotates the session (HTTP `401`, then refresh) during the
    /// upgrade, which the server then rejects. Later refreshes return `next`.
    RotateThenReject {
        rotated: RefreshResponse,
        next: RefreshResponse,
    },
    /// The upgrade is rejected and the next refresh waits for the test.
    RejectAndGateRefresh,
    /// The upgrade is rejected and the next refresh fails with this error.
    RejectAndFailRefresh(CoreError),
    /// The account signs in to another session during the upgrade, which the
    /// server then rejects.
    ReplaceSessionThenReject,
}

/// An upgrade that succeeds and then closes with `error` before `sync.caught_up`.
fn closes(error: WsError) -> Attempt {
    let (tx, rx) = mpsc::channel(4);
    tx.try_send(Err(error)).unwrap();
    Attempt::Open(rx)
}

/// An upgrade that reaches `sync.caught_up`, then closes with `error` if given.
fn caught_up(then: Option<WsError>) -> (mpsc::Sender<Result<ServerFrame, WsError>>, Attempt) {
    let (tx, rx) = mpsc::channel(4);
    tx.try_send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: CURSOR },
    }))
    .unwrap();
    if let Some(error) = then {
        tx.try_send(Err(error)).unwrap();
    }
    (tx, Attempt::Open(rx))
}

struct Script {
    attempts: Mutex<VecDeque<Attempt>>,
    accesses: mpsc::UnboundedSender<String>,
    gates: mpsc::UnboundedSender<Gate>,
    api: support::Fake,
    account: Arc<AccountService<support::Fake>>,
    sender: ScriptSender,
}

#[derive(Clone)]
struct ScriptSender {
    hellos: mpsc::UnboundedSender<EventSeq>,
    auths: mpsc::UnboundedSender<String>,
    sent: mpsc::UnboundedSender<String>,
}

struct ScriptReceiver(mpsc::Receiver<Result<ServerFrame, WsError>>);

impl SyncTransport for Script {
    type Sender = ScriptSender;
    type Receiver = ScriptReceiver;
    async fn connect(&self, access: String) -> Result<(ScriptSender, ScriptReceiver), WsError> {
        self.accesses.send(access).unwrap();
        let attempt = self
            .attempts
            .lock()
            .await
            .pop_front()
            .expect("unexpected connection attempt");
        match attempt {
            Attempt::Reject(error) => Err(error),
            Attempt::Open(frames) => Ok((self.sender.clone(), ScriptReceiver(frames))),
            Attempt::RotateThenReject { rotated, next } => {
                self.api.refresh_response(rotated);
                self.api
                    .device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
                self.account.list_devices().await.unwrap();
                self.api.refresh_response(next);
                Err(WsError::Unauthorized)
            }
            Attempt::RejectAndGateRefresh => {
                self.gates.send(self.api.gate_refresh()).unwrap();
                Err(WsError::Unauthorized)
            }
            Attempt::RejectAndFailRefresh(error) => {
                self.api.refresh_error(error);
                Err(WsError::Unauthorized)
            }
            Attempt::ReplaceSessionThenReject => {
                let mut other = support::stored("other");
                other.session_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
                self.account.restore(other).await.unwrap();
                Err(WsError::Unauthorized)
            }
        }
    }
}

impl SyncSender for ScriptSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        self.sent.send(message.body).unwrap();
        Ok("request-1".into())
    }
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        self.hellos.send(hello.cursor).unwrap();
        Ok(())
    }
    async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
        Ok(())
    }
    async fn send_conversation_read(
        &self,
        _: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        Ok("read-1".into())
    }
    async fn send_auth_refresh(&self, refresh: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        self.auths.send(refresh.access_token).unwrap();
        Ok(())
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}

impl SyncReceiver for ScriptReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        self.0
            .recv()
            .await
            .unwrap_or(Err(WsError::ConnectionClosed))
    }
    async fn close(self) {}
}

struct Harness {
    _dir: tempfile::TempDir,
    path: PathBuf,
    api: support::Fake,
    account: Arc<AccountService<support::Fake>>,
    store: StoreHandle,
    chat: ChatService<FakeChat, support::Fake>,
}

/// A signed-in account with an expired access token and a stored cursor.
async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .apply_batch(&[], CURSOR, identity().user_id)
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let api = support::Fake::default();
    api.refresh_response(expired("access-0", "refresh-0"));
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
    Harness {
        _dir: dir,
        path,
        api,
        account,
        store,
        chat,
    }
}

/// What one driver showed the outside world.
struct Probes {
    handle: SyncHandle,
    accesses: mpsc::UnboundedReceiver<String>,
    gates: mpsc::UnboundedReceiver<Gate>,
    hellos: mpsc::UnboundedReceiver<EventSeq>,
    auths: mpsc::UnboundedReceiver<String>,
    sent: mpsc::UnboundedReceiver<String>,
}

impl Probes {
    /// Every access token the driver connected with so far.
    fn accesses(&mut self) -> Vec<String> {
        std::iter::from_fn(|| self.accesses.try_recv().ok()).collect()
    }

    async fn wait_for(&mut self, want: SyncState) {
        while *self.handle.state.borrow_and_update() != want {
            self.handle.state.changed().await.unwrap();
        }
    }

    /// Waits until the driver ends and returns its last state.
    async fn final_state(&mut self) -> SyncState {
        while self.handle.state.changed().await.is_ok() {}
        self.handle.state.borrow().clone()
    }
}

/// Starts one driver; a new driver is what an explicit retry or a resume runs.
fn spawn(h: &Harness, attempts: Vec<Attempt>, cancel: CancellationToken) -> Probes {
    let (accesses_tx, accesses) = mpsc::unbounded_channel();
    let (gates_tx, gates) = mpsc::unbounded_channel();
    let (hellos_tx, hellos) = mpsc::unbounded_channel();
    let (auths_tx, auths) = mpsc::unbounded_channel();
    let (sent_tx, sent) = mpsc::unbounded_channel();
    let handle = SyncDriver::spawn(
        Script {
            attempts: Mutex::new(attempts.into()),
            accesses: accesses_tx,
            gates: gates_tx,
            api: h.api.clone(),
            account: h.account.clone(),
            sender: ScriptSender {
                hellos: hellos_tx,
                auths: auths_tx,
                sent: sent_tx,
            },
        },
        FakeChat,
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        cancel,
    );
    Probes {
        handle,
        accesses,
        gates,
        hellos,
        auths,
        sent,
    }
}

fn refreshes(api: &support::Fake) -> usize {
    api.calls()
        .iter()
        .filter(|c| c.starts_with("refresh:"))
        .count()
}

fn stored_cursor(path: &PathBuf) -> EventSeq {
    relay_storage::Store::open(path, &[3; 32])
        .unwrap()
        .cursor()
        .unwrap()
}

fn signed_in(account: &AccountService<support::Fake>) -> bool {
    let want = identity();
    matches!(&*account.session_stream().borrow(), SessionEvent::Rotated(s)
        if s.user_id == want.user_id && s.device_id == want.device_id && s.session_id == want.session_id)
}

/// The threshold is exact: four attempts (the first rejection only refreshes) and
/// three driver refreshes, then `ConnectionFailed` with the session, cursor and
/// pending send kept. Nothing restarts it: no timer, no send, and no refresh spin
/// on the expired token. A new driver (the explicit retry) counts from zero, so a
/// second counted rejection followed by recovery still goes live and delivers.
#[tokio::test(start_paused = true)]
async fn third_post_refresh_rejection_stops_and_keeps_everything() {
    let h = harness().await;
    h.chat.send(conversation(), "queued".into()).await.unwrap();
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            closes(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            closes(WsError::Unauthorized),
        ],
        CancellationToken::new(),
    );
    assert_eq!(driver.final_state().await, SyncState::ConnectionFailed);
    assert_eq!(driver.accesses().len(), 4, "one attempt per rejection");
    assert_eq!(refreshes(&h.api), 1 + 3, "restore plus three refreshes");
    assert!(signed_in(&h.account), "credentials are kept");
    assert_eq!(h.account.whoami().await, Ok(identity()));
    assert!(
        !h.api
            .calls()
            .iter()
            .any(|c| c.starts_with("revoke") || c.starts_with("me:"))
    );

    // A send only queues and the clock runs on: the stopped driver stays stopped.
    h.chat
        .send(conversation(), "after stop".into())
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(3600)).await;
    assert!(driver.accesses.try_recv().is_err(), "no restart");
    assert_eq!(refreshes(&h.api), 4, "past expiry does not spin");
    let pending = h.chat.pending().await.unwrap();
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().all(|p| p.status == PendingStatus::Pending));
    assert_eq!(stored_cursor(&h.path), CURSOR);

    // The explicit retry: a fresh count, so two counted rejections then recovery.
    let cancel = CancellationToken::new();
    let (_live, live) = caught_up(None);
    let mut retry = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            live,
        ],
        cancel.clone(),
    );
    retry.wait_for(SyncState::Live).await;
    assert_eq!(retry.accesses().len(), 4);
    assert_eq!(refreshes(&h.api), 4 + 3);
    assert_eq!(retry.hellos.recv().await, Some(CURSOR));
    assert_eq!(retry.sent.recv().await.as_deref(), Some("queued"));
    cancel.cancel();
}

/// Transport errors before or after an upgrade neither count nor reset, and spend
/// no refresh: the third counted rejection still stops the driver.
#[tokio::test(start_paused = true)]
async fn transient_errors_neither_count_nor_reset() {
    let h = harness().await;
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Transport),
            Attempt::Reject(WsError::Unauthorized),
            closes(WsError::Transport),
            Attempt::Reject(WsError::ConnectionClosed),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Dead),
            closes(WsError::Unauthorized),
        ],
        CancellationToken::new(),
    );
    assert_eq!(driver.final_state().await, SyncState::ConnectionFailed);
    assert_eq!(driver.accesses().len(), 8);
    assert_eq!(refreshes(&h.api), 1 + 3);
    assert!(signed_in(&h.account));
}

/// An upgrade that never reaches `sync.caught_up` does not reset the count, while
/// `sync.caught_up` does: the rejection after it is a first one again.
#[tokio::test(start_paused = true)]
async fn upgrade_without_caught_up_counts_and_caught_up_resets() {
    let h = harness().await;
    let (_reset, reset) = caught_up(Some(WsError::Unauthorized));
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            // Upgraded, then 4001 before catch-up: count 1.
            closes(WsError::Unauthorized),
            // Caught up, then 4001: the count resets and this only refreshes.
            reset,
            Attempt::Reject(WsError::Unauthorized),
            closes(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
        ],
        CancellationToken::new(),
    );
    assert_eq!(driver.final_state().await, SyncState::ConnectionFailed);
    assert_eq!(
        driver.accesses().len(),
        6,
        "without the reset it would stop at the fourth attempt"
    );
    assert_eq!(refreshes(&h.api), 1 + 5);
}

/// In-band and external rotations make a refresh unnecessary but do not hide a
/// rejection: an attempt with a rotated token counts without spending a refresh.
#[tokio::test(start_paused = true)]
async fn in_band_and_concurrent_rotations_count_without_extra_refreshes() {
    let h = harness().await;
    let (socket, open) = mpsc::channel(4);
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Open(open),
            // Another task rotates during this upgrade; the server rejects it: count 1.
            Attempt::RotateThenReject {
                rotated: expired("concurrent-access", "concurrent-refresh"),
                next: expired("driver-access", "driver-refresh"),
            },
            // The rotated token is rejected too: count 2, then the driver refreshes.
            Attempt::Reject(WsError::Unauthorized),
            // Count 3.
            Attempt::Reject(WsError::Unauthorized),
        ],
        CancellationToken::new(),
    );
    assert_eq!(driver.hellos.recv().await, Some(CURSOR));
    // An HTTP command rotates in-band on the live socket.
    h.api
        .refresh_response(expired("http-access", "http-refresh"));
    h.api
        .device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    h.account.list_devices().await.unwrap();
    assert_eq!(driver.auths.recv().await.as_deref(), Some("http-access"));
    // The server rejects the reauthorized socket: a first rejection, no refresh.
    socket.send(Err(WsError::Unauthorized)).await.unwrap();

    assert_eq!(driver.final_state().await, SyncState::ConnectionFailed);
    assert_eq!(
        driver.accesses(),
        [
            "access-0",
            "http-access",
            "concurrent-access",
            "driver-access"
        ]
    );
    assert_eq!(
        refreshes(&h.api),
        4,
        "restore, HTTP, concurrent and one driver refresh"
    );
    assert!(signed_in(&h.account));
}

/// Finding 3: a rotation by another task while the driver is in reconnect backoff
/// must not make the driver spend a second refresh before trying the new access token.
#[tokio::test(start_paused = true)]
async fn rotation_during_backoff_reuses_rotated_token_without_extra_refresh() {
    for attempt in 0..3 {
        let h = harness().await;
        let cancel = CancellationToken::new();
        let mut driver = spawn(
            &h,
            vec![
                Attempt::Reject(WsError::Unauthorized),
                Attempt::Reject(WsError::Unauthorized),
                Attempt::Reject(WsError::Unauthorized),
                Attempt::Reject(WsError::Unauthorized),
            ],
            cancel.clone(),
        );
        let first_access = support::within("the first access", driver.accesses.recv())
            .await
            .unwrap();
        let paused = support::within("the backoff or next connection", async {
            loop {
                if driver.accesses.try_recv().is_ok() {
                    break false;
                }
                if let SyncState::Offline { retry_in_ms } = *driver.handle.state.borrow_and_update()
                {
                    break retry_in_ms > 0;
                }
                tokio::select! {
                    biased;
                    token = driver.accesses.recv() => {
                        token.unwrap();
                        break false;
                    }
                    changed = driver.handle.state.changed() => changed.unwrap(),
                }
            }
        })
        .await;
        if !paused {
            cancel.cancel();
            driver.final_state().await;
            assert!(
                attempt < 2,
                "failed to observe a nonzero first backoff in 3 attempts"
            );
            continue;
        }

        // Another task rotates the session while the driver is sleeping in backoff.
        h.api
            .refresh_response(expired("rotated-during-backoff", "refresh-1"));
        h.api
            .device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
        h.account.list_devices().await.unwrap();

        // Subsequent refreshes (after rotated-during-backoff is rejected) issue driver tokens.
        h.api
            .refresh_response(expired("driver-after-backoff", "driver-refresh"));

        assert_eq!(driver.final_state().await, SyncState::ConnectionFailed);
        assert_eq!(
            [vec![first_access], driver.accesses()].concat(),
            [
                "access-0",
                "rotated-during-backoff",
                "driver-after-backoff",
                "driver-after-backoff",
            ]
        );
        assert_eq!(
            refreshes(&h.api),
            4,
            "restore, concurrent rotation during backoff, and two later driver refreshes"
        );
        assert!(signed_in(&h.account));
        return;
    }
}

/// Pausing during the refresh that follows the second counted rejection lets the
/// single-use rotation finish and publish (`CE-042`) without a stop state. The
/// resumed driver uses the new token and counts from zero.
#[tokio::test(start_paused = true)]
async fn cancel_during_refresh_publishes_it_and_resume_counts_from_zero() {
    let h = harness().await;
    let cancel = CancellationToken::new();
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::RejectAndGateRefresh,
        ],
        cancel.clone(),
    );
    let (mut accepted, release) = driver.gates.recv().await.unwrap();
    h.api
        .refresh_response(expired("last-access", "last-refresh"));
    let consumed = accepted.recv().await.unwrap();
    let presented = |api: &support::Fake| {
        api.calls()
            .iter()
            .filter(|c| **c == format!("refresh:{consumed}"))
            .count()
    };
    cancel.cancel();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    release.send(()).unwrap();
    let last = driver.final_state().await;
    assert_ne!(last, SyncState::ConnectionFailed);
    assert_ne!(last, SyncState::SignedOut);
    assert_eq!(driver.accesses().len(), 3, "no attempt after the cancel");
    assert!(
        matches!(&*h.account.session_stream().borrow(), SessionEvent::Rotated(s) if s.refresh_token == "last-refresh"),
        "the rotation is published before exit"
    );
    let before = presented(&h.api);

    let resume = CancellationToken::new();
    let (_live, live) = caught_up(None);
    let mut resumed = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            live,
        ],
        resume.clone(),
    );
    resumed.wait_for(SyncState::Live).await;
    assert_eq!(resumed.accesses()[0], "last-access");
    assert_eq!(
        presented(&h.api),
        before,
        "the consumed refresh token is never sent again"
    );
    resume.cancel();
}

/// A session replaced during the sequence ends the old driver as signed out, never
/// as connection-failed, and leaves the new session alone.
#[tokio::test(start_paused = true)]
async fn session_replaced_mid_sequence_never_reports_connection_failed() {
    let h = harness().await;
    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::ReplaceSessionThenReject,
        ],
        CancellationToken::new(),
    );
    assert_eq!(driver.final_state().await, SyncState::SignedOut);
    let current = h.account.whoami().await.unwrap();
    assert_ne!(current, identity());
    assert_eq!(
        current.session_id,
        "00000000-0000-0000-0000-000000000099".parse().unwrap()
    );
}

/// Counted rejections change nothing else: `4002` and a rejected refresh still sign
/// out at once, and `4003` still asks for an update with the session kept.
#[tokio::test(start_paused = true)]
async fn revocation_rejected_refresh_and_update_required_are_unchanged() {
    for (last, want, kept) in [
        (
            Attempt::Reject(WsError::SessionRevoked),
            SyncState::SignedOut,
            false,
        ),
        (
            Attempt::RejectAndFailRefresh(CoreError::Api(HttpErrorCode::InvalidToken)),
            SyncState::SignedOut,
            false,
        ),
        (
            Attempt::Reject(WsError::UnsupportedVersion),
            SyncState::UpdateRequired,
            true,
        ),
    ] {
        let h = harness().await;
        let mut driver = spawn(
            &h,
            vec![
                Attempt::Reject(WsError::Unauthorized),
                Attempt::Reject(WsError::Unauthorized),
                last,
            ],
            CancellationToken::new(),
        );
        assert_eq!(driver.final_state().await, want);
        assert_eq!(h.account.whoami().await.is_ok(), kept);
        assert_eq!(driver.accesses().len(), 3);
    }
}

/// P5 + ADR-042: an offline-restored session refreshes before its first socket
/// attempt (never connecting with `""`), and that successful refresh sets
/// `refresh_requested = true`, so the third post-refresh socket rejection still
/// stops the driver at `ConnectionFailed` (3 rejections, not 4).
#[tokio::test(start_paused = true)]
async fn offline_restore_pre_connect_refresh_sets_bound_at_three_rejections() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .apply_batch(&[], CURSOR, identity().user_id)
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let api = support::Fake::default();
    api.refresh_error(CoreError::Network);
    let account = Arc::new(AccountService::new(api.clone()));
    let saved = support::stored("saved");
    assert_eq!(account.restore(saved.clone()).await, Ok(saved));
    let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
    chat.send(conversation(), "queued offline".into())
        .await
        .unwrap();
    let h = Harness {
        _dir: dir,
        path,
        api,
        account,
        store,
        chat,
    };

    // Pre-connect refresh fails transiently once (must not count or connect ""),
    // then succeeds with an expired token so no proactive timer runs.
    h.api.refresh_error(CoreError::Network);
    h.api.refresh_response(expired("access-1", "refresh-1"));

    let mut driver = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Transport),
            closes(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
        ],
        CancellationToken::new(),
    );
    let ended = tokio::time::timeout(Duration::from_secs(3600), driver.final_state()).await;
    assert_eq!(
        ended.expect("the driver never stopped"),
        SyncState::ConnectionFailed
    );
    let accesses = driver.accesses();
    assert!(accesses.iter().all(|a| !a.is_empty()));
    assert_eq!(
        accesses.len(),
        4,
        "three post-refresh rejections plus one interleaved Transport failure"
    );
    assert_eq!(
        refreshes(&h.api),
        5,
        "provisional restore attempt + failed pre-connect + 1 pre-connect + 2 post-rejection refreshes"
    );
    assert_eq!(h.account.whoami().await, Ok(identity()));
    assert_eq!(h.chat.pending().await.unwrap().len(), 1);
    assert_eq!(stored_cursor(&h.path), CURSOR);

    // Explicit retry starts a fresh driver with count 0 and reaches Live.
    let cancel = CancellationToken::new();
    let (_live, live) = caught_up(None);
    let mut retry = spawn(
        &h,
        vec![
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            Attempt::Reject(WsError::Unauthorized),
            live,
        ],
        cancel.clone(),
    );
    let live = tokio::time::timeout(Duration::from_secs(3600), retry.wait_for(SyncState::Live));
    assert!(live.await.is_ok(), "the retry never reached Live");
    cancel.cancel();
}
