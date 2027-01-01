//! `rate_limited` keeps the socket: sends wait out `retry_after_ms`, then go one at a
//! time in creation order (PRO-018, PRO-025, CE-034, CE-037). After a close with 4009
//! they go the same way on the next socket. Paused time (TST-004).
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

mod support;

use relay_core::chat::{
    ports::{SyncReceiver, SyncSender, SyncTransport},
    sync_driver::{ChatChange, SyncDriver, SyncHandle, SyncState},
};
use relay_core::{AccountService, ChatApi, ChatService, CoreError, StoreHandle, http::*};
use relay_domain::{ClientMessageId, ConversationId, EventSeq, SequenceNumber};
use relay_network::ws::{DEAD_CONNECTION_TIMEOUT, ServerFrame, WsError};
use relay_protocol::{
    ErrorFrame, Event, EventType, MessageAccepted, MessageSend, SyncAck, SyncCaughtUp, SyncHello,
};
use relay_storage::PendingStatus;
use std::{
    collections::VecDeque,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Mutex, mpsc},
    time::Instant,
};
use tokio_util::sync::CancellationToken;

/// SEC-020 as enforced by the server in PR #36: burst 20, one token per 200 ms.
const BURST: u32 = 20;
const REFILL: Duration = Duration::from_millis(200);
/// Generous virtual-time guard; paused time only advances when every task is idle.
const GUARD: Duration = Duration::from_secs(600);

type Frames = mpsc::Sender<Result<ServerFrame, WsError>>;

/// Committed messages, shared by the fake socket and the fake history endpoint.
type Messages = Arc<std::sync::Mutex<Vec<MessageSummary>>>;

#[derive(Clone)]
struct ServerChat(Messages);
impl ChatApi for ServerChat {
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
        unreachable!("the conversation is stored locally")
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        assert_eq!(query.limit, Some(1));
        let before = query.before.unwrap().0;
        let messages = self.0.lock().unwrap();
        let message = messages
            .iter()
            .find(|m| m.sequence_number.0 + 1 == before)
            .unwrap();
        Ok(ConversationMessagesResponse {
            messages: vec![message.clone()],
            next_before: None,
        })
    }
}

/// One `message.send` as the server saw it.
struct Sent {
    request_id: String,
    message: MessageSend,
}

struct PacedTransport {
    connections: Mutex<VecDeque<mpsc::Receiver<Result<ServerFrame, WsError>>>>,
    sent: mpsc::UnboundedSender<Sent>,
    connects: Arc<AtomicUsize>,
    requests: Arc<AtomicU64>,
    connected_at: Arc<std::sync::Mutex<Vec<Instant>>>,
}
struct PacedSender {
    sent: mpsc::UnboundedSender<Sent>,
    requests: Arc<AtomicU64>,
}
struct PacedReceiver(mpsc::Receiver<Result<ServerFrame, WsError>>);

impl SyncTransport for PacedTransport {
    type Sender = PacedSender;
    type Receiver = PacedReceiver;
    async fn connect(&self, _: String) -> Result<(PacedSender, PacedReceiver), WsError> {
        let receiver = self
            .connections
            .lock()
            .await
            .pop_front()
            .ok_or(WsError::Transport)?;
        self.connects.fetch_add(1, Ordering::SeqCst);
        self.connected_at.lock().unwrap().push(Instant::now());
        Ok((
            PacedSender {
                sent: self.sent.clone(),
                requests: self.requests.clone(),
            },
            PacedReceiver(receiver),
        ))
    }
}
impl SyncSender for PacedSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        // A fresh request_id per transmission, so correlation is by request, not by send.
        let n = self.requests.fetch_add(1, Ordering::SeqCst) + 1;
        let request_id = format!("00000000-0000-4000-8000-{n:012}");
        self.sent
            .send(Sent {
                request_id: request_id.clone(),
                message,
            })
            .unwrap();
        Ok(request_id)
    }
    async fn send_hello(&self, _: SyncHello) -> Result<(), WsError> {
        // A test that dropped its end of `sent` plays a socket that is already closing.
        if self.sent.is_closed() {
            return Err(WsError::ConnectionClosed);
        }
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
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        Ok(())
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}
impl SyncReceiver for PacedReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        self.0
            .recv()
            .await
            .unwrap_or(Err(WsError::ConnectionClosed))
    }
    async fn close(self) {}
}

/// The per-user SEC-020 bucket on virtual time.
struct Bucket {
    tokens: u32,
    refilled_at: Instant,
}
impl Bucket {
    fn new(tokens: u32) -> Self {
        Self {
            tokens,
            refilled_at: Instant::now(),
        }
    }
    /// Takes a token, or returns the `retry_after_ms` until the next one.
    fn take(&mut self) -> Result<(), u64> {
        let now = Instant::now();
        let earned = (now - self.refilled_at).as_millis() / REFILL.as_millis();
        if earned > 0 {
            self.tokens = (self.tokens + earned as u32).min(BURST);
            self.refilled_at += REFILL * earned as u32;
        }
        if self.tokens == BURST {
            self.refilled_at = now;
        }
        if self.tokens > 0 {
            self.tokens -= 1;
            return Ok(());
        }
        let wait = self.refilled_at + REFILL - now;
        Err((wait.as_micros().div_ceil(1000) as u64).max(1))
    }
}

/// A fake server answering sends with a token bucket and recording what it committed.
struct FakeServer {
    bucket: Bucket,
    messages: Messages,
    conversation: ConversationId,
    accepted: Vec<ClientMessageId>,
    /// Earliest instant the client may send again after the last `rate_limited`.
    not_before: Option<Instant>,
    rate_limited: usize,
}

impl FakeServer {
    fn new(tokens: u32, messages: Messages, conversation: ConversationId) -> Self {
        Self {
            bucket: Bucket::new(tokens),
            messages,
            conversation,
            accepted: Vec::new(),
            not_before: None,
            rate_limited: 0,
        }
    }

    /// Checks PRO-018 and idempotency for a send transmitted after the client saw the
    /// last refusal (sends already on the wire when it was refused are exempt).
    fn check(&self, sent: &Sent) {
        if let Some(not_before) = self.not_before {
            assert!(
                Instant::now() >= not_before,
                "sent {:?} before retry_after_ms elapsed",
                not_before - Instant::now()
            );
        }
        assert!(
            !self.accepted.contains(&sent.message.client_message_id),
            "an accepted send was transmitted again"
        );
    }

    /// Commits the send and returns its summary.
    fn commit(&mut self, sent: &Sent) -> MessageSummary {
        let mut messages = self.messages.lock().unwrap();
        let n = messages.len() as u64 + 1;
        let summary = MessageSummary {
            id: format!("00000000-0000-7000-9000-{n:012}").parse().unwrap(),
            sequence_number: SequenceNumber(n),
            sender_id: support::stored("").user_id,
            sender_device_id: support::stored("").device_id,
            client_message_id: sent.message.client_message_id,
            content_type: "text/plain".into(),
            body: Some(sent.message.body.clone()),
            created_at: "2026-12-22T00:00:00Z".into(),
            parked: false,
        };
        messages.push(summary.clone());
        self.accepted.push(sent.message.client_message_id);
        summary
    }

    fn refuse(&mut self, sent: &Sent, retry_after_ms: u64) -> ServerFrame {
        self.rate_limited += 1;
        self.not_before = Some(Instant::now() + Duration::from_millis(retry_after_ms));
        ServerFrame::Error {
            request_id: Some(sent.request_id.parse().unwrap()),
            payload: ErrorFrame::rate_limited("rate limit exceeded", retry_after_ms),
        }
    }

    /// Answers one send like the server: accept with a token, else `rate_limited`.
    fn answer(&mut self, sent: &Sent) -> ServerFrame {
        match self.bucket.take() {
            Ok(()) => {
                let summary = self.commit(sent);
                ServerFrame::MessageAccepted {
                    request_id: Some(sent.request_id.parse().unwrap()),
                    payload: MessageAccepted {
                        message_id: summary.id,
                        conversation_id: self.conversation,
                        sequence_number: summary.sequence_number,
                        created_at: summary.created_at,
                    },
                }
            }
            Err(retry_after_ms) => self.refuse(sent, retry_after_ms),
        }
    }
}

fn caught_up() -> Result<ServerFrame, WsError> {
    Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    })
}

struct Harness {
    path: std::path::PathBuf,
    _dir: tempfile::TempDir,
    conversation: ConversationId,
    chat: ChatService<ServerChat, support::Fake>,
    account: Arc<AccountService<support::Fake>>,
    store: StoreHandle,
    messages: Messages,
}

async fn harness() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let conversation: ConversationId = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: conversation,
            peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            peer_handle: "peer".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-22T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let messages = Messages::default();
    let chat = ChatService::new(
        ServerChat(messages.clone()),
        account.clone(),
        support::stored("").user_id,
        store.clone(),
    );
    Harness {
        path,
        _dir: dir,
        conversation,
        chat,
        account,
        store,
        messages,
    }
}

fn confirmed_order(path: &Path, conversation: ConversationId) -> Vec<ClientMessageId> {
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    let mut page = stored.page(conversation, None, 100).unwrap();
    page.sort_by_key(|m| m.sequence_number);
    page.iter().map(|m| m.client_message_id).collect()
}

async fn wait_for_pending(
    chat: &ChatService<ServerChat, support::Fake>,
    changes: &mut tokio::sync::broadcast::Receiver<relay_core::chat::sync_driver::ChatChange>,
    count: usize,
) {
    tokio::time::timeout(GUARD, async {
        while chat.pending().await.unwrap().len() != count {
            let _ = changes.recv().await;
        }
    })
    .await
    .expect("pending sends never reached the expected count");
}

fn identity() -> relay_core::SessionIdentity {
    let session = support::stored("");
    relay_core::SessionIdentity {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    }
}

#[tokio::test(start_paused = true)]
async fn close_4009_reconnects_and_retries_pending_in_order_with_or_without_warning() {
    for warning in [false, true] {
        let h = harness().await;
        let mut ids = Vec::new();
        for n in 0..3 {
            ids.push(h.chat.send(h.conversation, format!("m{n}")).await.unwrap());
        }
        let (first_frames, first): (Frames, _) = mpsc::channel(8);
        let (second_frames, second): (Frames, _) = mpsc::channel(8);
        first_frames.send(caught_up()).await.unwrap();
        second_frames.send(caught_up()).await.unwrap();
        let (sent, mut sends) = mpsc::unbounded_channel();
        let connects = Arc::new(AtomicUsize::new(0));
        let mut handle = SyncDriver::spawn(
            PacedTransport {
                connections: Mutex::new([first, second].into()),
                sent,
                connects: connects.clone(),
                requests: Arc::default(),
                connected_at: Arc::default(),
            },
            ServerChat(h.messages.clone()),
            h.account.clone(),
            h.store.clone(),
            identity(),
            h.chat.outbound_signal(),
            CancellationToken::new(),
        );
        for expected in &ids {
            let sent = tokio::time::timeout(GUARD, sends.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(sent.message.client_message_id, *expected);
        }
        if warning {
            first_frames
                .send(Ok(ServerFrame::Error {
                    request_id: None,
                    payload: ErrorFrame::rate_limited("frame limit", 100),
                }))
                .await
                .unwrap();
        }
        first_frames.send(Err(WsError::Closed(4009))).await.unwrap();
        let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
        for expected in &ids {
            let sent = tokio::time::timeout(GUARD, sends.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(sent.message.client_message_id, *expected);
            assert_eq!(connects.load(Ordering::SeqCst), 2);
            tokio::task::yield_now().await;
            assert!(sends.try_recv().is_err(), "only one send may be in flight");
            second_frames.send(Ok(server.answer(&sent))).await.unwrap();
        }
        wait_for_pending(&h.chat, &mut handle.changes, 0).await;
        assert_eq!(confirmed_order(&h.path, h.conversation), ids);
    }
}

#[tokio::test(start_paused = true)]
async fn thirty_queued_sends_wait_out_rate_limits_on_one_connection_in_order() {
    let h = harness().await;
    let mut ids = Vec::new();
    for n in 0..30 {
        ids.push(h.chat.send(h.conversation, format!("m{n}")).await.unwrap());
    }
    let (frames, incoming): (Frames, _) = mpsc::channel(256);
    frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([incoming].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);

    // The offline queue goes out in creation order; the bucket admits 20 of 30.
    for expected in &ids {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sent.message.client_message_id, *expected);
        frames.send(Ok(server.answer(&sent))).await.unwrap();
    }
    assert_eq!(server.accepted, ids[..20]);
    assert_eq!(server.rate_limited, 10);

    // While paused the 10 refused sends stay durable and pending, and nothing is sent.
    wait_for_pending(&h.chat, &mut handle.changes, 10).await;
    let pending = h.chat.pending().await.unwrap();
    assert_eq!(
        pending
            .iter()
            .map(|p| p.client_message_id)
            .collect::<Vec<_>>(),
        ids[20..]
    );
    assert!(pending.iter().all(|p| p.status == PendingStatus::Pending));
    assert!(Instant::now() < server.not_before.unwrap());
    assert!(sends.try_recv().is_err(), "no send during the pause");
    assert_eq!(*handle.state.borrow(), SyncState::Live);

    // Paced: one send at a time, oldest first, each after the server's wait.
    while server.accepted.len() < ids.len() {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            sent.message.client_message_id,
            ids[server.accepted.len()],
            "paced sends go oldest first"
        );
        server.check(&sent);
        frames.send(Ok(server.answer(&sent))).await.unwrap();
    }
    assert!(server.rate_limited > 10, "the refill rate kept pacing");
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;

    assert_eq!(server.accepted, ids, "accepted in creation order");
    assert_eq!(
        confirmed_order(&h.path, h.conversation),
        ids,
        "no duplicates"
    );
    assert_eq!(connects.load(Ordering::SeqCst), 1, "never reconnected");
    assert_eq!(*handle.state.borrow_and_update(), SyncState::Live);
}

#[tokio::test(start_paused = true)]
async fn paced_send_with_a_lost_acceptance_reconciles_from_its_event() {
    let h = harness().await;
    let first = h.chat.send(h.conversation, "first".into()).await.unwrap();
    let second = h.chat.send(h.conversation, "second".into()).await.unwrap();
    let (frames, incoming): (Frames, _) = mpsc::channel(64);
    frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([incoming].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    // Another device of this user spent the shared bucket (SEC-020).
    let mut server = FakeServer::new(0, h.messages.clone(), h.conversation);
    for expected in [first, second] {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sent.message.client_message_id, expected);
        let refused = server.refuse(&sent, 300);
        frames.send(Ok(refused)).await.unwrap();
    }

    // The paced resend of `first` commits, but its message.accepted is lost; only the
    // live message.new echo reaches the client.
    let sent = tokio::time::timeout(GUARD, sends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sent.message.client_message_id, first);
    server.check(&sent);
    server.bucket.take().unwrap();
    let summary = server.commit(&sent);
    frames
        .send(Ok(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageNew,
            conversation_id: h.conversation,
            message_id: Some(summary.id),
            sequence_number: Some(summary.sequence_number),
            actor_id: None,
        })))
        .await
        .unwrap();

    // Reconciling `first` frees the paced slot, so `second` follows on the same socket.
    while server.accepted.len() < 2 {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .expect("the next paced send must follow the reconciled one");
        assert_eq!(sent.message.client_message_id, second);
        server.check(&sent);
        frames.send(Ok(server.answer(&sent))).await.unwrap();
    }
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
    assert_eq!(server.accepted, [first, second]);
    assert_eq!(confirmed_order(&h.path, h.conversation), [first, second]);
    assert_eq!(connects.load(Ordering::SeqCst), 1, "never reconnected");
}

#[tokio::test(start_paused = true)]
async fn socket_failure_during_the_pause_reconnects_and_still_honours_the_wait() {
    let h = harness().await;
    let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
    let (first_frames, first): (Frames, _) = mpsc::channel(8);
    let (second_frames, second): (Frames, _) = mpsc::channel(8);
    first_frames.send(caught_up()).await.unwrap();
    second_frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([first, second].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
    let sent = tokio::time::timeout(GUARD, sends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(sent.message.client_message_id, only);
    let refused = server.refuse(&sent, 5_000);
    let paused_until = server.not_before.unwrap();
    first_frames.send(Ok(refused)).await.unwrap();
    // A genuine socket failure mid-pause still drops and rebuilds the connection.
    first_frames
        .send(Err(WsError::ConnectionClosed))
        .await
        .unwrap();

    let resent = tokio::time::timeout(GUARD, sends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        connects.load(Ordering::SeqCst),
        2,
        "reconnected after the failure"
    );
    assert_eq!(
        resent.message.client_message_id, only,
        "same idempotency key"
    );
    assert!(
        Instant::now() >= paused_until,
        "the new socket still waited out retry_after_ms"
    );
    let pending = h.chat.pending().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].status, PendingStatus::Pending);
    server.check(&resent);
    second_frames
        .send(Ok(server.answer(&resent)))
        .await
        .unwrap();
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
    assert_eq!(confirmed_order(&h.path, h.conversation), [only]);
}

#[tokio::test(start_paused = true)]
async fn frame_flood_rate_limit_without_request_id_pauses_and_resends_unanswered_sends() {
    let h = harness().await;
    let first = h.chat.send(h.conversation, "first".into()).await.unwrap();
    let second = h.chat.send(h.conversation, "second".into()).await.unwrap();
    let (frames, incoming): (Frames, _) = mpsc::channel(64);
    frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([incoming].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
    for expected in [first, second] {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(sent.message.client_message_id, expected);
    }
    // SEC-022: one reply for the streak, no request_id, and both sends dropped unanswered.
    server.not_before = Some(Instant::now() + Duration::from_millis(20));
    frames
        .send(Ok(ServerFrame::Error {
            request_id: None,
            payload: ErrorFrame::rate_limited("frame flood", 20),
        }))
        .await
        .unwrap();
    while server.accepted.len() < 2 {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            sent.message.client_message_id,
            [first, second][server.accepted.len()]
        );
        server.check(&sent);
        frames.send(Ok(server.answer(&sent))).await.unwrap();
    }
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
    assert_eq!(confirmed_order(&h.path, h.conversation), [first, second]);
    assert_eq!(connects.load(Ordering::SeqCst), 1, "never reconnected");
}

#[tokio::test(start_paused = true)]
async fn oversized_retry_hint_pauses_without_panicking_or_reconnecting() {
    let h = harness().await;
    let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
    let (frames, incoming): (Frames, _) = mpsc::channel(8);
    frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([incoming].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    let sent = sends.recv().await.unwrap();
    assert_eq!(sent.message.client_message_id, only);
    frames
        .send(Ok(ServerFrame::Error {
            request_id: Some(sent.request_id.parse().unwrap()),
            payload: ErrorFrame::rate_limited("rate limit exceeded", u64::MAX),
        }))
        .await
        .unwrap();
    // The deadline saturates far in the future instead of overflowing: an hour later the
    // driver is alive (its send channel is open), still paused, and still connected.
    assert!(
        tokio::time::timeout(Duration::from_secs(3_600), sends.recv())
            .await
            .is_err()
    );
    assert_eq!(connects.load(Ordering::SeqCst), 1);
    assert_eq!(*handle.state.borrow(), SyncState::Live);
    assert_eq!(h.chat.pending().await.unwrap().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn rate_limit_during_catch_up_reconnects_after_the_hint() {
    let h = harness().await;
    let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
    // The first socket never reaches sync.caught_up: its hello or ack was refused.
    let (first_frames, first): (Frames, _) = mpsc::channel(8);
    let (second_frames, second): (Frames, _) = mpsc::channel(8);
    second_frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connected_at = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([first, second].into()),
            sent,
            connects: Arc::default(),
            requests: Arc::default(),
            connected_at: connected_at.clone(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    while *handle.state.borrow_and_update() != SyncState::CatchingUp {
        handle.state.changed().await.unwrap();
    }
    let refused_at = Instant::now();
    first_frames
        .send(Ok(ServerFrame::Error {
            request_id: None,
            payload: ErrorFrame::rate_limited("frame limit", 1_500),
        }))
        .await
        .unwrap();
    // CE-031: catch-up must complete, so the client resyncs on a fresh socket.
    let sent = tokio::time::timeout(GUARD, sends.recv())
        .await
        .expect("catch-up stalled on the refused socket")
        .unwrap();
    assert_eq!(sent.message.client_message_id, only);
    let connected_at = connected_at.lock().unwrap().clone();
    assert_eq!(connected_at.len(), 2);
    assert!(connected_at[1] - refused_at >= Duration::from_millis(1_500));
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
    second_frames.send(Ok(server.answer(&sent))).await.unwrap();
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
}

#[tokio::test(start_paused = true)]
async fn unanswered_paced_send_reconnects_after_the_dead_connection_bound() {
    let h = harness().await;
    let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
    let (first_frames, first): (Frames, _) = mpsc::channel(8);
    let (second_frames, second): (Frames, _) = mpsc::channel(8);
    first_frames.send(caught_up()).await.unwrap();
    second_frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connected_at = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([first, second].into()),
            sent,
            connects: Arc::default(),
            requests: Arc::default(),
            connected_at: connected_at.clone(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
    let sent = sends.recv().await.unwrap();
    first_frames
        .send(Ok(server.refuse(&sent, 100)))
        .await
        .unwrap();
    // The paced resend is dropped silently (a SEC-022 streak): no answer, no echo.
    let dropped = tokio::time::timeout(GUARD, sends.recv())
        .await
        .unwrap()
        .unwrap();
    let dropped_at = Instant::now();
    assert_eq!(dropped.message.client_message_id, only);
    assert_eq!(connected_at.lock().unwrap().len(), 1);
    let resent = tokio::time::timeout(GUARD, sends.recv())
        .await
        .expect("an unanswered paced send must not block the queue forever")
        .unwrap();
    assert_eq!(
        resent.message.client_message_id, only,
        "same idempotency key"
    );
    let connected_at = connected_at.lock().unwrap().clone();
    assert_eq!(connected_at.len(), 2, "fell back to the reconnect path");
    assert!(connected_at[1] - dropped_at >= DEAD_CONNECTION_TIMEOUT);
    second_frames
        .send(Ok(server.answer(&resent)))
        .await
        .unwrap();
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
    assert_eq!(confirmed_order(&h.path, h.conversation), [only]);
}

#[tokio::test(start_paused = true)]
async fn paced_send_timeout_reconnect_keeps_pacing_instead_of_bursting() {
    let h = harness().await;
    let mut ids = Vec::new();
    for n in 0..30 {
        ids.push(h.chat.send(h.conversation, format!("m{n}")).await.unwrap());
    }
    let (first_frames, first): (Frames, _) = mpsc::channel(256);
    let (second_frames, second): (Frames, _) = mpsc::channel(256);
    first_frames.send(caught_up()).await.unwrap();
    second_frames.send(caught_up()).await.unwrap();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let connects = Arc::new(AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        PacedTransport {
            connections: Mutex::new([first, second].into()),
            sent,
            connects: connects.clone(),
            requests: Arc::default(),
            connected_at: Arc::default(),
        },
        ServerChat(h.messages.clone()),
        h.account.clone(),
        h.store.clone(),
        identity(),
        h.chat.outbound_signal(),
        CancellationToken::new(),
    );
    // Another device spent the shared bucket: the whole first burst is refused.
    let mut server = FakeServer::new(0, h.messages.clone(), h.conversation);
    for expected in &ids {
        let sent = sends.recv().await.unwrap();
        assert_eq!(sent.message.client_message_id, *expected);
        first_frames
            .send(Ok(server.refuse(&sent, 100)))
            .await
            .unwrap();
    }
    // The paced resend is dropped silently, so the 45 s bound reconnects.
    let dropped = tokio::time::timeout(GUARD, sends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dropped.message.client_message_id, ids[0]);
    let mut server = FakeServer::new(BURST, h.messages.clone(), h.conversation);
    for expected in &ids {
        let sent = tokio::time::timeout(GUARD, sends.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(connects.load(Ordering::SeqCst), 2);
        assert_eq!(sent.message.client_message_id, *expected);
        // One at a time: nothing else leaves until this one is answered.
        assert!(
            tokio::time::timeout(Duration::from_secs(1), sends.recv())
                .await
                .is_err(),
            "the reconnected socket burst its queue"
        );
        second_frames.send(Ok(server.answer(&sent))).await.unwrap();
    }
    wait_for_pending(&h.chat, &mut handle.changes, 0).await;
    assert_eq!(confirmed_order(&h.path, h.conversation), ids);
    assert_eq!(connects.load(Ordering::SeqCst), 2);
}

/// How the driver that met a limit ended before the next one started (J2).
#[derive(Debug, Clone, Copy, PartialEq)]
enum End {
    /// The app was paused; a resume starts the next driver.
    Pause,
    /// Repeated `4001` closes stopped it (ADR-042); the user's Retry starts the next one.
    Retry,
    /// Closed with `4012`; the user's Reconnect starts the next one (ADR-040).
    Replaced,
}
const ENDS: [End; 3] = [End::Pause, End::Retry, End::Replaced];

const LIMIT: Duration = Duration::from_secs(60);

fn limited(request_id: Option<&str>) -> Result<ServerFrame, WsError> {
    Ok(ServerFrame::Error {
        request_id: request_id.map(|id| id.parse().unwrap()),
        payload: ErrorFrame::rate_limited("rate limit exceeded", LIMIT.as_millis() as u64),
    })
}

/// A driver on its own transport; every driver of one harness shares the account service.
struct Run {
    /// The server's end of each connection, in connection order.
    frames: Vec<Frames>,
    connected_at: Arc<std::sync::Mutex<Vec<Instant>>>,
    handle: SyncHandle,
    cancel: CancellationToken,
}

impl Run {
    fn start(
        h: &Harness,
        who: relay_core::SessionIdentity,
        connections: usize,
    ) -> (Self, mpsc::UnboundedReceiver<Sent>) {
        let (frames, incoming): (Vec<Frames>, VecDeque<_>) =
            (0..connections).map(|_| mpsc::channel(8)).unzip();
        let (sent, sends) = mpsc::unbounded_channel();
        let connected_at = Arc::default();
        let cancel = CancellationToken::new();
        let handle = SyncDriver::spawn(
            PacedTransport {
                connections: Mutex::new(incoming),
                sent,
                connects: Arc::default(),
                requests: Arc::default(),
                connected_at: Arc::clone(&connected_at),
            },
            ServerChat(h.messages.clone()),
            h.account.clone(),
            h.store.clone(),
            who,
            h.chat.outbound_signal(),
            cancel.clone(),
        );
        let run = Self {
            frames,
            connected_at,
            handle,
            cancel,
        };
        (run, sends)
    }

    async fn push(&self, connection: usize, frame: Result<ServerFrame, WsError>) {
        support::within("frame queue", self.frames[connection].send(frame))
            .await
            .unwrap();
    }

    async fn state(&mut self, expected: impl Fn(&SyncState) -> bool) {
        let reached = tokio::time::timeout(GUARD, self.handle.state.wait_for(expected)).await;
        reached.expect("sync state never reached").unwrap();
    }

    /// Cancels the driver like a pause does and waits until it has ended.
    async fn pause(mut self) {
        self.cancel.cancel();
        support::within("the cancelled driver to end", async {
            while !matches!(
                self.handle.changes.recv().await,
                Err(tokio::sync::broadcast::error::RecvError::Closed)
            ) {}
        })
        .await;
    }

    /// Lets the driver end as `end`. The server has already sent the limit on connection 0;
    /// the later connections, which only `Retry` needs, get `again` before their close.
    async fn end(mut self, end: End, again: Option<fn() -> Result<ServerFrame, WsError>>) {
        match end {
            End::Pause => {
                // The queue is empty, or closed with its socket: the driver took the limit.
                let _ = support::within("limit taken", self.frames[0].reserve_many(8)).await;
                self.pause().await;
            }
            End::Retry => {
                self.push(0, Err(WsError::Unauthorized)).await;
                for connection in 1..self.frames.len() {
                    if let Some(again) = again {
                        self.push(connection, again()).await;
                    }
                    self.push(connection, Err(WsError::Unauthorized)).await;
                }
                self.state(|s| *s == SyncState::ConnectionFailed).await;
            }
            End::Replaced => {
                self.push(0, Err(WsError::Replaced)).await;
                self.state(|s| *s == SyncState::Replaced).await;
            }
        }
    }
}

/// Signs another user in on the same engine.
async fn switch_user(h: &Harness) -> relay_core::SessionIdentity {
    let mut other = support::stored("other");
    other.user_id = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    support::within("sign in", h.account.restore(other))
        .await
        .unwrap();
    support::within("identity", h.account.whoami())
        .await
        .unwrap()
}

/// A driver whose first send was refused with [`LIMIT`], and the end of that limit.
async fn run_into_send_limit(h: &Harness) -> (Run, Instant) {
    let (run, mut sends) = Run::start(h, identity(), 4);
    run.push(0, caught_up()).await;
    let first = support::within("initial send", sends.recv()).await.unwrap();
    run.push(0, limited(Some(&first.request_id))).await;
    (run, Instant::now() + LIMIT)
}

/// The limit on sends is per user: the next driver connects, catches up and receives at
/// once, and sends nothing before the deadline (PRO-018).
#[tokio::test(start_paused = true)]
async fn send_limit_survives_a_restart_without_delaying_the_connection() {
    for end in ENDS {
        let h = harness().await;
        let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
        let (first, deadline) = run_into_send_limit(&h).await;
        first.end(end, None).await;

        let (mut next, mut sends) = Run::start(&h, identity(), 1);
        next.push(0, caught_up()).await;
        next.state(|s| *s == SyncState::Live).await;
        let received = MessageSummary {
            id: "00000000-0000-7000-9000-000000000001".parse().unwrap(),
            sequence_number: SequenceNumber(1),
            sender_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            sender_device_id: support::other_device(),
            client_message_id: "00000000-0000-7000-8000-000000000001".parse().unwrap(),
            content_type: "text/plain".into(),
            body: Some("from the peer".into()),
            created_at: "2026-12-22T00:00:00Z".into(),
            parked: false,
        };
        h.messages.lock().unwrap().push(received.clone());
        next.push(
            0,
            Ok(ServerFrame::Event(Event {
                event_seq: EventSeq(1),
                event_type: EventType::MessageNew,
                conversation_id: h.conversation,
                message_id: Some(received.id),
                sequence_number: Some(received.sequence_number),
                actor_id: None,
            })),
        )
        .await;
        support::within("received message", async {
            while next.handle.changes.recv().await.unwrap()
                != ChatChange::MessagesChanged(h.conversation)
            {}
        })
        .await;
        assert!(Instant::now() < deadline, "{end:?}: received too late");
        assert!(sends.try_recv().is_err(), "{end:?}: sent during the limit");

        let resent = tokio::time::timeout(GUARD, sends.recv()).await;
        assert_eq!(resent.unwrap().unwrap().message.client_message_id, only);
        assert!(Instant::now() >= deadline, "{end:?}: sent before the limit");
        assert_eq!(next.connected_at.lock().unwrap().len(), 1, "{end:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn send_limit_holds_for_its_user_only() {
    let h = harness().await;
    let only = h.chat.send(h.conversation, "only".into()).await.unwrap();
    let (first, deadline) = run_into_send_limit(&h).await;
    first.end(End::Pause, None).await;

    let other = switch_user(&h).await;
    let (run, mut sends) = Run::start(&h, other, 1);
    run.push(0, caught_up()).await;
    support::within("the other user's send", sends.recv())
        .await
        .unwrap();
    assert!(Instant::now() < deadline);
    run.pause().await;

    support::within("sign in again", h.account.restore(support::stored("saved")))
        .await
        .unwrap();
    let (run, mut sends) = Run::start(&h, identity(), 1);
    run.push(0, caught_up()).await;
    let resent = tokio::time::timeout(GUARD, sends.recv()).await;
    assert_eq!(resent.unwrap().unwrap().message.client_message_id, only);
    assert!(Instant::now() >= deadline, "the limit was forgotten");
}

/// The limit that asks for a later connection is per address: no driver of this engine
/// connects before the deadline, whoever is signed in (PRO-018).
#[tokio::test(start_paused = true)]
async fn connection_limit_survives_a_restart_and_a_user_switch() {
    for end in ENDS {
        for switch in [false, true] {
            let case = format!("{end:?}, other user: {switch}");
            let h = harness().await;
            let (first, sends) = Run::start(&h, identity(), 4);
            if end != End::Pause {
                // The close reason can only follow the limit while the driver drains a
                // socket whose hello failed.
                drop(sends);
            }
            first.push(0, limited(None)).await;
            first.end(end, Some(|| limited(None))).await;
            // The clock has not moved since the last limit arrived.
            let deadline = Instant::now() + LIMIT;

            let who = if switch {
                switch_user(&h).await
            } else {
                identity()
            };
            // A pause ends the wait at once and does not use the limit up.
            let (mut waiting, _sends) = Run::start(&h, who, 1);
            waiting.state(waits).await;
            let connected_at = waiting.connected_at.clone();
            waiting.pause().await;
            assert!(connected_at.lock().unwrap().is_empty(), "{case}");
            assert!(Instant::now() < deadline, "{case}");

            let (mut next, _sends) = Run::start(&h, who, 1);
            next.push(0, caught_up()).await;
            next.state(waits).await;
            next.state(|s| *s == SyncState::Live).await;
            let connected_at = next.connected_at.lock().unwrap().clone();
            assert_eq!(connected_at.len(), 1, "{case}");
            assert!(connected_at[0] >= deadline, "{case}: connected too early");
        }
    }
}

/// The state shown while a driver waits before its next connection.
fn waits(state: &SyncState) -> bool {
    matches!(state, SyncState::Offline { retry_in_ms } if *retry_in_ms > 0)
}
