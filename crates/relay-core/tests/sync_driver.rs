#![allow(clippy::unwrap_used, dead_code)]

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
        self.0.send(hello.cursor).unwrap();
        Ok(())
    }
    async fn send_ack(&self, ack: SyncAck) -> Result<(), WsError> {
        self.0.send(ack.cursor).unwrap();
        Ok(())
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
        id: conversation,
        peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
        peer_handle: "peer".into(),
        last_sequence: relay_domain::SequenceNumber(0),
        last_activity: "2026-12-09T00:00:00Z".into(),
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
        support::stored("").user_id,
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
            id: conversation,
            peer_user_id: peer,
            peer_handle: "peer".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-09T00:00:00Z".into(),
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
        support::stored("").user_id,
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
            event_type: EventType::MessageNew,
            conversation_id: conversation,
            message_id: Some(live_message.id),
            sequence_number: Some(live_message.sequence_number),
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
    assert_eq!(
        handle.changes.recv().await.unwrap(),
        ChatChange::MessagesChanged(conversation)
    );
    let stored = relay_storage::Store::open(path, &[3; 32]).unwrap();
    assert_eq!(stored.cursor().unwrap(), EventSeq(2));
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
            id: conversation,
            peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            peer_handle: "peer".into(),
            last_sequence: SequenceNumber(0),
            last_activity: "2026-12-09T00:00:00Z".into(),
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
        own,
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
        relay_core::chat::sync_driver::ChatChange::PendingChanged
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
        relay_core::chat::sync_driver::ChatChange::PendingChanged
    );
    assert_eq!(
        chat.pending().await.unwrap()[0].status,
        relay_storage::PendingStatus::Failed
    );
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
