#![allow(clippy::unwrap_used)]

use relay_core::{CoreError, StoreHandle};

#[tokio::test]
async fn wrong_key_is_a_typed_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [1; 32]).await.unwrap();
    drop(store);
    assert!(matches!(
        StoreHandle::open(path.clone(), [2; 32]).await,
        Err(CoreError::StorageUnreadable)
    ));
}

#[allow(dead_code)]
mod support;
use relay_core::{AccountService, ChatApi, ChatService, http::*};
use relay_domain::{ConversationId, SequenceNumber};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Default)]
struct FakeChat(Arc<AtomicUsize>, Arc<std::sync::Mutex<Option<String>>>);
fn conversation() -> ConversationSummary {
    ConversationSummary {
        id: "00000000-0000-0000-0000-000000000010".parse().unwrap(),
        kind: ConversationKind::Direct,
        peer: ConversationPeer {
            user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            handle: "bob".into(),
        },
        last_sequence: SequenceNumber(2),
        created_at: "2026-01-01T00:00:00Z".into(),
    }
}
fn message(n: u64, client: &str) -> MessageSummary {
    MessageSummary {
        id: format!("00000000-0000-0000-0000-{n:012}").parse().unwrap(),
        sequence_number: SequenceNumber(n),
        sender_id: support::stored("").user_id,
        sender_device_id: support::stored("").device_id,
        client_message_id: client.parse().unwrap(),
        content_type: "text/plain".into(),
        body: Some("hello".into()),
        created_at: format!("2026-01-0{}T00:00:00Z", 3 - n),
        parked: false,
    }
}
impl ChatApi for FakeChat {
    async fn open_direct(&self, _: String, _: String) -> Result<ConversationSummary, CoreError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(conversation())
    }
    async fn list_conversations(
        &self,
        _: String,
        _: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ConversationListResponse {
            conversations: vec![conversation()],
            next_cursor: None,
        })
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        _: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(ConversationMessagesResponse {
            messages: vec![
                message(
                    1,
                    self.1
                        .lock()
                        .unwrap()
                        .as_deref()
                        .unwrap_or("00000000-0000-0000-0000-000000000021"),
                ),
                message(2, "00000000-0000-0000-0000-000000000022"),
            ],
            next_before: None,
        })
    }
}

#[tokio::test]
async fn local_chat_backfill_and_pending_send() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let api = FakeChat::default();
    let service = ChatService::new(api.clone(), account, support::stored("").user_id, store);
    assert!(service.conversations().await.unwrap().is_empty());
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        service.conversations().await.unwrap()[0].id,
        conversation().id
    );
    assert_eq!(
        service.open_direct("bob".into()).await.unwrap(),
        conversation().id
    );
    assert_eq!(service.conversations().await.unwrap().len(), 1);
    let id = conversation().id;
    let before_calls = api.0.load(Ordering::SeqCst);
    assert_eq!(
        service.send(id, "  ".into()).await,
        Err(CoreError::InvalidInput)
    );
    assert_eq!(
        service
            .send(id, "x".repeat(relay_protocol::limits::MAX_BODY_BYTES + 1))
            .await,
        Err(CoreError::InvalidInput)
    );
    assert!(service.pending().await.unwrap().is_empty());
    let signal = service.outbound_signal();
    let client_id = service.send(id, "hello".into()).await.unwrap();
    assert_eq!(api.0.load(Ordering::SeqCst), before_calls);
    tokio::time::timeout(std::time::Duration::from_secs(1), signal.notified())
        .await
        .unwrap();
    assert_eq!(
        service.pending().await.unwrap()[0].client_message_id,
        client_id
    );
    *api.1.lock().unwrap() = Some(client_id.to_string());
    let rows = service.messages(id, None, 2).await.unwrap();
    assert_eq!(
        rows.iter().map(|m| m.sequence_number.0).collect::<Vec<_>>(),
        vec![2, 1]
    );
    let after_history = api.0.load(Ordering::SeqCst);
    service.messages(id, None, 2).await.unwrap();
    assert_eq!(api.0.load(Ordering::SeqCst), after_history);
    assert!(service.pending().await.unwrap().is_empty());
    service.messages(id, None, 3).await.unwrap();
    assert_eq!(api.0.load(Ordering::SeqCst), after_history);
    drop(service);
}
