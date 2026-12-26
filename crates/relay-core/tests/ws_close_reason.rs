//! Regression and guard tests for close-reason preservation when a driver send fails
//! after the connection task has ended (`CE-043`, `PRO-018`, `PRO-020`, `PRO-039`, `ADR-040`, `ADR-042`).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::type_complexity,
    dead_code
)]

#[path = "../../../apps/cli/tests/support/ws.rs"]
mod ws_support;

mod support;

use relay_core::chat::{
    network::NetworkSyncTransport,
    ports::{SyncReceiver, SyncSender, SyncTransport},
    sync_driver::{SyncDriver, SyncState},
};
use relay_core::{
    AccountService, ChatApi, ChatService, CoreError, HttpErrorCode, SessionIdentity, StoreHandle,
    http::*,
};
use relay_domain::{ConversationId, EventSeq, MessageId, SequenceNumber};
use relay_network::ws::{DEAD_CONNECTION_TIMEOUT, ServerFrame, WsError};
use relay_protocol::{
    ErrorCode, ErrorFrame, Event, EventType, MessageAccepted, MessageSend, SyncAck, SyncCaughtUp,
    SyncHello, SyncResetRequired,
};
use relay_storage::PendingStatus;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Mutex, mpsc, oneshot},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

const GUARD: Duration = Duration::from_secs(10);

fn expired(access: &str, refresh: &str) -> RefreshResponse {
    RefreshResponse {
        access_token: access.into(),
        refresh_token: refresh.into(),
        access_expires_at: "2000-01-01T00:00:00Z".into(),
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

fn msg_id(n: u128) -> MessageId {
    format!("019b0000-0000-7000-8000-{n:012}").parse().unwrap()
}

#[derive(Clone, Default)]
struct MemoryChat {
    messages: Arc<std::sync::Mutex<Vec<MessageSummary>>>,
    history_calls: Arc<AtomicUsize>,
    list_calls: Arc<AtomicUsize>,
    history_error: Arc<std::sync::Mutex<Option<CoreError>>>,
}

impl ChatApi for MemoryChat {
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
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        self.history_calls.fetch_add(1, Ordering::SeqCst);
        if let Some(err) = *self.history_error.lock().unwrap() {
            return Err(err);
        }
        assert_eq!(query.limit, Some(1));
        let before = query.before.unwrap().0;
        let messages = self.messages.lock().unwrap();
        let message = messages
            .iter()
            .find(|m| m.sequence_number.0 + 1 == before)
            .unwrap()
            .clone();
        Ok(ConversationMessagesResponse {
            messages: vec![message],
            next_before: None,
        })
    }
}

enum SendBehavior {
    Ok(String),
    Err(WsError),
}

struct ScriptedAttempt {
    hello_err: Option<WsError>,
    auth_refresh_err: Option<WsError>,
    ack_results: VecDeque<Result<(), WsError>>,
    read_results: VecDeque<SendBehavior>,
    send_results: VecDeque<SendBehavior>,
    frames: mpsc::Receiver<Result<ServerFrame, WsError>>,
    on_recv: Option<mpsc::UnboundedSender<usize>>,
}

impl ScriptedAttempt {
    fn hello_closed(frames: mpsc::Receiver<Result<ServerFrame, WsError>>) -> Self {
        Self {
            hello_err: Some(WsError::ConnectionClosed),
            ..Self::healthy(frames)
        }
    }

    fn healthy(frames: mpsc::Receiver<Result<ServerFrame, WsError>>) -> Self {
        Self {
            hello_err: None,
            auth_refresh_err: None,
            ack_results: VecDeque::new(),
            read_results: VecDeque::new(),
            send_results: VecDeque::new(),
            frames,
            on_recv: None,
        }
    }
}

struct ScriptedTransport {
    attempts: Mutex<VecDeque<ScriptedAttempt>>,
    connects: Arc<AtomicUsize>,
    connected_at: Arc<std::sync::Mutex<Vec<Instant>>>,
    sent_messages: mpsc::UnboundedSender<(usize, String, MessageSend)>,
    sent_acks: mpsc::UnboundedSender<(usize, SyncAck)>,
    sent_reads: mpsc::UnboundedSender<(usize, String, relay_protocol::ConversationRead)>,
    on_connect: Option<Arc<dyn Fn(usize) + Send + Sync>>,
}

struct ScriptedSender {
    attempt_idx: usize,
    hello_err: Option<WsError>,
    auth_refresh_err: Option<WsError>,
    ack_results: Mutex<VecDeque<Result<(), WsError>>>,
    read_results: Mutex<VecDeque<SendBehavior>>,
    send_results: Mutex<VecDeque<SendBehavior>>,
    sent_messages: mpsc::UnboundedSender<(usize, String, MessageSend)>,
    sent_acks: mpsc::UnboundedSender<(usize, SyncAck)>,
    sent_reads: mpsc::UnboundedSender<(usize, String, relay_protocol::ConversationRead)>,
}

struct ScriptedReceiver {
    rx: mpsc::Receiver<Result<ServerFrame, WsError>>,
    recv_calls: usize,
    on_recv: Option<mpsc::UnboundedSender<usize>>,
}

impl SyncTransport for ScriptedTransport {
    type Sender = ScriptedSender;
    type Receiver = ScriptedReceiver;

    async fn connect(&self, _: String) -> Result<(ScriptedSender, ScriptedReceiver), WsError> {
        let idx = self.connects.fetch_add(1, Ordering::SeqCst);
        if let Some(cb) = &self.on_connect {
            cb(idx);
        }
        let attempt = self
            .attempts
            .lock()
            .await
            .pop_front()
            .ok_or(WsError::Transport)?;
        self.connected_at.lock().unwrap().push(Instant::now());
        Ok((
            ScriptedSender {
                attempt_idx: idx,
                hello_err: attempt.hello_err,
                auth_refresh_err: attempt.auth_refresh_err,
                ack_results: Mutex::new(attempt.ack_results),
                read_results: Mutex::new(attempt.read_results),
                send_results: Mutex::new(attempt.send_results),
                sent_messages: self.sent_messages.clone(),
                sent_acks: self.sent_acks.clone(),
                sent_reads: self.sent_reads.clone(),
            },
            ScriptedReceiver {
                rx: attempt.frames,
                recv_calls: 0,
                on_recv: attempt.on_recv,
            },
        ))
    }
}

impl SyncSender for ScriptedSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        let behavior = self
            .send_results
            .lock()
            .await
            .pop_front()
            .unwrap_or_else(|| {
                SendBehavior::Ok(msg_id(9000 + self.attempt_idx as u128).0.to_string())
            });
        match behavior {
            SendBehavior::Ok(req_id) => {
                let _ = self
                    .sent_messages
                    .send((self.attempt_idx, req_id.clone(), message));
                Ok(req_id)
            }
            SendBehavior::Err(err) => Err(err),
        }
    }
    async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
        match self.hello_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        let result = self.ack_results.lock().await.pop_front().unwrap_or(Ok(()));
        if result.is_ok() {
            let _ = self.sent_acks.send((self.attempt_idx, ack));
        }
        result
    }
    async fn send_conversation_read(
        &self,
        read: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        let behavior = self
            .read_results
            .lock()
            .await
            .pop_front()
            .unwrap_or_else(|| {
                SendBehavior::Ok(msg_id(8000 + self.attempt_idx as u128).0.to_string())
            });
        match behavior {
            SendBehavior::Ok(req_id) => {
                let _ = self
                    .sent_reads
                    .send((self.attempt_idx, req_id.clone(), read));
                Ok(req_id)
            }
            SendBehavior::Err(err) => Err(err),
        }
    }
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        match self.auth_refresh_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}

impl SyncReceiver for ScriptedReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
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

struct TestEnv {
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
    store: StoreHandle,
    account: Arc<AccountService<support::Fake>>,
    fake_api: support::Fake,
    chat: ChatService<MemoryChat, support::Fake>,
    chat_api: MemoryChat,
}

struct EpochClock;
impl relay_domain::Clock for EpochClock {
    fn now(&self) -> relay_domain::Timestamp {
        relay_domain::Timestamp(std::time::UNIX_EPOCH)
    }
}

async fn setup_env() -> TestEnv {
    setup_env_with(expired("access-0", "refresh-1"), false).await
}

async fn setup_due_refresh_env() -> TestEnv {
    let env = setup_env_with(
        RefreshResponse {
            access_token: "access-0".into(),
            refresh_token: "refresh-1".into(),
            access_expires_at: "1970-01-01T00:00:02Z".into(),
        },
        true,
    )
    .await;
    // Advance past the 1s scheduled refresh deadline so `refresh_at` is already due.
    tokio::time::advance(Duration::from_secs(2)).await;
    env
}

async fn setup_env_with(initial_refresh: RefreshResponse, epoch_clock: bool) -> TestEnv {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: conversation(),
            peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            peer_handle: "peer".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-09T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let fake_api = support::Fake::default();
    fake_api.refresh_response(initial_refresh);
    let account = Arc::new(if epoch_clock {
        AccountService::with_clock(fake_api.clone(), EpochClock)
    } else {
        AccountService::new(fake_api.clone())
    });
    account.restore(support::stored("refresh-0")).await.unwrap();
    let chat_api = MemoryChat::default();
    let chat = ChatService::new(
        chat_api.clone(),
        account.clone(),
        support::stored("").user_id,
        store.clone(),
    );
    TestEnv {
        path,
        _dir: dir,
        store,
        account,
        fake_api,
        chat,
        chat_api,
    }
}

struct ScriptedStreams {
    messages: mpsc::UnboundedReceiver<(usize, String, MessageSend)>,
    acks: mpsc::UnboundedReceiver<(usize, SyncAck)>,
    reads: mpsc::UnboundedReceiver<(usize, String, relay_protocol::ConversationRead)>,
}

fn spawn_scripted_with_streams(
    env: &TestEnv,
    attempts: impl Into<VecDeque<ScriptedAttempt>>,
    on_connect: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    cancel: CancellationToken,
) -> (
    relay_core::chat::sync_driver::SyncHandle,
    Arc<AtomicUsize>,
    Arc<std::sync::Mutex<Vec<Instant>>>,
    ScriptedStreams,
) {
    let (sent_tx, sent_rx) = mpsc::unbounded_channel();
    let (ack_tx, ack_rx) = mpsc::unbounded_channel();
    let (read_tx, read_rx) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let connected_at = Arc::new(std::sync::Mutex::new(Vec::new()));
    let handle = SyncDriver::spawn(
        ScriptedTransport {
            attempts: Mutex::new(attempts.into()),
            connects: connects.clone(),
            connected_at: connected_at.clone(),
            sent_messages: sent_tx,
            sent_acks: ack_tx,
            sent_reads: read_tx,
            on_connect,
        },
        env.chat_api.clone(),
        env.account.clone(),
        env.store.clone(),
        identity(),
        env.chat.outbound_signal(),
        cancel,
    );
    (
        handle,
        connects,
        connected_at,
        ScriptedStreams {
            messages: sent_rx,
            acks: ack_rx,
            reads: read_rx,
        },
    )
}

fn spawn_scripted(
    env: &TestEnv,
    attempts: impl Into<VecDeque<ScriptedAttempt>>,
    on_connect: Option<Arc<dyn Fn(usize) + Send + Sync>>,
    cancel: CancellationToken,
) -> (
    relay_core::chat::sync_driver::SyncHandle,
    Arc<AtomicUsize>,
    Arc<std::sync::Mutex<Vec<Instant>>>,
    mpsc::UnboundedReceiver<(usize, String, MessageSend)>,
) {
    let (handle, connects, connected_at, streams) =
        spawn_scripted_with_streams(env, attempts, on_connect, cancel);
    (handle, connects, connected_at, streams.messages)
}

async fn wait_state(state: &mut tokio::sync::watch::Receiver<SyncState>, expected: SyncState) {
    tokio::time::timeout(GUARD, async {
        while *state.borrow_and_update() != expected {
            state.changed().await.unwrap();
        }
    })
    .await
    .unwrap_or_else(|_| panic!("timed out waiting for state {expected:?}"));
}

async fn wait_recv_call(recv_rx: &mut mpsc::UnboundedReceiver<usize>, target: usize) {
    tokio::time::timeout(GUARD, async {
        while let Some(count) = recv_rx.recv().await {
            if count >= target {
                return;
            }
        }
        panic!("receiver ended before call #{target}");
    })
    .await
    .unwrap();
}

fn confirmed_messages(path: &Path) -> Vec<relay_storage::ConfirmedMessage> {
    let store = relay_storage::Store::open(path, &[3; 32]).unwrap();
    store.page(conversation(), None, 100).unwrap()
}

fn store_cursor(path: &Path) -> EventSeq {
    let store = relay_storage::Store::open(path, &[3; 32]).unwrap();
    store.cursor().unwrap()
}

/// Regression (Part D): connection task ended before the first send (`send_hello` returns
/// `ConnectionClosed`) with 4012 / 4002 / 4003 / 4001 queued.
#[tokio::test(start_paused = true)]
async fn first_send_closed_handles_4012_4002_4003_and_4001() {
    for (err, expected_state, clears_session) in [
        (WsError::Replaced, SyncState::Replaced, false),
        (WsError::SessionRevoked, SyncState::SignedOut, true),
        (
            WsError::UnsupportedVersion,
            SyncState::UpdateRequired,
            false,
        ),
    ] {
        let env = setup_env().await;
        let (tx, rx) = mpsc::channel(4);
        tx.send(Err(err)).await.unwrap();
        let (mut handle, connects, _, _) = spawn_scripted(
            &env,
            [ScriptedAttempt::hello_closed(rx)],
            None,
            CancellationToken::new(),
        );
        wait_state(&mut handle.state, expected_state).await;
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(env.account.whoami().await.is_err(), clears_session);
    }

    // 4001 queued behind failed first send triggers refresh and stops at ADR-042's 3 post-refresh failures.
    let env = setup_env().await;
    let mut attempts = VecDeque::new();
    for _ in 0..4 {
        let (tx, rx) = mpsc::channel(4);
        tx.send(Err(WsError::Unauthorized)).await.unwrap();
        attempts.push_back(ScriptedAttempt::hello_closed(rx));
    }
    let (mut handle, connects, _, _) =
        spawn_scripted(&env, attempts, None, CancellationToken::new());
    wait_state(&mut handle.state, SyncState::ConnectionFailed).await;
    assert_eq!(connects.load(Ordering::SeqCst), 4);
    assert!(env.account.whoami().await.is_ok());
}

/// Regression (new drain rule): after a failed send (`ConnectionClosed`), queued
/// `message.accepted`, `forbidden`, `invalid_frame`, and `idempotency_conflict` frames
/// are ignored during the drain (nothing is marked failed or confirmed), while the
/// `rate_limited` delay is preserved; on connection 2 all five messages are resent with
/// the same `client_message_id`s, the server answers again, and each ends in its right
/// state exactly once.
#[tokio::test(start_paused = true)]
async fn drain_ignores_accept_and_errors_keeps_delay_and_resends_all_five_next_connection() {
    let env = setup_env().await;
    let m1 = env
        .chat
        .send(conversation(), "m1-accepted".into())
        .await
        .unwrap();
    let m2 = env
        .chat
        .send(conversation(), "m2-forbidden".into())
        .await
        .unwrap();
    let m3 = env
        .chat
        .send(conversation(), "m3-invalid".into())
        .await
        .unwrap();
    let m4 = env
        .chat
        .send(conversation(), "m4-conflict".into())
        .await
        .unwrap();
    let m5 = env
        .chat
        .send(conversation(), "m5-accepted".into())
        .await
        .unwrap();

    let msg1_id = msg_id(101);
    let msg5_id = msg_id(105);
    for (id, seq, client_id, body) in [
        (msg1_id, SequenceNumber(1), m1, "m1-accepted"),
        (msg5_id, SequenceNumber(2), m5, "m5-accepted"),
    ] {
        env.chat_api.messages.lock().unwrap().push(MessageSummary {
            id,
            sequence_number: seq,
            sender_id: support::stored("").user_id,
            sender_device_id: support::stored("").device_id,
            client_message_id: client_id,
            content_type: "text/plain".into(),
            body: Some(body.into()),
            created_at: "2026-12-23T00:00:00Z".into(),
            parked: false,
        });
    }

    let req1 = msg_id(1).0;
    let req2 = msg_id(2).0;
    let req3 = msg_id(3).0;
    let req4 = msg_id(4).0;
    let retry_reqs = [
        msg_id(11).0,
        msg_id(12).0,
        msg_id(13).0,
        msg_id(14).0,
        msg_id(15).0,
    ];

    let (tx1, rx1) = mpsc::channel(16);
    tx1.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    tx1.send(Ok(ServerFrame::MessageAccepted {
        request_id: Some(req1),
        payload: MessageAccepted {
            message_id: msg1_id,
            conversation_id: conversation(),
            sequence_number: SequenceNumber(1),
            created_at: "2026-12-23T00:00:00Z".into(),
        },
    }))
    .await
    .unwrap();
    for (req, code, msg) in [
        (req2, ErrorCode::Forbidden, "forbidden"),
        (req3, ErrorCode::InvalidFrame, "invalid"),
        (req4, ErrorCode::IdempotencyConflict, "conflict"),
    ] {
        tx1.send(Ok(ServerFrame::Error {
            request_id: Some(req),
            payload: ErrorFrame::new(code, msg),
        }))
        .await
        .unwrap();
    }
    tx1.send(Ok(ServerFrame::Error {
        request_id: None,
        payload: ErrorFrame::rate_limited("slow down", 5_000),
    }))
    .await
    .unwrap();
    tx1.send(Err(WsError::Closed(4010))).await.unwrap();

    let (tx2, rx2) = mpsc::channel(16);
    tx2.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();

    let conn2 = Arc::new(tokio::sync::Notify::new());
    let conn2_bg = conn2.clone();
    let cancel = CancellationToken::new();

    let (mut handle, connects, _, mut sent_rx) = spawn_scripted(
        &env,
        [
            ScriptedAttempt {
                send_results: [
                    SendBehavior::Ok(req1.to_string()),
                    SendBehavior::Ok(req2.to_string()),
                    SendBehavior::Ok(req3.to_string()),
                    SendBehavior::Ok(req4.to_string()),
                    SendBehavior::Err(WsError::ConnectionClosed),
                ]
                .into(),
                ..ScriptedAttempt::healthy(rx1)
            },
            ScriptedAttempt {
                send_results: retry_reqs
                    .iter()
                    .map(|r| SendBehavior::Ok(r.to_string()))
                    .collect(),
                ..ScriptedAttempt::healthy(rx2)
            },
        ],
        Some(Arc::new(move |idx| {
            if idx == 1 {
                conn2_bg.notify_one();
            }
        })),
        cancel.clone(),
    );

    // On connection 1, m1..m4 were sent; m5 failed with ConnectionClosed.
    for expected in [m1, m2, m3, m4] {
        let (attempt, _, msg) = tokio::time::timeout(GUARD, sent_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attempt, 0);
        assert_eq!(msg.client_message_id, expected);
    }

    let start_t = Instant::now();
    tokio::time::timeout(GUARD, conn2.notified()).await.unwrap();
    wait_state(&mut handle.state, SyncState::Live).await;
    assert_eq!(connects.load(Ordering::SeqCst), 2);

    // Nothing was marked failed or confirmed during the drain; all 5 remain pending.
    assert!(confirmed_messages(&env.path).is_empty());
    assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 0);
    let pending = env.chat.pending().await.unwrap();
    assert_eq!(pending.len(), 5);
    assert!(pending.iter().all(|r| r.status == PendingStatus::Pending));

    // After the 5000ms pause expires on connection 2, all five messages are resent in
    // order with their original client_message_ids and the server answers each again.
    let answers = [
        (
            m1,
            ServerFrame::MessageAccepted {
                request_id: Some(retry_reqs[0]),
                payload: MessageAccepted {
                    message_id: msg1_id,
                    conversation_id: conversation(),
                    sequence_number: SequenceNumber(1),
                    created_at: "2026-12-23T00:00:00Z".into(),
                },
            },
        ),
        (
            m2,
            ServerFrame::Error {
                request_id: Some(retry_reqs[1]),
                payload: ErrorFrame::new(ErrorCode::Forbidden, "forbidden"),
            },
        ),
        (
            m3,
            ServerFrame::Error {
                request_id: Some(retry_reqs[2]),
                payload: ErrorFrame::new(ErrorCode::InvalidFrame, "invalid"),
            },
        ),
        (
            m4,
            ServerFrame::Error {
                request_id: Some(retry_reqs[3]),
                payload: ErrorFrame::new(ErrorCode::IdempotencyConflict, "conflict"),
            },
        ),
        (
            m5,
            ServerFrame::MessageAccepted {
                request_id: Some(retry_reqs[4]),
                payload: MessageAccepted {
                    message_id: msg5_id,
                    conversation_id: conversation(),
                    sequence_number: SequenceNumber(2),
                    created_at: "2026-12-23T00:00:00Z".into(),
                },
            },
        ),
    ];
    for (idx, (expected_id, reply)) in answers.into_iter().enumerate() {
        let (attempt, _, resent) = tokio::time::timeout(Duration::from_secs(15), sent_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(attempt, 1);
        assert_eq!(resent.client_message_id, expected_id);
        if idx == 0 {
            assert!(
                start_t.elapsed() >= Duration::from_millis(5_000),
                "rate_limited delay must be honored across reconnect; elapsed={:?}",
                start_t.elapsed()
            );
        }
        tx2.send(Ok(reply)).await.unwrap();
    }

    tokio::time::timeout(GUARD, async {
        while confirmed_messages(&env.path).len() < 2
            || env
                .chat
                .pending()
                .await
                .unwrap()
                .iter()
                .any(|r| r.status == PendingStatus::Pending)
        {
            let _ = handle.changes.recv().await;
        }
    })
    .await
    .unwrap();

    let confirmed = confirmed_messages(&env.path);
    assert_eq!(confirmed.len(), 2);
    // `Store::page` returns confirmed messages newest first (`sequence_number DESC`).
    assert_eq!(confirmed[0].client_message_id, m5);
    assert_eq!(confirmed[1].client_message_id, m1);
    assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 2);

    let pending_after = env.chat.pending().await.unwrap();
    assert_eq!(pending_after.len(), 3);
    let find_row = |mid| {
        pending_after
            .iter()
            .find(|r| r.client_message_id == mid)
            .unwrap()
    };
    assert_eq!(find_row(m2).status, PendingStatus::Failed);
    assert_eq!(find_row(m2).last_error.as_deref(), Some("forbidden"));
    assert_eq!(find_row(m3).status, PendingStatus::Failed);
    assert_eq!(find_row(m3).last_error.as_deref(), Some("invalid_frame"));
    assert_eq!(find_row(m4).status, PendingStatus::Failed);
    assert_eq!(
        find_row(m4).last_error.as_deref(),
        Some("idempotency_conflict")
    );

    cancel.cancel();
}

/// Regression (Part D1 + A1 + reviewer notes): `rate_limited` before catch-up during
/// drain either yields to a typed close (`4012`/`4002`, ignoring `sync.caught_up`) or
/// preserves the `retry_after_ms` delay across `4001` (`Unauthorized`) and plain
/// `ConnectionClosed` (`Retry`), with or without an already-due refresh deadline.
#[tokio::test(start_paused = true)]
async fn drain_rate_limit_preserves_delay_or_lets_typed_close_win() {
    enum Expectation {
        Terminal {
            expected: SyncState,
            clears_session: bool,
            send_caught_up: bool,
        },
        ReconnectWithDelay {
            expect_refresh: bool,
        },
    }

    struct Case {
        due_refresh: bool,
        terminal: WsError,
        reject_refresh: bool,
        expectation: Expectation,
    }

    let cases = [
        Case {
            due_refresh: false,
            terminal: WsError::Replaced,
            reject_refresh: false,
            expectation: Expectation::Terminal {
                expected: SyncState::Replaced,
                clears_session: false,
                send_caught_up: true,
            },
        },
        Case {
            due_refresh: false,
            terminal: WsError::SessionRevoked,
            reject_refresh: false,
            expectation: Expectation::Terminal {
                expected: SyncState::SignedOut,
                clears_session: true,
                send_caught_up: true,
            },
        },
        Case {
            due_refresh: false,
            terminal: WsError::Unauthorized,
            reject_refresh: false,
            expectation: Expectation::ReconnectWithDelay {
                expect_refresh: true,
            },
        },
        Case {
            due_refresh: false,
            terminal: WsError::ConnectionClosed,
            reject_refresh: false,
            expectation: Expectation::ReconnectWithDelay {
                expect_refresh: false,
            },
        },
        Case {
            due_refresh: true,
            terminal: WsError::Replaced,
            reject_refresh: true,
            expectation: Expectation::Terminal {
                expected: SyncState::Replaced,
                clears_session: false,
                send_caught_up: false,
            },
        },
        Case {
            due_refresh: true,
            terminal: WsError::SessionRevoked,
            reject_refresh: false,
            expectation: Expectation::Terminal {
                expected: SyncState::SignedOut,
                clears_session: true,
                send_caught_up: false,
            },
        },
        Case {
            due_refresh: true,
            terminal: WsError::ConnectionClosed,
            reject_refresh: false,
            expectation: Expectation::ReconnectWithDelay {
                expect_refresh: false,
            },
        },
    ];

    for case in cases {
        let env = if case.due_refresh {
            setup_due_refresh_env().await
        } else {
            setup_env().await
        };
        if case.reject_refresh {
            env.fake_api
                .refresh_error(CoreError::Api(HttpErrorCode::Unauthorized));
        } else if case.due_refresh {
            env.fake_api.refresh_response(RefreshResponse {
                access_token: "access-1".into(),
                refresh_token: "refresh-2".into(),
                access_expires_at: "1970-01-01T00:15:00Z".into(),
            });
        }

        let (tx1, rx1) = mpsc::channel(8);
        tx1.send(Ok(ServerFrame::Error {
            request_id: None,
            payload: ErrorFrame::rate_limited("slow down", 5_000),
        }))
        .await
        .unwrap();

        match case.expectation {
            Expectation::Terminal {
                expected,
                clears_session,
                send_caught_up,
            } => {
                let (recv_tx, mut recv_rx) = mpsc::unbounded_channel();
                let target_recv = if send_caught_up {
                    tx1.send(Ok(ServerFrame::SyncCaughtUp {
                        request_id: None,
                        payload: SyncCaughtUp { head: EventSeq(0) },
                    }))
                    .await
                    .unwrap();
                    3
                } else {
                    2
                };

                let mut attempt1 = ScriptedAttempt::hello_closed(rx1);
                attempt1.on_recv = Some(recv_tx);
                let (mut handle, connects, _, _) =
                    spawn_scripted(&env, [attempt1], None, CancellationToken::new());

                // Wait until drain_after_failed_send has processed all queued frames and
                // parked on recv() so any short SyncState::Live transition cannot coalesce.
                wait_recv_call(&mut recv_rx, target_recv).await;
                assert_ne!(
                    *handle.state.borrow_and_update(),
                    SyncState::Live,
                    "drain must never publish SyncState::Live"
                );

                tx1.send(Err(case.terminal)).await.unwrap();
                wait_state(&mut handle.state, expected).await;
                assert_eq!(connects.load(Ordering::SeqCst), 1);
                assert_eq!(env.account.whoami().await.is_err(), clears_session);
                if case.due_refresh {
                    assert_eq!(
                        env.fake_api.calls(),
                        vec!["refresh:refresh-0"],
                        "no refresh request may be made while draining a closed socket"
                    );
                }
            }
            Expectation::ReconnectWithDelay { expect_refresh } => {
                tx1.send(Err(case.terminal)).await.unwrap();
                let (tx2, rx2) = mpsc::channel(8);
                tx2.send(Ok(ServerFrame::SyncCaughtUp {
                    request_id: None,
                    payload: SyncCaughtUp { head: EventSeq(0) },
                }))
                .await
                .unwrap();

                let calls_before_reconnect = Arc::new(std::sync::Mutex::new(Vec::new()));
                let calls_bg = calls_before_reconnect.clone();
                let fake_bg = env.fake_api.clone();
                let cancel = CancellationToken::new();

                let (mut handle, connects, connected_at, _) = spawn_scripted(
                    &env,
                    [
                        ScriptedAttempt::hello_closed(rx1),
                        ScriptedAttempt::healthy(rx2),
                    ],
                    Some(Arc::new(move |idx| {
                        if idx == 1 {
                            *calls_bg.lock().unwrap() = fake_bg.calls();
                        }
                    })),
                    cancel.clone(),
                );

                wait_state(&mut handle.state, SyncState::Live).await;
                assert_eq!(connects.load(Ordering::SeqCst), 2);
                let times = connected_at.lock().unwrap().clone();
                assert_eq!(times.len(), 2);
                assert!(
                    times[1] - times[0] >= Duration::from_millis(5_000),
                    "reconnect after rate_limited must preserve delay; gap={:?}",
                    times[1] - times[0]
                );
                if case.due_refresh {
                    assert_eq!(
                        calls_before_reconnect.lock().unwrap().as_slice(),
                        &["refresh:refresh-0"],
                        "no refresh request may be made before Retry handles the close"
                    );
                } else {
                    let calls = env.fake_api.calls();
                    assert_eq!(
                        calls.iter().any(|c| c == "refresh:refresh-1"),
                        expect_refresh,
                        "unexpected refresh calls: {calls:?}"
                    );
                }
                cancel.cancel();
            }
        }
    }
}

/// Regression (review #1 items 3(i) & 3(iv)): after a send reports `ConnectionClosed`,
/// queued `event`, `sync.caught_up`, and `sync.reset_required` (with or without `head`)
/// before `4012` / `4002` are ignored: zero history/list/refresh calls, cursor unchanged,
/// no `SyncState::Live`, and the terminal close reason wins.
#[tokio::test(start_paused = true)]
async fn failed_send_ignores_queued_frames_and_handles_close() {
    struct Case {
        frames: Vec<ServerFrame>,
        terminal: WsError,
        expected_state: SyncState,
        clears_session: bool,
        history_error: Option<CoreError>,
    }

    let peer_msg = || {
        (
            msg_id(701),
            MessageSummary {
                id: msg_id(701),
                sequence_number: SequenceNumber(1),
                sender_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
                sender_device_id: support::stored("").device_id,
                client_message_id: relay_domain::ClientMessageId(msg_id(702).0),
                content_type: "text/plain".into(),
                body: Some("ignored-during-drain".into()),
                created_at: "2026-12-23T00:00:00Z".into(),
                parked: false,
            },
        )
    };
    let event_frames = |id| {
        vec![
            ServerFrame::Event(Event {
                event_seq: EventSeq(1),
                event_type: EventType::MessageNew,
                conversation_id: conversation(),
                message_id: Some(id),
                sequence_number: Some(SequenceNumber(1)),
                actor_id: None,
            }),
            ServerFrame::SyncCaughtUp {
                request_id: None,
                payload: SyncCaughtUp { head: EventSeq(1) },
            },
        ]
    };

    let (id, summary) = peer_msg();
    let cases = [
        Case {
            frames: event_frames(id),
            terminal: WsError::Replaced,
            expected_state: SyncState::Replaced,
            clears_session: false,
            history_error: None,
        },
        Case {
            frames: event_frames(id),
            terminal: WsError::SessionRevoked,
            expected_state: SyncState::SignedOut,
            clears_session: true,
            history_error: None,
        },
        Case {
            frames: event_frames(id),
            terminal: WsError::Replaced,
            expected_state: SyncState::Replaced,
            clears_session: false,
            history_error: Some(CoreError::Api(HttpErrorCode::Unauthorized)),
        },
        Case {
            frames: event_frames(id),
            terminal: WsError::SessionRevoked,
            expected_state: SyncState::SignedOut,
            clears_session: true,
            history_error: Some(CoreError::Api(HttpErrorCode::Unauthorized)),
        },
        Case {
            frames: vec![ServerFrame::SyncResetRequired {
                request_id: None,
                payload: SyncResetRequired {
                    head: Some(EventSeq(5)),
                },
            }],
            terminal: WsError::Replaced,
            expected_state: SyncState::Replaced,
            clears_session: false,
            history_error: None,
        },
        Case {
            frames: vec![ServerFrame::SyncResetRequired {
                request_id: None,
                payload: SyncResetRequired { head: None },
            }],
            terminal: WsError::Replaced,
            expected_state: SyncState::Replaced,
            clears_session: false,
            history_error: None,
        },
    ];

    for case in cases {
        let env = setup_env().await;
        env.chat_api.messages.lock().unwrap().push(summary.clone());
        *env.chat_api.history_error.lock().unwrap() = case.history_error;

        let frame_count = case.frames.len();
        let (tx, rx) = mpsc::channel(8);
        for frame in case.frames {
            tx.send(Ok(frame)).await.unwrap();
        }
        let (recv_tx, mut recv_rx) = mpsc::unbounded_channel();
        let mut attempt = ScriptedAttempt::hello_closed(rx);
        attempt.on_recv = Some(recv_tx);

        let (mut handle, connects, _, _) =
            spawn_scripted(&env, [attempt], None, CancellationToken::new());

        // Park on recv() after all queued frames before sending the terminal error so
        // any brief SyncState::Live transition would stay observable in `handle.state`.
        wait_recv_call(&mut recv_rx, frame_count + 1).await;
        assert_ne!(
            *handle.state.borrow_and_update(),
            SyncState::Live,
            "drain must never publish SyncState::Live"
        );

        tx.send(Err(case.terminal)).await.unwrap();
        wait_state(&mut handle.state, case.expected_state).await;

        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(env.chat_api.list_calls.load(Ordering::SeqCst), 0);
        assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            env.fake_api.calls(),
            vec!["refresh:refresh-0"],
            "zero refresh calls may happen while draining"
        );
        assert_eq!(env.account.whoami().await.is_err(), case.clears_session);
        assert_eq!(store_cursor(&env.path), EventSeq(0));
        assert!(confirmed_messages(&env.path).is_empty());
    }
}

/// Regression (Part D + reviewer note): real core `SyncDriver` + real `NetworkSyncTransport`
/// and real loopback socket where the server closes `4012` directly after the upgrade and
/// the connection task ends BEFORE the first send (`send_hello`). Must reach `Replaced`
/// with exactly one WebSocket upgrade. Only TCP EOF (not a read timeout) releases the first send.
struct GatedFirstSendTransport {
    inner: NetworkSyncTransport,
    hello_released: Arc<std::sync::Mutex<Option<oneshot::Receiver<Result<(), String>>>>>,
    upgrades_requested: Arc<AtomicUsize>,
}

struct GatedSender {
    inner: relay_network::ws::WsSender,
    wait_eof: Arc<Mutex<Option<oneshot::Receiver<Result<(), String>>>>>,
}

impl SyncTransport for GatedFirstSendTransport {
    type Sender = GatedSender;
    type Receiver = relay_network::ws::WsReceiver;

    async fn connect(&self, access: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
        self.upgrades_requested.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = self.inner.connect(access).await?;
        let rx = self.hello_released.lock().unwrap().take();
        Ok((
            GatedSender {
                inner: sender,
                wait_eof: Arc::new(Mutex::new(rx)),
            },
            receiver,
        ))
    }
}

impl SyncSender for GatedSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        <relay_network::ws::WsSender as SyncSender>::send_message(&self.inner, message).await
    }
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        if let Some(rx) = self.wait_eof.lock().await.take() {
            match rx.await {
                Ok(Ok(())) => {}
                Ok(Err(msg)) => panic!("first send gate failed without EOF: {msg}"),
                Err(_) => panic!("first send gate dropped without EOF or timeout"),
            }
        }
        <relay_network::ws::WsSender as SyncSender>::send_hello(&self.inner, hello).await
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        <relay_network::ws::WsSender as SyncSender>::send_ack(&self.inner, ack).await
    }
    async fn send_conversation_read(
        &self,
        read: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        <relay_network::ws::WsSender as SyncSender>::send_conversation_read(&self.inner, read).await
    }
    async fn send_auth_refresh(&self, refresh: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        <relay_network::ws::WsSender as SyncSender>::send_auth_refresh(&self.inner, refresh).await
    }
    async fn close(&self) -> Result<(), WsError> {
        <relay_network::ws::WsSender as SyncSender>::close(&self.inner).await
    }
}

fn wait_for_tcp_eof(stream: &mut std::net::TcpStream) -> Result<(), String> {
    use std::io::{ErrorKind, Read};

    let mut buf = [0u8; 64];
    loop {
        match stream.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(_) => continue,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) if matches!(err.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                return Err(
                    "server socket timed out waiting for client TCP EOF after close 4012".into(),
                );
            }
            Err(err) => {
                return Err(format!(
                    "server socket read failed waiting for client TCP EOF: {err}"
                ));
            }
        }
    }
}

struct EofServerHandle {
    addr: std::net::SocketAddr,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl EofServerHandle {
    fn shutdown(mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap();
        }
    }
}

impl Drop for EofServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::net::TcpStream::connect(self.addr);
        if !std::thread::panicking()
            && let Some(thread) = self.thread.take()
        {
            thread.join().unwrap();
        }
    }
}

fn start_eof_4012_server(
    server_upgrades: Arc<AtomicUsize>,
    eof_tx: oneshot::Sender<Result<(), String>>,
    eof_error: Arc<std::sync::Mutex<Option<String>>>,
) -> (String, EofServerHandle) {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let thread = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        if stop_bg.load(Ordering::SeqCst) {
            return;
        }
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let mut headers = std::collections::HashMap::new();
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            let (k, v) = line.trim_end().split_once(':').unwrap();
            headers.insert(k.to_ascii_lowercase(), v.trim().to_owned());
        }
        assert!(
            headers
                .get("upgrade")
                .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
        );
        server_upgrades.fetch_add(1, Ordering::SeqCst);
        let key = headers.get("sec-websocket-key").unwrap();
        let accept = ws_support::sec_websocket_accept(key);
        write!(
            stream,
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
        )
        .unwrap();
        stream.flush().unwrap();

        let code = 4012_u16.to_be_bytes();
        stream.write_all(&[0x88, 0x02, code[0], code[1]]).unwrap();
        stream.flush().unwrap();

        let result = wait_for_tcp_eof(&mut stream);
        if let Err(ref msg) = result {
            *eof_error.lock().unwrap() = Some(msg.clone());
        }
        let _ = eof_tx.send(result);
    });
    (
        format!("http://{addr}"),
        EofServerHandle {
            addr,
            stop,
            thread: Some(thread),
        },
    )
}

#[tokio::test]
async fn loopback_4012_directly_after_upgrade_before_first_send_stops_with_replaced_and_one_upgrade()
 {
    let (eof_tx, eof_rx) = oneshot::channel::<Result<(), String>>();
    let eof_error = Arc::new(std::sync::Mutex::new(None));
    let server_upgrades = Arc::new(AtomicUsize::new(0));
    let (server_url, server) =
        start_eof_4012_server(server_upgrades.clone(), eof_tx, eof_error.clone());

    let env = setup_env().await;
    let client_upgrades = Arc::new(AtomicUsize::new(0));
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        GatedFirstSendTransport {
            inner: NetworkSyncTransport::new(server_url),
            hello_released: Arc::new(std::sync::Mutex::new(Some(eof_rx))),
            upgrades_requested: client_upgrades.clone(),
        },
        env.chat_api.clone(),
        env.account.clone(),
        env.store.clone(),
        identity(),
        env.chat.outbound_signal(),
        cancel.clone(),
    );

    let state = tokio::time::timeout(GUARD, async {
        loop {
            let s = handle.state.borrow_and_update().clone();
            if matches!(s, SyncState::Replaced | SyncState::Offline { .. }) {
                return s;
            }
            if handle.state.changed().await.is_err() {
                if let Some(msg) = eof_error.lock().unwrap().take() {
                    panic!("{msg}");
                }
                panic!("sync driver ended unexpectedly before Replaced or Offline");
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        if let Some(msg) = eof_error.lock().unwrap().take() {
            panic!("{msg}");
        }
        panic!("timed out waiting for Replaced or Offline");
    });

    if let Some(msg) = eof_error.lock().unwrap().take() {
        panic!("{msg}");
    }
    assert_eq!(state, SyncState::Replaced);
    assert_eq!(client_upgrades.load(Ordering::SeqCst), 1);
    assert_eq!(server_upgrades.load(Ordering::SeqCst), 1);
    cancel.cancel();
    server.shutdown();
}

/// Regression (Part A2): a paced send that fails with `ConnectionClosed` starts no
/// 45s `answer_deadline` and is resent with the same `client_message_id` on the next
/// connection.
#[tokio::test(start_paused = true)]
async fn paced_failed_send_starts_no_answer_deadline_and_resends_same_id() {
    let env = setup_env().await;
    let m1 = env
        .chat
        .send(conversation(), "paced-m1".into())
        .await
        .unwrap();
    let peer_msg_id = msg_id(501);
    env.chat_api.messages.lock().unwrap().push(MessageSummary {
        id: peer_msg_id,
        sequence_number: SequenceNumber(1),
        sender_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
        sender_device_id: support::stored("").device_id,
        client_message_id: relay_domain::ClientMessageId(msg_id(502).0),
        content_type: "text/plain".into(),
        body: Some("peer-msg".into()),
        created_at: "2026-12-23T00:00:00Z".into(),
        parked: false,
    });

    enum DelayedItem {
        Immediate(Result<ServerFrame, WsError>),
        WaitThen(Duration, Result<ServerFrame, WsError>),
    }

    struct DelayedReceiver {
        items: VecDeque<DelayedItem>,
        active: Option<(Instant, Result<ServerFrame, WsError>)>,
    }
    impl DelayedReceiver {
        fn new(items: impl Into<VecDeque<DelayedItem>>) -> Self {
            Self {
                items: items.into(),
                active: None,
            }
        }
    }
    impl SyncReceiver for DelayedReceiver {
        async fn recv(&mut self) -> Result<ServerFrame, WsError> {
            if self.active.is_none() {
                match self.items.pop_front() {
                    Some(DelayedItem::Immediate(res)) => return res,
                    Some(DelayedItem::WaitThen(dur, res)) => {
                        self.active = Some((Instant::now() + dur, res));
                    }
                    None => return std::future::pending().await,
                }
            }
            if let Some((deadline, _)) = &self.active {
                tokio::time::sleep_until(*deadline).await;
            }
            self.active.take().unwrap().1
        }
        async fn close(self) {}
    }

    struct MixedTransport {
        attempts: Mutex<VecDeque<(VecDeque<SendBehavior>, DelayedReceiver)>>,
        connects: Arc<AtomicUsize>,
        sent_tx: mpsc::UnboundedSender<(usize, String, MessageSend)>,
        conn2: Arc<tokio::sync::Notify>,
    }

    impl SyncTransport for MixedTransport {
        type Sender = ScriptedSender;
        type Receiver = DelayedReceiver;

        async fn connect(&self, _: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
            let idx = self.connects.fetch_add(1, Ordering::SeqCst);
            if idx == 1 {
                self.conn2.notify_one();
            }
            let (sends, rx) = self
                .attempts
                .lock()
                .await
                .pop_front()
                .ok_or(WsError::Transport)?;
            let (ack_tx, _) = mpsc::unbounded_channel();
            let (read_tx, _) = mpsc::unbounded_channel();
            Ok((
                ScriptedSender {
                    attempt_idx: idx,
                    hello_err: None,
                    auth_refresh_err: None,
                    ack_results: Mutex::new(VecDeque::new()),
                    read_results: Mutex::new(VecDeque::new()),
                    send_results: Mutex::new(sends),
                    sent_messages: self.sent_tx.clone(),
                    sent_acks: ack_tx,
                    sent_reads: read_tx,
                },
                rx,
            ))
        }
    }

    let req1 = msg_id(601).0;
    let req2 = msg_id(602).0;
    let rx1 = DelayedReceiver::new([
        DelayedItem::Immediate(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(0) },
        })),
        DelayedItem::Immediate(Ok(ServerFrame::Error {
            request_id: Some(req1),
            payload: ErrorFrame::rate_limited("slow", 50),
        })),
        // After 50ms pause, m1 retries and fails with ConnectionClosed.
        // If an answer_deadline (45s) had been started for m1, PacedSendTimedOut
        // would fire at 45s and reconnect BEFORE this 50s event arrives.
        DelayedItem::WaitThen(
            DEAD_CONNECTION_TIMEOUT + Duration::from_secs(5),
            Ok(ServerFrame::Event(Event {
                event_seq: EventSeq(1),
                event_type: EventType::MessageNew,
                conversation_id: conversation(),
                message_id: Some(peer_msg_id),
                sequence_number: Some(SequenceNumber(1)),
                actor_id: None,
            })),
        ),
        DelayedItem::Immediate(Err(WsError::Closed(4010))),
    ]);

    let rx2 = DelayedReceiver::new([
        DelayedItem::Immediate(Ok(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageNew,
            conversation_id: conversation(),
            message_id: Some(peer_msg_id),
            sequence_number: Some(SequenceNumber(1)),
            actor_id: None,
        }))),
        DelayedItem::Immediate(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        })),
    ]);

    let (sent_tx, mut sent_rx) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let conn2 = Arc::new(tokio::sync::Notify::new());
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        MixedTransport {
            attempts: Mutex::new(
                [
                    (
                        [
                            SendBehavior::Ok(req1.to_string()),
                            SendBehavior::Err(WsError::ConnectionClosed),
                        ]
                        .into(),
                        rx1,
                    ),
                    ([SendBehavior::Ok(req2.to_string())].into(), rx2),
                ]
                .into(),
            ),
            connects: connects.clone(),
            sent_tx,
            conn2: conn2.clone(),
        },
        env.chat_api.clone(),
        env.account.clone(),
        env.store.clone(),
        identity(),
        env.chat.outbound_signal(),
        cancel.clone(),
    );

    let started = Instant::now();
    let (attempt, _, sent1) = tokio::time::timeout(GUARD, sent_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt, 0);
    assert_eq!(sent1.client_message_id, m1);

    tokio::time::timeout(Duration::from_secs(100), conn2.notified())
        .await
        .unwrap();
    assert!(
        started.elapsed() >= DEAD_CONNECTION_TIMEOUT + Duration::from_secs(5),
        "expected connection 1 to stay open until 50s close; elapsed={:?}",
        started.elapsed()
    );
    wait_state(&mut handle.state, SyncState::Live).await;
    let (attempt, _, sent2) = tokio::time::timeout(Duration::from_secs(100), sent_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt, 1);
    assert_eq!(sent2.client_message_id, m1);

    assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 1);
    let confirmed = confirmed_messages(&env.path);
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].id, peer_msg_id);
    cancel.cancel();
}

struct AuthRefreshHookTransport {
    attempts: Mutex<VecDeque<AuthRefreshAttempt>>,
    connects: Arc<AtomicUsize>,
    sent_messages: mpsc::UnboundedSender<(usize, String, MessageSend)>,
}

struct AuthRefreshAttempt {
    rotate_account_on_connect: Option<Arc<AccountService<support::Fake>>>,
    send_results: VecDeque<SendBehavior>,
    frames: mpsc::Receiver<Result<ServerFrame, WsError>>,
    auth_refresh_called: mpsc::UnboundedSender<()>,
    auth_refresh_release: Mutex<Option<oneshot::Receiver<()>>>,
    auth_refresh_err: Option<WsError>,
}

struct AuthRefreshHookSender {
    attempt_idx: usize,
    send_results: Mutex<VecDeque<SendBehavior>>,
    sent_messages: mpsc::UnboundedSender<(usize, String, MessageSend)>,
    auth_refresh_called: mpsc::UnboundedSender<()>,
    auth_refresh_release: Mutex<Option<oneshot::Receiver<()>>>,
    auth_refresh_err: Option<WsError>,
}

impl SyncTransport for AuthRefreshHookTransport {
    type Sender = AuthRefreshHookSender;
    type Receiver = ScriptedReceiver;

    async fn connect(&self, _: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
        let idx = self.connects.fetch_add(1, Ordering::SeqCst);
        let mut attempt = self
            .attempts
            .lock()
            .await
            .pop_front()
            .ok_or(WsError::Transport)?;
        if let Some(account) = attempt.rotate_account_on_connect.take() {
            let _ = account.me().await.unwrap();
        }
        Ok((
            AuthRefreshHookSender {
                attempt_idx: idx,
                send_results: Mutex::new(attempt.send_results),
                sent_messages: self.sent_messages.clone(),
                auth_refresh_called: attempt.auth_refresh_called,
                auth_refresh_release: attempt.auth_refresh_release,
                auth_refresh_err: attempt.auth_refresh_err,
            },
            ScriptedReceiver {
                rx: attempt.frames,
                recv_calls: 0,
                on_recv: None,
            },
        ))
    }
}

impl SyncSender for AuthRefreshHookSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        let behavior = self
            .send_results
            .lock()
            .await
            .pop_front()
            .unwrap_or_else(|| {
                SendBehavior::Ok(msg_id(9100 + self.attempt_idx as u128).0.to_string())
            });
        match behavior {
            SendBehavior::Ok(req_id) => {
                let _ = self
                    .sent_messages
                    .send((self.attempt_idx, req_id.clone(), message));
                Ok(req_id)
            }
            SendBehavior::Err(err) => Err(err),
        }
    }
    async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
        Ok(())
    }
    async fn send_ack(&self, _: SyncAck) -> Result<(), WsError> {
        Ok(())
    }
    async fn send_conversation_read(
        &self,
        _: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        Ok(msg_id(8100).0.to_string())
    }
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        let _ = self.auth_refresh_called.send(());
        let rx = self.auth_refresh_release.lock().await.take();
        if let Some(rx) = rx {
            let _ = rx.await;
        }
        match self.auth_refresh_err {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}

/// Regression (review #1, item 3(ii)): `message.accepted` queued after a failed send
/// followed by `4012` makes zero history calls, keeps the message pending, and on
/// the next connection resends with the same `client_message_id` and confirms once.
#[tokio::test(start_paused = true)]
async fn failed_send_ignores_message_accepted_keeps_pending_and_confirms_once_next_connection() {
    let env = setup_env().await;
    let m1 = env
        .chat
        .send(conversation(), "confirm-next-conn".into())
        .await
        .unwrap();
    let msg1_id = msg_id(801);
    env.chat_api.messages.lock().unwrap().push(MessageSummary {
        id: msg1_id,
        sequence_number: SequenceNumber(1),
        sender_id: support::stored("").user_id,
        sender_device_id: support::stored("").device_id,
        client_message_id: m1,
        content_type: "text/plain".into(),
        body: Some("confirm-next-conn".into()),
        created_at: "2026-12-23T00:00:00Z".into(),
        parked: false,
    });

    let req1 = msg_id(811).0;
    let (tx1, rx1) = mpsc::channel(8);
    tx1.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();

    let (auth_called_tx, mut auth_called_rx) = mpsc::unbounded_channel();
    let (sent_tx, mut sent_rx) = mpsc::unbounded_channel();
    let connects1 = Arc::new(AtomicUsize::new(0));
    let mut handle1 = SyncDriver::spawn(
        AuthRefreshHookTransport {
            attempts: Mutex::new(
                [AuthRefreshAttempt {
                    rotate_account_on_connect: None,
                    send_results: [SendBehavior::Ok(req1.to_string())].into(),
                    frames: rx1,
                    auth_refresh_called: auth_called_tx,
                    auth_refresh_release: Mutex::new(None),
                    auth_refresh_err: Some(WsError::ConnectionClosed),
                }]
                .into(),
            ),
            connects: connects1.clone(),
            sent_messages: sent_tx,
        },
        env.chat_api.clone(),
        env.account.clone(),
        env.store.clone(),
        identity(),
        env.chat.outbound_signal(),
        CancellationToken::new(),
    );

    let (attempt, _, sent1) = tokio::time::timeout(GUARD, sent_rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(attempt, 0);
    assert_eq!(sent1.client_message_id, m1);

    env.fake_api
        .refresh_response(expired("access-1", "refresh-2"));
    env.fake_api
        .me_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    let _ = env.account.me().await.unwrap();
    tokio::time::timeout(GUARD, auth_called_rx.recv())
        .await
        .unwrap()
        .unwrap();

    tx1.send(Ok(ServerFrame::MessageAccepted {
        request_id: Some(req1),
        payload: MessageAccepted {
            message_id: msg1_id,
            conversation_id: conversation(),
            sequence_number: SequenceNumber(1),
            created_at: "2026-12-23T00:00:00Z".into(),
        },
    }))
    .await
    .unwrap();
    tx1.send(Err(WsError::Replaced)).await.unwrap();

    wait_state(&mut handle1.state, SyncState::Replaced).await;
    assert_eq!(connects1.load(Ordering::SeqCst), 1);
    assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 0);
    assert!(confirmed_messages(&env.path).is_empty());
    let pending = env.chat.pending().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].client_message_id, m1);
    assert_eq!(pending[0].status, PendingStatus::Pending);

    // Next connection (started after 4012 Replaced): resends m1 with the same
    // client_message_id and confirms it exactly once.
    let req2 = msg_id(812).0;
    let (tx2, rx2) = mpsc::channel(8);
    tx2.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    let cancel2 = CancellationToken::new();
    let (mut handle2, _, _, mut sent_rx2) = spawn_scripted(
        &env,
        [ScriptedAttempt {
            send_results: [SendBehavior::Ok(req2.to_string())].into(),
            ..ScriptedAttempt::healthy(rx2)
        }],
        None,
        cancel2.clone(),
    );

    let (_, _, resent) = tokio::time::timeout(GUARD, sent_rx2.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(resent.client_message_id, m1);

    tx2.send(Ok(ServerFrame::MessageAccepted {
        request_id: Some(req2),
        payload: MessageAccepted {
            message_id: msg1_id,
            conversation_id: conversation(),
            sequence_number: SequenceNumber(1),
            created_at: "2026-12-23T00:00:00Z".into(),
        },
    }))
    .await
    .unwrap();

    tokio::time::timeout(GUARD, async {
        while confirmed_messages(&env.path).is_empty() {
            let _ = handle2.changes.recv().await;
        }
    })
    .await
    .unwrap();

    let confirmed = confirmed_messages(&env.path);
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].client_message_id, m1);
    assert_eq!(env.chat_api.history_calls.load(Ordering::SeqCst), 1);
    assert!(env.chat.pending().await.unwrap().is_empty());
    cancel2.cancel();
}

/// Regression (review #2, item 3(iii) & Part A2): when `auth.refresh` fails with
/// `ConnectionClosed` (in both the initial `connected_inner` path, with or without the
/// account lock held, and `forward_auth_refresh` with the account lock held), `4012` is
/// handled immediately without waiting on the account lock.
#[tokio::test(start_paused = true)]
async fn failed_auth_refresh_handles_4012_without_account_lock() {
    for hold_lock in [false, true] {
        // Caller 1: initial auth.refresh in connected_inner.
        let env = setup_env().await;
        env.fake_api
            .refresh_response(expired("access-1", "refresh-2"));
        env.fake_api
            .me_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);

        let (tx, rx) = mpsc::channel(4);
        tx.send(Err(WsError::Replaced)).await.unwrap();

        let (called_tx, mut called_rx) = mpsc::unbounded_channel();
        let (release_tx, release_rx) = oneshot::channel();
        let (sent_tx, _) = mpsc::unbounded_channel();
        let connects = Arc::new(AtomicUsize::new(0));
        let mut handle = SyncDriver::spawn(
            AuthRefreshHookTransport {
                attempts: Mutex::new(
                    [AuthRefreshAttempt {
                        rotate_account_on_connect: Some(env.account.clone()),
                        send_results: VecDeque::new(),
                        frames: rx,
                        auth_refresh_called: called_tx,
                        auth_refresh_release: Mutex::new(Some(release_rx)),
                        auth_refresh_err: Some(WsError::ConnectionClosed),
                    }]
                    .into(),
                ),
                connects: connects.clone(),
                sent_messages: sent_tx,
            },
            env.chat_api.clone(),
            env.account.clone(),
            env.store.clone(),
            identity(),
            env.chat.outbound_signal(),
            CancellationToken::new(),
        );

        tokio::time::timeout(GUARD, called_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let _never_release_me = if hold_lock {
            let (mut me_accepted_rx, guard) = env.fake_api.gate_me();
            let holder_account = env.account.clone();
            let _holder = tokio::spawn(async move { holder_account.me().await });
            tokio::time::timeout(GUARD, me_accepted_rx.recv())
                .await
                .unwrap()
                .unwrap();
            Some(guard)
        } else {
            None
        };

        let started = Instant::now();
        release_tx.send(()).unwrap();
        wait_state(&mut handle.state, SyncState::Replaced).await;
        assert_eq!(connects.load(Ordering::SeqCst), 1);
        assert_eq!(
            started.elapsed(),
            Duration::ZERO,
            "initial auth.refresh failure must handle 4012 without waiting for account lock"
        );
    }

    // Caller 2: forward_auth_refresh on sessions.changed() with account lock held.
    let env = setup_env().await;
    let (tx, rx) = mpsc::channel(4);
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();

    let (called_tx, mut called_rx) = mpsc::unbounded_channel();
    let (release_tx, release_rx) = oneshot::channel();
    let (sent_tx, _) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        AuthRefreshHookTransport {
            attempts: Mutex::new(
                [AuthRefreshAttempt {
                    rotate_account_on_connect: None,
                    send_results: VecDeque::new(),
                    frames: rx,
                    auth_refresh_called: called_tx,
                    auth_refresh_release: Mutex::new(Some(release_rx)),
                    auth_refresh_err: Some(WsError::ConnectionClosed),
                }]
                .into(),
            ),
            connects,
            sent_messages: sent_tx,
        },
        env.chat_api.clone(),
        env.account.clone(),
        env.store.clone(),
        identity(),
        env.chat.outbound_signal(),
        CancellationToken::new(),
    );

    wait_state(&mut handle.state, SyncState::Live).await;

    env.fake_api
        .refresh_response(expired("access-1", "refresh-2"));
    env.fake_api
        .me_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    let _ = env.account.me().await.unwrap();

    tokio::time::timeout(GUARD, called_rx.recv())
        .await
        .unwrap()
        .unwrap();
    let (mut me_accepted_rx, _never_release_me) = env.fake_api.gate_me();
    let holder_account = env.account.clone();
    let _holder = tokio::spawn(async move { holder_account.me().await });
    tokio::time::timeout(GUARD, me_accepted_rx.recv())
        .await
        .unwrap()
        .unwrap();

    tx.send(Err(WsError::Replaced)).await.unwrap();
    let started = Instant::now();
    release_tx.send(()).unwrap();
    wait_state(&mut handle.state, SyncState::Replaced).await;
    assert_eq!(
        started.elapsed(),
        Duration::ZERO,
        "forward_auth_refresh failure must handle 4012 without waiting for account lock"
    );
}

/// Regression (round 4, SendAck): when `send_ack` fails with `ConnectionClosed`, the
/// driver enters `drain_after_failed_send` (handling `4012` and `4002` immediately, and
/// on plain close reconnecting and resending the pending `sync.ack` after `sync.caught_up`).
#[tokio::test(start_paused = true)]
async fn failed_send_ack_handles_4012_4002_and_resends_after_catchup_on_plain_close() {
    enum Expectation {
        Terminal {
            state: SyncState,
            clears_session: bool,
        },
        ReconnectAndResendAck,
    }
    struct Case {
        terminal: WsError,
        expectation: Expectation,
    }

    let cases = [
        Case {
            terminal: WsError::Replaced,
            expectation: Expectation::Terminal {
                state: SyncState::Replaced,
                clears_session: false,
            },
        },
        Case {
            terminal: WsError::SessionRevoked,
            expectation: Expectation::Terminal {
                state: SyncState::SignedOut,
                clears_session: true,
            },
        },
        Case {
            terminal: WsError::Closed(4010),
            expectation: Expectation::ReconnectAndResendAck,
        },
    ];

    for case in cases {
        let env = setup_env().await;
        let (tx1, rx1) = mpsc::channel(8);
        tx1.send(Ok(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageDelivered,
            conversation_id: conversation(),
            message_id: None,
            sequence_number: Some(SequenceNumber(1)),
            actor_id: Some(identity().user_id),
        })))
        .await
        .unwrap();
        tx1.send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        }))
        .await
        .unwrap();

        let (recv_tx, mut recv_rx) = mpsc::unbounded_channel();
        let mut attempt1 = ScriptedAttempt {
            ack_results: [Err(WsError::ConnectionClosed)].into(),
            ..ScriptedAttempt::healthy(rx1)
        };
        attempt1.on_recv = Some(recv_tx);

        let cancel = CancellationToken::new();
        let mut attempts = VecDeque::from([attempt1]);
        let (tx2, conn2) = match case.expectation {
            Expectation::Terminal { .. } => (None, None),
            Expectation::ReconnectAndResendAck => {
                let (tx2, rx2) = mpsc::channel(8);
                attempts.push_back(ScriptedAttempt::healthy(rx2));
                (Some(tx2), Some(Arc::new(tokio::sync::Notify::new())))
            }
        };
        let conn2_cb = conn2.clone().map(|n| {
            Arc::new(move |idx: usize| {
                if idx == 1 {
                    n.notify_one();
                }
            }) as Arc<dyn Fn(usize) + Send + Sync>
        });

        let (mut handle, connects, _, mut streams) =
            spawn_scripted_with_streams(&env, attempts, conn2_cb, cancel.clone());

        // Recv #1 = Event(1), #2 = SyncCaughtUp(1), #3 = drain_after_failed_send after send_ack fails.
        wait_recv_call(&mut recv_rx, 3).await;
        assert_ne!(
            *handle.state.borrow_and_update(),
            SyncState::Live,
            "failed send_ack drain must not publish SyncState::Live"
        );
        assert!(streams.acks.try_recv().is_err());

        tx1.send(Err(case.terminal)).await.unwrap();

        match case.expectation {
            Expectation::Terminal {
                state,
                clears_session,
            } => {
                wait_state(&mut handle.state, state).await;
                assert_eq!(connects.load(Ordering::SeqCst), 1);
                assert_eq!(env.account.whoami().await.is_err(), clears_session);
                assert_eq!(store_cursor(&env.path), EventSeq(1));
                assert!(streams.acks.try_recv().is_err());
            }
            Expectation::ReconnectAndResendAck => {
                tokio::time::timeout(GUARD, conn2.unwrap().notified())
                    .await
                    .unwrap();
                assert_eq!(connects.load(Ordering::SeqCst), 2);
                assert!(
                    streams.acks.try_recv().is_err(),
                    "pending ack must only be sent after catch-up on connection 2"
                );
                let tx2 = tx2.unwrap();
                tx2.send(Ok(ServerFrame::SyncCaughtUp {
                    request_id: None,
                    payload: SyncCaughtUp { head: EventSeq(1) },
                }))
                .await
                .unwrap();

                let (attempt, ack) = tokio::time::timeout(GUARD, streams.acks.recv())
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(attempt, 1);
                assert_eq!(
                    ack,
                    SyncAck {
                        cursor: EventSeq(1)
                    }
                );
                wait_state(&mut handle.state, SyncState::Live).await;
                drop(tx2);
                cancel.cancel();
            }
        }
    }
}
