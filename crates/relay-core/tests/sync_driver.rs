#![allow(clippy::unwrap_used, clippy::expect_used, dead_code)]

#[path = "support/snapshot.rs"]
mod snapshot;
mod support;

use relay_core::chat::{
    ports::{SyncReceiver, SyncSender, SyncTransport},
    sync_driver::{SyncDriver, SyncState},
};
use relay_core::{AccountService, ChatApi, ChatService, CoreError, StoreHandle, http::*};
use relay_domain::{ConversationId, EventSeq};
use relay_network::ws::{ServerFrame, WsError};
use relay_protocol::{MessageSend, SyncAck, SyncHello, SyncResetRequired};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Mutex, mpsc};
use tokio_util::sync::CancellationToken;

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

struct FakeTransport {
    incoming: Mutex<Option<mpsc::Receiver<ServerFrame>>>,
    hello: mpsc::UnboundedSender<EventSeq>,
}
struct FakeSender(mpsc::UnboundedSender<EventSeq>);
struct FakeReceiver(mpsc::Receiver<ServerFrame>);
impl SyncTransport for FakeTransport {
    type Sender = FakeSender;
    type Receiver = FakeReceiver;
    async fn connect(&self, _: String) -> Result<(FakeSender, FakeReceiver), WsError> {
        Ok((
            FakeSender(self.hello.clone()),
            FakeReceiver(self.incoming.lock().await.take().unwrap()),
        ))
    }
}
impl SyncSender for FakeSender {
    async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
        unreachable!()
    }
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        assert_eq!(hello.whole_author_parked, Some(true));
        self.0.send(hello.cursor).unwrap();
        Ok(())
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        self.0.send(ack.cursor).unwrap();
        Ok(())
    }
    async fn send_conversation_read(
        &self,
        _: relay_protocol::ConversationRead,
    ) -> Result<String, WsError> {
        Ok("read-1".into())
    }
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        unreachable!("long-lived fixture must not refresh during this test")
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}
impl SyncReceiver for FakeReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        self.0.recv().await.ok_or(WsError::ConnectionClosed)
    }
    async fn close(self) {}
}

#[tokio::test]
async fn reset_required_preserves_pending_and_stops() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    let original = relay_storage::ConversationRow {
        peer_deleted: false,
        id: conversation,
        peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
        peer_handle: "peer".into(),
        last_sequence: relay_domain::SequenceNumber(0),
        last_activity: "2026-12-09T00:00:00Z".into(),
        created_at: None,
        reported: relay_storage::ReportedCursors::default(),
        contact_state: None,
    };
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&original)
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let chat = ChatService::new(
        FakeChat,
        account.clone(),
        support::stored("").user_id,
        store.clone(),
    );
    chat.send(conversation, "pending".into()).await.unwrap();
    let before = chat.pending().await.unwrap();
    let (incoming_tx, incoming) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        chat.outbound_signal(),
        cancel,
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), hellos.recv())
            .await
            .unwrap(),
        Some(EventSeq(0))
    );
    incoming_tx
        .send(ServerFrame::SyncResetRequired {
            request_id: None,
            payload: SyncResetRequired::default(),
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::ResetRequired {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(2), handle.state.changed())
            .await
            .unwrap()
            .is_err(),
        "reset must stop the driver"
    );
    assert_eq!(chat.pending().await.unwrap(), before);
    drop(chat);
    let store = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(store.cursor().unwrap(), EventSeq(0));
    assert_eq!(store.conversations().unwrap(), vec![original]);
    assert_eq!(store.list_in_creation_order().unwrap(), before);
}

struct HistoryChat(Vec<MessageSummary>);
impl ChatApi for HistoryChat {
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
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        assert_eq!(query.limit, Some(1));
        let message = self
            .0
            .iter()
            .find(|message| query.before.unwrap().0 == message.sequence_number.0 + 1)
            .unwrap();
        Ok(ConversationMessagesResponse {
            messages: vec![message.clone()],
            next_before: None,
        })
    }
}

#[tokio::test]
async fn contact_change_for_unknown_conversation_only_advances_cursor() {
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let conversation = test_conversation(10).id;
    let chat = GatedChat::default();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(4);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(1),
        event_type: EventType::ContactChanged,
        conversation_id: conversation,
        message_id: None,
        sequence_number: None,
        actor_id: None,
    }))
    .await
    .unwrap();
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(1) },
    })
    .await
    .unwrap();
    assert_eq!(support::within("ack", sent.recv()).await, Some(EventSeq(1)));
    assert!(chat.calls().is_empty());
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(1));
    assert!(stored.conversations().unwrap().is_empty());
    assert!(stored.page(conversation, None, 10).unwrap().is_empty());
    assert_eq!(stored.receipt_cursors(conversation).unwrap(), None);
    cancel.cancel();
}

#[tokio::test]
async fn catch_up_live_peer_and_cancel() {
    use relay_core::chat::sync_driver::ChatChange;
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    let peer = "00000000-0000-0000-0000-000000000011".parse().unwrap();
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: conversation,
            peer_user_id: peer,
            peer_handle: "peer".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-09T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    let message = MessageSummary {
        id: "00000000-0000-0000-0000-000000000012".parse().unwrap(),
        sequence_number: SequenceNumber(1),
        sender_id: peer,
        sender_device_id: "00000000-0000-0000-0000-000000000013".parse().unwrap(),
        client_message_id: "00000000-0000-0000-0000-000000000014".parse().unwrap(),
        content_type: "text/plain".into(),
        body: Some("hello".into()),
        created_at: "2026-12-09T00:00:01Z".into(),
        parked: false,
    };
    let mut live_message = message.clone();
    live_message.id = "00000000-0000-0000-0000-000000000015".parse().unwrap();
    live_message.sequence_number = SequenceNumber(2);
    live_message.client_message_id = "00000000-0000-0000-0000-000000000016".parse().unwrap();
    live_message.body = Some("live".into());
    let event = Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageNew,
        conversation_id: conversation,
        message_id: Some(message.id),
        sequence_number: Some(message.sequence_number),
        actor_id: None,
    };
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (incoming_tx, incoming) = mpsc::channel(4);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        HistoryChat(vec![message.clone(), live_message.clone()]),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(sent.recv().await, Some(EventSeq(0)));
    incoming_tx.send(ServerFrame::Event(event)).await.unwrap();
    incoming_tx
        .send(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        })
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::Live {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(sent.recv().await, Some(EventSeq(1)));
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::MessagesChanged(conversation)
    );
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::ConversationsChanged
    );
    let stored = relay_storage::Store::open(path.clone(), &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(1));
    assert_eq!(
        stored.page(conversation, None, 10).unwrap()[0].body,
        b"hello"
    );
    drop(stored);
    incoming_tx
        .send(ServerFrame::Event(Event {
            event_seq: EventSeq(2),
            event_type: EventType::ContactChanged,
            conversation_id: conversation,
            message_id: None,
            sequence_number: None,
            actor_id: None,
        }))
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), sent.recv())
            .await
            .unwrap(),
        Some(EventSeq(2))
    );
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::ConversationsChanged
    );
    assert!(handle.changes.try_recv().is_err());
    let stored = relay_storage::Store::open(path.clone(), &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(2));
    assert_eq!(stored.page(conversation, None, 10).unwrap().len(), 1);
    drop(stored);
    incoming_tx
        .send(ServerFrame::Event(Event {
            event_seq: EventSeq(3),
            event_type: EventType::MessageNew,
            conversation_id: conversation,
            message_id: Some(live_message.id),
            sequence_number: Some(live_message.sequence_number),
            actor_id: None,
        }))
        .await
        .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), sent.recv())
            .await
            .unwrap(),
        Some(EventSeq(3))
    );
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::MessagesChanged(conversation)
    );
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::ConversationsChanged
    );
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(3));
    assert_eq!(
        stored.page(conversation, None, 10).unwrap()[0].body,
        b"live"
    );
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(1), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .unwrap();
}

struct OutboundTransport {
    incoming: Mutex<Option<mpsc::Receiver<ServerFrame>>>,
    sent: mpsc::UnboundedSender<MessageSend>,
}
struct OutboundSender(mpsc::UnboundedSender<MessageSend>);
impl SyncTransport for OutboundTransport {
    type Sender = OutboundSender;
    type Receiver = FakeReceiver;
    async fn connect(&self, _: String) -> Result<(OutboundSender, FakeReceiver), WsError> {
        Ok((
            OutboundSender(self.sent.clone()),
            FakeReceiver(self.incoming.lock().await.take().unwrap()),
        ))
    }
}
impl SyncSender for OutboundSender {
    async fn send_message(&self, message: MessageSend) -> Result<String, WsError> {
        let request = message.client_message_id.to_string();
        self.0.send(message).unwrap();
        Ok(request)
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
        Ok("read-1".into())
    }
    async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
        unreachable!("long-lived fixture must not refresh during this test")
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}

#[tokio::test]
async fn outbound_waits_for_catchup_and_confirms() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{MessageAccepted, SyncCaughtUp};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    let own = support::stored("").user_id;
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: conversation,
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
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let chat = ChatService::new(FakeChat, account.clone(), own, store.clone());
    let first = chat.send(conversation, "first".into()).await.unwrap();
    let second = chat.send(conversation, "second".into()).await.unwrap();
    let message = MessageSummary {
        id: "00000000-0000-0000-0000-000000000012".parse().unwrap(),
        sequence_number: SequenceNumber(1),
        sender_id: own,
        sender_device_id: "00000000-0000-0000-0000-000000000013".parse().unwrap(),
        client_message_id: first,
        content_type: "text/plain".into(),
        body: Some("first".into()),
        created_at: "2026-12-09T00:00:01Z".into(),
        parked: false,
    };
    let (tx, incoming) = mpsc::channel(8);
    let (sent, mut sends) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        OutboundTransport {
            incoming: Mutex::new(Some(incoming)),
            sent,
        },
        HistoryChat(vec![message.clone()]),
        account,
        store,
        identity(),
        chat.outbound_signal(),
        CancellationToken::new(),
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(100), sends.recv())
            .await
            .is_err()
    );
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();
    assert_eq!(sends.recv().await.unwrap().client_message_id, first);
    assert_eq!(sends.recv().await.unwrap().client_message_id, second);
    tx.send(ServerFrame::MessageAccepted {
        request_id: Some(first.to_string().parse().unwrap()),
        payload: MessageAccepted {
            message_id: message.id,
            conversation_id: conversation,
            sequence_number: message.sequence_number,
            created_at: message.created_at,
        },
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), handle.changes.recv())
            .await
            .unwrap()
            .unwrap(),
        relay_core::chat::sync_driver::ChatChange::PendingChanged(Some(conversation))
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), handle.changes.recv())
            .await
            .unwrap()
            .unwrap(),
        relay_core::chat::sync_driver::ChatChange::MessagesChanged(conversation)
    );
    assert_eq!(chat.pending().await.unwrap()[0].client_message_id, second);
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.page(conversation, None, 10).unwrap().len(), 1);
    drop(stored);
    tx.send(ServerFrame::Error {
        request_id: Some(second.to_string().parse().unwrap()),
        payload: relay_protocol::ErrorFrame::new(relay_protocol::ErrorCode::Forbidden, "forbidden"),
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), handle.changes.recv())
            .await
            .unwrap()
            .unwrap(),
        relay_core::chat::sync_driver::ChatChange::PendingChanged(Some(conversation))
    );
    assert_eq!(
        chat.pending().await.unwrap()[0].status,
        relay_storage::PendingStatus::Failed
    );
    chat.retry(second).await.unwrap();
    let retried = tokio::time::timeout(Duration::from_secs(2), sends.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        retried.client_message_id, second,
        "manual retry must resend the same ID on the live socket"
    );
    assert_eq!(retried.body, "second");
    assert_eq!(*handle.state.borrow(), SyncState::Live);
    let third = chat.send(conversation, "third".into()).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), sends.recv())
            .await
            .unwrap()
            .unwrap()
            .client_message_id,
        third
    );
    tx.send(ServerFrame::Error {
        request_id: Some(third.to_string().parse().unwrap()),
        payload: relay_protocol::ErrorFrame::new(
            relay_protocol::ErrorCode::Unavailable,
            "unavailable",
        ),
    })
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while !matches!(*handle.state.borrow_and_update(), SyncState::Offline { .. }) {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    let pending = chat.pending().await.unwrap();
    assert_eq!(
        pending
            .iter()
            .find(|p| p.client_message_id == third)
            .unwrap()
            .status,
        relay_storage::PendingStatus::Pending
    );
}

struct ReconnectingTransport {
    connections: Mutex<std::collections::VecDeque<mpsc::Receiver<Result<ServerFrame, WsError>>>>,
    hello: mpsc::UnboundedSender<EventSeq>,
}
struct ReconnectingReceiver(mpsc::Receiver<Result<ServerFrame, WsError>>);
impl SyncTransport for ReconnectingTransport {
    type Sender = FakeSender;
    type Receiver = ReconnectingReceiver;
    async fn connect(&self, _: String) -> Result<(FakeSender, ReconnectingReceiver), WsError> {
        match self.connections.lock().await.pop_front() {
            Some(receiver) => Ok((
                FakeSender(self.hello.clone()),
                ReconnectingReceiver(receiver),
            )),
            None => Err(WsError::Transport),
        }
    }
}
impl SyncReceiver for ReconnectingReceiver {
    async fn recv(&mut self) -> Result<ServerFrame, WsError> {
        self.0
            .recv()
            .await
            .unwrap_or(Err(WsError::ConnectionClosed))
    }
    async fn close(self) {}
}

#[tokio::test]
async fn disconnect_reconnects_from_durable_cursor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .apply_batch(&[], EventSeq(7), support::stored("").user_id)
        .unwrap();
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([first, second].into()),
            hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(7)));
    first_tx.send(Err(WsError::ConnectionClosed)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
        while !matches!(*handle.state.borrow_and_update(), SyncState::Offline { .. }) {
            handle.state.changed().await.unwrap();
        }
        assert_eq!(hellos.recv().await, Some(EventSeq(7)));
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn close_codes_refresh_once_or_sign_out() {
    for (error, fail_refresh, expect_reconnect) in [
        (WsError::Unauthorized, false, true),
        (WsError::Unauthorized, true, false),
        (WsError::SessionRevoked, false, false),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
            .await
            .unwrap();
        let api = support::Fake::default();
        let account = Arc::new(AccountService::new(api.clone()));
        account.restore(support::stored("saved")).await.unwrap();
        if fail_refresh {
            api.refresh_error(CoreError::Api(HttpErrorCode::InvalidToken));
        }
        let (first_tx, first) = mpsc::channel(4);
        let (second_tx, second) = mpsc::channel(4);
        let (hello, mut hellos) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let mut handle = SyncDriver::spawn(
            ReconnectingTransport {
                connections: Mutex::new([first, second].into()),
                hello,
            },
            FakeChat,
            account,
            store,
            identity(),
            Arc::new(tokio::sync::Notify::new()),
            cancel.clone(),
        );
        assert_eq!(hellos.recv().await, Some(EventSeq(0)));
        let revoked = matches!(error, WsError::SessionRevoked);
        first_tx.send(Err(error)).await.unwrap();
        if expect_reconnect {
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(2), hellos.recv())
                    .await
                    .unwrap(),
                Some(EventSeq(0))
            );
            api.refresh_error(CoreError::Api(HttpErrorCode::Unauthorized));
            second_tx.send(Err(WsError::Unauthorized)).await.unwrap();
            tokio::time::timeout(Duration::from_secs(5), async {
                while *handle.state.borrow_and_update() != SyncState::SignedOut {
                    handle.state.changed().await.unwrap();
                }
            })
            .await
            .unwrap();
        } else {
            tokio::time::timeout(Duration::from_secs(5), async {
                while *handle.state.borrow_and_update() != SyncState::SignedOut {
                    handle.state.changed().await.unwrap();
                }
            })
            .await
            .unwrap();
            assert_eq!(hellos.recv().await, None);
        }
        assert_eq!(
            api.calls()
                .iter()
                .filter(|c| c.starts_with("refresh:"))
                .count(),
            if revoked {
                1
            } else if expect_reconnect {
                3
            } else {
                2
            }
        );
        cancel.cancel();
    }
}

#[tokio::test]
async fn close_4003_stops_and_signals_update_required() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    assert!(matches!(
        *sessions.borrow_and_update(),
        relay_core::SessionEvent::Rotated(_)
    ));
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([first, second].into()),
            hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    first_tx
        .send(Err(WsError::UnsupportedVersion))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::UpdateRequired {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(
        tokio::time::timeout(Duration::from_secs(1), handle.state.changed())
            .await
            .unwrap()
            .is_err(),
        "4003 must stop the driver"
    );
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), hellos.recv())
            .await
            .unwrap(),
        None,
        "4003 must not reconnect"
    );
    assert!(
        matches!(
            *sessions.borrow_and_update(),
            relay_core::SessionEvent::Rotated(_)
        ),
        "4003 asks for an update, not a sign-out"
    );
    cancel.cancel();
}

#[tokio::test]
async fn gap_reconnects_from_stored_cursor() {
    // `rate_limited` no longer reconnects; tests/rate_limit_pacing.rs covers it (PRO-018).
    use relay_protocol::{Event, EventType};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .apply_batch(&[], EventSeq(7), support::stored("").user_id)
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([first, second].into()),
            hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(7)));
    let frame = ServerFrame::Event(Event {
        event_seq: EventSeq(9),
        event_type: EventType::ConversationCreated,
        conversation_id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
        message_id: None,
        sequence_number: None,
        actor_id: None,
    });
    first_tx.send(Ok(frame)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let SyncState::Offline { .. } = *handle.state.borrow_and_update() {
                break;
            }
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(3), hellos.recv())
            .await
            .unwrap(),
        Some(EventSeq(7))
    );
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(7));
    assert!(stored.conversations().unwrap().is_empty());
    cancel.cancel();
}

fn identity() -> relay_core::SessionIdentity {
    let session = support::stored("");
    relay_core::SessionIdentity {
        user_id: session.user_id,
        device_id: session.device_id,
        session_id: session.session_id,
    }
}

struct UpgradeTransport {
    inner: ReconnectingTransport,
    reject: std::sync::atomic::AtomicBool,
}
impl SyncTransport for UpgradeTransport {
    type Sender = FakeSender;
    type Receiver = ReconnectingReceiver;
    async fn connect(&self, access: String) -> Result<(FakeSender, ReconnectingReceiver), WsError> {
        if self.reject.swap(false, std::sync::atomic::Ordering::SeqCst) {
            return Err(WsError::Unauthorized);
        }
        self.inner.connect(access).await
    }
}

#[tokio::test]
async fn auth_refresh_transient_retries_but_rejection_signs_out() {
    for upgrade in [false, true] {
        for error in [
            CoreError::Network,
            CoreError::Api(HttpErrorCode::Internal),
            CoreError::Api(HttpErrorCode::InvalidToken),
            CoreError::Api(HttpErrorCode::TokenReused),
            CoreError::Api(HttpErrorCode::Unauthorized),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
            let api = support::Fake::default();
            let account = Arc::new(AccountService::new(api.clone()));
            account.restore(support::stored("saved")).await.unwrap();
            let chat =
                ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
            let pending = chat
                .send(
                    "00000000-0000-0000-0000-000000000010".parse().unwrap(),
                    "queued".into(),
                )
                .await
                .unwrap();
            let (first_tx, first) = mpsc::channel(4);
            let (_second_tx, second) = mpsc::channel(4);
            let (hello, mut hellos) = mpsc::unbounded_channel();
            api.refresh_error(error);
            let cancel = CancellationToken::new();
            let mut handle = SyncDriver::spawn(
                UpgradeTransport {
                    inner: ReconnectingTransport {
                        connections: Mutex::new(if upgrade {
                            [second].into()
                        } else {
                            [first, second].into()
                        }),
                        hello,
                    },
                    reject: std::sync::atomic::AtomicBool::new(upgrade),
                },
                FakeChat,
                account.clone(),
                store,
                identity(),
                chat.outbound_signal(),
                cancel.clone(),
            );
            if !upgrade {
                assert_eq!(hellos.recv().await, Some(EventSeq(0)));
                first_tx.send(Err(WsError::Unauthorized)).await.unwrap();
            }
            let rejected = matches!(
                error,
                CoreError::Api(
                    HttpErrorCode::InvalidToken
                        | HttpErrorCode::TokenReused
                        | HttpErrorCode::Unauthorized
                )
            );
            tokio::time::timeout(Duration::from_secs(8), async {
                loop {
                    let state = handle.state.borrow_and_update().clone();
                    if rejected && state == SyncState::SignedOut {
                        break;
                    }
                    if !rejected
                        && api
                            .calls()
                            .iter()
                            .filter(|c| c.starts_with("refresh:"))
                            .count()
                            >= 2
                    {
                        assert!(
                            account.whoami().await.is_ok(),
                            "transient refresh must retain session"
                        );
                        assert!(matches!(
                            *account.session_stream().borrow(),
                            relay_core::SessionEvent::Rotated(_)
                        ));
                        assert_eq!(hellos.recv().await, Some(EventSeq(0)));
                        break;
                    }
                    handle.state.changed().await.unwrap();
                }
            })
            .await
            .unwrap();
            if rejected {
                assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
                assert_eq!(hellos.recv().await, None);
            }
            assert_eq!(chat.pending().await.unwrap()[0].client_message_id, pending);
            cancel.cancel();
        }
    }
}

#[tokio::test]
async fn failed_revoke_stops_live_driver_without_losing_pending() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
    let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    let (tx, incoming) = mpsc::channel(4);
    let (sent, mut sends) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        OutboundTransport {
            incoming: Mutex::new(Some(incoming)),
            sent,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        chat.outbound_signal(),
        CancellationToken::new(),
    );
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::Live {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    api.revoke_error(CoreError::Network);
    assert_eq!(account.logout().await, Err(CoreError::Network));
    assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(
        *account.session_stream().borrow(),
        relay_core::SessionEvent::SignedOut
    );
    let queued = chat
        .send(conversation, "keep locally".into())
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::SignedOut {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(
        handle.state.changed().await.is_err(),
        "signed-out driver must stop"
    );
    assert!(
        tx.send(ServerFrame::Unknown {
            frame_type: relay_protocol::FrameType::Unknown
        })
        .await
        .is_err(),
        "no live receiver after sign-out"
    );
    assert_eq!(
        sends.recv().await,
        None,
        "no outbound send after failed remote revoke"
    );
    assert_eq!(chat.pending().await.unwrap()[0].client_message_id, queued);
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        1
    );
}

struct EmptyConversation;
impl ChatApi for EmptyConversation {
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
        Ok(ConversationListResponse {
            conversations: vec![ConversationSummary {
                id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
                kind: ConversationKind::Direct,
                peer: ConversationPeer {
                    user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                    handle: "peer".into(),
                    deleted: false,
                },
                last_sequence: relay_domain::SequenceNumber(0),
                last_read_sequence: None,
                peer_delivered_sequence: None,
                peer_read_sequence: None,
                contact_state: None,
                created_at: "2026-12-09T00:00:00Z".into(),
            }],
            next_cursor: None,
        })
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        _: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        unreachable!("empty conversation needs no history")
    }
}

#[tokio::test]
async fn empty_conversation_event_is_committed_before_ack() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        EmptyConversation,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    let id = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    tx.send(ServerFrame::Event(relay_protocol::Event {
        event_seq: EventSeq(1),
        event_type: relay_protocol::EventType::ConversationCreated,
        conversation_id: id,
        message_id: None,
        sequence_number: None,
        actor_id: None,
    }))
    .await
    .unwrap();
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(1) },
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), hellos.recv())
            .await
            .unwrap(),
        Some(EventSeq(1))
    );
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(1));
    assert_eq!(
        stored.conversations().unwrap().len(),
        1,
        "conversation.created must materialize the empty chat before ack"
    );
    assert_eq!(stored.conversations().unwrap()[0].id, id);
    assert!(stored.page(id, None, 50).unwrap().is_empty());
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        relay_core::chat::sync_driver::ChatChange::ConversationsChanged
    );
}

struct AuthTransport {
    during_connect: Option<Arc<AccountService<support::Fake>>>,
    incoming: Mutex<Option<mpsc::Receiver<ServerFrame>>>,
    auth: mpsc::UnboundedSender<relay_protocol::AuthRefresh>,
    hello: mpsc::UnboundedSender<EventSeq>,
    connects: Arc<std::sync::atomic::AtomicUsize>,
}
struct AuthSender {
    auth: mpsc::UnboundedSender<relay_protocol::AuthRefresh>,
    hello: mpsc::UnboundedSender<EventSeq>,
}
impl SyncTransport for AuthTransport {
    type Sender = AuthSender;
    type Receiver = FakeReceiver;
    async fn connect(&self, _: String) -> Result<(AuthSender, FakeReceiver), WsError> {
        self.connects
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(account) = &self.during_connect {
            account.list_devices().await.unwrap();
        }
        Ok((
            AuthSender {
                auth: self.auth.clone(),
                hello: self.hello.clone(),
            },
            FakeReceiver(self.incoming.lock().await.take().unwrap()),
        ))
    }
}
impl SyncSender for AuthSender {
    async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
        unreachable!()
    }
    async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
        self.hello.send(hello.cursor).unwrap();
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
        self.auth.send(refresh).unwrap();
        Ok(())
    }
    async fn close(&self) -> Result<(), WsError> {
        Ok(())
    }
}
struct EpochClock;
impl relay_domain::Clock for EpochClock {
    fn now(&self) -> relay_domain::Timestamp {
        relay_domain::Timestamp(std::time::UNIX_EPOCH)
    }
}

#[tokio::test]
async fn short_expiry_rotates_in_band_and_publishes_credentials_without_reconnect() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "1970-01-01T00:00:04Z".into(),
    });
    let account = Arc::new(AccountService::with_clock(api.clone(), EpochClock));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();
    api.refresh_response(RefreshResponse {
        access_token: "live-access".into(),
        refresh_token: "live-refresh".into(),
        access_expires_at: "1970-01-01T00:15:00Z".into(),
    });
    let (tx, incoming) = mpsc::channel(4);
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let connects = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        AuthTransport {
            during_connect: None,
            incoming: Mutex::new(Some(incoming)),
            auth,
            hello,
            connects: connects.clone(),
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(
        refreshes.try_recv().is_err(),
        "must schedule refresh, not rotate immediately"
    );
    tokio::time::advance(Duration::from_millis(1100)).await;
    let refresh = tokio::time::timeout(Duration::from_secs(1), refreshes.recv())
        .await
        .expect("auth.refresh must be emitted before access expiry")
        .unwrap();
    assert_eq!(refresh.access_token, "live-access");
    assert!(start.elapsed() < Duration::from_secs(4));
    assert!(
        matches!(&*sessions.borrow_and_update(), relay_core::SessionEvent::Rotated(s) if s.refresh_token == "live-refresh")
    );
    tokio::time::advance(Duration::from_secs(3)).await;
    assert_eq!(*handle.state.borrow(), SyncState::Live);
    assert_eq!(connects.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(refreshes.try_recv().is_err());
    // An HTTP command may rotate the same session while the socket stays live.
    api.refresh_response(RefreshResponse {
        access_token: "http-access".into(),
        refresh_token: "http-refresh".into(),
        access_expires_at: "1970-01-01T00:15:00Z".into(),
    });
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    account.list_devices().await.unwrap();
    let refresh = tokio::time::timeout(Duration::from_secs(1), refreshes.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refresh.access_token, "http-access");
    assert!(
        matches!(&*sessions.borrow_and_update(), relay_core::SessionEvent::Rotated(s) if s.refresh_token == "http-refresh")
    );
    assert_eq!(connects.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn rotation_during_upgrade_reauthorizes_the_live_socket() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    api.refresh_response(RefreshResponse {
        access_token: "during-upgrade-access".into(),
        refresh_token: "during-upgrade-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    let (_tx, incoming) = mpsc::channel(4);
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, _hellos) = mpsc::unbounded_channel();
    let _handle = SyncDriver::spawn(
        AuthTransport {
            during_connect: Some(account.clone()),
            incoming: Mutex::new(Some(incoming)),
            auth,
            hello,
            connects: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    let refresh = tokio::time::timeout(Duration::from_secs(1), refreshes.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refresh.access_token, "during-upgrade-access");
}

struct RecordingTransport {
    connections: Mutex<std::collections::VecDeque<mpsc::Receiver<Result<ServerFrame, WsError>>>>,
    accesses: mpsc::UnboundedSender<String>,
    auth: mpsc::UnboundedSender<relay_protocol::AuthRefresh>,
    hello: mpsc::UnboundedSender<EventSeq>,
}
impl SyncTransport for RecordingTransport {
    type Sender = AuthSender;
    type Receiver = ReconnectingReceiver;
    async fn connect(&self, access: String) -> Result<(AuthSender, ReconnectingReceiver), WsError> {
        self.accesses.send(access).unwrap();
        match self.connections.lock().await.pop_front() {
            Some(receiver) => Ok((
                AuthSender {
                    auth: self.auth.clone(),
                    hello: self.hello.clone(),
                },
                ReconnectingReceiver(receiver),
            )),
            None => Err(WsError::Transport),
        }
    }
}

#[tokio::test]
async fn close_after_in_band_rotation_reconnects_without_another_refresh() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([first, second].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    api.refresh_response(RefreshResponse {
        access_token: "http-access".into(),
        refresh_token: "http-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    account.list_devices().await.unwrap();
    let refresh = tokio::time::timeout(Duration::from_secs(2), refreshes.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(refresh.access_token, "http-access");
    // A server that rejects the reauthorization closes with 4001.
    first_tx.send(Err(WsError::Unauthorized)).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), accesses.recv())
            .await
            .unwrap()
            .unwrap(),
        "http-access"
    );
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        2,
        "the already-rotated token is tried before spending another refresh"
    );
    cancel.cancel();
}

#[tokio::test]
async fn transient_in_band_refresh_failure_keeps_the_live_socket() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "1970-01-01T00:00:04Z".into(),
    });
    let account = Arc::new(AccountService::with_clock(api.clone(), EpochClock));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(4);
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let connects = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut handle = SyncDriver::spawn(
        AuthTransport {
            during_connect: None,
            incoming: Mutex::new(Some(incoming)),
            auth,
            hello,
            connects: connects.clone(),
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }
    api.refresh_error(CoreError::Network);
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3)).await;
    for _ in 0..10_000 {
        if api.calls().iter().any(|c| c == "refresh:initial-refresh") {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(
        api.calls().iter().any(|c| c == "refresh:initial-refresh"),
        "scheduled rotation must be attempted"
    );
    tokio::time::advance(Duration::from_secs(1)).await;
    assert_eq!(*handle.state.borrow(), SyncState::Live);
    assert_eq!(
        connects.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "a transient rotation failure must not drop a working socket"
    );
    assert!(refreshes.try_recv().is_err());
    assert!(account.whoami().await.is_ok());
}

/// `CE-043`, `PRO-020`: a 4002 close clears the local session, stops reconnecting and
/// signals sign-out at once. `GET /v1/me` would still accept the session here (as it does
/// when the server closed a replaced socket), so any confirmation step before clearing
/// makes this test fail. Pending sends stay on disk (`CE-025`).
#[tokio::test]
async fn close_4002_signs_out_without_checking_me() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();
    let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
    let pending = chat
        .send(
            "00000000-0000-0000-0000-000000000010".parse().unwrap(),
            "queued".into(),
        )
        .await
        .unwrap();
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([first, second].into()),
            hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        chat.outbound_signal(),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    first_tx.send(Err(WsError::SessionRevoked)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while *handle.state.borrow_and_update() != SyncState::SignedOut {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(
        handle.state.changed().await.is_err(),
        "the driver stops after 4002"
    );
    assert_eq!(hellos.recv().await, None, "no reconnect after 4002");
    assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
    assert_eq!(
        *sessions.borrow_and_update(),
        relay_core::SessionEvent::SignedOut,
        "sign-out is signalled to the platform"
    );
    let calls = api.calls();
    assert!(
        !calls.iter().any(|c| c.starts_with("me:")),
        "4002 must not be confirmed with GET /v1/me: {calls:?}"
    );
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("refresh:")).count(),
        1,
        "only the restore refresh; 4002 rotates nothing"
    );
    assert_eq!(chat.pending().await.unwrap()[0].client_message_id, pending);
}

/// ADR-040 (`CE-043`, `PRO-020`): `4012` stops the driver in `Replaced` with no
/// refresh, no reconnect and no sign-out; the session, cursor and pending send stay.
#[tokio::test]
async fn close_4012_stops_as_replaced_and_keeps_session_cursor_and_pending() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .apply_batch(&[], EventSeq(7), identity().user_id)
        .unwrap();
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();
    let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
    let pending = chat
        .send(
            "00000000-0000-0000-0000-000000000010".parse().unwrap(),
            "queued".into(),
        )
        .await
        .unwrap();
    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([first, second].into()),
            hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        chat.outbound_signal(),
        CancellationToken::new(),
    );
    assert_eq!(hellos.recv().await, Some(EventSeq(7)));
    first_tx.send(Err(WsError::Replaced)).await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while *handle.state.borrow_and_update() != SyncState::Replaced {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert!(
        handle.state.changed().await.is_err(),
        "the driver stops after 4012"
    );
    assert_eq!(hellos.recv().await, None, "no reconnect after 4012");
    assert_eq!(account.whoami().await, Ok(identity()));
    assert!(
        !sessions.has_changed().unwrap(),
        "4012 neither signs out nor rotates the session"
    );
    let calls = api.calls();
    assert_eq!(
        calls.iter().filter(|c| c.starts_with("refresh:")).count(),
        1,
        "only the restore refresh; 4012 refreshes nothing: {calls:?}"
    );
    assert!(
        !calls
            .iter()
            .any(|c| c.starts_with("revoke") || c.starts_with("me:"))
    );
    // A later send only queues: the stopped driver cannot pick it up.
    chat.send(
        "00000000-0000-0000-0000-000000000010".parse().unwrap(),
        "after replacement".into(),
    )
    .await
    .unwrap();
    let rows = chat.pending().await.unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|row| row.client_message_id == pending));
    assert!(
        rows.iter()
            .all(|row| row.status == relay_storage::PendingStatus::Pending)
    );
    assert_eq!(
        relay_storage::Store::open(&path, &[3; 32])
            .unwrap()
            .cursor()
            .unwrap(),
        EventSeq(7)
    );
}

struct FixedClock(std::time::SystemTime);
impl relay_domain::Clock for FixedClock {
    fn now(&self) -> relay_domain::Timestamp {
        relay_domain::Timestamp(self.0)
    }
}

#[tokio::test]
async fn cancel_during_forced_setup_refresh_completes_rotation_before_exit_and_resume_uses_replacement()
 {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();

    let (first_tx, first) = mpsc::channel(4);
    let (_second_tx, second) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([first, second].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        FakeChat,
        account.clone(),
        store.clone(),
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));

    api.refresh_response(RefreshResponse {
        access_token: "replacement-access".into(),
        refresh_token: "replacement-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    let (mut accepted_rx, release_tx) = api.gate_refresh();

    first_tx.send(Err(WsError::Unauthorized)).await.unwrap();
    let retry_in_ms = loop {
        if let SyncState::Offline { retry_in_ms } = *handle.state.borrow_and_update() {
            break retry_in_ms;
        }
        handle.state.changed().await.unwrap();
    };
    tokio::time::pause();
    tokio::time::advance(Duration::from_millis(retry_in_ms + 1)).await;
    let consumed = accepted_rx.recv().await.unwrap();
    assert_eq!(consumed, "rotated-refresh");

    // Pause/cancel arrives after server accepted the single-use refresh token.
    cancel.cancel();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }

    release_tx.send(()).unwrap();
    while handle.state.changed().await.is_ok() {}

    assert!(
        accesses.try_recv().is_err(),
        "cancelled driver must not open a new socket"
    );
    assert!(
        refreshes.try_recv().is_err(),
        "cancelled driver must not send auth.refresh"
    );
    assert!(
        matches!(
            &*sessions.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s) if s.refresh_token == "replacement-refresh"
        ),
        "replacement credentials must be committed and published before exit"
    );

    // Resuming spawns a fresh driver using the replacement credentials, never the consumed token.
    let (_resumed_tx, resumed) = mpsc::channel(4);
    let (resumed_accesses_tx, mut resumed_accesses) = mpsc::unbounded_channel();
    let (resumed_auth, _resumed_refreshes) = mpsc::unbounded_channel();
    let (resumed_hello, mut resumed_hellos) = mpsc::unbounded_channel();
    let resume_cancel = CancellationToken::new();
    let _resumed_handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([resumed].into()),
            accesses: resumed_accesses_tx,
            auth: resumed_auth,
            hello: resumed_hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        resume_cancel.clone(),
    );
    assert_eq!(resumed_accesses.recv().await.unwrap(), "replacement-access");
    assert_eq!(resumed_hellos.recv().await, Some(EventSeq(0)));
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.as_str() == "refresh:rotated-refresh")
            .count(),
        1,
        "consumed refresh token must never be submitted again on resume"
    );
    resume_cancel.cancel();
}

#[tokio::test]
async fn cancel_during_scheduled_in_band_refresh_completes_rotation_before_exit() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "1970-01-01T00:00:04Z".into(),
    });
    let account = Arc::new(AccountService::with_clock(api.clone(), EpochClock));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        FakeChat,
        account.clone(),
        store.clone(),
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "initial-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    api.refresh_response(RefreshResponse {
        access_token: "replacement-access".into(),
        refresh_token: "replacement-refresh".into(),
        access_expires_at: "1970-01-01T00:15:00Z".into(),
    });
    let (mut accepted_rx, release_tx) = api.gate_refresh();

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3)).await;
    let consumed = accepted_rx.recv().await.unwrap();
    assert_eq!(consumed, "initial-refresh");

    // Cancel arrives mid-refresh.
    cancel.cancel();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }

    release_tx.send(()).unwrap();
    while handle.state.changed().await.is_ok() {}

    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(
        refreshes.try_recv().is_err(),
        "cancelled driver must not send auth.refresh on the closing socket"
    );
    assert!(
        matches!(
            &*sessions.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s) if s.refresh_token == "replacement-refresh"
        ),
        "in-band replacement credentials must be published before exit"
    );

    // Resume never submits the consumed initial-refresh token.
    let (_resumed_tx, resumed) = mpsc::channel(4);
    let (resumed_accesses_tx, mut resumed_accesses) = mpsc::unbounded_channel();
    let (resumed_auth, _resumed_refreshes) = mpsc::unbounded_channel();
    let (resumed_hello, mut resumed_hellos) = mpsc::unbounded_channel();
    let resume_cancel = CancellationToken::new();
    let _resumed_handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([resumed].into()),
            accesses: resumed_accesses_tx,
            auth: resumed_auth,
            hello: resumed_hello,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        resume_cancel.clone(),
    );
    assert_eq!(resumed_accesses.recv().await.unwrap(), "replacement-access");
    assert_eq!(resumed_hellos.recv().await, Some(EventSeq(0)));
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.as_str() == "refresh:initial-refresh")
            .count(),
        1
    );
    resume_cancel.cancel();
}

#[tokio::test]
async fn cancel_without_in_flight_rotation_exits_promptly_and_closes_socket() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    tokio::time::pause();
    cancel.cancel();
    while handle.state.changed().await.is_ok() {}
    assert!(tx.is_closed());
    assert!(refreshes.try_recv().is_err());
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        1
    );
}

#[tokio::test]
async fn past_expiry_does_not_spin_and_still_refreshes_on_4001() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "1970-01-01T00:00:10Z".into(),
    });
    let account = Arc::new(AccountService::with_clock(
        api.clone(),
        FixedClock(std::time::UNIX_EPOCH + Duration::from_secs(100)),
    ));
    account.restore(support::stored("saved")).await.unwrap();

    let (first_tx, first) = mpsc::channel(4);
    let (second_tx, second) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([first, second].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "initial-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    first_tx
        .send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
        }))
        .await
        .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(60)).await;
    for _ in 0..32 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        1,
        "past expiry must not trigger timed refresh spin"
    );
    assert!(refreshes.try_recv().is_err());

    api.refresh_response(RefreshResponse {
        access_token: "after-4001-access".into(),
        refresh_token: "after-4001-refresh".into(),
        access_expires_at: "1970-01-01T00:00:20Z".into(),
    });
    first_tx.send(Err(WsError::Unauthorized)).await.unwrap();
    let retry_in_ms = loop {
        if let SyncState::Offline { retry_in_ms } = *handle.state.borrow_and_update() {
            break retry_in_ms;
        }
        handle.state.changed().await.unwrap();
    };
    tokio::time::advance(Duration::from_millis(retry_in_ms + 1)).await;
    assert_eq!(accesses.recv().await.unwrap(), "after-4001-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    second_tx
        .send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
        }))
        .await
        .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    tokio::time::advance(Duration::from_secs(60)).await;
    for _ in 0..32 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        2,
        "only restore + 4001 refresh, no self-sustaining timed loop"
    );
    assert!(refreshes.try_recv().is_err());
    cancel.cancel();
}

enum ChatStep<T> {
    Ready(Result<T, CoreError>),
    Gated {
        started: mpsc::UnboundedSender<()>,
        release: tokio::sync::oneshot::Receiver<Result<T, CoreError>>,
    },
}

#[derive(Default)]
struct GatedChatState {
    calls: Vec<String>,
    lists: std::collections::VecDeque<ChatStep<ConversationListResponse>>,
    histories: std::collections::VecDeque<ChatStep<ConversationMessagesResponse>>,
}

#[derive(Clone, Default)]
struct GatedChat(Arc<std::sync::Mutex<GatedChatState>>);

impl GatedChat {
    fn calls(&self) -> Vec<String> {
        self.0.lock().unwrap().calls.clone()
    }

    fn push_list(&self, result: Result<ConversationListResponse, CoreError>) {
        self.0
            .lock()
            .unwrap()
            .lists
            .push_back(ChatStep::Ready(result));
    }

    fn gate_list(
        &self,
    ) -> (
        mpsc::UnboundedReceiver<()>,
        tokio::sync::oneshot::Sender<Result<ConversationListResponse, CoreError>>,
    ) {
        let (started, started_rx) = mpsc::unbounded_channel();
        let (release_tx, release) = tokio::sync::oneshot::channel();
        self.0
            .lock()
            .unwrap()
            .lists
            .push_back(ChatStep::Gated { started, release });
        (started_rx, release_tx)
    }

    fn push_history(&self, result: Result<ConversationMessagesResponse, CoreError>) {
        self.0
            .lock()
            .unwrap()
            .histories
            .push_back(ChatStep::Ready(result));
    }

    fn gate_history(
        &self,
    ) -> (
        mpsc::UnboundedReceiver<()>,
        tokio::sync::oneshot::Sender<Result<ConversationMessagesResponse, CoreError>>,
    ) {
        let (started, started_rx) = mpsc::unbounded_channel();
        let (release_tx, release) = tokio::sync::oneshot::channel();
        self.0
            .lock()
            .unwrap()
            .histories
            .push_back(ChatStep::Gated { started, release });
        (started_rx, release_tx)
    }
}

impl ChatApi for GatedChat {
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
        access: String,
        _: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        let step = {
            let mut state = self.0.lock().unwrap();
            state.calls.push(format!("list:{access}"));
            state.lists.pop_front().expect("unexpected list call")
        };
        match step {
            ChatStep::Ready(res) => res,
            ChatStep::Gated { started, release } => {
                let _ = started.send(());
                release.await.unwrap_or(Err(CoreError::Internal))
            }
        }
    }

    async fn history(
        &self,
        access: String,
        id: ConversationId,
        _: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        let step = {
            let mut state = self.0.lock().unwrap();
            state.calls.push(format!("history:{access}:{id}"));
            state
                .histories
                .pop_front()
                .expect("unexpected history call")
        };
        match step {
            ChatStep::Ready(res) => res,
            ChatStep::Gated { started, release } => {
                let _ = started.send(());
                release.await.unwrap_or(Err(CoreError::Internal))
            }
        }
    }
}

fn test_conversation(n: u8) -> ConversationSummary {
    ConversationSummary {
        id: format!("00000000-0000-0000-0000-{n:012}").parse().unwrap(),
        kind: ConversationKind::Direct,
        peer: ConversationPeer {
            user_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
            handle: format!("peer{n}"),
            deleted: false,
        },
        last_sequence: relay_domain::SequenceNumber(1),
        last_read_sequence: None,
        peer_delivered_sequence: None,
        peer_read_sequence: None,
        contact_state: None,
        created_at: "2026-12-09T00:00:00Z".into(),
    }
}

fn test_message(n: u8) -> MessageSummary {
    MessageSummary {
        id: format!("00000000-0000-0000-0001-{n:012}").parse().unwrap(),
        client_message_id: format!("00000000-0000-0000-0002-{n:012}").parse().unwrap(),
        sender_id: "00000000-0000-0000-0000-000000000099".parse().unwrap(),
        sender_device_id: support::other_device(),
        sequence_number: relay_domain::SequenceNumber(n.into()),
        content_type: "text/plain".into(),
        body: Some(format!("message {n}")),
        created_at: format!("2026-12-09T00:00:{n:02}Z"),
        parked: false,
    }
}

/// ADR-053 §2: a chat fetched for an event is stored with the reported cursors, in the
/// transaction that is acknowledged; a server that omits them confirms nothing.
#[tokio::test]
async fn missing_chat_fetched_for_an_event_stores_reported_receipt_cursors() {
    for (reported, expected) in [(Some((3, 5, 4)), (3, 5, 4)), (None, (0, 0, 0))] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
        let account = Arc::new(AccountService::new(support::Fake::default()));
        account.restore(support::stored("saved")).await.unwrap();
        let mut summary = test_conversation(10);
        summary.last_sequence = relay_domain::SequenceNumber(6);
        if let Some((read, delivered, peer_read)) = reported {
            summary.last_read_sequence = Some(relay_domain::SequenceNumber(read));
            summary.peer_delivered_sequence = Some(relay_domain::SequenceNumber(delivered));
            summary.peer_read_sequence = Some(relay_domain::SequenceNumber(peer_read));
        }
        let id = summary.id;
        let chat = GatedChat::default();
        chat.push_list(Ok(ConversationListResponse {
            conversations: vec![summary],
            next_cursor: None,
        }));
        let (tx, incoming) = mpsc::channel(4);
        let (hello, mut hellos) = mpsc::unbounded_channel();
        let _handle = SyncDriver::spawn(
            FakeTransport {
                incoming: Mutex::new(Some(incoming)),
                hello,
            },
            chat,
            account,
            store,
            identity(),
            Arc::new(tokio::sync::Notify::new()),
            CancellationToken::new(),
        );
        assert_eq!(hellos.recv().await, Some(EventSeq(0)));
        tx.send(ServerFrame::Event(relay_protocol::Event {
            event_seq: EventSeq(1),
            event_type: relay_protocol::EventType::ConversationCreated,
            conversation_id: id,
            message_id: None,
            sequence_number: None,
            actor_id: None,
        }))
        .await
        .unwrap();
        tx.send(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: relay_protocol::SyncCaughtUp { head: EventSeq(1) },
        })
        .await
        .unwrap();
        let acked = tokio::time::timeout(Duration::from_secs(2), hellos.recv());
        assert_eq!(acked.await.unwrap(), Some(EventSeq(1)));
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        let cursors = stored.receipt_cursors(id).unwrap().unwrap();
        assert_eq!(
            (
                cursors.synced_read_sequence.0,
                cursors.peer_delivered_sequence.0,
                cursors.peer_read_sequence.0,
            ),
            expected
        );
    }
}

#[tokio::test]
async fn cancel_during_stalled_snapshot_reset_exits_promptly_without_further_chat_requests() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();

    let conv_a = test_conversation(10);
    let conv_b = test_conversation(20);
    let chat_api = GatedChat::default();
    chat_api.push_list(Ok(ConversationListResponse {
        conversations: vec![conv_a.clone(), conv_b.clone()],
        next_cursor: None,
    }));
    let (mut history_started, history_release) = chat_api.gate_history();
    chat_api.push_history(Ok(ConversationMessagesResponse {
        messages: vec![],
        next_before: None,
    }));

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        chat_api.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));

    tx.send(Ok(ServerFrame::SyncResetRequired {
        request_id: None,
        payload: SyncResetRequired {
            head: Some(EventSeq(5)),
        },
    }))
    .await
    .unwrap();
    history_started.recv().await.unwrap();

    tokio::time::pause();
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .expect("driver must retire promptly when cancelled during stalled snapshot fetch");

    assert!(
        history_release.is_closed(),
        "stalled snapshot HTTP fetch must be dropped on cancel"
    );
    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(refreshes.try_recv().is_err());
    assert!(hellos.try_recv().is_err());
    assert_eq!(
        chat_api.calls(),
        vec![
            "list:rotated-access".to_string(),
            format!("history:rotated-access:{}", conv_a.id),
        ],
        "no further conversation history requests may start after pause"
    );
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        1
    );
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(0));
    assert!(stored.conversations().unwrap().is_empty());
}

#[tokio::test]
async fn cancel_during_stalled_message_fetch_exits_promptly_without_further_chat_requests() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();

    let conv = test_conversation(10);
    let msg = test_message(1);
    let chat_api = GatedChat::default();
    let (mut history_started, history_release) = chat_api.gate_history();

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        chat_api.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    tx.send(Ok(ServerFrame::Event(relay_protocol::Event {
        event_seq: EventSeq(1),
        event_type: relay_protocol::EventType::MessageNew,
        conversation_id: conv.id,
        message_id: Some(msg.id),
        sequence_number: Some(msg.sequence_number),
        actor_id: None,
    })))
    .await
    .unwrap();
    history_started.recv().await.unwrap();

    tokio::time::pause();
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .expect("driver must retire promptly when cancelled during stalled message fetch");

    assert!(
        history_release.is_closed(),
        "stalled message fetch must be dropped on cancel"
    );
    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(refreshes.try_recv().is_err());
    assert!(hellos.try_recv().is_err());
    assert_eq!(
        chat_api.calls(),
        vec![format!("history:rotated-access:{}", conv.id)]
    );
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.starts_with("refresh:"))
            .count(),
        1
    );
}

#[tokio::test]
async fn cancel_during_stalled_batch_ensure_conversations_exits_promptly() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api));
    account.restore(support::stored("saved")).await.unwrap();

    let conv = test_conversation(10);
    let chat_api = GatedChat::default();
    let (mut list_started, list_release) = chat_api.gate_list();

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        chat_api.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "rotated-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));

    tx.send(Ok(ServerFrame::Event(relay_protocol::Event {
        event_seq: EventSeq(1),
        event_type: relay_protocol::EventType::ConversationCreated,
        conversation_id: conv.id,
        message_id: None,
        sequence_number: None,
        actor_id: None,
    })))
    .await
    .unwrap();
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(1) },
    }))
    .await
    .unwrap();
    list_started.recv().await.unwrap();

    tokio::time::pause();
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .expect("driver must retire promptly when cancelled during stalled batch preparation");

    assert!(
        list_release.is_closed(),
        "stalled batch conversation fetch must be dropped on cancel"
    );
    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(refreshes.try_recv().is_err());
    assert!(hellos.try_recv().is_err());
    assert_eq!(chat_api.calls(), vec!["list:rotated-access".to_string()]);
}

#[tokio::test]
async fn cancel_during_refresh_triggered_by_authenticated_chat_fetch_completes_rotation_and_stops_chat_work()
 {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();

    let conv = test_conversation(10);
    let msg = test_message(1);
    let chat_api = GatedChat::default();
    chat_api.push_history(Err(CoreError::Api(HttpErrorCode::Unauthorized)));
    chat_api.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg.clone()],
        next_before: None,
    }));

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        chat_api.clone(),
        account.clone(),
        store.clone(),
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "initial-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: relay_protocol::SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    while *handle.state.borrow_and_update() != SyncState::Live {
        handle.state.changed().await.unwrap();
    }

    api.refresh_response(RefreshResponse {
        access_token: "replacement-access".into(),
        refresh_token: "replacement-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    let (mut accepted_rx, release_tx) = api.gate_refresh();

    tx.send(Ok(ServerFrame::Event(relay_protocol::Event {
        event_seq: EventSeq(1),
        event_type: relay_protocol::EventType::MessageNew,
        conversation_id: conv.id,
        message_id: Some(msg.id),
        sequence_number: Some(msg.sequence_number),
        actor_id: None,
    })))
    .await
    .unwrap();

    let consumed = accepted_rx.recv().await.unwrap();
    assert_eq!(consumed, "initial-refresh");

    tokio::time::pause();
    cancel.cancel();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !release_tx.is_closed(),
        "already-started single-use refresh must not be cancelled mid-flight"
    );

    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .expect("driver must retire once in-flight refresh completes");

    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(
        refreshes.try_recv().is_err(),
        "cancelled driver must not send auth.refresh on the closing socket"
    );
    assert!(
        hellos.try_recv().is_err(),
        "cancelled driver must not send further protocol frames"
    );
    assert!(
        matches!(
            &*sessions.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s) if s.refresh_token == "replacement-refresh"
        ),
        "replacement credentials must be committed and published before exit"
    );
    assert_eq!(
        chat_api.calls(),
        vec![format!("history:initial-access:{}", conv.id)],
        "cancelled driver must not retry chat request after refresh completes"
    );

    let (_resumed_tx, resumed) = mpsc::channel(4);
    let (resumed_accesses_tx, mut resumed_accesses) = mpsc::unbounded_channel();
    let (resumed_auth, _resumed_refreshes) = mpsc::unbounded_channel();
    let (resumed_hello, mut resumed_hellos) = mpsc::unbounded_channel();
    let resume_cancel = CancellationToken::new();
    let _resumed_handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([resumed].into()),
            accesses: resumed_accesses_tx,
            auth: resumed_auth,
            hello: resumed_hello,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        resume_cancel.clone(),
    );
    assert_eq!(resumed_accesses.recv().await.unwrap(), "replacement-access");
    assert_eq!(resumed_hellos.recv().await, Some(EventSeq(0)));
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.as_str() == "refresh:initial-refresh")
            .count(),
        1,
        "consumed refresh token must never be submitted again on resume"
    );
    resume_cancel.cancel();
}

#[tokio::test]
async fn cancel_during_refresh_triggered_by_snapshot_reset_completes_rotation_and_stops_chat_work()
{
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    api.refresh_response(RefreshResponse {
        access_token: "initial-access".into(),
        refresh_token: "initial-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let mut sessions = account.session_stream();
    sessions.borrow_and_update();

    let conv = test_conversation(10);
    let chat_api = GatedChat::default();
    chat_api.push_list(Err(CoreError::Api(HttpErrorCode::Unauthorized)));
    chat_api.push_list(Ok(ConversationListResponse {
        conversations: vec![conv],
        next_cursor: None,
    }));

    let (tx, incoming) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth, mut refreshes) = mpsc::unbounded_channel();
    let (hello, mut hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([incoming].into()),
            accesses: accesses_tx,
            auth,
            hello,
        },
        chat_api.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    assert_eq!(accesses.recv().await.unwrap(), "initial-access");
    assert_eq!(hellos.recv().await, Some(EventSeq(0)));

    api.refresh_response(RefreshResponse {
        access_token: "replacement-access".into(),
        refresh_token: "replacement-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    let (mut accepted_rx, release_tx) = api.gate_refresh();

    tx.send(Ok(ServerFrame::SyncResetRequired {
        request_id: None,
        payload: SyncResetRequired {
            head: Some(EventSeq(5)),
        },
    }))
    .await
    .unwrap();

    let consumed = accepted_rx.recv().await.unwrap();
    assert_eq!(consumed, "initial-refresh");

    tokio::time::pause();
    cancel.cancel();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    assert!(
        !release_tx.is_closed(),
        "already-started single-use refresh must not be cancelled mid-flight"
    );

    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while handle.state.changed().await.is_ok() {}
    })
    .await
    .expect("driver must retire once in-flight refresh completes");

    assert!(tx.is_closed(), "cancelled driver must close the socket");
    assert!(refreshes.try_recv().is_err());
    assert!(hellos.try_recv().is_err());
    assert!(
        matches!(
            &*sessions.borrow_and_update(),
            relay_core::SessionEvent::Rotated(s) if s.refresh_token == "replacement-refresh"
        ),
        "replacement credentials must be committed and published before exit"
    );
    assert_eq!(
        chat_api.calls(),
        vec!["list:initial-access".to_string()],
        "cancelled driver must not retry snapshot list or fetch history after refresh completes"
    );
    assert_eq!(
        api.calls()
            .iter()
            .filter(|c| c.as_str() == "refresh:initial-refresh")
            .count(),
        1
    );
}

#[tokio::test(start_paused = true)]
async fn offline_restore_never_connects_empty_and_recovers_to_flush_pending() {
    use relay_domain::SequenceNumber;
    use relay_protocol::SyncCaughtUp;
    for transient in [
        CoreError::Network,
        CoreError::Internal,
        CoreError::Api(HttpErrorCode::Internal),
        CoreError::Api(HttpErrorCode::RateLimited),
    ] {
        for attempt in 0..3 {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("store.db");
            let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
            relay_storage::Store::open(&path, &[3; 32])
                .unwrap()
                .upsert_conversation(&relay_storage::ConversationRow {
                    peer_deleted: false,
                    id: conversation,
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
            let api = support::Fake::default();
            let account = Arc::new(AccountService::new(api.clone()));
            let mut sessions = account.session_stream();
            sessions.borrow_and_update();

            api.refresh_error(transient);
            let saved = support::stored("saved");
            assert_eq!(account.restore(saved.clone()).await, Ok(saved));
            assert!(!sessions.has_changed().unwrap());

            let chat =
                ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
            let pending = chat
                .send(conversation, "offline queued".into())
                .await
                .unwrap();

            // First pre-connect refresh in SyncDriver also fails transiently, forcing backoff.
            api.refresh_error(transient);

            struct OutboundAuthTransport {
                incoming: Mutex<Option<mpsc::Receiver<ServerFrame>>>,
                accesses: mpsc::UnboundedSender<String>,
                sent: mpsc::UnboundedSender<MessageSend>,
            }
            impl SyncTransport for OutboundAuthTransport {
                type Sender = OutboundSender;
                type Receiver = FakeReceiver;
                async fn connect(
                    &self,
                    access: String,
                ) -> Result<(OutboundSender, FakeReceiver), WsError> {
                    self.accesses.send(access).unwrap();
                    Ok((
                        OutboundSender(self.sent.clone()),
                        FakeReceiver(self.incoming.lock().await.take().unwrap()),
                    ))
                }
            }

            let (tx, incoming) = mpsc::channel(4);
            let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
            let (sent_tx, mut sends) = mpsc::unbounded_channel();
            let cancel = CancellationToken::new();
            let mut handle = SyncDriver::spawn(
                OutboundAuthTransport {
                    incoming: Mutex::new(Some(incoming)),
                    accesses: accesses_tx,
                    sent: sent_tx,
                },
                FakeChat,
                account.clone(),
                store,
                identity(),
                chat.outbound_signal(),
                cancel.clone(),
            );

            let first = support::within("the backoff or first connection", async {
                loop {
                    if let Ok(token) = accesses.try_recv() {
                        assert!(
                            !token.is_empty(),
                            "driver must never connect with an empty access token"
                        );
                        break None;
                    }
                    if let SyncState::Offline { retry_in_ms } = *handle.state.borrow_and_update() {
                        break Some(retry_in_ms);
                    }
                    tokio::select! {
                        token = accesses.recv() => {
                            assert!(
                                !token.unwrap().is_empty(),
                                "driver must never connect with an empty access token"
                            );
                            break None;
                        }
                        changed = handle.state.changed() => changed.unwrap(),
                    }
                }
            })
            .await;
            let retry_in_ms = match first {
                Some(retry_in_ms) if retry_in_ms > 0 => retry_in_ms,
                _ => {
                    cancel.cancel();
                    support::within("the cancelled driver to end", async {
                        while handle.state.changed().await.is_ok() {}
                    })
                    .await;
                    while let Ok(token) = accesses.try_recv() {
                        assert!(
                            !token.is_empty(),
                            "driver must never connect with an empty access token"
                        );
                    }
                    assert!(
                        attempt < 2,
                        "failed to observe a nonzero backoff for {transient:?} in 3 attempts"
                    );
                    continue;
                }
            };
            assert!(
                accesses.try_recv().is_err(),
                "driver must never connect with an empty access token"
            );
            assert!(!sessions.has_changed().unwrap());

            tokio::time::advance(Duration::from_millis(retry_in_ms + 1)).await;
            let used = support::within("the reconnect", accesses.recv())
                .await
                .unwrap();
            assert_eq!(used, "rotated-access");
            assert!(matches!(
                &*sessions.borrow_and_update(),
                relay_core::SessionEvent::Rotated(s) if s.refresh_token == "rotated-refresh"
            ));

            tx.send(ServerFrame::SyncCaughtUp {
                request_id: None,
                payload: SyncCaughtUp { head: EventSeq(0) },
            })
            .await
            .unwrap();
            support::within("sync state Live", async {
                while *handle.state.borrow_and_update() != SyncState::Live {
                    handle.state.changed().await.unwrap();
                }
            })
            .await;
            let sent = support::within("the queued send", sends.recv())
                .await
                .unwrap();
            assert_eq!(sent.client_message_id, pending);
            assert_eq!(sent.body, "offline queued");
            cancel.cancel();
            break;
        }
    }
}

#[tokio::test(start_paused = true)]
async fn offline_restore_recovery_rejection_signs_out_and_keeps_pending() {
    for rejection in [
        HttpErrorCode::Unauthorized,
        HttpErrorCode::TokenReused,
        HttpErrorCode::InvalidToken,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
        relay_storage::Store::open(&path, &[3; 32])
            .unwrap()
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conversation,
                peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
                peer_handle: "peer".into(),
                last_sequence: relay_domain::SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
        let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
        let api = support::Fake::default();
        let account = Arc::new(AccountService::new(api.clone()));
        let mut sessions = account.session_stream();
        sessions.borrow_and_update();

        api.refresh_error(CoreError::Network);
        account.restore(support::stored("saved")).await.unwrap();

        let chat = ChatService::new(FakeChat, account.clone(), identity().user_id, store.clone());
        let pending = chat
            .send(conversation, "keep on rejection".into())
            .await
            .unwrap();

        api.refresh_error(CoreError::Api(rejection));
        let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
        let (auth, _refreshes) = mpsc::unbounded_channel();
        let (hello, _hellos) = mpsc::unbounded_channel();
        let mut handle = SyncDriver::spawn(
            RecordingTransport {
                connections: Mutex::new(Default::default()),
                accesses: accesses_tx,
                auth,
                hello,
            },
            FakeChat,
            account.clone(),
            store,
            identity(),
            chat.outbound_signal(),
            CancellationToken::new(),
        );
        support::within("sync state SignedOut", async {
            while *handle.state.borrow_and_update() != SyncState::SignedOut {
                handle.state.changed().await.unwrap();
            }
        })
        .await;
        let ended = support::within("the driver to stop", handle.state.changed()).await;
        assert!(ended.is_err());
        assert!(accesses.try_recv().is_err());
        assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
        assert_eq!(
            *sessions.borrow_and_update(),
            relay_core::SessionEvent::SignedOut
        );
        assert_eq!(chat.pending().await.unwrap()[0].client_message_id, pending);
        assert_eq!(chat.conversations().await.unwrap().len(), 1);
    }
}

/// AccountApi wrapper whose `refresh` completes synchronously without yielding,
/// allowing `A -> B -> A` to coalesce in `AccountService`'s watch channel before
/// an existing `SyncDriver` task polls again.
#[derive(Clone)]
struct NoYieldAccountApi(support::Fake);

impl relay_core::AccountApi for NoYieldAccountApi {
    async fn delete_account(
        &self,
        access: String,
        body: relay_core::http::AccountDeletionRequest,
    ) -> Result<relay_core::http::AccountDeletionStatus, CoreError> {
        self.0.delete_account(access, body).await
    }
    async fn register(&self, body: RegisterRequest) -> Result<(), CoreError> {
        self.0.register(body).await
    }
    async fn verify_email(&self, body: VerifyEmailRequest) -> Result<(), CoreError> {
        self.0.verify_email(body).await
    }
    async fn resend_verification(&self, body: VerifyEmailResendRequest) -> Result<(), CoreError> {
        self.0.resend_verification(body).await
    }
    async fn me(&self, access: String) -> Result<MeResponse, CoreError> {
        self.0.me(access).await
    }
    async fn login(&self, body: LoginRequest) -> Result<LoginResponse, CoreError> {
        self.0.login(body).await
    }
    async fn refresh(&self, body: RefreshRequest) -> Result<RefreshResponse, CoreError> {
        Ok(RefreshResponse {
            access_token: format!("access-for-{}", body.refresh_token),
            refresh_token: format!("rotated-{}", body.refresh_token),
            access_expires_at: "2099-01-01T00:00:00Z".into(),
        })
    }
    async fn list_devices(&self, access: String) -> Result<DeviceListResponse, CoreError> {
        self.0.list_devices(access).await
    }
    async fn revoke_device(
        &self,
        access: String,
        id: relay_core::DeviceId,
    ) -> Result<(), CoreError> {
        self.0.revoke_device(access, id).await
    }
    async fn lookup(
        &self,
        access: String,
        handle: String,
    ) -> Result<UserLookupResponse, CoreError> {
        self.0.lookup(access, handle).await
    }
    async fn forgot_password(&self, body: PasswordResetRequest) -> Result<(), CoreError> {
        self.0.forgot_password(body).await
    }
    async fn reset_password(&self, body: PasswordResetConfirm) -> Result<(), CoreError> {
        self.0.reset_password(body).await
    }
}

#[tokio::test]
async fn coalesced_a_b_a_stops_old_driver_before_poll() {
    use relay_protocol::SyncCaughtUp;
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let account = Arc::new(AccountService::new(NoYieldAccountApi(
        support::Fake::default(),
    )));
    let session_a = support::stored("refresh-a1");
    let mut session_b = support::stored("refresh-b");
    session_b.user_id = "00000000-0000-0000-0000-000000000091".parse().unwrap();
    session_b.session_id = "00000000-0000-0000-0000-000000000092".parse().unwrap();

    account.restore(session_a.clone()).await.unwrap();

    let (tx_a, rx_a) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth_tx, _auths) = mpsc::unbounded_channel();
    let (hello_tx, _hellos) = mpsc::unbounded_channel();
    let cancel_a = CancellationToken::new();
    let mut handle_a = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([rx_a].into()),
            accesses: accesses_tx.clone(),
            auth: auth_tx.clone(),
            hello: hello_tx.clone(),
        },
        FakeChat,
        account.clone(),
        store.clone(),
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel_a.clone(),
    );
    let access = support::within("a connection", accesses.recv()).await;
    assert_eq!(access.unwrap(), "access-for-refresh-a1");
    tx_a.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        support::within("sync state Live", async {
            while *handle_a.state.borrow_and_update() != SyncState::Live {
                handle_a.state.changed().await.unwrap();
            }
        })
        .await;
    })
    .await
    .unwrap();

    // Coalesce A -> B -> A with zero yields before `driver_a` polls again.
    account.restore(session_b).await.unwrap();
    let session_a2 = support::stored("refresh-a2");
    account.restore(session_a2).await.unwrap();

    tokio::time::timeout(Duration::from_secs(2), async {
        while handle_a.state.changed().await.is_ok() {}
    })
    .await
    .unwrap();
    assert!(
        tx_a.is_closed(),
        "coalesced A -> B -> A must stop A's old driver"
    );

    // Exactly one new driver for the new A generation connects and reaches Live.
    let (tx_a2, rx_a2) = mpsc::channel(4);
    let cancel_a2 = CancellationToken::new();
    let mut handle_a2 = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([rx_a2].into()),
            accesses: accesses_tx,
            auth: auth_tx,
            hello: hello_tx,
        },
        FakeChat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel_a2.clone(),
    );
    let access = support::within("a connection", accesses.recv()).await;
    assert_eq!(access.unwrap(), "access-for-refresh-a2");
    tx_a2
        .send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(0) },
        }))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        support::within("sync state Live", async {
            while *handle_a2.state.borrow_and_update() != SyncState::Live {
                handle_a2.state.changed().await.unwrap();
            }
        })
        .await;
    })
    .await
    .unwrap();
    cancel_a2.cancel();
}

#[tokio::test]
async fn token_rotation_does_not_restart_driver() {
    use relay_protocol::SyncCaughtUp;
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let api = support::Fake::default();
    let account = Arc::new(AccountService::new(api.clone()));
    account.restore(support::stored("saved")).await.unwrap();

    let (tx, rx) = mpsc::channel(4);
    let (accesses_tx, mut accesses) = mpsc::unbounded_channel();
    let (auth_tx, mut auths) = mpsc::unbounded_channel();
    let (hello_tx, _hellos) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        RecordingTransport {
            connections: Mutex::new([rx].into()),
            accesses: accesses_tx,
            auth: auth_tx,
            hello: hello_tx,
        },
        FakeChat,
        account.clone(),
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    let access = support::within("a connection", accesses.recv()).await;
    assert_eq!(access.unwrap(), "rotated-access");
    tx.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    }))
    .await
    .unwrap();
    tokio::time::timeout(Duration::from_secs(2), async {
        support::within("sync state Live", async {
            while *handle.state.borrow_and_update() != SyncState::Live {
                handle.state.changed().await.unwrap();
            }
        })
        .await;
    })
    .await
    .unwrap();

    api.device_errors([CoreError::Api(HttpErrorCode::Unauthorized)]);
    api.refresh_response(RefreshResponse {
        access_token: "fresh-access".into(),
        refresh_token: "fresh-refresh".into(),
        access_expires_at: "2099-01-01T00:00:00Z".into(),
    });
    account.list_devices().await.unwrap();

    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), auths.recv())
            .await
            .unwrap()
            .unwrap()
            .access_token,
        "fresh-access"
    );
    assert!(accesses.try_recv().is_err(), "rotation must not reconnect");
    assert!(!tx.is_closed(), "rotation must keep existing socket open");
    assert_eq!(*handle.state.borrow_and_update(), SyncState::Live);
    cancel.cancel();
}

#[tokio::test]
async fn empty_catchup_reacks_nonzero_cursor_and_receipt_events_advance_cursor() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let own = support::stored("").user_id;
    let peer = "00000000-0000-0000-0000-000000000011".parse().unwrap();
    let conversation = "00000000-0000-0000-0000-000000000010".parse().unwrap();
    {
        let mut store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store.apply_batch(&[], EventSeq(5), own).unwrap();
    }
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let chat = GatedChat::default();
    for _ in 0..4 {
        chat.push_list(Ok(ConversationListResponse {
            conversations: Vec::new(),
            next_cursor: None,
        }));
    }
    let mut handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    // Initial sync.hello(5).
    assert_eq!(sent.recv().await, Some(EventSeq(5)));
    // Empty catch-up must re-acknowledge cursor 5.
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(5) },
    })
    .await
    .unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(2), sent.recv())
            .await
            .unwrap(),
        Some(EventSeq(5))
    );
    tokio::time::timeout(Duration::from_secs(2), async {
        while *handle.state.borrow_and_update() != SyncState::Live {
            handle.state.changed().await.unwrap();
        }
    })
    .await
    .unwrap();

    // Receipt events (with and without actor_id) and unknown events advance the cursor cleanly.
    for (seq, kind, actor) in [
        (6, EventType::MessageDelivered, Some(peer)),
        (7, EventType::MessageRead, Some(peer)),
        (8, EventType::MessageRead, Some(own)),
        (9, EventType::MessageDelivered, None),
        (10, EventType::Unknown, Some(peer)),
    ] {
        tx.send(ServerFrame::Event(Event {
            event_seq: EventSeq(seq),
            event_type: kind,
            conversation_id: conversation,
            message_id: None,
            sequence_number: Some(SequenceNumber(seq)),
            actor_id: actor,
        }))
        .await
        .unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), sent.recv())
                .await
                .unwrap(),
            Some(EventSeq(seq))
        );
    }
    cancel.cancel();
    drop(handle);
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(10));
}

#[tokio::test(start_paused = true)]
async fn receipt_batch_commits_atomically_survives_crash_before_ack_and_gap_resyncs() {
    use relay_core::chat::sync_driver::ChatChange;
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    type AckFailConn = (bool, mpsc::Receiver<Result<ServerFrame, WsError>>);

    struct AckFailTransport {
        connections: Mutex<std::collections::VecDeque<AckFailConn>>,
        frames_tx: mpsc::UnboundedSender<(&'static str, EventSeq)>,
    }
    struct AckFailSender {
        fail_ack: bool,
        frames_tx: mpsc::UnboundedSender<(&'static str, EventSeq)>,
    }
    impl SyncTransport for AckFailTransport {
        type Sender = AckFailSender;
        type Receiver = ReconnectingReceiver;
        async fn connect(&self, _: String) -> Result<(Self::Sender, Self::Receiver), WsError> {
            let (fail_ack, rx) = self
                .connections
                .lock()
                .await
                .pop_front()
                .ok_or(WsError::Transport)?;
            Ok((
                AckFailSender {
                    fail_ack,
                    frames_tx: self.frames_tx.clone(),
                },
                ReconnectingReceiver(rx),
            ))
        }
    }
    impl SyncSender for AckFailSender {
        async fn send_message(&self, _: MessageSend) -> Result<String, WsError> {
            unreachable!()
        }
        async fn send_hello(&self, hello: SyncHello) -> Result<(), WsError> {
            self.frames_tx.send(("hello", hello.cursor)).unwrap();
            Ok(())
        }
        async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
            if self.fail_ack {
                Err(WsError::ConnectionClosed)
            } else {
                self.frames_tx.send(("ack", ack.cursor)).unwrap();
                Ok(())
            }
        }
        async fn send_conversation_read(
            &self,
            _: relay_protocol::ConversationRead,
        ) -> Result<String, WsError> {
            unreachable!()
        }
        async fn send_auth_refresh(&self, _: relay_protocol::AuthRefresh) -> Result<(), WsError> {
            unreachable!()
        }
        async fn close(&self) -> Result<(), WsError> {
            Ok(())
        }
    }

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let own = identity().user_id;
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let unknown: relay_domain::UserId = "00000000-0000-0000-0000-000000000777".parse().unwrap();
    let conv_summary = test_conversation(10);
    let conv = conv_summary.id;
    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conv,
                peer_user_id: peer,
                peer_handle: "peer".into(),
                last_sequence: SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let msg1 = test_message(1);
    let msg2 = test_message(2);
    let chat = GatedChat::default();
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg1.clone()],
        next_before: None,
    }));
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg2.clone()],
        next_before: None,
    }));
    // Best-effort refresh for unknown/missing actor events in the batch.
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![conv_summary.clone()],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();

    // First run: connection 1 receives a gap (seq 2 at cursor 0), resyncs; connection 2
    // commits a mixed message + receipt batch, announces changes, and crashes before ack.
    let (tx1, rx1) = mpsc::channel(8);
    let (tx2, rx2) = mpsc::channel(16);
    let (frames_tx, mut frames) = mpsc::unbounded_channel();
    let cancel1 = CancellationToken::new();
    let mut handle1 = SyncDriver::spawn(
        AckFailTransport {
            connections: Mutex::new([(false, rx1), (true, rx2)].into()),
            frames_tx: frames_tx.clone(),
        },
        chat.clone(),
        account.clone(),
        store.clone(),
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel1.clone(),
    );

    assert_eq!(
        support::within("initial hello", frames.recv()).await,
        Some(("hello", EventSeq(0)))
    );
    // Out-of-order receipt event (gap: expected 1, got 2): discarded, no receipt/cursor advance.
    tx1.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(2),
        event_type: EventType::MessageDelivered,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(9)),
        actor_id: Some(peer),
    })))
    .await
    .unwrap();
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(
        support::within("gap resync hello", frames.recv()).await,
        Some(("hello", EventSeq(0)))
    );
    {
        let s = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(s.cursor().unwrap(), EventSeq(0));
        let c = s.receipt_cursors(conv).unwrap().unwrap();
        assert_eq!(
            (
                c.synced_read_sequence.0,
                c.peer_delivered_sequence.0,
                c.peer_read_sequence.0
            ),
            (0, 0, 0)
        );
    }

    // Batch on connection 2: msg1, msg2, peer delivered 2, peer read 1, own read 2, own delivered 2,
    // unknown actor read 2, missing actor delivered 2.
    for ev in [
        Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageNew,
            conversation_id: conv,
            message_id: Some(msg1.id),
            sequence_number: Some(msg1.sequence_number),
            actor_id: None,
        },
        Event {
            event_seq: EventSeq(2),
            event_type: EventType::MessageNew,
            conversation_id: conv,
            message_id: Some(msg2.id),
            sequence_number: Some(msg2.sequence_number),
            actor_id: None,
        },
        Event {
            event_seq: EventSeq(3),
            event_type: EventType::MessageDelivered,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(2)),
            actor_id: Some(peer),
        },
        Event {
            event_seq: EventSeq(4),
            event_type: EventType::MessageRead,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(1)),
            actor_id: Some(peer),
        },
        Event {
            event_seq: EventSeq(5),
            event_type: EventType::MessageRead,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(2)),
            actor_id: Some(own),
        },
        Event {
            event_seq: EventSeq(6),
            event_type: EventType::MessageDelivered,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(9)),
            actor_id: Some(own),
        },
        Event {
            event_seq: EventSeq(7),
            event_type: EventType::MessageRead,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(9)),
            actor_id: Some(unknown),
        },
        Event {
            event_seq: EventSeq(8),
            event_type: EventType::MessageDelivered,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(9)),
            actor_id: None,
        },
    ] {
        tx2.send(Ok(ServerFrame::Event(ev))).await.unwrap();
    }
    tx2.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(8) },
    }))
    .await
    .unwrap();

    // Changes are emitted right after the single transaction commits, before send_ack fails.
    assert_eq!(
        support::within("messages changed", handle1.changes.recv())
            .await
            .unwrap(),
        ChatChange::MessagesChanged(conv)
    );
    assert_eq!(
        support::within("conversations changed", handle1.changes.recv())
            .await
            .unwrap(),
        ChatChange::ConversationsChanged
    );
    // Simulate process crash right as send_ack fails (before any ack leaves).
    tx2.send(Err(WsError::Closed(4010))).await.unwrap();
    cancel1.cancel();
    drop(handle1);
    assert!(frames.try_recv().is_err());

    // Verify durable SQLite state right after crash before ack.
    {
        let reopened = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(reopened.cursor().unwrap(), EventSeq(8));
        assert_eq!(reopened.page(conv, None, 10).unwrap().len(), 2);
        let c = reopened.receipt_cursors(conv).unwrap().unwrap();
        assert_eq!(
            (
                c.synced_read_sequence.0,
                c.peer_delivered_sequence.0,
                c.peer_read_sequence.0
            ),
            (2, 2, 1)
        );
        let ov = reopened.overview(own, None, conv).unwrap().unwrap();
        assert_eq!(ov.last_read_sequence.0, 2);
        assert_eq!(ov.unread_count, 0);
    }

    // Second run (restart): resumes from committed cursor 8, re-acks 8, ignores descending
    // receipts, and advances on higher peer read while keeping unknown actors ignored.
    let (tx3, rx3) = mpsc::channel(8);
    let cancel2 = CancellationToken::new();
    let mut handle2 = SyncDriver::spawn(
        AckFailTransport {
            connections: Mutex::new([(false, rx3)].into()),
            frames_tx,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel2.clone(),
    );
    assert_eq!(
        support::within("restart hello", frames.recv()).await,
        Some(("hello", EventSeq(8)))
    );
    tx3.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(8) },
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("restart re-ack", frames.recv()).await,
        Some(("ack", EventSeq(8)))
    );
    // Live descending peer delivery (1 < 2) and higher peer read (2 > 1).
    tx3.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(9),
        event_type: EventType::MessageDelivered,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(1)),
        actor_id: Some(peer),
    })))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 9", frames.recv()).await,
        Some(("ack", EventSeq(9)))
    );
    assert_eq!(
        support::within(
            "descending receipt emits no MessagesChanged",
            handle2.changes.recv()
        )
        .await
        .unwrap(),
        ChatChange::ConversationsChanged
    );
    tx3.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(10),
        event_type: EventType::MessageRead,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(2)),
        actor_id: Some(peer),
    })))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 10", frames.recv()).await,
        Some(("ack", EventSeq(10)))
    );
    assert_eq!(
        support::within("peer read change", handle2.changes.recv())
            .await
            .unwrap(),
        ChatChange::MessagesChanged(conv)
    );
    assert_eq!(
        support::within("peer read conv change", handle2.changes.recv())
            .await
            .unwrap(),
        ChatChange::ConversationsChanged
    );
    cancel2.cancel();
    drop(handle2);

    let final_store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(final_store.cursor().unwrap(), EventSeq(10));
    let c = final_store.receipt_cursors(conv).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (2, 2, 2)
    );
}

#[tokio::test(start_paused = true)]
async fn failed_receipt_batch_stores_nothing_acks_nothing_and_announces_no_change() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let own = identity().user_id;
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let conv_summary = test_conversation(10);
    let conv = conv_summary.id;
    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conv,
                peer_user_id: peer,
                peer_handle: "peer".into(),
                last_sequence: SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();

    let msg1 = test_message(1);
    let chat = GatedChat::default();
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg1.clone()],
        next_before: None,
    }));

    let (tx1, rx1) = mpsc::channel(8);
    let (tx2, rx2) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([rx1, rx2].into()),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello 1", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx1.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageNew,
        conversation_id: conv,
        message_id: Some(msg1.id),
        sequence_number: Some(msg1.sequence_number),
        actor_id: None,
    })))
    .await
    .unwrap();
    tx1.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(2),
        event_type: EventType::MessageDelivered,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(1)),
        actor_id: Some(peer),
    })))
    .await
    .unwrap();
    tx1.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(3),
        event_type: EventType::MessageRead,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(1)),
        actor_id: Some(own),
    })))
    .await
    .unwrap();
    // Unencodable sequence forces SQLite batch failure after the message and earlier receipts.
    tx1.send(Ok(ServerFrame::Event(Event {
        event_seq: EventSeq(4),
        event_type: EventType::MessageRead,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(u64::MAX)),
        actor_id: Some(peer),
    })))
    .await
    .unwrap();
    tx1.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(4) },
    }))
    .await
    .unwrap();

    // Must reconnect from 0 without sending ack or announcing any change.
    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(
        support::within("reconnect hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    assert!(handle.changes.try_recv().is_err());
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(0));
    assert!(stored.page(conv, None, 10).unwrap().is_empty());
    let c = stored.receipt_cursors(conv).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (0, 0, 0)
    );
    drop(tx2);
    cancel.cancel();
}

#[tokio::test]
async fn missing_chat_receipt_resolves_conversation_and_unknown_actor_refreshes_summary() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let own = identity().user_id;
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let unknown: relay_domain::UserId = "00000000-0000-0000-0000-000000000777".parse().unwrap();
    let mut summary = test_conversation(10);
    summary.last_sequence = SequenceNumber(6);
    summary.peer.user_id = peer;
    let conv = summary.id;

    let mut refreshed = summary.clone();
    refreshed.peer_delivered_sequence = Some(SequenceNumber(5));
    refreshed.peer_read_sequence = Some(SequenceNumber(4));

    let chat = GatedChat::default();
    // 1) Missing conversation resolved before committing peer delivery (seq 3).
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![summary],
        next_cursor: None,
    }));
    // 2) Unknown actor refreshes summary when possible (advances peer_delivered to 5, peer_read to 4).
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![refreshed],
        next_cursor: None,
    }));
    // 3) Missing actor when summary refresh fails still advances event_cursor without inventing state.
    chat.push_list(Err(CoreError::Network));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageDelivered,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(3)),
        actor_id: Some(peer),
    }))
    .await
    .unwrap();
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(1) },
    })
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 1", sent.recv()).await,
        Some(EventSeq(1))
    );

    // Unknown actor: does not attribute 6 to peer, refreshes summary to (0, 5, 4).
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(2),
        event_type: EventType::MessageRead,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(6)),
        actor_id: Some(unknown),
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 2", sent.recv()).await,
        Some(EventSeq(2))
    );

    // Missing actor with failing summary refresh: does not attribute 6, still advances cursor to 3.
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(3),
        event_type: EventType::MessageDelivered,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(6)),
        actor_id: None,
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 3", sent.recv()).await,
        Some(EventSeq(3))
    );

    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(3));
    let c = stored.receipt_cursors(conv).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (0, 5, 4)
    );
    let ov = stored.overview(own, None, conv).unwrap().unwrap();
    assert_eq!(ov.last_read_sequence.0, 0);
    cancel.cancel();
}

#[tokio::test]
async fn unknown_actor_refreshes_at_most_once_per_connection() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let unknown: relay_domain::UserId = "00000000-0000-0000-0000-000000000777".parse().unwrap();
    let mut summary = test_conversation(10);
    summary.last_sequence = SequenceNumber(8);
    summary.peer.user_id = peer;
    let conv = summary.id;
    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conv,
                peer_user_id: peer,
                peer_handle: "peer".into(),
                last_sequence: SequenceNumber(8),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let mut refreshed = summary.clone();
    refreshed.peer_delivered_sequence = Some(SequenceNumber(5));

    let chat = GatedChat::default();
    // Only one list response is pushed; any second list call panics.
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![refreshed],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();

    for (seq, kind) in [
        (1, EventType::MessageRead),
        (2, EventType::MessageDelivered),
        (3, EventType::MessageRead),
    ] {
        tx.send(ServerFrame::Event(Event {
            event_seq: EventSeq(seq),
            event_type: kind,
            conversation_id: conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(8)),
            actor_id: Some(unknown),
        }))
        .await
        .unwrap();
        assert_eq!(
            support::within("ack", sent.recv()).await,
            Some(EventSeq(seq))
        );
    }

    assert_eq!(chat.calls().len(), 1);
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(3));
    let c = stored.receipt_cursors(conv).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (0, 5, 0)
    );
    cancel.cancel();
}

#[tokio::test]
async fn best_effort_refresh_does_not_hide_ended_session() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp, http::HttpErrorCode};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let unknown: relay_domain::UserId = "00000000-0000-0000-0000-000000000777".parse().unwrap();
    let conv = test_conversation(10).id;
    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: conv,
                peer_user_id: peer,
                peer_handle: "peer".into(),
                last_sequence: SequenceNumber(8),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let chat = GatedChat::default();
    let (mut started, release) = chat.gate_list();

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let fake_account = support::Fake::default();
    let account = Arc::new(AccountService::new(fake_account.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    fake_account.refresh_error(CoreError::Api(HttpErrorCode::Unauthorized));
    let (tx, incoming) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let mut handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(0) },
    })
    .await
    .unwrap();
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageRead,
        conversation_id: conv,
        message_id: None,
        sequence_number: Some(SequenceNumber(8)),
        actor_id: Some(unknown),
    }))
    .await
    .unwrap();

    support::within("list started", started.recv())
        .await
        .unwrap();
    let _ = release.send(Err(CoreError::Api(HttpErrorCode::Unauthorized)));

    support::within("signed out", async {
        while *handle.state.borrow_and_update() != SyncState::SignedOut {
            handle.state.changed().await.unwrap();
        }
    })
    .await;
    assert!(sent.try_recv().is_err());
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(0));
    cancel.cancel();
}

#[derive(Clone, Copy)]
enum ListLoopMode {
    Repeating,
    Endless,
}

struct ScriptedListChat {
    mode: ListLoopMode,
    max_calls: usize,
    pages_before_match: usize,
    match_summary: Option<ConversationSummary>,
    other_summary: ConversationSummary,
    messages: Mutex<std::collections::VecDeque<MessageSummary>>,
    list_calls: Mutex<Vec<Option<String>>>,
}

impl ScriptedListChat {
    fn new(
        mode: ListLoopMode,
        max_calls: usize,
        pages_before_match: usize,
        match_summary: Option<ConversationSummary>,
    ) -> Self {
        Self {
            mode,
            max_calls,
            pages_before_match,
            match_summary,
            other_summary: test_conversation(99),
            messages: Mutex::new(Default::default()),
            list_calls: Mutex::new(Vec::new()),
        }
    }

    async fn push_message(&self, msg: MessageSummary) {
        self.messages.lock().await.push_back(msg);
    }

    async fn list_calls(&self) -> Vec<Option<String>> {
        self.list_calls.lock().await.clone()
    }
}

impl ChatApi for ScriptedListChat {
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
        let mut calls = self.list_calls.lock().await;
        let call_index = calls.len();
        calls.push(cursor);
        assert!(
            call_index < self.max_calls,
            "list_conversations exceeded {max} calls (looped on {mode})",
            max = self.max_calls,
            mode = match self.mode {
                ListLoopMode::Repeating => "repeating cursor",
                ListLoopMode::Endless => "endless list",
            }
        );
        let conversations = if call_index + 1 == self.pages_before_match {
            self.match_summary.iter().cloned().collect()
        } else {
            vec![self.other_summary.clone()]
        };
        let next_cursor = Some(match self.mode {
            ListLoopMode::Repeating => "same-cursor".to_string(),
            ListLoopMode::Endless => format!("page-{}", call_index + 1),
        });
        Ok(ConversationListResponse {
            conversations,
            next_cursor,
        })
    }

    async fn history(
        &self,
        _: String,
        _: ConversationId,
        _: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        let msg = self
            .messages
            .lock()
            .await
            .pop_front()
            .expect("unexpected history call");
        Ok(ConversationMessagesResponse {
            messages: vec![msg],
            next_before: None,
        })
    }
}

#[tokio::test]
async fn optional_receipt_refresh_reads_one_page_for_repeating_or_endless_list() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let missing_conv = test_conversation(10).id;

    for mode in [ListLoopMode::Repeating, ListLoopMode::Endless] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
        let account = Arc::new(AccountService::new(support::Fake::default()));
        account.restore(support::stored("saved")).await.unwrap();

        let chat = Arc::new(ScriptedListChat::new(mode, 1, 0, None));
        struct ArcChat(Arc<ScriptedListChat>);
        impl ChatApi for ArcChat {
            async fn conversation(
                &self,
                _: String,
                _: relay_domain::ConversationId,
            ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError>
            {
                Err(relay_core::CoreError::Network)
            }
            async fn open_direct(
                &self,
                a: String,
                b: String,
            ) -> Result<ConversationSummary, CoreError> {
                self.0.open_direct(a, b).await
            }
            async fn list_conversations(
                &self,
                a: String,
                c: Option<String>,
            ) -> Result<ConversationListResponse, CoreError> {
                self.0.list_conversations(a, c).await
            }
            async fn history(
                &self,
                a: String,
                id: ConversationId,
                q: HistoryQuery,
            ) -> Result<ConversationMessagesResponse, CoreError> {
                self.0.history(a, id, q).await
            }
        }

        let (tx, incoming) = mpsc::channel(8);
        let (hello, mut sent) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let _handle = SyncDriver::spawn(
            FakeTransport {
                incoming: Mutex::new(Some(incoming)),
                hello,
            },
            ArcChat(chat.clone()),
            account,
            store,
            identity(),
            Arc::new(tokio::sync::Notify::new()),
            cancel.clone(),
        );

        assert_eq!(
            support::within("hello", sent.recv()).await,
            Some(EventSeq(0))
        );
        tx.send(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageDelivered,
            conversation_id: missing_conv,
            message_id: None,
            sequence_number: Some(SequenceNumber(4)),
            actor_id: Some(peer),
        }))
        .await
        .unwrap();
        tx.send(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        })
        .await
        .unwrap();

        assert_eq!(
            support::within("ack 1", sent.recv()).await,
            Some(EventSeq(1))
        );
        assert_eq!(chat.list_calls().await, vec![None]);
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(1));
        assert_eq!(stored.receipt_cursors(missing_conv).unwrap(), None);
        cancel.cancel();
    }
}

#[tokio::test(start_paused = true)]
async fn required_message_lookup_fails_on_repeated_cursor_and_stops_when_found_on_endless_list() {
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    struct ArcChat(Arc<ScriptedListChat>);
    impl ChatApi for ArcChat {
        async fn conversation(
            &self,
            _: String,
            _: relay_domain::ConversationId,
        ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError> {
            Err(relay_core::CoreError::Network)
        }
        async fn open_direct(
            &self,
            a: String,
            b: String,
        ) -> Result<ConversationSummary, CoreError> {
            self.0.open_direct(a, b).await
        }
        async fn list_conversations(
            &self,
            a: String,
            c: Option<String>,
        ) -> Result<ConversationListResponse, CoreError> {
            self.0.list_conversations(a, c).await
        }
        async fn history(
            &self,
            a: String,
            id: ConversationId,
            q: HistoryQuery,
        ) -> Result<ConversationMessagesResponse, CoreError> {
            self.0.history(a, id, q).await
        }
    }

    // 1. Required path + repeating cursor: fails batch via existing error path without looping.
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
        let account = Arc::new(AccountService::new(support::Fake::default()));
        account.restore(support::stored("saved")).await.unwrap();

        let missing_conv = test_conversation(10);
        let msg = test_message(1);
        let chat = Arc::new(ScriptedListChat::new(ListLoopMode::Repeating, 2, 0, None));
        chat.push_message(msg.clone()).await;

        let (tx1, rx1) = mpsc::channel(8);
        let (tx2, rx2) = mpsc::channel(8);
        let (hello, mut sent) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let _handle = SyncDriver::spawn(
            ReconnectingTransport {
                connections: Mutex::new([rx1, rx2].into()),
                hello,
            },
            ArcChat(chat.clone()),
            account,
            store,
            identity(),
            Arc::new(tokio::sync::Notify::new()),
            cancel.clone(),
        );

        assert_eq!(
            support::within("hello 1", sent.recv()).await,
            Some(EventSeq(0))
        );
        tx1.send(Ok(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageNew,
            conversation_id: missing_conv.id,
            message_id: Some(msg.id),
            sequence_number: Some(msg.sequence_number),
            actor_id: None,
        })))
        .await
        .unwrap();
        tx1.send(Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        }))
        .await
        .unwrap();

        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(
            support::within("reconnect hello after repeated cursor", sent.recv()).await,
            Some(EventSeq(0))
        );
        assert_eq!(
            chat.list_calls().await,
            vec![None, Some("same-cursor".to_string())]
        );
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(0));
        assert!(stored.page(missing_conv.id, None, 10).unwrap().is_empty());
        drop(tx2);
        cancel.cancel();
    }

    // 2. Required path + endless list: follows pages until missing conversation is found, then stops.
    {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("store.db");
        let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
        let account = Arc::new(AccountService::new(support::Fake::default()));
        account.restore(support::stored("saved")).await.unwrap();

        let missing_conv = test_conversation(10);
        let msg = test_message(1);
        let chat = Arc::new(ScriptedListChat::new(
            ListLoopMode::Endless,
            2,
            2,
            Some(missing_conv.clone()),
        ));
        chat.push_message(msg.clone()).await;

        let (tx, incoming) = mpsc::channel(8);
        let (hello, mut sent) = mpsc::unbounded_channel();
        let cancel = CancellationToken::new();
        let _handle = SyncDriver::spawn(
            FakeTransport {
                incoming: Mutex::new(Some(incoming)),
                hello,
            },
            ArcChat(chat.clone()),
            account,
            store,
            identity(),
            Arc::new(tokio::sync::Notify::new()),
            cancel.clone(),
        );

        assert_eq!(
            support::within("hello", sent.recv()).await,
            Some(EventSeq(0))
        );
        tx.send(ServerFrame::Event(Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageNew,
            conversation_id: missing_conv.id,
            message_id: Some(msg.id),
            sequence_number: Some(msg.sequence_number),
            actor_id: None,
        }))
        .await
        .unwrap();
        tx.send(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        })
        .await
        .unwrap();

        assert_eq!(
            support::within("ack 1", sent.recv()).await,
            Some(EventSeq(1))
        );
        assert_eq!(
            chat.list_calls().await,
            vec![None, Some("page-1".to_string())]
        );
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(1));
        assert_eq!(stored.page(missing_conv.id, None, 10).unwrap().len(), 1);
        cancel.cancel();
    }
}

#[tokio::test]
async fn transient_list_error_skips_receipt_only_chat_and_commits_later_events_then_applies_later_summary()
 {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let known_conv = test_conversation(10);
    let mut receipt_conv = test_conversation(20);
    receipt_conv.last_sequence = SequenceNumber(5);
    receipt_conv.last_read_sequence = Some(SequenceNumber(3));
    receipt_conv.peer_delivered_sequence = Some(SequenceNumber(5));
    receipt_conv.peer_read_sequence = Some(SequenceNumber(2));

    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: known_conv.id,
                peer_user_id: peer,
                peer_handle: "peer10".into(),
                last_sequence: SequenceNumber(0),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let msg1 = test_message(1);
    let msg2 = test_message(2);
    let msg3 = test_message(1);
    let chat = GatedChat::default();
    // Batch 1: transient list error for receipt-only chat; message for known chat still commits.
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg1.clone()],
        next_before: None,
    }));
    chat.push_list(Err(CoreError::Network));
    // Batch 2 (next batch): later message for known chat commits cleanly.
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg2.clone()],
        next_before: None,
    }));
    // Batch 3: later summary for receipt-only chat arrives with its own positions.
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg3.clone()],
        next_before: None,
    }));
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![receipt_conv.clone()],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(16);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    // Batch 1: receipt-only absent chat + later message in the same batch.
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageDelivered,
        conversation_id: receipt_conv.id,
        message_id: None,
        sequence_number: Some(SequenceNumber(5)),
        actor_id: Some(peer),
    }))
    .await
    .unwrap();
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(2),
        event_type: EventType::MessageNew,
        conversation_id: known_conv.id,
        message_id: Some(msg1.id),
        sequence_number: Some(msg1.sequence_number),
        actor_id: None,
    }))
    .await
    .unwrap();
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(2) },
    })
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 2", sent.recv()).await,
        Some(EventSeq(2))
    );
    {
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(2));
        assert_eq!(stored.page(known_conv.id, None, 10).unwrap().len(), 1);
        assert_eq!(stored.receipt_cursors(receipt_conv.id).unwrap(), None);
    }

    // Batch 2: next batch continues committing without getting blocked.
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(3),
        event_type: EventType::MessageNew,
        conversation_id: known_conv.id,
        message_id: Some(msg2.id),
        sequence_number: Some(msg2.sequence_number),
        actor_id: None,
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 3", sent.recv()).await,
        Some(EventSeq(3))
    );
    {
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(3));
        assert_eq!(stored.page(known_conv.id, None, 10).unwrap().len(), 2);
    }

    // Batch 3: later summary brings the receipt-only chat's positions.
    tx.send(ServerFrame::Event(Event {
        event_seq: EventSeq(4),
        event_type: EventType::MessageNew,
        conversation_id: receipt_conv.id,
        message_id: Some(msg3.id),
        sequence_number: Some(msg3.sequence_number),
        actor_id: None,
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 4", sent.recv()).await,
        Some(EventSeq(4))
    );
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(4));
    let c = stored.receipt_cursors(receipt_conv.id).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (3, 5, 2)
    );
    cancel.cancel();
}

#[tokio::test(start_paused = true)]
async fn transient_list_error_fails_batch_when_message_needs_missing_conversation() {
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let missing_conv = test_conversation(10);
    let msg = test_message(1);

    let chat = GatedChat::default();
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg.clone()],
        next_before: None,
    }));
    chat.push_list(Err(CoreError::Network));
    chat.push_history(Ok(ConversationMessagesResponse {
        messages: vec![msg.clone()],
        next_before: None,
    }));
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![missing_conv.clone()],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx1, rx1) = mpsc::channel(8);
    let (tx2, rx2) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([rx1, rx2].into()),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello 1", sent.recv()).await,
        Some(EventSeq(0))
    );
    let ev = Event {
        event_seq: EventSeq(1),
        event_type: EventType::MessageNew,
        conversation_id: missing_conv.id,
        message_id: Some(msg.id),
        sequence_number: Some(msg.sequence_number),
        actor_id: None,
    };
    tx1.send(Ok(ServerFrame::Event(ev.clone()))).await.unwrap();
    tx1.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(1) },
    }))
    .await
    .unwrap();

    tokio::time::advance(Duration::from_secs(2)).await;
    assert_eq!(
        support::within("reconnect hello 2", sent.recv()).await,
        Some(EventSeq(0))
    );
    {
        let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        assert_eq!(stored.cursor().unwrap(), EventSeq(0));
        assert!(stored.page(missing_conv.id, None, 10).unwrap().is_empty());
    }

    tx2.send(Ok(ServerFrame::Event(ev))).await.unwrap();
    tx2.send(Ok(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(1) },
    }))
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 1", sent.recv()).await,
        Some(EventSeq(1))
    );
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(1));
    assert_eq!(stored.page(missing_conv.id, None, 10).unwrap().len(), 1);
    cancel.cancel();
}

/// A `conversation.created` row is required: nothing else announces the chat, so the event
/// cursor waits until the row is stored.
#[tokio::test(start_paused = true)]
async fn transient_list_error_keeps_cursor_before_a_created_chat_and_the_retry_stores_it() {
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let created = test_conversation(10);
    let chat = GatedChat::default();
    chat.push_list(Err(CoreError::Network));
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![created.clone()],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx1, rx1) = mpsc::channel(8);
    let (tx2, rx2) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        ReconnectingTransport {
            connections: Mutex::new([rx1, rx2].into()),
            hello,
        },
        chat.clone(),
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );
    let event = Event {
        event_seq: EventSeq(1),
        event_type: EventType::ConversationCreated,
        conversation_id: created.id,
        message_id: None,
        sequence_number: None,
        actor_id: None,
    };
    let caught_up = || {
        Ok(ServerFrame::SyncCaughtUp {
            request_id: None,
            payload: SyncCaughtUp { head: EventSeq(1) },
        })
    };

    assert_eq!(
        support::within("hello 1", sent.recv()).await,
        Some(EventSeq(0))
    );
    tx1.send(Ok(ServerFrame::Event(event.clone())))
        .await
        .unwrap();
    tx1.send(caught_up()).await.unwrap();
    // No ack for the failed batch: the next cursor on the wire is the unchanged one.
    assert_eq!(
        support::within("hello 2", sent.recv()).await,
        Some(EventSeq(0))
    );
    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(0));
    assert!(stored.conversations().unwrap().is_empty());

    tx2.send(Ok(ServerFrame::Event(event))).await.unwrap();
    tx2.send(caught_up()).await.unwrap();
    assert_eq!(
        support::within("ack 1", sent.recv()).await,
        Some(EventSeq(1))
    );
    assert_eq!(stored.cursor().unwrap(), EventSeq(1));
    assert_eq!(stored.conversations().unwrap()[0].id, created.id);
    assert_eq!(chat.calls().len(), 2);
    cancel.cancel();
}

#[tokio::test]
async fn unattributable_receipts_above_i64_max_advance_cursor_in_driver() {
    use relay_domain::SequenceNumber;
    use relay_protocol::{Event, EventType, SyncCaughtUp};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let own = identity().user_id;
    let peer: relay_domain::UserId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    let unknown: relay_domain::UserId = "00000000-0000-0000-0000-000000000777".parse().unwrap();
    let known = test_conversation(10);
    let missing = test_conversation(20).id;
    {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        store
            .upsert_conversation(&relay_storage::ConversationRow {
                peer_deleted: false,
                id: known.id,
                peer_user_id: peer,
                peer_handle: "peer".into(),
                last_sequence: SequenceNumber(4),
                last_activity: "2026-12-09T00:00:00Z".into(),
                created_at: None,
                reported: relay_storage::ReportedCursors::default(),
                contact_state: None,
            })
            .unwrap();
    }

    let chat = GatedChat::default();
    chat.push_list(Ok(ConversationListResponse {
        conversations: vec![known.clone()],
        next_cursor: None,
    }));

    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let (tx, incoming) = mpsc::channel(8);
    let (hello, mut sent) = mpsc::unbounded_channel();
    let cancel = CancellationToken::new();
    let _handle = SyncDriver::spawn(
        FakeTransport {
            incoming: Mutex::new(Some(incoming)),
            hello,
        },
        chat,
        account,
        store,
        identity(),
        Arc::new(tokio::sync::Notify::new()),
        cancel.clone(),
    );

    assert_eq!(
        support::within("hello", sent.recv()).await,
        Some(EventSeq(0))
    );
    for ev in [
        Event {
            event_seq: EventSeq(1),
            event_type: EventType::MessageRead,
            conversation_id: known.id,
            message_id: None,
            sequence_number: Some(SequenceNumber(u64::MAX)),
            actor_id: Some(unknown),
        },
        Event {
            event_seq: EventSeq(2),
            event_type: EventType::MessageRead,
            conversation_id: missing,
            message_id: None,
            sequence_number: Some(SequenceNumber(u64::MAX)),
            actor_id: Some(peer),
        },
        Event {
            event_seq: EventSeq(3),
            event_type: EventType::MessageDelivered,
            conversation_id: known.id,
            message_id: None,
            sequence_number: Some(SequenceNumber(u64::MAX)),
            actor_id: Some(own),
        },
    ] {
        tx.send(ServerFrame::Event(ev)).await.unwrap();
    }
    tx.send(ServerFrame::SyncCaughtUp {
        request_id: None,
        payload: SyncCaughtUp { head: EventSeq(3) },
    })
    .await
    .unwrap();
    assert_eq!(
        support::within("ack 3", sent.recv()).await,
        Some(EventSeq(3))
    );

    let stored = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(3));
    let c = stored.receipt_cursors(known.id).unwrap().unwrap();
    assert_eq!(
        (
            c.synced_read_sequence.0,
            c.peer_delivered_sequence.0,
            c.peer_read_sequence.0
        ),
        (0, 0, 0)
    );
    assert_eq!(stored.receipt_cursors(missing).unwrap(), None);
    cancel.cancel();
}
