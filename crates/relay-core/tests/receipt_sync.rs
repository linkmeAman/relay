//! Read intent, the receipt repair, equal reads and receipts across a reset
//! (ADR-053, ADR-029, ADR-056 §6).
#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

mod support;

use relay_core::chat::{
    ports::{SyncReceiver, SyncSender, SyncTransport},
    sync_driver::{ChatChange, SyncDriver, SyncHandle, SyncState},
};
use relay_core::{AccountService, ChatApi, ChatService, CoreError, StoreHandle, http::*};
use relay_domain::{ClientMessageId, ConversationId, EventSeq, SequenceNumber, UserId};
use relay_network::ws::{ServerFrame, WsError};
use relay_protocol::{
    AuthRefresh, ConversationRead, ErrorCode, ErrorFrame, Event, EventType, MessageSend, SyncAck,
    SyncCaughtUp, SyncHello, SyncResetRequired,
};
use relay_storage::{ConversationRow, RECEIPTS_APPLIED_KEY, ReportedCursors, Store};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

const KEY: [u8; 32] = [3; 32];

fn chat(n: u8) -> ConversationId {
    format!("00000000-0000-0000-0000-{n:012}").parse().unwrap()
}
fn read_request(id: ConversationId, seq: u64) -> String {
    format!("{}-0000-4000-8000-{seq:012x}", &id.to_string()[28..])
}
fn own() -> UserId {
    support::stored("").user_id
}
fn peer() -> UserId {
    "00000000-0000-0000-0000-000000000099".parse().unwrap()
}

/// `(last_read_sequence, peer_delivered_sequence, peer_read_sequence)` as reported.
type Report = (Option<u64>, Option<u64>, Option<u64>);
const ABSENT: Report = (None, None, None);
fn all(value: u64) -> Report {
    (Some(value), Some(value), Some(value))
}

fn summary(n: u8, last_sequence: u64, (read, delivered, peer_read): Report) -> ConversationSummary {
    ConversationSummary {
        id: chat(n),
        kind: ConversationKind::Direct,
        peer: ConversationPeer {
            user_id: peer(),
            handle: format!("peer{n}"),
            deleted: false,
        },
        last_sequence: SequenceNumber(last_sequence),
        last_read_sequence: read.map(SequenceNumber),
        peer_delivered_sequence: delivered.map(SequenceNumber),
        peer_read_sequence: peer_read.map(SequenceNumber),
        contact_state: None,
        created_at: "2026-12-09T00:00:00Z".into(),
    }
}

type ListResult = Result<ConversationListResponse, CoreError>;
fn page(conversations: Vec<ConversationSummary>, next: Option<&str>) -> ListResult {
    Ok(ConversationListResponse {
        conversations,
        next_cursor: next.map(Into::into),
    })
}

/// The peer's message at `n`, in whatever chat is asked for.
fn message(n: u64) -> MessageSummary {
    MessageSummary {
        id: format!("00000000-0000-7000-9000-{n:012}").parse().unwrap(),
        sequence_number: SequenceNumber(n),
        sender_id: peer(),
        sender_device_id: support::stored("").device_id,
        client_message_id: format!("00000000-0000-4000-9000-{n:012}").parse().unwrap(),
        content_type: "text/plain".into(),
        body: Some("hello".into()),
        created_at: "2026-12-09T00:01:00Z".into(),
        parked: false,
    }
}

#[derive(Default)]
struct Lists {
    /// The page cursor of every request, in order.
    requests: Vec<Option<String>>,
    answers: VecDeque<ListResult>,
    /// Holds the next request until released.
    gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    /// The same for the next history request.
    history_gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    contact_gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
    contact_answered: Option<oneshot::Sender<()>>,
    contact_requests: Vec<ConversationId>,
    contact_started: Option<mpsc::UnboundedSender<ConversationId>>,
    contact_answers: VecDeque<Result<ConversationSummary, CoreError>>,
    contact_error: Option<(ConversationId, CoreError)>,
    direct_answers: VecDeque<Result<ConversationSummary, CoreError>>,
    report_calls: usize,
}
/// Chat list with scripted answers; a request without one fails like a lost network.
#[derive(Clone, Default)]
struct Api(Arc<Mutex<Lists>>);
impl Api {
    fn answer(&self, answers: impl IntoIterator<Item = ListResult>) {
        self.0.lock().unwrap().answers.extend(answers);
    }
    /// The page cursors requested since the last call.
    fn requests(&self) -> Vec<Option<String>> {
        std::mem::take(&mut self.0.lock().unwrap().requests)
    }
    fn gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (started, started_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        self.0.lock().unwrap().gate = Some((started, release_rx));
        (started_rx, release)
    }
    fn contact_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (started, started_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        self.0.lock().unwrap().contact_gate = Some((started, release_rx));
        (started_rx, release)
    }
    fn history_gate(&self) -> (oneshot::Receiver<()>, oneshot::Sender<()>) {
        let (started, started_rx) = oneshot::channel();
        let (release, release_rx) = oneshot::channel();
        self.0.lock().unwrap().history_gate = Some((started, release_rx));
        (started_rx, release)
    }
}
impl relay_core::chat::contacts::ContactApi for Api {
    async fn set_blocked(&self, _: String, _: UserId, _: bool) -> Result<(), CoreError> {
        unreachable!()
    }
    async fn blocked_people(
        &self,
        _: String,
        _: Option<String>,
    ) -> Result<BlockedPeopleResponse, CoreError> {
        unreachable!()
    }
    async fn report_chat(
        &self,
        _: String,
        _: ConversationId,
        _: relay_core::taste::ReportReason,
    ) -> Result<ChatReportResponse, CoreError> {
        self.0.lock().unwrap().report_calls += 1;
        Err(CoreError::Network)
    }
}
impl ChatApi for Api {
    async fn open_direct(&self, _: String, _: String) -> Result<ConversationSummary, CoreError> {
        self.0.lock().unwrap().direct_answers.pop_front().unwrap()
    }
    async fn list_conversations(&self, _: String, cursor: Option<String>) -> ListResult {
        let (answer, gate) = {
            let mut lists = self.0.lock().unwrap();
            lists.requests.push(cursor);
            let answer = lists.answers.pop_front();
            (answer.unwrap_or(Err(CoreError::Network)), lists.gate.take())
        };
        if let Some((started, release)) = gate {
            let _ = started.send(());
            let _ = release.await;
        }
        answer
    }
    async fn conversation(
        &self,
        _: String,
        id: ConversationId,
    ) -> Result<ConversationSummary, CoreError> {
        let (answer, gate) = {
            let mut lists = self.0.lock().unwrap();
            lists.contact_requests.push(id);
            if let Some(started) = &lists.contact_started {
                let _ = started.send(id);
            }
            let answer = match lists.contact_error {
                Some((chat, error)) if chat == id => Err(error),
                _ => lists
                    .contact_answers
                    .pop_front()
                    .unwrap_or(Err(CoreError::Network)),
            };
            (answer, lists.contact_gate.take())
        };
        if let Some((started, release)) = gate {
            let _ = started.send(());
            let _ = release.await;
        }
        if let Some(answered) = self.0.lock().unwrap().contact_answered.take() {
            let _ = answered.send(());
        }
        answer
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        let gate = self.0.lock().unwrap().history_gate.take();
        if let Some((started, release)) = gate {
            let _ = started.send(());
            let _ = release.await;
        }
        let messages = query.before.map(|before| message(before.0 - 1));
        Ok(ConversationMessagesResponse {
            messages: messages.into_iter().collect(),
            next_before: None,
        })
    }
}

/// One frame the client sent.
#[derive(Debug, PartialEq, Eq)]
enum Sent {
    Hello(u64),
    Ack(u64),
    FailedAck(u64),
    Message(String),
    Read(ConversationId, u64),
    Refresh,
}

type Incoming = mpsc::Receiver<Result<ServerFrame, WsError>>;
struct Wire {
    connections: tokio::sync::Mutex<VecDeque<Incoming>>,
    sent: mpsc::UnboundedSender<Sent>,
    fail_ack: Arc<AtomicBool>,
}
struct WireSender(mpsc::UnboundedSender<Sent>, Arc<AtomicBool>);
struct WireReceiver(Incoming);
impl SyncTransport for Wire {
    type Sender = WireSender;
    type Receiver = WireReceiver;
    async fn connect(&self, _: String) -> Result<(WireSender, WireReceiver), WsError> {
        let next = self.connections.lock().await.pop_front();
        let incoming = next.ok_or(WsError::Transport)?;
        Ok((
            WireSender(self.sent.clone(), self.fail_ack.clone()),
            WireReceiver(incoming),
        ))
    }
}
impl SyncSender for WireSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        let request = message.client_message_id.to_string();
        self.0.send(Sent::Message(message.body)).unwrap();
        Ok(request)
    }
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        self.0.send(Sent::Hello(hello.cursor.0)).unwrap();
        Ok(())
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        if self.1.swap(false, Ordering::SeqCst) {
            self.0.send(Sent::FailedAck(ack.cursor.0)).unwrap();
            return Err(WsError::ConnectionClosed);
        }
        self.0.send(Sent::Ack(ack.cursor.0)).unwrap();
        Ok(())
    }
    async fn send_conversation_read(&self, read: ConversationRead) -> Result<String, WsError> {
        let (id, seq) = (read.conversation_id, read.last_read_sequence.0);
        self.0.send(Sent::Read(id, seq)).unwrap();
        Ok(read_request(id, seq))
    }
    async fn send_auth_refresh(&self, _: AuthRefresh) -> Result<(), WsError> {
        self.0.send(Sent::Refresh).unwrap();
        Ok(())
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}
impl SyncReceiver for WireReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        let frame = self.0.recv().await;
        frame.unwrap_or(Err(WsError::ConnectionClosed))
    }
    async fn close(self) {}
}

/// Chats at sequence 12 in a store that has passed event 5. Unless `repaired`, an older
/// build moved the event cursor there without storing receipts.
fn seed(path: &Path, chats: &[u8], repaired: bool) {
    let mut store = Store::open(path, &KEY).unwrap();
    for n in chats {
        store
            .upsert_conversation(&ConversationRow {
                peer_deleted: false,
                id: chat(*n),
                peer_user_id: peer(),
                peer_handle: format!("peer{n}"),
                last_sequence: SequenceNumber(12),
                // Lists the chats in the order of their numbers.
                last_activity: format!("2026-12-09T00:00:{:02}Z", 59 - n),
                created_at: None,
                reported: ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }
    store.apply_batch(&[], EventSeq(5), own()).unwrap();
    if !repaired {
        assert!(store.delete_setting(RECEIPTS_APPLIED_KEY).unwrap());
    }
}

/// The clock of a session whose access token is refreshed on time after 3,570 seconds.
struct EpochClock;
impl relay_domain::Clock for EpochClock {
    fn now(&self) -> relay_domain::Timestamp {
        relay_domain::Timestamp(std::time::UNIX_EPOCH)
    }
}
fn expires_in_an_hour(token: &str) -> RefreshResponse {
    RefreshResponse {
        access_token: format!("{token}-access"),
        refresh_token: format!("{token}-refresh"),
        access_expires_at: "1970-01-01T01:00:00Z".into(),
    }
}

/// One run of the app on the store at `path`, with up to two connections.
struct App {
    path: PathBuf,
    api: Api,
    account: support::Fake,
    session: Arc<AccountService<support::Fake>>,
    chat: ChatService<Api, support::Fake>,
    handle: SyncHandle,
    cancel: CancellationToken,
    incoming: Vec<mpsc::Sender<Result<ServerFrame, WsError>>>,
    connection: usize,
    sent: mpsc::UnboundedReceiver<Sent>,
    fail_ack: Arc<AtomicBool>,
}
impl App {
    async fn start(path: &Path, api: &Api) -> Self {
        let store = StoreHandle::open(path.into(), KEY).await.unwrap();
        let fake = support::Fake::default();
        fake.refresh_response(expires_in_an_hour("first"));
        let account = Arc::new(AccountService::with_clock(fake.clone(), EpochClock));
        account.restore(support::stored("saved")).await.unwrap();
        let chat = ChatService::new(api.clone(), account.clone(), own(), store.clone());
        let (first_tx, first) = mpsc::channel(16);
        let (second_tx, second) = mpsc::channel(16);
        let (sent_tx, sent) = mpsc::unbounded_channel();
        let fail_ack = Arc::new(AtomicBool::new(false));
        let cancel = CancellationToken::new();
        let session = support::stored("");
        let handle = SyncDriver::spawn(
            Wire {
                connections: tokio::sync::Mutex::new([first, second].into()),
                sent: sent_tx,
                fail_ack: fail_ack.clone(),
            },
            api.clone(),
            account.clone(),
            store,
            relay_core::SessionIdentity {
                user_id: session.user_id,
                device_id: session.device_id,
                session_id: session.session_id,
            },
            chat.outbound_signal(),
            cancel.clone(),
        );
        Self {
            path: path.into(),
            api: api.clone(),
            account: fake,
            session: account.clone(),
            chat,
            handle,
            cancel,
            incoming: vec![first_tx, second_tx],
            connection: 0,
            sent,
            fail_ack,
        }
    }
    fn store(&self) -> Store {
        Store::open(&self.path, &KEY).unwrap()
    }
    /// The local read cursor, then the confirmed read, peer delivery and peer read cursors.
    fn positions(&self, n: u8) -> (u64, u64, u64, u64) {
        let states = self.store().conversation_receipt_states().unwrap();
        let c = states.iter().find(|c| c.id == chat(n)).unwrap();
        (
            c.last_read_sequence.0,
            c.cursors.synced_read_sequence.0,
            c.cursors.peer_delivered_sequence.0,
            c.cursors.peer_read_sequence.0,
        )
    }
    /// When the chat was created, as far as this device knows.
    fn started(&self, n: u8) -> Option<String> {
        let chats = self.store().conversations().unwrap();
        let row = chats.into_iter().find(|c| c.id == chat(n)).unwrap();
        row.created_at
    }
    fn needs_repair(&self) -> bool {
        self.store().receipts_need_repair().unwrap()
    }
    async fn next_sent(&mut self) -> Sent {
        let sent = support::within("a frame from the client", self.sent.recv()).await;
        sent.expect("the driver stopped")
    }
    async fn expect_sent(&mut self, expected: impl IntoIterator<Item = Sent>) {
        for frame in expected {
            assert_eq!(self.next_sent().await, frame);
        }
    }
    async fn frame(&self, frame: ServerFrame) {
        let incoming = &self.incoming[self.connection];
        incoming.send(Ok(frame)).await.unwrap();
    }
    async fn caught_up(&self, head: u64) {
        self.frame(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp {
                head: EventSeq(head),
            },
        })
        .await;
    }
    async fn event(&self, seq: u64, event_type: EventType, n: u8, position: u64, actor: UserId) {
        self.frame(ServerFrame::Event(Event {
            event_seq: EventSeq(seq),
            event_type,
            conversation_id: chat(n),
            message_id: None,
            sequence_number: Some(SequenceNumber(position)),
            actor_id: Some(actor),
        }))
        .await;
    }
    /// Sends an event without an effect and waits for its ack. Everything the client does
    /// on its own before that has then happened, so what is absent stays absent.
    async fn settle(&mut self, seq: u64) {
        self.event(seq, EventType::Unknown, 1, 0, peer()).await;
        self.expect_sent([Sent::Ack(seq)]).await;
    }
    /// Reads up to `position` in the app.
    async fn read(&self, n: u8, position: u64) {
        let position = SequenceNumber(position);
        self.chat.mark_read(chat(n), position).await.unwrap();
    }
    async fn read_error(&self, n: u8, position: u64, payload: ErrorFrame) {
        self.frame(ServerFrame::Error {
            request_id: Some(read_request(chat(n), position).parse().unwrap()),
            payload,
        })
        .await;
    }
    /// The first queued message.
    fn queued(&self) -> ClientMessageId {
        let queued = self.store().list_in_creation_order().unwrap();
        queued[0].client_message_id
    }
    /// The server asks the client to replace its state by a snapshot at `head`.
    async fn reset(&self, head: u64) {
        self.frame(ServerFrame::SyncResetRequired {
            request_id: None,
            payload: SyncResetRequired {
                head: Some(EventSeq(head)),
            },
        })
        .await;
    }
    async fn reconnect(&mut self) {
        let incoming = &self.incoming[self.connection];
        incoming.send(Err(WsError::ConnectionClosed)).await.unwrap();
        self.connection += 1;
    }
    async fn state(&mut self, expected: SyncState) {
        support::within("the sync state", async {
            while *self.handle.state.borrow_and_update() != expected {
                self.handle.state.changed().await.unwrap();
            }
        })
        .await;
    }
    /// Ends this run and waits until the driver is gone.
    async fn stop(mut self) {
        self.cancel.cancel();
        support::within("the driver to stop", async {
            while self.handle.state.changed().await.is_ok() {}
        })
        .await;
    }
}

fn cursors(requests: &[Option<&str>]) -> Vec<Option<String>> {
    requests.iter().map(|c| c.map(Into::into)).collect()
}

// Receipts of an open chat.

/// A chat service without a sync driver, so that every change comes from the service.
async fn service(path: &Path, api: &Api) -> ChatService<Api, support::Fake> {
    let store = StoreHandle::open(path.into(), KEY).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    ChatService::new(api.clone(), account, own(), store)
}

#[tokio::test]
async fn a_list_refresh_announces_exactly_the_chats_whose_peer_cursors_moved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2, 3, 4], true);
    let api = Api::default();
    let service = service(&path, &api).await;
    let mut changes = service.subscribe_changes();
    let list = || {
        page(
            vec![
                summary(1, 12, (None, Some(9), None)),
                // Only this user's own read moved, which no tick shows.
                summary(2, 12, (Some(5), Some(0), Some(0))),
                summary(3, 12, (None, None, Some(4))),
                summary(4, 12, ABSENT),
                // New here, so without messages that could show a tick.
                summary(5, 12, all(7)),
            ],
            None,
        )
    };
    api.answer([list(), list()]);
    service.refresh_conversations().await.unwrap();
    for expected in [
        ChatChange::MessagesChanged(chat(1)),
        ChatChange::MessagesChanged(chat(3)),
        ChatChange::ConversationsChanged,
    ] {
        assert_eq!(changes.try_recv().unwrap(), expected);
    }
    assert!(changes.try_recv().is_err());

    // The same list again changes no cursor.
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert!(changes.try_recv().is_err());
}

/// A page that was stored is announced even when the refresh fails after it: the next one
/// finds those cursors stored and has nothing to announce.
#[tokio::test]
async fn a_refresh_that_fails_later_still_announces_the_moved_peer_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let service = service(&path, &api).await;
    let mut changes = service.subscribe_changes();
    api.answer([page(vec![summary(1, 12, all(9))], Some("p2"))]);
    assert_eq!(
        service.refresh_conversations().await,
        Err(CoreError::Network)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(chat(1))
    );
}

#[tokio::test]
async fn a_page_comes_with_the_receipt_cursors_of_its_own_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let api = Api::default();
    let service = service(&path, &api).await;
    api.answer([page(
        vec![
            summary(1, 12, (None, Some(9), Some(8))),
            summary(2, 12, (None, Some(4), Some(3))),
        ],
        None,
    )]);
    service.refresh_conversations().await.unwrap();
    for (n, expected) in [(1, (9, 8)), (2, (4, 3))] {
        let (_, cursors) = service
            .messages_with_receipts(chat(n), None, 1)
            .await
            .unwrap();
        let cursors = cursors.unwrap();
        assert_eq!(
            (
                cursors.peer_delivered_sequence.0,
                cursors.peer_read_sequence.0
            ),
            expected,
            "chat {n}"
        );
    }
}

/// The timeline subscribes, then reads its page. A receipt applied during that read is
/// announced, so the timeline reads again, and that page has it.
#[tokio::test(start_paused = true)]
async fn a_receipt_during_a_page_read_is_announced_and_in_the_reloaded_page() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    let mut changes = app.handle.changes.resubscribe();
    let load = || {
        app.chat
            .messages_with_receipts(chat(1), Some(SequenceNumber(2)), 1)
    };
    let (started, release) = api.history_gate();
    let (loaded, ()) = tokio::join!(support::within("the page", load()), async {
        support::within("the history request", started)
            .await
            .unwrap();
        app.event(6, EventType::MessageRead, 1, 1, peer()).await;
        let change = support::within("the change", changes.recv()).await;
        assert_eq!(change.unwrap(), ChatChange::MessagesChanged(chat(1)));
        release.send(()).unwrap();
    });
    let reloaded = support::within("the reload", load()).await.unwrap();
    // The first page read its cursors only after the backfill, together with its rows.
    for (rows, cursors) in [loaded.unwrap(), reloaded] {
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].sequence_number, SequenceNumber(1));
        assert_eq!(cursors.unwrap().peer_read_sequence, SequenceNumber(1));
    }
    app.stop().await;
}

// Repair.

#[tokio::test(start_paused = true)]
async fn repair_reads_every_page_once_and_no_later_connection_repeats_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], false);
    let api = Api::default();
    let mut first = summary(1, 12, (Some(7), Some(9), Some(8)));
    first.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    });
    api.answer([
        page(vec![first], Some("p2")),
        page(vec![summary(1, 12, ABSENT), summary(2, 12, all(3))], None),
    ]);
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    assert!(api.requests().is_empty(), "messages first, then the repair");
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    for expected in [
        ChatChange::MessagesChanged(chat(1)),
        ChatChange::MessagesChanged(chat(2)),
        ChatChange::ConversationsChanged,
    ] {
        let change = support::within("a change", app.handle.changes.recv()).await;
        assert_eq!(change.unwrap(), expected);
    }
    assert_eq!(api.requests(), cursors(&[None, Some("p2")]));
    // Catches duplicate repair pages discarding a state or receipt fields on the first page.
    assert_eq!(
        app.store()
            .conversations()
            .unwrap()
            .into_iter()
            .find(|c| c.id == chat(1))
            .unwrap()
            .contact_state,
        Some(relay_storage::ContactState {
            blocked_by_me: true,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        })
    );
    assert_eq!(app.positions(1), (7, 7, 9, 8));
    assert_eq!(app.positions(2), (3, 3, 3, 3));
    assert!(!app.needs_repair());

    app.reconnect().await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.settle(6).await;
    assert!(api.requests().is_empty());
}

#[tokio::test(start_paused = true)]
async fn incomplete_repair_writes_nothing_and_the_next_connection_repairs() {
    let first = || summary(1, 12, all(9));
    // Every attempt that must not count, with the pages it may request.
    let attempts = [
        (
            "a page fails",
            vec![page(vec![first()], Some("p2")), Err(CoreError::Network)],
            vec![None, Some("p2")],
        ),
        (
            "a page cursor repeats",
            vec![
                page(vec![first()], Some("p2")),
                page(vec![summary(2, 12, all(9))], Some("p2")),
            ],
            vec![None, Some("p2")],
        ),
        (
            "a page brings no new chat",
            vec![
                page(vec![first()], Some("p2")),
                page(vec![first()], Some("p3")),
            ],
            vec![None, Some("p2")],
        ),
        (
            "the server omits a cursor",
            vec![page(
                vec![first(), summary(2, 12, (Some(9), None, Some(9)))],
                None,
            )],
            vec![None],
        ),
    ];
    for (case, answers, requests) in attempts {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1, 2], false);
        let api = Api::default();
        api.answer(answers);
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        // One attempt without a new token, and it does not disturb the connection.
        app.settle(6).await;
        app.settle(7).await;
        assert_eq!(api.requests(), cursors(&requests), "{case}");
        assert_eq!(app.positions(1), (0, 0, 0, 0), "{case}");
        assert_eq!(app.positions(2), (0, 0, 0, 0), "{case}");
        assert!(app.needs_repair(), "{case}");

        api.answer([page(vec![first(), summary(2, 12, all(4))], None)]);
        app.reconnect().await;
        app.expect_sent([Sent::Hello(7)]).await;
        app.caught_up(7).await;
        app.expect_sent([Sent::Ack(7)]).await;
        app.settle(8).await;
        assert_eq!(app.positions(1), (9, 9, 9, 9), "{case}");
        assert_eq!(app.positions(2), (4, 4, 4, 4), "{case}");
        assert!(!app.needs_repair(), "{case}");
        app.stop().await;
    }
}

#[tokio::test]
async fn older_page_never_moves_a_position_from_an_event_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    // Read by the server before the events 6 to 8 below.
    api.answer([page(vec![summary(1, 12, all(4))], None)]);
    let (started, release) = api.gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.event(6, EventType::MessageRead, 1, 8, own()).await;
    app.event(7, EventType::MessageDelivered, 1, 10, peer())
        .await;
    app.caught_up(7).await;
    app.expect_sent([Sent::Ack(7)]).await;
    support::within("the repair", started).await.unwrap();
    // This one arrives while the page is on its way.
    app.event(8, EventType::MessageRead, 1, 9, peer()).await;
    release.send(()).unwrap();
    app.expect_sent([Sent::Ack(8)]).await;
    // The event can be first, so wait until the page is stored too.
    app.settle(9).await;
    assert_eq!(app.positions(1), (8, 8, 10, 9));
    assert!(!app.needs_repair());
    app.stop().await;
}

#[tokio::test]
async fn repair_of_an_ended_session_writes_nothing() {
    for sign_out in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], false);
        let api = Api::default();
        api.answer([page(vec![summary(1, 12, all(9))], None)]);
        let (started, release) = api.gate();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        support::within("the repair", started).await.unwrap();
        if sign_out {
            // The request holds no session lock, so this does not wait for it.
            support::within("the sign-out", app.session.logout())
                .await
                .unwrap();
        } else {
            app.cancel.cancel();
        }
        let _ = release.send(());
        support::within("the driver to stop", async {
            while app.handle.state.changed().await.is_ok() {}
        })
        .await;
        assert_eq!(app.positions(1), (0, 0, 0, 0), "sign-out: {sign_out}");
        assert!(app.needs_repair(), "sign-out: {sign_out}");
    }
}

/// The older build can run once more after a repair, on the same store.
#[tokio::test(start_paused = true)]
async fn repair_runs_again_after_an_older_build_moved_the_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    let mut cursor = 5;
    for position in [4, 9] {
        api.answer([page(vec![summary(1, 12, all(position))], None)]);
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(cursor)]).await;
        app.caught_up(cursor).await;
        app.expect_sent([Sent::Ack(cursor)]).await;
        app.settle(cursor + 1).await;
        app.settle(cursor + 2).await;
        assert_eq!(api.requests(), cursors(&[None]), "{position}");
        assert_eq!(app.positions(1), (position, position, position, position));
        assert!(!app.needs_repair());
        app.stop().await;

        // It moves the event cursor and leaves the unknown setting alone.
        let mut store = Store::open(&path, &KEY).unwrap();
        let applied = store.setting(RECEIPTS_APPLIED_KEY).unwrap().unwrap();
        cursor += 10;
        store.apply_batch(&[], EventSeq(cursor), own()).unwrap();
        store.put_setting(RECEIPTS_APPLIED_KEY, &applied).unwrap();
    }
}

// The list request runs beside the connection.

/// Frames, queued messages and the answer deadline do not wait for the list.
#[tokio::test(start_paused = true)]
async fn pending_list_request_does_not_stop_the_connection() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    api.answer([page(vec![summary(1, 12, all(9))], None)]);
    let (started, release) = api.gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    support::within("the repair", started).await.unwrap();

    // A message needs a request of its own, with the same session.
    app.frame(ServerFrame::Event(Event {
        event_seq: EventSeq(6),
        event_type: EventType::MessageNew,
        conversation_id: chat(1),
        message_id: Some(message(13).id),
        sequence_number: Some(SequenceNumber(13)),
        actor_id: None,
    }))
    .await;
    app.expect_sent([Sent::Ack(6)]).await;
    app.read(1, 13).await;
    app.expect_sent([Sent::Read(chat(1), 13)]).await;
    app.chat.send(chat(1), "hi".into()).await.unwrap();
    app.expect_sent([Sent::Message("hi".into())]).await;
    let request = app.queued().to_string().parse().unwrap();
    app.frame(ServerFrame::Error {
        request_id: Some(request),
        payload: ErrorFrame::rate_limited("rate limit exceeded", 20),
    })
    .await;
    app.expect_sent([Sent::Message("hi".into())]).await;
    // Never a second request beside the first, although a read waits for its summary.
    assert_eq!(api.requests(), cursors(&[None]));

    // No answer to the paced send: the driver gives the connection up after 45 seconds.
    app.connection += 1;
    tokio::time::sleep(std::time::Duration::from_secs(46)).await;
    app.expect_sent([Sent::Hello(6)]).await;
    assert!(release.send(()).is_err(), "the request ended with it");
    assert_eq!(app.positions(1), (13, 0, 0, 0), "nothing was applied");
    assert!(app.needs_repair());
    app.stop().await;
}

#[tokio::test]
async fn driver_stops_while_a_list_request_is_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    let (started, release) = api.gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    support::within("the repair", started).await.unwrap();
    app.stop().await;
    assert!(release.send(()).is_err(), "the request ended with it");
}

/// Pages from before a reset are older than the snapshot, which may be lower.
#[tokio::test]
async fn reset_drops_the_pending_list_request() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    api.answer([
        page(vec![summary(1, 12, all(9))], None),
        page(vec![summary(1, 12, all(4))], None),
    ]);
    let (started, release) = api.gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    support::within("the repair", started).await.unwrap();
    app.reset(20).await;
    app.expect_sent([Sent::Hello(20)]).await;
    assert!(release.send(()).is_err(), "the request ended with it");
    app.caught_up(20).await;
    app.expect_sent([Sent::Ack(20)]).await;
    app.settle(21).await;
    assert_eq!(app.positions(1), (4, 4, 4, 4));
    // The snapshot has repaired the store, so nothing is loaded again.
    assert_eq!(api.requests(), cursors(&[None, None]));
    assert!(!app.needs_repair());
    app.stop().await;
}

/// A rejected token on the list ends the attempt, not the session, and it does not spend
/// the single-use refresh token.
#[tokio::test(start_paused = true)]
async fn rejected_token_on_the_list_leaves_the_connection_and_the_session_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], false);
    let api = Api::default();
    let rejected = || Err(CoreError::Api(HttpErrorCode::Unauthorized));
    let pages = || {
        [
            page(vec![summary(1, 12, all(9))], Some("p2")),
            page(vec![summary(2, 12, all(9))], None),
        ]
    };
    let [first, _] = pages();
    // The repair fails on its second page, then the confirmation of a read.
    api.answer([first, rejected(), rejected()]);
    let mut app = App::start(&path, &api).await;
    let refreshes = app.account.presented();
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.settle(6).await;
    app.read(1, 7).await;
    app.expect_sent([Sent::Read(chat(1), 7)]).await;
    app.settle(7).await;
    app.settle(8).await;
    assert_eq!(api.requests(), cursors(&[None, Some("p2"), None]));
    assert_eq!(*app.handle.state.borrow(), SyncState::Live);
    assert_eq!(app.account.presented(), refreshes);
    assert_eq!(app.positions(1), (7, 0, 0, 0));
    assert!(app.needs_repair());

    api.answer(pages());
    app.reconnect().await;
    app.expect_sent([Sent::Hello(8)]).await;
    app.caught_up(8).await;
    app.expect_sent([Sent::Ack(8), Sent::Read(chat(1), 7)])
        .await;
    app.settle(9).await;
    app.settle(10).await;
    assert_eq!(app.positions(1), (9, 9, 9, 9));
    assert!(!app.needs_repair());
    assert_eq!(app.account.presented(), refreshes);
    app.stop().await;
}

/// A failed repair does not wait for the end of a healthy connection. Each new token, from
/// the timer or from another task, allows one more attempt.
#[tokio::test(start_paused = true)]
async fn failed_repair_runs_again_on_the_same_connection_after_a_token_refresh() {
    for (timer, error) in [
        (true, CoreError::Api(HttpErrorCode::Unauthorized)),
        (false, CoreError::Network),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], false);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        // The first attempt belongs to the connection, and it has no answer.
        app.settle(6).await;
        app.settle(7).await;
        assert_eq!(api.requests().len(), 1);
        let mut seq = 7;
        for (answer, attempts) in [
            (Some(Err(error)), 1),
            (Some(Err(error)), 1),
            (Some(page(vec![summary(1, 12, all(9))], None)), 1),
            // The repair is done.
            (None, 0),
        ] {
            // Time alone brings no second attempt.
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
            app.settle(seq + 1).await;
            assert!(api.requests().is_empty(), "timer: {timer}");

            api.answer(answer);
            if timer {
                tokio::time::sleep(std::time::Duration::from_secs(3_570)).await;
            } else {
                let expired = CoreError::Api(HttpErrorCode::Unauthorized);
                app.account.device_errors([expired]);
                app.session.list_devices().await.unwrap();
            }
            app.expect_sent([Sent::Refresh]).await;
            app.settle(seq + 2).await;
            app.settle(seq + 3).await;
            seq += 3;
            assert_eq!(api.requests().len(), attempts, "timer: {timer}");
        }
        assert_eq!(app.positions(1), (9, 9, 9, 9), "timer: {timer}");
        assert!(!app.needs_repair(), "timer: {timer}");
        assert_eq!(app.connection, 0);
        app.stop().await;
    }
}

// Read intent.

#[tokio::test]
async fn read_on_a_live_connection_is_sent_at_once_and_only_when_it_advances() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.read(1, 7).await;
    app.expect_sent([Sent::Read(chat(1), 7)]).await;
    app.read(1, 7).await;
    app.read(1, 3).await;
    app.settle(6).await;
    app.read(1, 20).await;
    // Limited to the last message of the chat.
    app.expect_sent([Sent::Read(chat(1), 12)]).await;
    app.stop().await;
}

/// ADR-053 §3: only the server confirms a read. Until then it survives a lost connection
/// and a restart, and it waits for the catch-up and behind queued messages.
#[tokio::test(start_paused = true)]
async fn unconfirmed_read_is_sent_again_after_reconnect_and_restart_until_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    // Before the catch-up nothing but the hello may leave.
    app.chat.send(chat(1), "hi".into()).await.unwrap();
    app.read(2, 9).await;
    app.caught_up(5).await;
    app.expect_sent([
        Sent::Ack(5),
        Sent::Message("hi".into()),
        Sent::Read(chat(2), 9),
    ])
    .await;
    assert_eq!(app.positions(2), (9, 0, 0, 0), "a sent frame is no answer");

    app.reconnect().await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([
        Sent::Ack(5),
        Sent::Message("hi".into()),
        Sent::Read(chat(2), 9),
    ])
    .await;
    app.stop().await;

    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([
        Sent::Ack(5),
        Sent::Message("hi".into()),
        Sent::Read(chat(2), 9),
    ])
    .await;
    app.event(6, EventType::MessageRead, 2, 9, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    assert_eq!(app.positions(2), (9, 9, 0, 0));

    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6), Sent::Message("hi".into())])
        .await;
    app.settle(7).await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn permanently_rejected_read_ends_across_reconnect_and_restart() {
    for code in [
        ErrorCode::Forbidden,
        ErrorCode::InvalidFrame,
        ErrorCode::IdempotencyConflict,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        app.read(1, 7).await;
        app.expect_sent([Sent::Read(chat(1), 7)]).await;
        app.read_error(1, 7, ErrorFrame::new(code, "rejected"))
            .await;
        app.settle(6).await;
        assert!(app.store().unconfirmed_reads().unwrap().is_empty());
        assert_eq!(app.positions(1), (7, 0, 0, 0));

        app.reconnect().await;
        app.expect_sent([Sent::Hello(6)]).await;
        app.caught_up(6).await;
        app.expect_sent([Sent::Ack(6)]).await;
        app.settle(7).await;
        app.stop().await;

        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(7)]).await;
        app.caught_up(7).await;
        app.expect_sent([Sent::Ack(7)]).await;
        app.settle(8).await;
        app.read(1, 9).await;
        app.expect_sent([Sent::Read(chat(1), 9)]).await;
        app.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn read_rejected_during_send_failure_drain_stays_ended() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.read(1, 7).await;
    app.expect_sent([Sent::Read(chat(1), 7)]).await;

    app.fail_ack.store(true, Ordering::SeqCst);
    app.event(6, EventType::Unknown, 1, 0, peer()).await;
    app.expect_sent([Sent::FailedAck(6)]).await;
    app.read_error(1, 7, ErrorFrame::new(ErrorCode::Forbidden, "rejected"))
        .await;
    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    app.settle(7).await;
    assert!(app.store().unconfirmed_reads().unwrap().is_empty());
    app.stop().await;

    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(7)]).await;
    app.caught_up(7).await;
    app.expect_sent([Sent::Ack(7)]).await;
    app.settle(8).await;
    app.read(1, 9).await;
    app.expect_sent([Sent::Read(chat(1), 9)]).await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn late_rejection_keeps_the_newer_sent_and_stored_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.read(1, 7).await;
    app.expect_sent([Sent::Read(chat(1), 7)]).await;
    app.read(1, 9).await;
    app.expect_sent([Sent::Read(chat(1), 9)]).await;
    app.read_error(1, 7, ErrorFrame::new(ErrorCode::Forbidden, "late"))
        .await;
    app.settle(6).await;
    assert_eq!(
        app.store().unconfirmed_reads().unwrap(),
        vec![(chat(1), SequenceNumber(9))]
    );
    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6), Sent::Read(chat(1), 9)])
        .await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn rejection_keeps_a_newer_read_only_in_storage() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.read(1, 7).await;
    app.expect_sent([Sent::Read(chat(1), 7)]).await;
    app.store().record_read(chat(1), SequenceNumber(9)).unwrap();
    app.read_error(1, 7, ErrorFrame::new(ErrorCode::Forbidden, "rejected"))
        .await;
    app.settle(6).await;
    assert_eq!(
        app.store().unconfirmed_reads().unwrap(),
        vec![(chat(1), SequenceNumber(9))]
    );
    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6), Sent::Read(chat(1), 9)])
        .await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn nonterminal_read_errors_keep_the_stored_intent() {
    for code in [
        ErrorCode::RateLimited,
        ErrorCode::Unavailable,
        ErrorCode::Unauthorized,
        ErrorCode::UnsupportedVersion,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        app.read(1, 7).await;
        app.expect_sent([Sent::Read(chat(1), 7)]).await;
        let error = if code == ErrorCode::RateLimited {
            ErrorFrame::rate_limited("limited", 1000)
        } else {
            ErrorFrame::new(code, "error")
        };
        app.read_error(1, 7, error).await;
        if code != ErrorCode::Unavailable {
            app.reconnect().await;
        } else {
            app.connection += 1;
        }
        app.expect_sent([Sent::Hello(5)]).await;
        assert_eq!(
            app.store().unconfirmed_reads().unwrap(),
            vec![(chat(1), SequenceNumber(7))]
        );
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5), Sent::Read(chat(1), 7)])
            .await;
        app.stop().await;
    }
}

// Equal reads and old servers.

/// The server does not answer a read at or below its own position, so one summary does.
#[tokio::test(start_paused = true)]
async fn equal_read_is_confirmed_by_one_summary() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let api = Api::default();
    // The other chat and the further pages are not needed.
    api.answer([page(
        vec![
            summary(1, 12, (Some(9), None, None)),
            summary(2, 12, all(5)),
        ],
        Some("p2"),
    )]);
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.read(1, 9).await;
    app.expect_sent([Sent::Read(chat(1), 9)]).await;
    app.settle(6).await;
    assert_eq!(api.requests(), cursors(&[None]));
    assert_eq!(app.positions(1), (9, 9, 0, 0));
    assert_eq!(app.positions(2), (0, 0, 0, 0));
    assert_eq!(app.store().cursor().unwrap(), EventSeq(6));

    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    app.settle(7).await;
    assert!(api.requests().is_empty());
    app.stop().await;
}

/// The user read further on another device: the summary marks the chat read here too.
#[tokio::test(start_paused = true)]
async fn summary_with_a_higher_own_read_marks_the_chat_read_here() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.frame(ServerFrame::Event(Event {
        event_seq: EventSeq(6),
        event_type: EventType::MessageNew,
        conversation_id: chat(1),
        message_id: Some(message(13).id),
        sequence_number: Some(SequenceNumber(13)),
        actor_id: None,
    }))
    .await;
    app.expect_sent([Sent::Ack(6)]).await;
    let unread = async |app: &App| {
        let row = app.chat.overview(chat(1)).await.unwrap().unwrap();
        (row.last_read_sequence.0, row.unread_count)
    };
    api.answer([page(vec![summary(1, 13, all(13))], None)]);
    let (started, release) = api.gate();
    app.read(1, 5).await;
    app.expect_sent([Sent::Read(chat(1), 5)]).await;
    support::within("the summary", started).await.unwrap();
    assert_eq!(unread(&app).await, (5, 1));
    while app.handle.changes.try_recv().is_ok() {}
    release.send(()).unwrap();
    for expected in [
        ChatChange::MessagesChanged(chat(1)),
        ChatChange::ConversationsChanged,
    ] {
        let change = support::within("a change", app.handle.changes.recv()).await;
        assert_eq!(change.unwrap(), expected);
    }
    assert_eq!(unread(&app).await, (13, 0));
    app.stop().await;
}

/// An old server ignores the frame and omits the cursors. The client then asks once per
/// connection and chat, keeps the read, and tries again on the next connection.
#[tokio::test(start_paused = true)]
async fn unanswered_read_asks_once_per_connection_and_chat_and_stays() {
    for fails in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1, 2], true);
        let api = Api::default();
        let answers = || {
            (0..3).map(move |_| {
                if fails {
                    Err(CoreError::Network)
                } else {
                    page(vec![summary(1, 12, ABSENT), summary(2, 12, ABSENT)], None)
                }
            })
        };
        api.answer(answers());
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        app.read(1, 7).await;
        app.expect_sent([Sent::Read(chat(1), 7)]).await;
        app.settle(6).await;
        assert_eq!(api.requests().len(), 1, "fails: {fails}");
        app.read(1, 9).await;
        app.expect_sent([Sent::Read(chat(1), 9)]).await;
        app.settle(7).await;
        app.settle(8).await;
        assert!(api.requests().is_empty(), "fails: {fails}");
        app.read(2, 4).await;
        app.expect_sent([Sent::Read(chat(2), 4)]).await;
        app.settle(9).await;
        assert_eq!(api.requests().len(), 1, "another chat, fails: {fails}");
        assert_eq!(app.positions(1), (9, 0, 0, 0), "fails: {fails}");
        assert_eq!(app.positions(2), (4, 0, 0, 0), "fails: {fails}");

        app.reconnect().await;
        app.expect_sent([Sent::Hello(9)]).await;
        app.caught_up(9).await;
        app.expect_sent([Sent::Ack(9), Sent::Read(chat(1), 9), Sent::Read(chat(2), 4)])
            .await;
        app.settle(10).await;
        app.settle(11).await;
        assert_eq!(api.requests().len(), 1, "both chats, fails: {fails}");
        app.stop().await;
    }
}

// Reset.

/// CE-033, ADR-053 §2: after a reset the committed snapshot counts, not what the client
/// knew before. A read the server lost is reported again, an omitted cursor keeps the
/// confirmed value, and a chat that is new here sends no receipt (ADR-056 §6).
#[tokio::test]
async fn reset_rebuilds_receipts_from_the_snapshot_and_keeps_reads_and_sends() {
    for (report, expected) in [
        ((Some(4), Some(6), Some(5)), (9, 4, 6, 5)),
        (ABSENT, (9, 9, 9, 9)),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.read(1, 9).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.event(6, EventType::MessageRead, 1, 9, own()).await;
        app.event(7, EventType::MessageRead, 1, 9, peer()).await;
        app.event(8, EventType::MessageDelivered, 1, 9, peer())
            .await;
        app.caught_up(8).await;
        app.expect_sent([Sent::Ack(8)]).await;
        assert_eq!(app.positions(1), (9, 9, 9, 9));

        api.answer([page(
            vec![summary(1, 12, report), summary(3, 8, all(2))],
            None,
        )]);
        let (started, release) = api.gate();
        app.reset(3).await;
        support::within("the snapshot", started).await.unwrap();
        app.chat.send(chat(1), "hi".into()).await.unwrap();
        release.send(()).unwrap();
        app.expect_sent([Sent::Hello(3)]).await;
        assert_eq!(app.positions(1), expected, "{report:?}");
        // Read here, so nothing counts as unread, but the server knows better.
        assert_eq!(app.positions(3), (8, 2, 2, 2));
        app.caught_up(3).await;
        app.expect_sent([Sent::Ack(3), Sent::Message("hi".into())])
            .await;
        if report != ABSENT {
            app.expect_sent([Sent::Read(chat(1), 9)]).await;
        }
        app.settle(4).await;
        app.stop().await;
    }
}

/// A reset brings a chat as read that nobody opened here (ADR-032 §1). Opening it is the
/// read, although the local position is there already and no message is new. A read of a
/// chat that disappears ends with it.
#[tokio::test]
async fn opening_a_chat_from_a_reset_sends_its_first_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    let mut head = 20;
    app.expect_sent([Sent::Hello(5)]).await;
    for opened in [true, false] {
        // Chat 3 is there, then gone.
        let chats = [
            vec![summary(1, 12, all(12)), summary(3, 8, all(2))],
            vec![summary(1, 12, all(12))],
        ];
        for chats in chats {
            let listed = chats.len() == 2;
            api.answer([page(chats, None)]);
            app.reset(head).await;
            app.expect_sent([Sent::Hello(head)]).await;
            app.caught_up(head).await;
            app.expect_sent([Sent::Ack(head)]).await;
            if listed {
                assert_eq!(app.positions(3), (8, 2, 2, 2));
                // The second time the chat is new again, and nobody has opened it.
                app.settle(head + 1).await;
                if opened {
                    app.read(3, 8).await;
                    app.expect_sent([Sent::Read(chat(3), 8)]).await;
                    app.read(3, 8).await;
                    app.settle(head + 2).await;
                }
            }
            head += 10;
        }
    }
    app.stop().await;
}

/// The creation time that [`summary`] reports.
const START: &str = "2026-12-09T00:00:00Z";

/// A list load of the sync driver that brings nothing but creation times tells the chat
/// list once, and no chat that its messages changed.
#[tokio::test(start_paused = true)]
async fn a_list_load_that_only_brings_a_start_is_announced_once() {
    // The repair loads every chat, the question about a read only that one.
    for repaired in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1, 2], repaired);
        let api = Api::default();
        let list = || page(vec![summary(1, 12, all(0)), summary(2, 12, all(0))], None);
        api.answer([list(), list()]);
        let mut app = App::start(&path, &api).await;
        assert_eq!(app.started(1), None);
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        if repaired {
            app.read(1, 9).await;
            app.expect_sent([Sent::Read(chat(1), 9)]).await;
        }
        let change = support::within("a change", app.handle.changes.recv()).await;
        assert_eq!(change.unwrap(), ChatChange::ConversationsChanged);
        assert_eq!(app.started(1).as_deref(), Some(START));
        assert_eq!(app.started(2).as_deref(), (!repaired).then_some(START));
        assert!(app.handle.changes.try_recv().is_err());
        assert_eq!(api.requests(), cursors(&[None]));
        if repaired {
            // The same list again has nothing to tell: only the two events are announced.
            app.reconnect().await;
            app.expect_sent([Sent::Hello(5)]).await;
            app.caught_up(5).await;
            app.expect_sent([Sent::Ack(5), Sent::Read(chat(1), 9)])
                .await;
            app.settle(6).await;
            app.settle(7).await;
            assert_eq!(api.requests(), cursors(&[None]));
            for _ in 0..2 {
                let change = app.handle.changes.try_recv();
                assert_eq!(change.unwrap(), ChatChange::ConversationsChanged);
            }
            assert!(app.handle.changes.try_recv().is_err());
        }
        app.stop().await;
    }
}

/// A list load of the sync driver that only brings another name of the peer is announced
/// once, for the header of an open chat. The name it already has is no news.
#[tokio::test(start_paused = true)]
async fn a_list_load_that_only_renames_the_peer_is_announced_once() {
    for (repaired, stored) in [
        (false, "before"),
        (true, "before"),
        (false, "peer1"),
        (true, "peer1"),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], repaired);
        let store = Store::open(&path, &KEY).unwrap();
        let mut row = store.conversations().unwrap().remove(0);
        row.peer_handle = stored.into();
        row.created_at = Some(START.into());
        store.upsert_conversation(&row).unwrap();
        drop(store);
        let api = Api::default();
        api.answer([page(vec![summary(1, 12, all(0))], None)]);
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        if repaired {
            app.read(1, 9).await;
            app.expect_sent([Sent::Read(chat(1), 9)]).await;
        }
        app.settle(6).await;
        support::within("the name from the list", async {
            while app.store().conversations().unwrap()[0].peer_handle != "peer1" {
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
        })
        .await;
        app.settle(7).await;
        assert_eq!(api.requests(), cursors(&[None]));
        let mut changes = Vec::new();
        while let Ok(change) = app.handle.changes.try_recv() {
            changes.push(change);
        }
        // One for each of the two events, and one more for a new name.
        let expected = if stored == "peer1" { 2 } else { 3 };
        let expected = vec![ChatChange::ConversationsChanged; expected];
        assert_eq!(changes, expected, "repaired: {repaired}, stored: {stored}");
        app.stop().await;
    }
}

/// A chat fetched for an event is stored with its creation time, also when the list has it
/// twice and the later page has no usable one.
#[tokio::test(start_paused = true)]
async fn a_chat_fetched_for_an_event_or_a_reset_keeps_its_start() {
    let undated = |n| {
        let mut summary = summary(n, 12, all(0));
        summary.created_at = "garbage".into();
        summary
    };
    for reset in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        let mut first = summary(2, 12, all(0));
        first.contact_state = Some(ContactState {
            blocked_by_me: true,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        api.answer([
            page(vec![first], Some("p2")),
            page(vec![undated(2), summary(3, 12, all(0))], None),
        ]);
        if reset {
            app.reset(8).await;
            app.expect_sent([Sent::Hello(8)]).await;
        } else {
            for (seq, n) in [(6, 2), (7, 3)] {
                app.event(seq, EventType::ConversationCreated, n, 0, peer())
                    .await;
            }
            app.caught_up(7).await;
            app.expect_sent([Sent::Ack(7)]).await;
        }
        assert_eq!(api.requests(), cursors(&[None, Some("p2")]));
        assert_eq!(app.started(2).as_deref(), Some(START), "reset {reset}");
        // Catches a required lookup or reset dropping the first page's contact state.
        assert_eq!(
            app.store()
                .conversations()
                .unwrap()
                .into_iter()
                .find(|c| c.id == chat(2))
                .unwrap()
                .contact_state,
            Some(relay_storage::ContactState {
                blocked_by_me: true,
                ended_by_me: false,
                can_block: true,
                can_report: false,
            })
        );
        assert_eq!(app.started(3).as_deref(), Some(START), "reset {reset}");
        app.stop().await;
    }
}

/// A reset writes every chat again: what the snapshot does not know stays known.
#[tokio::test(start_paused = true)]
async fn a_reset_without_a_usable_start_keeps_the_stored_one() {
    // One run each: the driver stops at the third reset without an event in between.
    for unusable in ["", "garbage"] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        for (head, sent) in [(6, START), (7, unusable)] {
            let mut summary = summary(1, 12, all(0));
            summary.created_at = sent.into();
            api.answer([page(vec![summary], None)]);
            app.reset(head).await;
            app.expect_sent([Sent::Hello(head)]).await;
            assert_eq!(app.started(1).as_deref(), Some(START), "{sent:?}");
        }
        app.stop().await;
    }
}

// Catches contact-only changes lost by repair or read confirmation, and catches notices
// repeated for an equal or absent answer.
#[tokio::test(start_paused = true)]
async fn contact_state_from_repair_and_confirmation_is_announced_once() {
    for (repaired, present, changed) in [
        (false, true, true),
        (true, true, true),
        (false, false, false),
        (true, false, false),
        (false, true, false),
        (true, true, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], repaired);
        let store = Store::open(&path, &KEY).unwrap();
        let mut row = store.conversations().unwrap().remove(0);
        row.created_at = Some(START.into());
        row.contact_state = Some(relay_storage::ContactState {
            blocked_by_me: false,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        store.upsert_conversation(&row).unwrap();
        drop(store);
        let mut answer = summary(1, 12, all(0));
        if present {
            answer.contact_state = Some(ContactState {
                blocked_by_me: false,
                ended_by_me: false,
                can_block: !changed,
                can_report: false,
            });
        }
        let api = Api::default();
        api.answer([page(vec![answer], None)]);
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        if repaired {
            app.read(1, 9).await;
            app.expect_sent([Sent::Read(chat(1), 9)]).await;
        }
        support::within("list response", async {
            while api.requests().is_empty() {
                tokio::task::yield_now().await;
            }
        })
        .await;
        if changed {
            assert_eq!(
                support::within("contact change", app.handle.changes.recv())
                    .await
                    .unwrap(),
                ChatChange::MessagesChanged(chat(1))
            );
            assert_eq!(
                support::within("list change", app.handle.changes.recv())
                    .await
                    .unwrap(),
                ChatChange::ConversationsChanged
            );
        } else {
            app.settle(6).await;
            assert_eq!(
                app.handle.changes.try_recv().unwrap(),
                ChatChange::ConversationsChanged
            );
        }
        assert!(app.handle.changes.try_recv().is_err());
        assert_eq!(
            app.store().conversations().unwrap()[0]
                .contact_state
                .unwrap()
                .can_block,
            !changed
        );
        app.stop().await;
    }
}

// Catches a paged refresh losing a state on a later legacy page or failing to notify.
#[tokio::test]
async fn paged_refresh_preserves_contact_state_on_duplicate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let api = Api::default();
    let mut first = summary(1, 12, ABSENT);
    first.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: true,
        can_block: false,
        can_report: false,
    });
    api.answer([
        page(vec![first], Some("p2")),
        page(vec![summary(1, 12, ABSENT), summary(2, 12, ABSENT)], None),
    ]);
    let service = service(&path, &api).await;
    let mut changes = service.subscribe_changes();
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(chat(1))
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .conversations()
            .unwrap()
            .into_iter()
            .find(|row| row.id == chat(1))
            .unwrap()
            .contact_state,
        Some(relay_storage::ContactState {
            blocked_by_me: true,
            ended_by_me: true,
            can_block: false,
            can_report: false,
        })
    );
}

#[tokio::test(start_paused = true)]
async fn contact_fetch_does_not_delay_messages() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(0))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("the contact fetch", started).await.unwrap();
    app.frame(ServerFrame::Event(Event {
        event_seq: EventSeq(7),
        event_type: EventType::MessageNew,
        conversation_id: chat(1),
        message_id: Some(message(13).id),
        sequence_number: Some(SequenceNumber(13)),
        actor_id: None,
    }))
    .await;
    app.expect_sent([Sent::Ack(7)]).await;
    app.chat.send(chat(1), "hi".into()).await.unwrap();
    app.expect_sent([Sent::Message("hi".into())]).await;
    release.send(()).unwrap();
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn fifty_due_contacts_are_fetched_one_at_a_time_with_message_traffic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let chats: Vec<u8> = (1..=50).collect();
    seed(&path, &chats, true);
    let mut store = Store::open(&path, &KEY).unwrap();
    let ids: Vec<_> = chats.iter().map(|n| chat(*n)).collect();
    store
        .apply_batch_with_effects(&[], &[], &[], &ids, &[], EventSeq(6), own())
        .unwrap();
    drop(store);
    let api = Api::default();
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script
            .contact_answers
            .extend(chats.iter().map(|n| Ok(summary(*n, 12, all(0)))));
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact request", started)
        .await
        .unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    assert!(requests.try_recv().is_err());
    app.frame(ServerFrame::Event(Event {
        event_seq: EventSeq(7),
        event_type: EventType::MessageNew,
        conversation_id: chat(1),
        message_id: Some(message(13).id),
        sequence_number: Some(SequenceNumber(13)),
        actor_id: None,
    }))
    .await;
    app.expect_sent([Sent::Ack(7)]).await;
    app.chat.send(chat(1), "hi".into()).await.unwrap();
    app.expect_sent([Sent::Message("hi".into())]).await;
    release.send(()).unwrap();
    for n in 2..=50 {
        assert_eq!(
            support::within("contact request", requests.recv()).await,
            Some(chat(n))
        );
    }
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn failed_contact_does_not_starve_later_ids() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let mut store = Store::open(&path, &KEY).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[chat(1), chat(2)], &[], EventSeq(6), own())
        .unwrap();
    drop(store);
    let api = Api::default();
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script.contact_answers.extend([
            Err(CoreError::Network),
            Ok(summary(2, 12, all(0))),
            Err(CoreError::Api(HttpErrorCode::NotFound)),
        ]);
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact request", started)
        .await
        .unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    release.send(()).unwrap();
    assert_eq!(
        support::within("second contact request", requests.recv()).await,
        Some(chat(2))
    );
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert_eq!(
        support::within("delayed retry", requests.recv()).await,
        Some(chat(1))
    );
    app.stop().await;
}

#[tokio::test]
async fn contact_reset_discards_old_fetch() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.answer([page(vec![summary(1, 12, all(4))], None)]);
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(9))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("the contact fetch", started).await.unwrap();
    app.reset(20).await;
    app.expect_sent([Sent::Hello(20)]).await;
    assert!(release.send(()).is_err());
    app.caught_up(20).await;
    app.expect_sent([Sent::Ack(20)]).await;
    assert_eq!(app.positions(1), (4, 4, 4, 4));
    app.stop().await;
}

#[tokio::test]
async fn contact_mark_during_fetch_is_retried_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut first = summary(1, 12, all(0));
    first.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    });
    let mut second = first.clone();
    second.contact_state.as_mut().unwrap().blocked_by_me = false;
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script.contact_answers.extend([Ok(first), Ok(second)]);
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact fetch", started)
        .await
        .unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    app.event(7, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(7)]).await;
    assert!(requests.try_recv().is_err());
    release.send(()).unwrap();
    assert_eq!(
        support::within("newer contact fetch", requests.recv()).await,
        Some(chat(1))
    );
    support::within("second contact applied", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                assert!(
                    !store.conversations().unwrap()[0]
                        .contact_state
                        .unwrap()
                        .blocked_by_me
                );
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(
        api.0.lock().unwrap().contact_requests,
        vec![chat(1), chat(1)]
    );
    app.stop().await;
}

#[tokio::test]
async fn contact_not_found_finishes_the_mark_without_removing_the_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Err(CoreError::Api(HttpErrorCode::NotFound)));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("the contact request", started)
        .await
        .unwrap();
    release.send(()).unwrap();
    support::within("the completed mark", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                assert_eq!(store.conversations().unwrap().len(), 1);
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn unreadable_and_rate_limited_contact_errors_defer_the_whole_pass() {
    for failure in [
        CoreError::Internal,
        CoreError::Api(HttpErrorCode::RateLimited),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1, 2], true);
        let mut store = Store::open(&path, &KEY).unwrap();
        store
            .apply_batch_with_effects(&[], &[], &[], &[chat(1), chat(2)], &[], EventSeq(6), own())
            .unwrap();
        drop(store);
        let api = Api::default();
        let (requested, mut requests) = mpsc::unbounded_channel();
        {
            let mut script = api.0.lock().unwrap();
            script.contact_started = Some(requested);
            script
                .contact_answers
                .extend([Err(failure), Err(CoreError::Api(HttpErrorCode::NotFound))]);
        }
        let (started, release) = api.contact_gate();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(6)]).await;
        app.caught_up(6).await;
        app.expect_sent([Sent::Ack(6)]).await;
        support::within("first request", started).await.unwrap();
        assert_eq!(requests.recv().await, Some(chat(1)));
        let (second_started, second_release) = api.contact_gate();
        release.send(()).unwrap();
        tokio::time::advance(std::time::Duration::from_secs(60)).await;
        assert_eq!(
            support::within("delayed request", requests.recv()).await,
            Some(chat(2))
        );
        support::within("second request", second_started)
            .await
            .unwrap();
        let (wrapped_started, wrapped_release) = api.contact_gate();
        second_release.send(()).unwrap();
        assert_eq!(
            support::within("wrapped request", requests.recv()).await,
            Some(chat(1))
        );
        support::within("wrapped request started", wrapped_started)
            .await
            .unwrap();
        assert_eq!(
            app.store().due_contact_summaries(None, 1).unwrap()[0].0,
            chat(1)
        );
        wrapped_release.send(()).unwrap();
        app.stop().await;
    }
}

#[tokio::test]
async fn contact_fetch_session_fence() {
    for switch_account in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let api = Api::default();
        api.0
            .lock()
            .unwrap()
            .contact_answers
            .push_back(Ok(summary(1, 12, all(9))));
        let (started, release) = api.contact_gate();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        app.event(6, EventType::ContactChanged, 1, 0, own()).await;
        app.expect_sent([Sent::Ack(6)]).await;
        support::within("contact request", started).await.unwrap();
        app.session.logout().await.unwrap();
        if switch_account {
            let mut other = support::stored("other");
            other.user_id = peer();
            app.session.restore(other).await.unwrap();
        }
        let _ = release.send(());
        support::within("driver shutdown", async {
            while app.handle.state.changed().await.is_ok() {}
        })
        .await;
        assert_eq!(app.positions(1), (0, 0, 0, 0));
        assert_eq!(app.store().due_contact_summaries(None, 1).unwrap().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn contact_restart_and_offline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(9))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact request", started)
        .await
        .unwrap();
    app.stop().await;
    assert!(release.send(()).is_err());
    assert_eq!(
        Store::open(&path, &KEY)
            .unwrap()
            .due_contact_summaries(None, 1)
            .unwrap()
            .len(),
        1
    );
    let before = api.0.lock().unwrap().contact_requests.len();
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert_eq!(api.0.lock().unwrap().contact_requests.len(), before);
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(9))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("restarted contact request", started)
        .await
        .unwrap();
    release.send(()).unwrap();
    support::within("restarted contact applied", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(app.positions(1), (9, 9, 9, 9));
    assert_eq!(
        api.0.lock().unwrap().contact_requests,
        vec![chat(1), chat(1)]
    );
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn rejected_contact_token_waits_for_session_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let mut store = Store::open(&path, &KEY).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[chat(1)], &[], EventSeq(6), own())
        .unwrap();
    drop(store);
    let api = Api::default();
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script.contact_answers.extend([
            Err(CoreError::Api(HttpErrorCode::Unauthorized)),
            Err(CoreError::Api(HttpErrorCode::NotFound)),
        ]);
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("rejected request", started).await.unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    let (mut refreshing, release_refresh) = app.account.gate_refresh();
    let (answered, answer_received) = oneshot::channel();
    api.0.lock().unwrap().contact_answered = Some(answered);
    release.send(()).unwrap();
    support::within("rejected answer", answer_received)
        .await
        .unwrap();
    tokio::time::advance(std::time::Duration::from_secs(3570)).await;
    support::within("refresh started", refreshing.recv())
        .await
        .unwrap();
    assert!(requests.try_recv().is_err());
    release_refresh.send(()).unwrap();
    app.expect_sent([Sent::Refresh]).await;
    assert_eq!(
        support::within("request after refresh", requests.recv()).await,
        Some(chat(1))
    );
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn renewal_while_contact_request_is_in_flight_retries_old_token() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let mut store = Store::open(&path, &KEY).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[chat(1)], &[], EventSeq(6), own())
        .unwrap();
    drop(store);
    let api = Api::default();
    let (tx, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(tx);
        script.contact_answers.extend([
            Err(CoreError::Api(HttpErrorCode::Unauthorized)),
            Err(CoreError::Api(HttpErrorCode::NotFound)),
        ]);
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("old token request", started).await.unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    tokio::time::advance(std::time::Duration::from_secs(3570)).await;
    app.expect_sent([Sent::Refresh]).await;
    release.send(()).unwrap();
    assert_eq!(
        support::within("renewed token request", requests.recv()).await,
        Some(chat(1))
    );
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn unreadable_contact_does_not_starve_later_contacts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2, 3], true);
    let mut store = Store::open(&path, &KEY).unwrap();
    store
        .apply_batch_with_effects(
            &[],
            &[],
            &[],
            &[chat(1), chat(2), chat(3)],
            &[],
            EventSeq(6),
            own(),
        )
        .unwrap();
    drop(store);
    let api = Api::default();
    let (tx, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(tx);
        script.contact_error = Some((chat(1), CoreError::Internal));
        script.contact_answers.extend([
            Err(CoreError::Api(HttpErrorCode::NotFound)),
            Err(CoreError::Api(HttpErrorCode::NotFound)),
        ]);
    }
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    assert_eq!(
        support::within("first contact", requests.recv()).await,
        Some(chat(1))
    );
    assert_eq!(
        support::within("second contact", requests.recv()).await,
        Some(chat(2))
    );
    assert_eq!(
        support::within("third contact", requests.recv()).await,
        Some(chat(3))
    );
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn contact_failures_retry_without_busy_looping() {
    for error in [
        CoreError::Network,
        CoreError::Api(HttpErrorCode::RateLimited),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let mut store = Store::open(&path, &KEY).unwrap();
        store
            .apply_batch_with_effects(&[], &[], &[], &[chat(1)], &[], EventSeq(6), own())
            .unwrap();
        drop(store);
        let api = Api::default();
        let (started, mut requests) = mpsc::unbounded_channel();
        {
            let mut script = api.0.lock().unwrap();
            script.contact_error = Some((chat(1), error));
            script.contact_started = Some(started);
        }
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(6)]).await;
        app.caught_up(6).await;
        app.expect_sent([Sent::Ack(6)]).await;
        // Paused time moves only while everything waits: retries without a delay need none.
        let mut first = None;
        for _ in 0..6 {
            let next =
                tokio::time::timeout(std::time::Duration::from_secs(600), requests.recv()).await;
            assert_eq!(next.unwrap(), Some(chat(1)), "{error:?}");
            first.get_or_insert_with(tokio::time::Instant::now);
        }
        let elapsed = first.unwrap().elapsed();
        assert!(
            elapsed > std::time::Duration::from_secs(1),
            "{error:?}: {elapsed:?}"
        );
        app.stop().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_completed_contact_mark_is_not_requested_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(0))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("contact request", started).await.unwrap();
    release.send(()).unwrap();
    support::within("contact mark completed", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    app.settle(7).await;
    tokio::time::advance(std::time::Duration::from_secs(60)).await;
    assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
    app.stop().await;
}

#[tokio::test]
async fn stale_list_raises_contact_mark_and_fetches_a_correction() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let mut old = summary(1, 12, all(0));
    old.contact_state = Some(ContactState {
        blocked_by_me: false,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    });
    let mut fresh = old.clone();
    fresh.contact_state.as_mut().unwrap().blocked_by_me = true;
    let api = Api::default();
    api.answer([page(vec![old], None)]);
    let (list_started, list_release) = api.gate();
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script
            .contact_answers
            .extend([Ok(fresh.clone()), Ok(fresh)]);
    }
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    support::within("old list request", list_started)
        .await
        .unwrap();
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    assert_eq!(
        support::within("first contact request", requests.recv()).await,
        Some(chat(1))
    );
    support::within("first contact applied", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty()
                && store.conversations().unwrap()[0]
                    .contact_state
                    .is_some_and(|c| c.blocked_by_me)
            {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    list_release.send(()).unwrap();
    assert_eq!(
        support::within("corrective contact request", requests.recv()).await,
        Some(chat(1))
    );
    support::within("corrected contact", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty()
                && store.conversations().unwrap()[0]
                    .contact_state
                    .is_some_and(|c| c.blocked_by_me)
            {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(
        api.0.lock().unwrap().contact_requests,
        vec![chat(1), chat(1)]
    );
    app.stop().await;
}

#[tokio::test]
async fn legacy_contact_summary_completes_mark_without_controls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(0))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("legacy summary", started).await.unwrap();
    release.send(()).unwrap();
    support::within("legacy mark completed", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                assert!(store.conversations().unwrap()[0].contact_state.is_none());
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn server_error_does_not_starve_later_contact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1, 2], true);
    let mut store = Store::open(&path, &KEY).unwrap();
    store
        .apply_batch_with_effects(&[], &[], &[], &[chat(1), chat(2)], &[], EventSeq(6), own())
        .unwrap();
    drop(store);
    let api = Api::default();
    let (tx, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(tx);
        script.contact_answers.extend([
            Err(CoreError::Api(HttpErrorCode::Internal)),
            Err(CoreError::Api(HttpErrorCode::NotFound)),
        ]);
    }
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(6)]).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact", started).await.unwrap();
    assert_eq!(requests.recv().await, Some(chat(1)));
    release.send(()).unwrap();
    assert_eq!(
        support::within("second contact", requests.recv()).await,
        Some(chat(2))
    );
    support::within("second mark completed", async {
        loop {
            let due = app.store().due_contact_summaries(None, 2).unwrap();
            if due.len() == 1 {
                assert_eq!(due[0].0, chat(1));
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn rejected_refresh_leaves_contact_mark_for_next_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Err(CoreError::Api(HttpErrorCode::Unauthorized)));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("contact request", started).await.unwrap();
    app.account
        .refresh_error(CoreError::Api(HttpErrorCode::Unauthorized));
    release.send(()).unwrap();
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(std::time::Duration::from_secs(3570)).await;
    app.state(SyncState::SignedOut).await;
    assert_eq!(app.store().due_contact_summaries(None, 1).unwrap().len(), 1);
    assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn disconnected_contact_request_is_dropped_and_retried_on_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .extend([Ok(summary(1, 12, all(9))), Ok(summary(1, 12, all(4)))]);
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("first contact request", started)
        .await
        .unwrap();
    app.reconnect().await;
    app.expect_sent([Sent::Hello(6)]).await;
    assert!(release.send(()).is_err());
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("reconnected contact applied", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(app.positions(1), (4, 4, 4, 4));
    assert_eq!(
        api.0.lock().unwrap().contact_requests,
        vec![chat(1), chat(1)]
    );
    app.stop().await;
}

#[tokio::test]
async fn stale_can_block_alone_waits_for_the_next_list() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let mut old = summary(1, 12, all(0));
    old.contact_state = Some(ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: false,
        can_report: false,
    });
    let mut fresh = old.clone();
    fresh.contact_state.as_mut().unwrap().can_block = true;
    let api = Api::default();
    api.answer([page(vec![old], None)]);
    let (list_started, list_release) = api.gate();
    let (requested, mut requests) = mpsc::unbounded_channel();
    {
        let mut script = api.0.lock().unwrap();
        script.contact_started = Some(requested);
        script.contact_answers.push_back(Ok(fresh));
    }
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    support::within("old list request", list_started)
        .await
        .unwrap();
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    assert_eq!(
        support::within("contact request", requests.recv()).await,
        Some(chat(1))
    );
    support::within("contact applied", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty()
                && store.conversations().unwrap()[0]
                    .contact_state
                    .is_some_and(|c| c.can_block)
            {
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    list_release.send(()).unwrap();
    support::within("list repair", async {
        while app.needs_repair() {
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert!(
        !app.store().conversations().unwrap()[0]
            .contact_state
            .unwrap()
            .can_block
    );
    assert!(
        app.store()
            .due_contact_summaries(None, 1)
            .unwrap()
            .is_empty()
    );
    assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
    app.stop().await;
}

#[tokio::test]
async fn fetched_contact_announces_list_changes_and_peer_cursor_changes() {
    for contact_only in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let store = Store::open(&path, &KEY).unwrap();
        let mut row = store.conversations().unwrap().remove(0);
        row.created_at = Some("2026-12-09T00:00:00Z".into());
        row.contact_state = Some(relay_storage::ContactState {
            blocked_by_me: false,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        store.upsert_conversation(&row).unwrap();
        drop(store);
        let mut answer = summary(
            1,
            12,
            if contact_only {
                all(0)
            } else {
                (Some(0), Some(4), Some(4))
            },
        );
        answer.contact_state = Some(ContactState {
            blocked_by_me: contact_only,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        let api = Api::default();
        api.0.lock().unwrap().contact_answers.push_back(Ok(answer));
        let (started, release) = api.contact_gate();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        app.event(6, EventType::ContactChanged, 1, 0, own()).await;
        app.expect_sent([Sent::Ack(6)]).await;
        support::within("contact request", started).await.unwrap();
        while app.handle.changes.try_recv().is_ok() {}
        release.send(()).unwrap();
        if contact_only {
            assert_eq!(
                support::within("list change", app.handle.changes.recv())
                    .await
                    .unwrap(),
                ChatChange::ConversationsChanged
            );
        }
        assert_eq!(
            support::within("chat change", app.handle.changes.recv())
                .await
                .unwrap(),
            ChatChange::MessagesChanged(chat(1))
        );
        assert!(app.handle.changes.try_recv().is_err());
        app.stop().await;
    }
}

#[tokio::test]
async fn legacy_contact_summary_preserves_cached_state_and_completes_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let store = Store::open(&path, &KEY).unwrap();
    let mut row = store.conversations().unwrap().remove(0);
    let cached = relay_storage::ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    };
    row.contact_state = Some(cached);
    store.upsert_conversation(&row).unwrap();
    drop(store);
    let api = Api::default();
    api.0
        .lock()
        .unwrap()
        .contact_answers
        .push_back(Ok(summary(1, 12, all(0))));
    let (started, release) = api.contact_gate();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.event(6, EventType::ContactChanged, 1, 0, own()).await;
    app.expect_sent([Sent::Ack(6)]).await;
    support::within("legacy summary", started).await.unwrap();
    release.send(()).unwrap();
    support::within("mark completed", async {
        loop {
            let store = app.store();
            if store.due_contact_summaries(None, 1).unwrap().is_empty() {
                assert_eq!(
                    store.conversations().unwrap()[0].contact_state,
                    Some(cached)
                );
                break;
            }
            drop(store);
            tokio::task::yield_now().await;
        }
    })
    .await;
    assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
    app.stop().await;
}

#[tokio::test]
async fn open_and_refresh_wake_contact_fetch_after_raising_a_mark() {
    for open in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        seed(&path, &[1], true);
        let store = Store::open(&path, &KEY).unwrap();
        let mut row = store.conversations().unwrap().remove(0);
        row.contact_state = Some(relay_storage::ContactState {
            blocked_by_me: false,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        store.upsert_conversation(&row).unwrap();
        drop(store);
        let mut changed = summary(1, 12, all(0));
        changed.contact_state = Some(ContactState {
            blocked_by_me: true,
            ended_by_me: false,
            can_block: true,
            can_report: false,
        });
        let api = Api::default();
        {
            let mut script = api.0.lock().unwrap();
            script.direct_answers.push_back(Ok(changed.clone()));
            script.answers.push_back(page(vec![changed.clone()], None));
            script.contact_answers.push_back(Ok(changed));
        }
        let (started, release) = api.contact_gate();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.caught_up(5).await;
        app.expect_sent([Sent::Ack(5)]).await;
        if open {
            assert_eq!(app.chat.open_direct("peer1".into()).await.unwrap(), chat(1));
        } else {
            app.chat.refresh_conversations().await.unwrap();
        }
        support::within("contact fetch after summary write", started)
            .await
            .unwrap();
        assert_eq!(app.store().due_contact_summaries(None, 1).unwrap().len(), 1);
        release.send(()).unwrap();
        support::within("contact mark completed", async {
            loop {
                if app
                    .store()
                    .due_contact_summaries(None, 1)
                    .unwrap()
                    .is_empty()
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(api.0.lock().unwrap().contact_requests, vec![chat(1)]);
        app.stop().await;
    }
}

#[tokio::test]
async fn event_shapes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    for (seq, message_id, actor_id) in [
        (6, Some(message(1).id), Some(peer())),
        (7, None, None),
        (8, None, Some(own())),
    ] {
        app.frame(ServerFrame::Event(Event {
            event_seq: EventSeq(seq),
            event_type: EventType::MessageParked,
            conversation_id: chat(1),
            message_id,
            sequence_number: None,
            actor_id,
        }))
        .await;
        app.expect_sent([Sent::Ack(seq)]).await;
        assert!(!app.store().conversations().unwrap()[0].peer_deleted);
    }
    app.event(9, EventType::MessageParked, 1, 0, peer()).await;
    app.expect_sent([Sent::Ack(9)]).await;
    assert!(app.store().conversations().unwrap()[0].peer_deleted);
    let mut changed_chat = false;
    let mut changed_list = false;
    while let Ok(change) = app.handle.changes.try_recv() {
        changed_chat |= change == ChatChange::MessagesChanged(chat(1));
        changed_list |= change == ChatChange::ConversationsChanged;
    }
    assert!(changed_chat && changed_list);
    app.stop().await;
}

#[tokio::test]
async fn event_for_unknown_chat() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.frame(ServerFrame::Event(Event {
        event_seq: EventSeq(6),
        event_type: EventType::MessageParked,
        conversation_id: chat(1),
        message_id: None,
        sequence_number: None,
        actor_id: Some(peer()),
    }))
    .await;
    app.expect_sent([Sent::Ack(6)]).await;
    assert!(app.store().conversations().unwrap().is_empty());
    app.stop().await;
    let mut store = Store::open(&path, &KEY).unwrap();
    let mut row = summary(1, 0, ABSENT);
    row.peer.deleted = false;
    drop(store);
    api.answer([page(vec![row], None)]);
    let service = service(&path, &api).await;
    service.refresh_conversations().await.unwrap();
    store = Store::open(&path, &KEY).unwrap();
    assert!(store.conversations().unwrap()[0].peer_deleted);
}

#[tokio::test]
async fn queued_send_rejected_after_deleted_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.chat.send(chat(1), "waiting".into()).await.unwrap();
    let request = app.queued().to_string().parse().unwrap();
    app.event(6, EventType::MessageParked, 1, 0, peer()).await;
    app.caught_up(6).await;
    app.expect_sent([Sent::Ack(6), Sent::Message("waiting".into())])
        .await;
    assert!(app.store().conversations().unwrap()[0].peer_deleted);
    app.frame(ServerFrame::Error {
        request_id: Some(request),
        payload: ErrorFrame::new(ErrorCode::Forbidden, "Message not sent"),
    })
    .await;
    support::within("the rejected send", async {
        loop {
            let rows = app.store().list_in_creation_order().unwrap();
            if rows[0].status == relay_storage::PendingStatus::Failed {
                assert_eq!(rows[0].body, b"waiting");
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    app.stop().await;
}

#[tokio::test]
async fn summary_and_reset_race() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let mut deleted = summary(1, 12, all(0));
    deleted.peer.deleted = true;
    api.answer([
        page(vec![deleted.clone()], None),
        page(vec![summary(1, 12, all(0))], None),
    ]);
    let service = service(&path, &api).await;
    service.refresh_conversations().await.unwrap();
    service.refresh_conversations().await.unwrap();
    assert!(Store::open(&path, &KEY).unwrap().conversations().unwrap()[0].peer_deleted);
    api.answer([
        page(vec![deleted], Some("next")),
        page(vec![summary(1, 12, all(0))], None),
    ]);
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.reset(8).await;
    app.expect_sent([Sent::Hello(8)]).await;
    assert!(app.store().conversations().unwrap()[0].peer_deleted);
    app.stop().await;
}

#[tokio::test]
async fn later_open_and_multi_device() {
    let dir = tempfile::tempdir().unwrap();
    for device in 0..2 {
        let path = dir.path().join(format!("device{device}.db"));
        seed(&path, &[1], true);
        let api = Api::default();
        let mut app = App::start(&path, &api).await;
        app.expect_sent([Sent::Hello(5)]).await;
        app.event(6, EventType::MessageParked, 1, 0, peer()).await;
        app.caught_up(6).await;
        app.expect_sent([Sent::Ack(6)]).await;
        app.stop().await;
        assert!(Store::open(&path, &KEY).unwrap().conversations().unwrap()[0].peer_deleted);
    }
    let path = dir.path().join("new.db");
    seed(&path, &[], true);
    let api = Api::default();
    let mut deleted = summary(1, 0, ABSENT);
    deleted.peer.deleted = true;
    api.answer([page(vec![deleted], None)]);
    service(&path, &api)
        .await
        .refresh_conversations()
        .await
        .unwrap();
    assert!(Store::open(&path, &KEY).unwrap().conversations().unwrap()[0].peer_deleted);
}

#[tokio::test(start_paused = true)]
async fn park_event_commits_before_ack() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], true);
    let api = Api::default();
    let bad = summary(2, u64::MAX, ABSENT);
    api.answer([
        page(vec![bad], None),
        page(vec![summary(2, 0, ABSENT)], None),
    ]);
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.event(6, EventType::MessageParked, 1, 0, peer()).await;
    app.event(7, EventType::ConversationCreated, 2, 0, peer())
        .await;
    app.caught_up(7).await;
    support::within("failed batch disconnect", async {
        loop {
            if matches!(
                *app.handle.state.borrow_and_update(),
                SyncState::Offline { .. }
            ) {
                break;
            }
            app.handle.state.changed().await.unwrap();
        }
    })
    .await;
    assert!(app.sent.try_recv().is_err());
    assert_eq!(app.store().cursor().unwrap(), EventSeq(5));
    assert!(!app.store().conversations().unwrap()[0].peer_deleted);
    app.connection = 1;
    app.expect_sent([Sent::Hello(5)]).await;
    app.event(6, EventType::MessageParked, 1, 0, peer()).await;
    app.event(7, EventType::ConversationCreated, 2, 0, peer())
        .await;
    app.caught_up(7).await;
    app.expect_sent([Sent::Ack(7)]).await;
    assert_eq!(app.store().cursor().unwrap(), EventSeq(7));
    assert!(
        app.store()
            .conversations()
            .unwrap()
            .iter()
            .find(|c| c.id == chat(1))
            .unwrap()
            .peer_deleted
    );
    app.stop().await;
}

#[tokio::test(start_paused = true)]
async fn a_report_with_a_lost_answer_is_not_repeated_after_reconnect() {
    use relay_core::chat::contacts::ChatReportOutcome;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    seed(&path, &[1], false);
    let api = Api::default();
    let mut app = App::start(&path, &api).await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    assert_eq!(
        app.chat
            .report_chat(chat(1), relay_core::taste::ReportReason::Spam)
            .await
            .unwrap(),
        ChatReportOutcome::Unclear
    );
    app.reconnect().await;
    app.expect_sent([Sent::Hello(5)]).await;
    app.caught_up(5).await;
    app.expect_sent([Sent::Ack(5)]).await;
    app.stop().await;
    assert_eq!(api.0.lock().unwrap().report_calls, 1);
}
