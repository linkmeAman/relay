use super::*;
use relay_core::chat::sync_driver::{ChatChange, SyncHandle};
use relay_domain::{SequenceNumber, UserId};
use relay_protocol::{Event, EventType, SyncCaughtUp};
use relay_storage::{
    ConfirmedMessage, ConversationRow, PendingSend, PendingStatus, ReportedCursors, Store,
};
use std::{collections::VecDeque, path::PathBuf};

#[derive(Default)]
struct Script {
    lists: VecDeque<(Option<String>, Result<ConversationListResponse, CoreError>)>,
    histories: VecDeque<(
        ConversationId,
        HistoryQuery,
        Result<ConversationMessagesResponse, CoreError>,
    )>,
}
#[derive(Clone, Default)]
struct SnapshotApi(Arc<Mutex<Script>>);
impl ChatApi for SnapshotApi {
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
        cursor: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        let (expected, result) = self.0.lock().await.lists.pop_front().unwrap();
        assert_eq!(cursor, expected);
        result
    }
    async fn history(
        &self,
        _: String,
        id: ConversationId,
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        let (expected_id, expected_query, result) =
            self.0.lock().await.histories.pop_front().unwrap();
        assert_eq!((id, query), (expected_id, expected_query));
        result
    }
}

struct SnapshotTransport {
    connections: Mutex<VecDeque<mpsc::Receiver<Result<ServerFrame, WsError>>>>,
    hello: mpsc::UnboundedSender<EventSeq>,
    sent: mpsc::UnboundedSender<MessageSend>,
}
struct SnapshotSender {
    hello: mpsc::UnboundedSender<EventSeq>,
    sent: mpsc::UnboundedSender<MessageSend>,
}
impl SyncTransport for SnapshotTransport {
    type Sender = SnapshotSender;
    type Receiver = ReconnectingReceiver;
    async fn connect(&self, _: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
        let receiver = self
            .connections
            .lock()
            .await
            .pop_front()
            .ok_or(WsError::Transport)?;
        Ok((
            SnapshotSender {
                hello: self.hello.clone(),
                sent: self.sent.clone(),
            },
            ReconnectingReceiver(receiver),
        ))
    }
}
impl SyncSender for SnapshotSender {
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        self.hello.send(hello.cursor).unwrap();
        Ok(())
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        self.hello.send(ack.cursor).unwrap();
        Ok(())
    }
    async fn send_conversation_read(
        &self,
        _: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        Ok("read-1".into())
    }
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        let request = message.client_message_id.to_string();
        self.sent.send(message).unwrap();
        Ok(request)
    }
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        unreachable!("long-lived fixture must not refresh during this test")
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}

fn conversation(n: u8) -> ConversationSummary {
    ConversationSummary {
        id: format!("00000000-0000-0000-0000-{n:012}").parse().unwrap(),
        kind: ConversationKind::Direct,
        peer: ConversationPeer {
            user_id: peer(),
            handle: format!("peer{n}"),
            deleted: false,
        },
        last_sequence: SequenceNumber(3),
        last_read_sequence: None,
        peer_delivered_sequence: None,
        peer_read_sequence: None,
        contact_state: None,
        created_at: "2026-12-09T00:00:00Z".into(),
    }
}
fn peer() -> UserId {
    "00000000-0000-0000-0000-000000000099".parse().unwrap()
}
fn message(n: u8) -> MessageSummary {
    MessageSummary {
        id: format!("00000000-0000-0000-0001-{n:012}").parse().unwrap(),
        client_message_id: format!("00000000-0000-0000-0002-{n:012}").parse().unwrap(),
        sender_id: peer(),
        sender_device_id: support::other_device(),
        sequence_number: SequenceNumber(n.into()),
        content_type: "text/plain".into(),
        body: Some(format!("message {n}")),
        created_at: format!("2026-12-09T00:00:{n:02}Z"),
        parked: false,
    }
}
fn row(c: &ConversationSummary) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: c.id,
        peer_user_id: c.peer.user_id,
        peer_handle: c.peer.handle.clone(),
        last_sequence: c.last_sequence,
        last_activity: c.created_at.clone(),
        created_at: Some(c.created_at.clone()),
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}
fn confirmed(c: ConversationId, m: &MessageSummary) -> ConfirmedMessage {
    ConfirmedMessage {
        id: m.id,
        conversation_id: c,
        sender_id: m.sender_id,
        client_message_id: m.client_message_id,
        sequence_number: m.sequence_number,
        body: if m.parked {
            vec![]
        } else {
            m.body.clone().unwrap().into_bytes()
        },
        created_at: m.created_at.clone(),
        parked: m.parked,
    }
}
impl Script {
    fn list(
        &mut self,
        cursor: Option<&str>,
        conversations: Vec<ConversationSummary>,
        next: Option<&str>,
    ) {
        self.lists.push_back((
            cursor.map(str::to_owned),
            Ok(ConversationListResponse {
                conversations,
                next_cursor: next.map(str::to_owned),
            }),
        ));
    }
    fn history(
        &mut self,
        id: ConversationId,
        before: Option<SequenceNumber>,
        result: Result<Vec<MessageSummary>, CoreError>,
    ) {
        self.histories.push_back((
            id,
            HistoryQuery {
                before,
                limit: Some(if before.is_some() {
                    1
                } else {
                    HISTORY_DEFAULT_LIMIT
                }),
            },
            result.map(|messages| ConversationMessagesResponse {
                messages,
                next_before: Some(SequenceNumber(1)),
            }),
        ));
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    path: PathBuf,
    fake: support::Fake,
    api: SnapshotApi,
    account: Arc<AccountService<support::Fake>>,
    outbound: Arc<tokio::sync::Notify>,
    handle: SyncHandle,
    incoming: Vec<mpsc::Sender<Result<ServerFrame, WsError>>>,
    hellos: mpsc::UnboundedReceiver<EventSeq>,
    sends: mpsc::UnboundedReceiver<MessageSend>,
    pending: Vec<PendingSend>,
}
impl Harness {
    async fn start(script: Script) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let own = support::stored("").user_id;
        let mut store = Store::open(&path, &[3; 32]).unwrap();
        store.upsert_conversation(&row(&conversation(10))).unwrap();
        store
            .apply_batch(
                &[confirmed(conversation(10).id, &message(1))],
                EventSeq(100),
                own,
            )
            .unwrap();
        for n in [1, 2] {
            store
                .enqueue(&PendingSend {
                    client_message_id: format!("00000000-0000-0000-0003-{n:012}").parse().unwrap(),
                    conversation_id: conversation(10).id,
                    body: format!("pending {n}").into_bytes(),
                    created_at: n.to_string(),
                    attempts: n,
                    last_error: None,
                    status: PendingStatus::Pending,
                })
                .unwrap();
        }
        let pending = store.list_in_creation_order().unwrap();
        drop(store);
        let fake = support::Fake::default();
        let account = Arc::new(AccountService::new(fake.clone()));
        account.restore(support::stored("saved")).await.unwrap();
        let api = SnapshotApi(Arc::new(Mutex::new(script)));
        let (hello, hellos) = mpsc::unbounded_channel();
        let (sent, sends) = mpsc::unbounded_channel();
        let (first_tx, first) = mpsc::channel(16);
        let (second_tx, second) = mpsc::channel(16);
        let (third_tx, third) = mpsc::channel(16);
        let outbound = Arc::new(tokio::sync::Notify::new());
        let handle = SyncDriver::spawn(
            SnapshotTransport {
                connections: Mutex::new([first, second, third].into()),
                hello,
                sent,
            },
            api.clone(),
            account.clone(),
            StoreHandle::open(path.clone(), [3; 32]).await.unwrap(),
            relay_core::SessionIdentity {
                user_id: own,
                device_id: support::stored("").device_id,
                session_id: support::stored("").session_id,
            },
            outbound.clone(),
            CancellationToken::new(),
        );
        let mut harness = Self {
            _dir: dir,
            path,
            fake,
            api,
            account,
            outbound,
            handle,
            incoming: vec![first_tx, second_tx, third_tx],
            hellos,
            sends,
            pending,
        };
        assert_eq!(harness.hello().await, EventSeq(100));
        harness
    }
    fn store(&self) -> Store {
        Store::open(&self.path, &[3; 32]).unwrap()
    }
    async fn hello(&mut self) -> EventSeq {
        tokio::time::timeout(Duration::from_secs(3), self.hellos.recv())
            .await
            .unwrap()
            .unwrap()
    }
    async fn frame(&self, connection: usize, frame: ServerFrame) {
        self.incoming[connection].send(Ok(frame)).await.unwrap();
    }
    async fn reset(&self, connection: usize, head: Option<u64>) {
        self.frame(
            connection,
            ServerFrame::SyncResetRequired {
                request_id: None,
                payload: SyncResetRequired {
                    head: head.map(EventSeq),
                },
            },
        )
        .await;
    }
    async fn caught_up(&self, connection: usize, head: u64) {
        self.frame(
            connection,
            ServerFrame::SyncCaughtUp {
                request_id: None,
                payload: SyncCaughtUp {
                    head: EventSeq(head),
                },
            },
        )
        .await;
    }
    async fn state(&mut self, expected: SyncState) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while *self.handle.state.borrow_and_update() != expected {
                self.handle.state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
    }
    fn unchanged(&self) {
        let store = self.store();
        assert_eq!(store.cursor().unwrap(), EventSeq(100));
        assert_eq!(store.conversations().unwrap()[0].id, conversation(10).id);
        assert_eq!(
            store.page(conversation(10).id, None, 50).unwrap(),
            vec![confirmed(conversation(10).id, &message(1))]
        );
        assert_eq!(store.list_in_creation_order().unwrap(), self.pending);
    }
    async fn script_consumed(&self) {
        let script = self.api.0.lock().await;
        assert!(script.lists.is_empty());
        assert!(script.histories.is_empty());
    }
}

#[tokio::test]
async fn sync_snapshot_reset_atomic_preserves_pending_sends() {
    for head in [0, 5] {
        let a = conversation(10);
        let b = conversation(20);
        let mut parked = message(3);
        parked.parked = true;
        parked.body = None;
        let mut script = Script::default();
        script.list(None, vec![a.clone()], Some("page2"));
        script.list(Some("page2"), vec![b.clone()], None);
        script.history(a.id, None, Ok(vec![message(2)]));
        script.history(b.id, None, Ok(vec![parked.clone()]));
        let mut h = Harness::start(script).await;
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        let store = h.store();
        assert_eq!(store.cursor().unwrap(), EventSeq(head));
        assert_eq!(store.conversations().unwrap().len(), 2);
        assert_eq!(
            store.page(a.id, None, 50).unwrap(),
            vec![confirmed(a.id, &message(2))]
        );
        assert_eq!(
            store.page(b.id, None, 50).unwrap(),
            vec![confirmed(b.id, &parked)]
        );
        assert_eq!(store.list_in_creation_order().unwrap(), h.pending);
        drop(store);
        assert_eq!(h.handle.state.borrow().clone(), SyncState::CatchingUp);
        assert!(h.sends.try_recv().is_err());
        assert_eq!(
            h.handle.changes.recv().await.unwrap(),
            ChatChange::ConversationsChanged
        );
        assert_eq!(
            h.handle.changes.recv().await.unwrap(),
            ChatChange::MessagesChanged(a.id)
        );
        assert_eq!(
            h.handle.changes.recv().await.unwrap(),
            ChatChange::MessagesChanged(b.id)
        );
        h.caught_up(0, head).await;
        if head > 0 {
            assert_eq!(h.hello().await, EventSeq(head));
        }
        h.state(SyncState::Live).await;
        for pending in &h.pending {
            let sent = h.sends.recv().await.unwrap();
            assert_eq!(sent.client_message_id, pending.client_message_id);
            assert_eq!(sent.body.as_bytes(), pending.body);
        }
        h.script_consumed().await;
    }
}

#[tokio::test]
async fn sync_snapshot_reset_replays_concurrent_events() {
    let a = conversation(10);
    let b = conversation(20);
    let mut script = Script::default();
    script.list(None, vec![a.clone()], Some("page2"));
    script.list(Some("page2"), vec![b.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    script.history(b.id, None, Ok(vec![message(2)]));
    // The first event was absent from its earlier snapshot read; the second overlaps it.
    for (id, n) in [(a.id, 1), (b.id, 2), (a.id, 3)] {
        script.history(id, Some(SequenceNumber(n + 1)), Ok(vec![message(n as u8)]));
    }
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(5));
    for (seq, id, n) in [(6, a.id, 1), (7, b.id, 2), (8, a.id, 3)] {
        h.frame(
            0,
            ServerFrame::Event(Event {
                event_seq: EventSeq(seq),
                event_type: EventType::MessageNew,
                conversation_id: id,
                message_id: Some(message(n).id),
                sequence_number: Some(SequenceNumber(n.into())),
                actor_id: None,
            }),
        )
        .await;
    }
    assert!(h.sends.try_recv().is_err());
    h.caught_up(0, 8).await;
    assert_eq!(h.hello().await, EventSeq(8)); // Ack after the catch-up transaction.
    h.state(SyncState::Live).await;
    let store = h.store();
    assert_eq!(store.cursor().unwrap(), EventSeq(8));
    assert_eq!(
        store.page(a.id, None, 50).unwrap(),
        vec![confirmed(a.id, &message(3)), confirmed(a.id, &message(1))]
    );
    assert_eq!(
        store.page(b.id, None, 50).unwrap(),
        vec![confirmed(b.id, &message(2))]
    );
    h.script_consumed().await;
}

#[tokio::test]
async fn sync_snapshot_reset_missing_head_preserves_state() {
    let mut h = Harness::start(Script::default()).await;
    h.reset(0, None).await;
    h.state(SyncState::ResetRequired).await;
    assert!(h.handle.state.changed().await.is_err());
    h.unchanged();
    assert!(h.hellos.try_recv().is_err());
    assert!(h.sends.try_recv().is_err());
    h.script_consumed().await;
}

#[tokio::test]
async fn sync_snapshot_reset_ignores_abandoned_completion() {
    for failure in ["list", "history", "body", "store"] {
        let a = conversation(10);
        let b = conversation(20);
        let mut script = Script::default();
        script.list(None, vec![a.clone()], Some("page2"));
        if failure == "list" {
            script
                .lists
                .push_back((Some("page2".into()), Err(CoreError::Network)));
        } else {
            script.list(Some("page2"), vec![b.clone()], None);
            script.history(a.id, None, Ok(vec![message(2)]));
            let mut bad = message(3);
            if failure == "body" {
                bad.body = None;
            }
            // Overflow fails inside reset_snapshot after its deletes/inserts; SQLite must roll back.
            if failure == "store" {
                bad.sequence_number = SequenceNumber(u64::MAX);
            }
            script.history(
                b.id,
                None,
                if failure == "history" {
                    Err(CoreError::Network)
                } else {
                    Ok(vec![bad])
                },
            );
        }
        script.list(None, vec![b.clone()], None);
        script.history(b.id, None, Ok(vec![message(3)]));
        let mut h = Harness::start(script).await;
        h.reset(0, Some(5)).await;
        tokio::time::timeout(Duration::from_secs(3), async {
            while !matches!(
                *h.handle.state.borrow_and_update(),
                SyncState::Offline { .. }
            ) {
                h.handle.state.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        h.unchanged();
        assert!(h.handle.changes.try_recv().is_err());
        assert!(h.sends.try_recv().is_err());
        assert_eq!(h.hello().await, EventSeq(100));
        h.reset(1, Some(9)).await;
        assert_eq!(h.hello().await, EventSeq(9));
        let store = h.store();
        assert_eq!(store.cursor().unwrap(), EventSeq(9));
        assert_eq!(store.conversations().unwrap().len(), 1);
        assert_eq!(store.conversations().unwrap()[0].id, b.id);
        assert!(store.page(a.id, None, 50).unwrap().is_empty());
        assert_eq!(
            store.page(b.id, None, 50).unwrap(),
            vec![confirmed(b.id, &message(3))]
        );
        assert_eq!(store.list_in_creation_order().unwrap(), h.pending);
        drop(store);
        assert!(h.sends.try_recv().is_err());
        h.caught_up(1, 9).await;
        h.state(SyncState::Live).await;
        h.script_consumed().await;
    }
}

/// ADR-053 §2: a reset stores reported cursors; one from a server that omits them keeps
/// what was confirmed.
#[tokio::test]
async fn sync_snapshot_reset_stores_reported_receipt_cursors_and_keeps_absent_ones() {
    let a = conversation(10);
    let mut reported = a.clone();
    reported.last_read_sequence = Some(SequenceNumber(2));
    reported.peer_delivered_sequence = Some(SequenceNumber(3));
    reported.peer_read_sequence = Some(SequenceNumber(1));
    let mut script = Script::default();
    for summary in [reported, a.clone()] {
        script.list(None, vec![summary], None);
        script.history(a.id, None, Ok(vec![]));
    }
    let mut h = Harness::start(script).await;
    for head in [5, 9] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        let store = h.store();
        let cursors = store.receipt_cursors(a.id).unwrap().unwrap();
        assert_eq!(
            (
                cursors.synced_read_sequence,
                cursors.peer_delivered_sequence,
                cursors.peer_read_sequence,
            ),
            (SequenceNumber(2), SequenceNumber(3), SequenceNumber(1)),
            "reset to {head}"
        );
        let own = support::stored("").user_id;
        let overview = store.overview(own, None, a.id).unwrap().unwrap();
        assert_eq!(overview.last_read_sequence, SequenceNumber(2));
    }
    h.script_consumed().await;
}

/// CE-033: a paged list can return a chat twice. The later page is the newer answer, so
/// it replaces the earlier entry in place, and the history is fetched once. A cursor that
/// only the earlier entry reported stays reported (ADR-053 §2).
#[tokio::test]
async fn sync_snapshot_reset_keeps_the_newer_entry_of_a_repeated_chat() {
    type Report = (Option<u64>, Option<u64>, Option<u64>);
    const ABSENT: Report = (None, None, None);
    let all = |value| (Some(value), Some(value), Some(value));
    let (a, b, c) = (conversation(10), conversation(20), conversation(30));
    let summary = |(last_sequence, (read, delivered, peer_read)): (u64, Report)| {
        let mut summary = a.clone();
        summary.last_sequence = SequenceNumber(last_sequence);
        summary.last_read_sequence = read.map(SequenceNumber);
        summary.peer_delivered_sequence = delivered.map(SequenceNumber);
        summary.peer_read_sequence = peer_read.map(SequenceNumber);
        summary
    };
    // One reset each: first entry, second entry, then the stored local read position and
    // the confirmed read, delivery and peer read cursors.
    let cases = [
        // The later page changes every value.
        ((4, all(2)), (12, all(7)), 7, (7, 7, 7)),
        // The older entry is behind the saved read position of 7.
        ((4, ABSENT), (12, ABSENT), 7, (7, 7, 7)),
        // Only the first entry reports.
        ((12, all(9)), (12, ABSENT), 9, (9, 9, 9)),
        // Both report: the newer value wins, also when it is lower.
        ((12, all(11)), (12, all(8)), 9, (8, 8, 8)),
        // Each cursor on its own.
        (
            (12, (Some(10), Some(11), Some(5))),
            (12, (None, Some(6), None)),
            10,
            (10, 6, 5),
        ),
    ];
    let mut script = Script::default();
    for (first, second, _, _) in cases {
        script.list(None, vec![summary(first), b.clone()], Some("page2"));
        script.list(Some("page2"), vec![summary(second), c.clone()], None);
        script.history(a.id, None, Ok(vec![message(2)]));
        script.history(b.id, None, Ok(vec![]));
        script.history(c.id, None, Ok(vec![]));
    }
    let mut h = Harness::start(script).await;
    for (head, (first, second, read, confirmed_cursors)) in (5..).zip(cases) {
        let case = format!("{first:?}, then {second:?}");
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head), "must succeed: {case}");
        let store = h.store();
        assert_eq!(store.cursor().unwrap(), EventSeq(head));
        assert_eq!(store.conversations().unwrap().len(), 3);
        let own = support::stored("").user_id;
        let overview = store.overview(own, None, a.id).unwrap().unwrap();
        assert_eq!(overview.conversation.last_sequence, SequenceNumber(12));
        assert_eq!(overview.last_read_sequence, SequenceNumber(read), "{case}");
        let cursors = store.receipt_cursors(a.id).unwrap().unwrap();
        assert_eq!(
            (
                cursors.synced_read_sequence.0,
                cursors.peer_delivered_sequence.0,
                cursors.peer_read_sequence.0,
            ),
            confirmed_cursors,
            "{case}"
        );
        assert_eq!(
            store.page(a.id, None, 50).unwrap(),
            vec![confirmed(a.id, &message(2))]
        );
        assert_eq!(store.list_in_creation_order().unwrap(), h.pending);
        // One change per chat, in list order.
        for expected in [
            ChatChange::ConversationsChanged,
            ChatChange::MessagesChanged(a.id),
            ChatChange::MessagesChanged(b.id),
            ChatChange::MessagesChanged(c.id),
        ] {
            assert_eq!(h.handle.changes.recv().await.unwrap(), expected);
        }
        h.frame(
            0,
            ServerFrame::Event(Event {
                event_seq: EventSeq(head + 1),
                event_type: EventType::Unknown,
                conversation_id: a.id,
                message_id: None,
                sequence_number: None,
                actor_id: None,
            }),
        )
        .await;
        h.caught_up(0, head + 1).await;
        assert_eq!(h.hello().await, EventSeq(head + 1));
        assert_eq!(
            support::within("snapshot conversation change", h.handle.changes.recv())
                .await
                .unwrap(),
            ChatChange::ConversationsChanged
        );
    }
    h.script_consumed().await;
}

// ADR-056 item 5: caught-up and snapshot cursor changes do not refill the budget.
#[tokio::test]
async fn snapshot_budget_stops_on_third_reset_including_headless() {
    for third_head in [Some(9), None] {
        let mut script = Script::default();
        script.list(None, vec![], None);
        script.list(None, vec![], None);
        let mut h = Harness::start(script).await;
        for head in [5, 7] {
            h.reset(0, Some(head)).await;
            assert_eq!(h.hello().await, EventSeq(head));
            h.caught_up(0, head).await;
            assert_eq!(h.hello().await, EventSeq(head));
        }
        h.reset(0, third_head).await;
        h.state(SyncState::ConnectionFailed).await;
        assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
        assert_eq!(h.store().list_in_creation_order().unwrap(), h.pending);
        h.script_consumed().await;
    }
}

// Failures consume attempts across sockets, including a failure after the list.
#[tokio::test]
async fn snapshot_budget_counts_failed_attempts_across_connections() {
    let a = conversation(10);
    let mut script = Script::default();
    script.lists.push_back((None, Err(CoreError::Network)));
    script.list(None, vec![a.clone()], None);
    script.history(a.id, None, Err(CoreError::Network));
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(100));
    h.reset(1, Some(6)).await;
    assert_eq!(h.hello().await, EventSeq(100));
    h.reset(2, Some(7)).await;
    h.state(SyncState::ConnectionFailed).await;
    h.unchanged();
    h.script_consumed().await;
}

// Unknown but contiguous, durably applied events refill the budget.
#[tokio::test]
async fn snapshot_budget_refills_on_durable_event_progress() {
    let mut script = Script::default();
    for _ in 0..4 {
        script.list(None, vec![], None);
    }
    let mut h = Harness::start(script).await;
    for head in [5, 7] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    h.frame(
        0,
        ServerFrame::Event(Event {
            event_seq: EventSeq(8),
            event_type: EventType::Unknown,
            conversation_id: conversation(10).id,
            message_id: None,
            sequence_number: None,
            actor_id: None,
        }),
    )
    .await;
    h.caught_up(0, 8).await;
    assert_eq!(h.hello().await, EventSeq(8));
    for head in [9, 11] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    h.reset(0, Some(12)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(11));
    h.script_consumed().await;
}

#[tokio::test]
async fn snapshot_budget_does_not_refill_for_a_gap() {
    let mut script = Script::default();
    script.list(None, vec![], None);
    script.list(None, vec![], None);
    let mut h = Harness::start(script).await;
    for head in [5, 7] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    h.frame(
        0,
        ServerFrame::Event(Event {
            event_seq: EventSeq(9),
            event_type: EventType::Unknown,
            conversation_id: conversation(10).id,
            message_id: None,
            sequence_number: None,
            actor_id: None,
        }),
    )
    .await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(1, Some(10)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

#[tokio::test]
async fn snapshot_budget_does_not_refill_when_event_lookup_fails() {
    let a = conversation(10);
    let mut script = Script::default();
    script.list(None, vec![], None);
    script.list(None, vec![], None);
    script.history(a.id, Some(SequenceNumber(2)), Err(CoreError::Network));
    let mut h = Harness::start(script).await;
    for head in [5, 7] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    h.frame(
        0,
        ServerFrame::Event(Event {
            event_seq: EventSeq(8),
            event_type: EventType::MessageNew,
            conversation_id: a.id,
            message_id: Some(message(1).id),
            sequence_number: Some(SequenceNumber(1)),
            actor_id: None,
        }),
    )
    .await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(1, Some(9)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

#[tokio::test(start_paused = true)]
async fn retry_after_snapshot_stop_preserves_rate_limit_and_gets_fresh_budget() {
    let mut script = Script::default();
    for _ in 0..4 {
        script.list(None, vec![], None);
    }
    let mut h = Harness::start(script).await;
    for head in [5, 7] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    let pending = support::within("pending send", h.sends.recv())
        .await
        .unwrap();
    h.frame(
        0,
        ServerFrame::Error {
            request_id: Some(pending.client_message_id.to_string().parse().unwrap()),
            payload: relay_protocol::ErrorFrame::rate_limited("rate limit exceeded", 10_000),
        },
    )
    .await;
    h.reset(0, Some(8)).await;
    h.state(SyncState::ConnectionFailed).await;
    let (tx, rx) = mpsc::channel(16);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let session = support::stored("");
    let mut retry = SyncDriver::spawn(
        SnapshotTransport {
            connections: Mutex::new([rx].into()),
            hello,
            sent,
        },
        h.api.clone(),
        h.account.clone(),
        StoreHandle::open(h.path.clone(), [3; 32]).await.unwrap(),
        relay_core::SessionIdentity {
            user_id: session.user_id,
            device_id: session.device_id,
            session_id: session.session_id,
        },
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    // The limit covers sends only: the new driver connects and catches up at once.
    let limited_at = tokio::time::Instant::now();
    assert_eq!(
        support::within("retry hello", hellos.recv()).await.unwrap(),
        EventSeq(7)
    );
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(7) },
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("retry ack", hellos.recv()).await.unwrap(),
        EventSeq(7)
    );
    assert_eq!(limited_at.elapsed(), Duration::ZERO);
    let early = tokio::time::timeout(Duration::from_millis(9_999), sends.recv()).await;
    assert!(early.is_err(), "sent before the limit ended");
    let resent = support::within("retry send", sends.recv()).await.unwrap();
    assert_eq!(resent.client_message_id, pending.client_message_id);
    for head in [9, 11] {
        tx.send(Ok(ServerFrame::SyncResetRequired {
            request_id: None,
            payload: SyncResetRequired {
                head: Some(EventSeq(head)),
            },
        }))
        .await
        .unwrap();
        assert_eq!(
            support::within("snapshot hello", hellos.recv())
                .await
                .unwrap(),
            EventSeq(head)
        );
    }
    tx.send(Ok(ServerFrame::SyncResetRequired {
        request_id: None,
        payload: SyncResetRequired { head: None },
    }))
    .await
    .unwrap();
    support::within("snapshot limit", async {
        while *retry.state.borrow_and_update() != SyncState::ConnectionFailed {
            retry.state.changed().await.unwrap();
        }
    })
    .await;
    h.script_consumed().await;
}

#[tokio::test]
async fn failed_snapshot_then_success_reaches_live_and_sends_queue() {
    let a = conversation(10);
    let mut script = Script::default();
    script.lists.push_back((None, Err(CoreError::Network)));
    script.list(None, vec![a.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(100));
    h.reset(1, Some(7)).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.caught_up(1, 7).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.state(SyncState::Live).await;
    for pending in &h.pending {
        let sent = support::within("queued send", h.sends.recv())
            .await
            .unwrap();
        assert_eq!(sent.client_message_id, pending.client_message_id);
    }
    h.script_consumed().await;
}

#[tokio::test(start_paused = true)]
async fn healthy_uptime_does_not_refill_budget_or_restart_a_stopped_driver() {
    let mut script = Script::default();
    script.list(None, vec![], None);
    script.list(None, vec![], None);
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(5));
    h.caught_up(0, 5).await;
    assert_eq!(h.hello().await, EventSeq(5));
    tokio::time::advance(Duration::from_secs(31)).await;
    h.reset(0, Some(7)).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.caught_up(0, 7).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(0, Some(9)).await;
    h.state(SyncState::ConnectionFailed).await;
    h.store()
        .enqueue(&PendingSend {
            client_message_id: "00000000-0000-0000-0003-000000000099".parse().unwrap(),
            conversation_id: conversation(10).id,
            body: b"queued while stopped".to_vec(),
            created_at: "3".into(),
            attempts: 0,
            last_error: None,
            status: PendingStatus::Pending,
        })
        .unwrap();
    h.outbound.notify_one();
    tokio::time::advance(Duration::from_secs(3_600)).await;
    tokio::task::yield_now().await;
    assert!(h.hellos.try_recv().is_err());
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

#[tokio::test]
async fn snapshot_budget_does_not_refill_when_batch_fails() {
    let mut script = Script::default();
    script.list(None, vec![], None);
    script.list(None, vec![], None);
    script.lists.push_back((None, Err(CoreError::Network)));
    let mut h = Harness::start(script).await;
    for head in [5, 7] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        h.caught_up(0, head).await;
        assert_eq!(h.hello().await, EventSeq(head));
    }
    h.frame(
        0,
        ServerFrame::Event(Event {
            event_seq: EventSeq(8),
            event_type: EventType::ConversationCreated,
            conversation_id: conversation(10).id,
            message_id: None,
            sequence_number: None,
            actor_id: None,
        }),
    )
    .await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(1, Some(9)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

#[tokio::test]
async fn confirmed_read_from_list_does_not_refill_snapshot_budget() {
    let a = conversation(10);
    let mut confirmed = a.clone();
    confirmed.last_read_sequence = Some(SequenceNumber(2));
    let mut script = Script::default();
    script.list(None, vec![a.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    script.list(None, vec![confirmed], None);
    script.list(None, vec![], None);
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(5));
    assert!(h.store().mark_read(a.id, SequenceNumber(2)).unwrap());
    h.outbound.notify_one();
    h.caught_up(0, 5).await;
    assert_eq!(h.hello().await, EventSeq(5));
    support::within("read confirmation", async {
        loop {
            if h.store().unconfirmed_reads().unwrap().is_empty() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await;
    h.reset(0, Some(7)).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(0, Some(9)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

#[tokio::test]
async fn caught_up_clears_auth_failures_but_not_snapshot_attempts() {
    let mut script = Script::default();
    script.list(None, vec![], None);
    script.list(None, vec![], None);
    let mut h = Harness::start(script).await;
    h.reset(0, Some(5)).await;
    assert_eq!(h.hello().await, EventSeq(5));
    h.caught_up(0, 5).await;
    assert_eq!(h.hello().await, EventSeq(5));
    h.incoming[0]
        .send(Err(WsError::Unauthorized))
        .await
        .unwrap();
    assert_eq!(h.hello().await, EventSeq(5));
    h.reset(1, Some(7)).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.caught_up(1, 7).await;
    assert_eq!(h.hello().await, EventSeq(7));
    h.incoming[1]
        .send(Err(WsError::Unauthorized))
        .await
        .unwrap();
    assert_eq!(h.hello().await, EventSeq(7));
    h.reset(2, Some(9)).await;
    h.state(SyncState::ConnectionFailed).await;
    assert_eq!(h.store().cursor().unwrap(), EventSeq(7));
    h.script_consumed().await;
}

// Catches reset losing a present duplicate-page state, clearing it on a legacy answer,
// or deleting waiting sends and drafts while replacing the snapshot.
#[tokio::test]
async fn reset_keeps_contact_state_pending_sends_and_draft() {
    let a = conversation(10);
    let mut present = a.clone();
    present.contact_state = Some(relay_protocol::http::ContactState {
        blocked_by_me: true,
        ended_by_me: false,
        can_block: true,
        can_report: false,
    });
    let mut script = Script::default();
    script.list(None, vec![present], Some("p2"));
    script.list(Some("p2"), vec![a.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    script.list(None, vec![a.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    let mut h = Harness::start(script).await;
    let draft = relay_storage::Draft {
        conversation_id: a.id,
        session_id: support::stored("").session_id,
        body: b"draft".to_vec(),
        send_id: "00000000-0000-0000-0004-000000000001".parse().unwrap(),
    };
    assert_eq!(
        h.store().save_draft(&draft).unwrap(),
        relay_storage::DraftSaved::Stored
    );
    {
        let mut store = h.store();
        store
            .apply_batch_with_effects(
                &[],
                &[],
                &[],
                &[a.id],
                &[],
                EventSeq(100),
                support::stored("").user_id,
            )
            .unwrap();
        assert_eq!(store.due_contact_summaries(None, 1).unwrap().len(), 1);
    }
    for head in [5, 9] {
        h.reset(0, Some(head)).await;
        assert_eq!(h.hello().await, EventSeq(head));
        let store = h.store();
        assert_eq!(store.cursor().unwrap(), EventSeq(head));
        assert_eq!(store.due_contact_summaries(None, 1).unwrap().len(), 1);
        assert_eq!(
            store.conversations().unwrap()[0].contact_state,
            Some(relay_storage::ContactState {
                blocked_by_me: true,
                ended_by_me: false,
                can_block: true,
                can_report: false,
            })
        );
        assert_eq!(store.list_in_creation_order().unwrap(), h.pending);
        assert_eq!(
            store.draft(a.id, draft.session_id).unwrap(),
            Some(draft.clone())
        );
        assert_eq!(
            h.handle.changes.recv().await.unwrap(),
            ChatChange::ConversationsChanged
        );
        assert_eq!(
            h.handle.changes.recv().await.unwrap(),
            ChatChange::MessagesChanged(a.id)
        );
    }
    h.script_consumed().await;
}

/// ADR-082: a server restored from a copy refuses the phone's session and has lost messages the
/// phone already had. After the new sign-in the phone loads its chats again and only then sends
/// what was waiting, from before the forced sign-out.
#[tokio::test]
async fn a_phone_signed_out_by_a_restored_server_reloads_and_sends_its_queue() {
    // The restore moves every event counter to the current time in microseconds.
    let head = EventSeq(1_798_761_600_000_000);
    let mut a = conversation(10);
    a.last_sequence = SequenceNumber(0);
    let mut script = Script::default();
    script.list(None, vec![a.clone()], None);
    script.history(a.id, None, Ok(vec![]));
    let mut h = Harness::start(script).await;

    h.fake
        .refresh_error(CoreError::Api(HttpErrorCode::InvalidToken));
    h.incoming[0]
        .send(Err(WsError::Unauthorized))
        .await
        .unwrap();
    h.state(SyncState::SignedOut).await;
    assert_eq!(h.account.whoami().await, Err(CoreError::NotSignedIn));
    h.unchanged();

    // The new sign-in is another session on another device id. The app ends and begins the
    // sessions of the store itself.
    let old = support::stored("").session_id;
    let mut session = support::stored("new");
    session.session_id = "00000000-0000-0000-0000-000000000005".parse().unwrap();
    session.device_id = support::other_device();
    let mut store = h.store();
    assert!(store.end_session(old, || true).unwrap());
    store.begin_session(session.session_id).unwrap();
    drop(store);
    let identity = relay_core::SessionIdentity {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    };
    h.account.restore(session).await.unwrap();
    let (tx, rx) = mpsc::channel(16);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let (sent, mut sends) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        SnapshotTransport {
            connections: Mutex::new([rx].into()),
            hello,
            sent,
        },
        h.api.clone(),
        h.account.clone(),
        StoreHandle::open(h.path.clone(), [3; 32]).await.unwrap(),
        identity,
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    let hello = support::within("hello after sign-in", hellos.recv()).await;
    assert_eq!(hello, Some(EventSeq(100)));
    tx.send(Ok(ServerFrame::SyncResetRequired {
        request_id: None,
        payload: SyncResetRequired { head: Some(head) },
    }))
    .await
    .unwrap();
    let hello = support::within("hello after the reload", hellos.recv()).await;
    assert_eq!(hello, Some(head));
    let store = h.store();
    assert_eq!(store.cursor().unwrap(), head);
    assert_eq!(store.conversations().unwrap().len(), 1);
    assert_eq!(store.page(a.id, None, 50).unwrap(), vec![]);
    assert_eq!(store.list_in_creation_order().unwrap(), h.pending);
    drop(store);
    assert!(sends.try_recv().is_err(), "sent before it was caught up");

    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head },
    }))
    .await
    .unwrap();
    support::within("live", async {
        while *handle.state.borrow_and_update() != SyncState::Live {
            handle.state.changed().await.unwrap();
        }
    })
    .await;
    for pending in &h.pending {
        let sent = support::within("waiting send", sends.recv()).await.unwrap();
        assert_eq!(sent.client_message_id, pending.client_message_id);
        assert_eq!(sent.body.as_bytes(), pending.body);
    }
    h.script_consumed().await;
}
