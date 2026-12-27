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
            deleted: false,
        },
        last_sequence: SequenceNumber(2),
        last_read_sequence: None,
        peer_delivered_sequence: None,
        peer_read_sequence: None,
        contact_state: None,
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
    async fn conversation(
        &self,
        _: String,
        _: relay_domain::ConversationId,
    ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError> {
        Err(relay_core::CoreError::Network)
    }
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

#[derive(Clone)]
struct HistoryFake {
    calls: Arc<std::sync::Mutex<Vec<Option<SequenceNumber>>>>,
    available: bool,
    error: Arc<std::sync::Mutex<Option<CoreError>>>,
    errors: Arc<std::sync::Mutex<std::collections::VecDeque<CoreError>>>,
}

fn history_message(n: u64) -> MessageSummary {
    let mut m = message(1, &format!("00000000-0000-0000-0001-{n:012}"));
    m.id = format!("00000000-0000-0000-0002-{n:012}").parse().unwrap();
    m.sequence_number = SequenceNumber(n);
    m
}

impl ChatApi for HistoryFake {
    async fn conversation(
        &self,
        _: String,
        _: relay_domain::ConversationId,
    ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError> {
        Err(relay_core::CoreError::Network)
    }
    async fn open_direct(
        &self,
        access: String,
        handle: String,
    ) -> Result<ConversationSummary, CoreError> {
        FakeChat::default().open_direct(access, handle).await
    }
    async fn list_conversations(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        FakeChat::default().list_conversations(access, cursor).await
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        self.calls.lock().unwrap().push(query.before);
        if let Some(error) = self.errors.lock().unwrap().pop_front() {
            return Err(error);
        }
        if let Some(error) = *self.error.lock().unwrap() {
            return Err(error);
        }
        let end = query.before.map_or(61, |n| n.0).min(61);
        let messages = if self.available {
            (1..end)
                .rev()
                .take(query.limit.unwrap() as usize)
                .map(history_message)
                .collect()
        } else {
            vec![]
        };
        Ok(ConversationMessagesResponse {
            messages,
            next_before: None,
        })
    }
}

async fn history_service(
    sequences: &[u64],
    available: bool,
) -> (
    tempfile::TempDir,
    ChatService<HistoryFake, support::Fake>,
    HistoryFake,
) {
    let (dir, service, api, _, _) = history_service_with_account(sequences, available).await;
    (dir, service, api)
}

async fn history_service_with_account(
    sequences: &[u64],
    available: bool,
) -> (
    tempfile::TempDir,
    ChatService<HistoryFake, support::Fake>,
    HistoryFake,
    Arc<AccountService<support::Fake>>,
    support::Fake,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let mut store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    let summary = conversation();
    store
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: summary.id,
            peer_user_id: summary.peer.user_id,
            peer_handle: summary.peer.handle,
            last_sequence: summary.last_sequence,
            last_activity: summary.created_at,
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    for &n in sequences {
        let m = history_message(n);
        store
            .upsert_confirmed(
                &relay_storage::ConfirmedMessage {
                    id: m.id,
                    conversation_id: summary.id,
                    sender_id: m.sender_id,
                    client_message_id: m.client_message_id,
                    sequence_number: m.sequence_number,
                    body: m.body.unwrap().into_bytes(),
                    created_at: m.created_at,
                    parked: false,
                },
                support::stored("").user_id,
            )
            .unwrap();
    }
    drop(store);
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account_api = support::Fake::default();
    let account = Arc::new(AccountService::new(account_api.clone()));
    account.restore(support::stored("saved")).await.unwrap();
    let api = HistoryFake {
        calls: Default::default(),
        available,
        error: Default::default(),
        errors: Default::default(),
    };
    let service = ChatService::new(
        api.clone(),
        account.clone(),
        support::stored("").user_id,
        store,
    );
    (dir, service, api, account, account_api)
}

#[tokio::test]
async fn history_fills_internal_gap_even_when_page_ends_at_one() {
    let sequences: Vec<_> = (1..=5).chain(50..=60).collect();
    let (_dir, service, api) = history_service(&sequences, true).await;
    let rows = service.messages(conversation().id, None, 50).await.unwrap();
    assert_eq!(
        rows.iter().map(|m| m.sequence_number.0).collect::<Vec<_>>(),
        (11..=60).rev().collect::<Vec<_>>()
    );
    assert_eq!(*api.calls.lock().unwrap(), vec![Some(SequenceNumber(50))]);
}

#[tokio::test]
async fn contiguous_history_needs_no_fetch() {
    let (_dir, service, api) = history_service(&(1..=5).collect::<Vec<_>>(), true).await;
    assert_eq!(
        service
            .messages(conversation().id, None, 50)
            .await
            .unwrap()
            .len(),
        5
    );
    assert!(api.calls.lock().unwrap().is_empty());
}

#[tokio::test]
async fn history_backfill_stops_after_three_empty_responses() {
    let (_dir, service, api) = history_service(&[1, 5], false).await;
    assert_eq!(
        service
            .messages(conversation().id, None, 50)
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(*api.calls.lock().unwrap(), vec![Some(SequenceNumber(5)); 3]);
}

#[tokio::test]
async fn history_fills_gap_at_requested_upper_bound() {
    let (_dir, service, api) = history_service(&(1..=5).collect::<Vec<_>>(), true).await;
    let rows = service
        .messages(conversation().id, Some(SequenceNumber(11)), 5)
        .await
        .unwrap();
    assert_eq!(
        rows.iter().map(|m| m.sequence_number.0).collect::<Vec<_>>(),
        vec![10, 9, 8, 7, 6]
    );
    assert_eq!(*api.calls.lock().unwrap(), vec![Some(SequenceNumber(11))]);
}

#[tokio::test]
async fn retry_requeues_and_wakes_outbound() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let storage = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    let service = ChatService::new(
        FakeChat::default(),
        account,
        support::stored("").user_id,
        store,
    );
    let signal = service.outbound_signal();
    let id = service
        .send(conversation().id, "hello".into())
        .await
        .unwrap();
    signal.notified().await;
    storage.bump_attempt(id).unwrap();
    storage.mark_failed(id, "forbidden").unwrap();
    service.retry(id).await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(1), signal.notified())
        .await
        .unwrap();
    let row = &service.pending().await.unwrap()[0];
    assert_eq!(row.status, relay_storage::PendingStatus::Pending);
    assert_eq!(row.attempts, 0);
    assert_eq!(row.last_error, None);
}

#[tokio::test]
async fn overview_and_mark_read_emit_only_on_a_real_change() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    // Signed in as the user the service reads as: not the author of the history messages.
    let mut session = support::stored("saved");
    session.user_id = "00000000-0000-0000-0000-0000000000aa".parse().unwrap();
    account.restore(session).await.unwrap();
    let service = ChatService::new(
        FakeChat::default(),
        account,
        "00000000-0000-0000-0000-0000000000aa".parse().unwrap(),
        store,
    );
    let mut changes = service.subscribe_changes();
    let id = conversation().id;
    assert_eq!(service.overview(id).await.unwrap(), None);
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    // The fake's two history messages come from another user, so both are unread.
    service.messages(id, None, 50).await.unwrap();
    let row = service.overview(id).await.unwrap().unwrap();
    assert_eq!(row.unread_count, 2);
    assert_eq!(row.preview.as_deref(), Some("hello"));
    assert_eq!(service.overviews().await.unwrap(), vec![row]);
    service.mark_read(id, SequenceNumber(1)).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    let signal = service.outbound_signal();
    support::within("the sender's wake-up", signal.notified()).await;
    service.mark_read(id, SequenceNumber(1)).await.unwrap();
    service.mark_read(id, SequenceNumber(0)).await.unwrap();
    assert!(changes.try_recv().is_err());
    tokio::select! {
        biased;
        _ = signal.notified() => panic!("a read that moved nothing woke the sender"),
        _ = std::future::ready(()) => {}
    }
    let row = service.overview(id).await.unwrap().unwrap();
    assert_eq!(
        (row.unread_count, row.last_read_sequence),
        (1, SequenceNumber(1))
    );
}

#[tokio::test]
async fn send_retry_and_discard_publish_scoped_pending_changes() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let storage = relay_storage::Store::open(&path, &[3; 32]).unwrap();
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    let service = ChatService::new(
        FakeChat::default(),
        account,
        support::stored("").user_id,
        store,
    );
    let mut changes = service.subscribe_changes();
    let id = conversation().id;
    let other: ConversationId = "00000000-0000-0000-0000-0000000000ff".parse().unwrap();

    // An offline enqueue announces itself for its conversation.
    let queued = service.send(id, "hello".into()).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::PendingChanged(Some(id))
    );

    // Discard refuses a queued send and changes nothing.
    assert_eq!(
        service.discard(id, queued).await,
        Err(CoreError::InvalidInput)
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(service.pending().await.unwrap().len(), 1);

    // Retrying a send that isn't failed is a silent no-op.
    service.retry(queued).await.unwrap();
    assert!(changes.try_recv().is_err());

    storage.mark_failed(queued, "forbidden").unwrap();
    service.retry(queued).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::PendingChanged(Some(id))
    );

    // A failed send is discarded only under its own conversation.
    storage.mark_failed(queued, "forbidden").unwrap();
    assert_eq!(
        service.discard(other, queued).await,
        Err(CoreError::InvalidInput)
    );
    service.discard(id, queued).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::PendingChanged(Some(id))
    );
    assert!(service.pending().await.unwrap().is_empty());
}

#[tokio::test]
async fn discard_never_touches_a_confirmed_message() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    // Signed in as the user the service reads as: not the author of the history messages.
    let mut session = support::stored("saved");
    session.user_id = "00000000-0000-0000-0000-0000000000aa".parse().unwrap();
    account.restore(session).await.unwrap();
    let service = ChatService::new(
        FakeChat::default(),
        account,
        "00000000-0000-0000-0000-0000000000aa".parse().unwrap(),
        store,
    );
    let id = conversation().id;
    service.refresh_conversations().await.unwrap();
    let confirmed = service.messages(id, None, 50).await.unwrap();
    assert!(!confirmed.is_empty());
    for message in &confirmed {
        assert_eq!(
            service.discard(id, message.client_message_id).await,
            Err(CoreError::InvalidInput)
        );
    }
    assert_eq!(service.messages(id, None, 50).await.unwrap(), confirmed);
}

#[tokio::test]
async fn conversation_upserts_publish_invalidation() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
        .await
        .unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let service = ChatService::new(
        FakeChat::default(),
        account,
        support::stored("").user_id,
        store,
    );
    let mut changes = service.subscribe_changes();
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    service.open_direct("bob".into()).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
}

#[tokio::test]
async fn offline_backfill_returns_empty_or_sparse_cache_and_pending() {
    for sequences in [vec![], vec![1, 5]] {
        for error in [
            CoreError::Network,
            CoreError::Api(HttpErrorCode::Internal),
            CoreError::Internal,
        ] {
            let (dir, service, api) = history_service(&sequences, true).await;
            *api.error.lock().unwrap() = Some(error);
            let pending = service
                .send(conversation().id, "offline pending".into())
                .await
                .unwrap();
            let rows = service.messages(conversation().id, None, 50).await;
            assert!(
                rows.is_ok(),
                "backfill failure must not hide local chat rows: {error:?}"
            );
            assert_eq!(
                rows.unwrap()
                    .iter()
                    .map(|m| m.sequence_number.0)
                    .collect::<Vec<_>>(),
                sequences.iter().rev().copied().collect::<Vec<_>>()
            );
            assert_eq!(
                service.pending().await.unwrap()[0].client_message_id,
                pending
            );
            assert_eq!(api.calls.lock().unwrap().len(), 1);
            drop(service);
            let reopened =
                relay_storage::Store::open(dir.path().join("store.db"), &[3; 32]).unwrap();
            assert_eq!(
                reopened.list_in_creation_order().unwrap()[0].client_message_id,
                pending
            );
            assert_eq!(
                reopened.page(conversation().id, None, 50).unwrap().len(),
                sequences.len()
            );
        }
    }
}

#[tokio::test]
async fn history_propagates_auth_and_permanent_errors_instead_of_cache_fallback() {
    for sequences in [vec![], vec![1, 5]] {
        // NotSignedIn propagates without hitting the API.
        {
            let (_dir, service, api, account, _account_api) =
                history_service_with_account(&sequences, true).await;
            account.logout().await.unwrap();
            assert_eq!(
                service.messages(conversation().id, None, 50).await,
                Err(CoreError::NotSignedIn)
            );
            assert!(api.calls.lock().unwrap().is_empty());
        }

        // Unauthorized flows through AccountService's refresh-and-retry path before failing.
        {
            let (_dir, service, api, account, account_api) =
                history_service_with_account(&sequences, true).await;
            *api.error.lock().unwrap() = Some(CoreError::Api(HttpErrorCode::Unauthorized));
            assert_eq!(
                service.messages(conversation().id, None, 50).await,
                Err(CoreError::Api(HttpErrorCode::Unauthorized))
            );
            assert_eq!(api.calls.lock().unwrap().len(), 2);
            assert_eq!(
                account_api
                    .calls()
                    .iter()
                    .filter(|c| c.starts_with("refresh:"))
                    .count(),
                2
            );
            assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
        }

        // Refresh rejection during Unauthorized retry propagates TokenReused / InvalidToken.
        for refresh_err in [
            CoreError::Api(HttpErrorCode::TokenReused),
            CoreError::Api(HttpErrorCode::InvalidToken),
        ] {
            let (_dir, service, api, account, account_api) =
                history_service_with_account(&sequences, true).await;
            api.errors
                .lock()
                .unwrap()
                .push_back(CoreError::Api(HttpErrorCode::Unauthorized));
            account_api.refresh_error(refresh_err);
            assert_eq!(
                service.messages(conversation().id, None, 50).await,
                Err(refresh_err)
            );
            assert_eq!(api.calls.lock().unwrap().len(), 1);
            assert_eq!(account.whoami().await, Err(CoreError::NotSignedIn));
        }

        // Direct permanent/authz API errors (including HTTP 403 EmailNotVerified and 404 NotFound).
        for error in [
            CoreError::Api(HttpErrorCode::TokenReused),
            CoreError::Api(HttpErrorCode::InvalidToken),
            CoreError::Api(HttpErrorCode::EmailNotVerified),
            CoreError::Api(HttpErrorCode::NotFound),
            CoreError::Api(HttpErrorCode::InvalidRequest),
        ] {
            let (_dir, service, api, _account, _account_api) =
                history_service_with_account(&sequences, true).await;
            *api.error.lock().unwrap() = Some(error);
            assert_eq!(
                service.messages(conversation().id, None, 50).await,
                Err(error)
            );
            assert_eq!(api.calls.lock().unwrap().len(), 1);
        }

        // Single Unauthorized recovered by refresh succeeds and fills history.
        {
            let (_dir, service, api, account, _account_api) =
                history_service_with_account(&sequences, true).await;
            api.errors
                .lock()
                .unwrap()
                .push_back(CoreError::Api(HttpErrorCode::Unauthorized));
            let rows = service.messages(conversation().id, None, 50).await.unwrap();
            assert!(!rows.is_empty());
            assert_eq!(api.calls.lock().unwrap().len(), 2);
            assert!(account.whoami().await.is_ok());
        }
    }
}

/// Answers every summary request with the summary the test last put in.
#[derive(Clone)]
struct SummaryChat(Arc<std::sync::Mutex<ConversationSummary>>);
impl ChatApi for SummaryChat {
    async fn conversation(
        &self,
        _: String,
        _: relay_domain::ConversationId,
    ) -> Result<relay_protocol::http::ConversationSummary, relay_core::CoreError> {
        Err(relay_core::CoreError::Network)
    }
    async fn open_direct(&self, _: String, _: String) -> Result<ConversationSummary, CoreError> {
        Ok(self.0.lock().unwrap().clone())
    }
    async fn list_conversations(
        &self,
        _: String,
        _: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        Ok(ConversationListResponse {
            conversations: vec![self.0.lock().unwrap().clone()],
            next_cursor: None,
        })
    }
    async fn history(
        &self,
        _: String,
        _: ConversationId,
        _: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        unreachable!("summaries need no history")
    }
}

/// ADR-053 §2: opening a chat and refreshing the list store reported cursors, and a
/// server that omits them changes nothing that was confirmed.
#[tokio::test]
async fn opened_and_refreshed_chats_store_reported_receipt_cursors() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let report = |read, delivered, peer_read| {
        let mut summary = conversation();
        summary.last_sequence = SequenceNumber(9);
        summary.last_read_sequence = Some(SequenceNumber(read));
        summary.peer_delivered_sequence = Some(SequenceNumber(delivered));
        summary.peer_read_sequence = Some(SequenceNumber(peer_read));
        summary
    };
    let api = SummaryChat(Arc::new(std::sync::Mutex::new(report(2, 4, 3))));
    let service = ChatService::new(api.clone(), account, support::stored("").user_id, store);
    let id = conversation().id;
    let stored = || {
        let store = relay_storage::Store::open(&path, &[3; 32]).unwrap();
        let cursors = store.receipt_cursors(id).unwrap().unwrap();
        (
            cursors.synced_read_sequence.0,
            cursors.peer_delivered_sequence.0,
            cursors.peer_read_sequence.0,
        )
    };

    service.open_direct("bob".into()).await.unwrap();
    assert_eq!(stored(), (2, 4, 3));
    *api.0.lock().unwrap() = report(5, 7, 6);
    service.refresh_conversations().await.unwrap();
    assert_eq!(stored(), (5, 7, 6));

    // An old server omits the fields; an answer can also be older than applied events.
    for older in [conversation(), report(1, 1, 1)] {
        *api.0.lock().unwrap() = older;
        service.open_direct("bob".into()).await.unwrap();
        assert_eq!(stored(), (5, 7, 6));
        service.refresh_conversations().await.unwrap();
        assert_eq!(stored(), (5, 7, 6));
    }
    // The highest own read the server reported is read here too.
    let overview = service.overview(id).await.unwrap().unwrap();
    assert_eq!(overview.last_read_sequence, SequenceNumber(5));
}

/// Opening a chat stores its summary, so peer cursors it moves reach the open timeline.
#[tokio::test]
async fn opening_a_chat_announces_moved_peer_cursors_once() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("store.db"), [3; 32]);
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let api = SummaryChat(Arc::new(std::sync::Mutex::new(conversation())));
    let own = support::stored("").user_id;
    let service = ChatService::new(api.clone(), account, own, store.await.unwrap());
    service.open_direct("bob".into()).await.unwrap();
    let mut changes = service.subscribe_changes();

    api.0.lock().unwrap().peer_read_sequence = Some(SequenceNumber(2));
    service.open_direct("bob".into()).await.unwrap();
    service.open_direct("bob".into()).await.unwrap();
    for expected in [
        ChatChange::MessagesChanged(conversation().id),
        ChatChange::ConversationsChanged,
        ChatChange::ConversationsChanged,
    ] {
        assert_eq!(changes.try_recv().unwrap(), expected);
    }
    assert!(changes.try_recv().is_err());
}

/// The cursors belong to the page: also when the page first has to be fetched.
#[tokio::test]
async fn a_backfilled_page_comes_with_the_receipt_cursors() {
    let (dir, service, api) = history_service(&[1, 2, 5], true).await;
    let path = dir.path().join("store.db");
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: conversation().id,
            peer_user_id: conversation().peer.user_id,
            peer_handle: "bob".into(),
            last_sequence: SequenceNumber(5),
            last_activity: conversation().created_at,
            created_at: None,
            reported: relay_storage::ReportedCursors {
                last_read_sequence: None,
                peer_delivered_sequence: Some(SequenceNumber(4)),
                peer_read_sequence: Some(SequenceNumber(3)),
            },
            contact_state: None,
        })
        .unwrap();
    let (rows, cursors) = service
        .messages_with_receipts(conversation().id, None, 5)
        .await
        .unwrap();
    let sequences: Vec<_> = rows.iter().map(|m| m.sequence_number.0).collect();
    assert_eq!(sequences, vec![5, 4, 3, 2, 1]);
    let cursors = cursors.unwrap();
    assert_eq!(cursors.peer_delivered_sequence, SequenceNumber(4));
    assert_eq!(cursors.peer_read_sequence, SequenceNumber(3));
    assert_eq!(*api.calls.lock().unwrap(), vec![Some(SequenceNumber(5))]);
}

/// ADR-032 §1, ADR-053 §3: a reset sets the local cursor of a chat nobody opened here.
/// Opening it changes nothing in the list, but it is a read the server has to hear of.
#[tokio::test]
async fn first_read_of_a_chat_from_a_reset_wakes_the_sender_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let id = conversation().id;
    let snapshot = relay_storage::Snapshot {
        conversations: vec![relay_storage::ConversationRow {
            peer_deleted: false,
            id,
            peer_user_id: "00000000-0000-0000-0000-0000000000bb".parse().unwrap(),
            peer_handle: "bob".into(),
            last_sequence: SequenceNumber(8),
            last_activity: "2026-12-09T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors {
                last_read_sequence: Some(SequenceNumber(2)),
                peer_delivered_sequence: Some(SequenceNumber(2)),
                peer_read_sequence: Some(SequenceNumber(2)),
            },
            contact_state: None,
        }],
        messages: vec![],
    };
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .reset_snapshot(&snapshot, relay_domain::EventSeq(5))
        .unwrap();
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    let own = support::stored("").user_id;
    let service = ChatService::new(FakeChat::default(), account, own, store);
    let mut changes = service.subscribe_changes();
    let signal = service.outbound_signal();

    service.mark_read(id, SequenceNumber(8)).await.unwrap();
    support::within("the sender's wake-up", signal.notified()).await;
    service.mark_read(id, SequenceNumber(8)).await.unwrap();
    tokio::select! {
        biased;
        _ = signal.notified() => panic!("the same read woke the sender again"),
        _ = std::future::ready(()) => {}
    }
    assert!(changes.try_recv().is_err(), "the list did not change");
}

/// Opening a chat and refreshing the list both store when the server created it. A value
/// that is no time stores nothing and leaves a known one alone.
#[tokio::test]
async fn opened_and_refreshed_chats_store_when_they_started() {
    const START: &str = "2026-01-01T00:00:00Z";
    let dir = tempfile::tempdir().unwrap();
    for refresh in [false, true] {
        let path = dir.path().join(format!("{refresh}.db"));
        let store = StoreHandle::open(path, [3; 32]).await.unwrap();
        let account = Arc::new(AccountService::new(support::Fake::default()));
        account.restore(support::stored("saved")).await.unwrap();
        let api = SummaryChat(Arc::new(std::sync::Mutex::new(conversation())));
        let own = support::stored("").user_id;
        let service = ChatService::new(api.clone(), account, own, store);
        for (sent, expected) in [
            ("garbage", None),
            (START, Some(START)),
            ("", Some(START)),
            ("2026-02-31T00:00:00Z", Some(START)),
        ] {
            api.0.lock().unwrap().created_at = sent.into();
            if refresh {
                service.refresh_conversations().await.unwrap();
            } else {
                service.open_direct("bob".into()).await.unwrap();
            }
            let row = service.overview(conversation().id).await.unwrap().unwrap();
            assert_eq!(row.conversation.created_at.as_deref(), expected, "{sent:?}");
        }
    }
}

/// An app that updates knows its chats but not when they started: the first list refresh
/// says so once, and reading again finds nothing more to tell.
#[tokio::test]
async fn a_refresh_that_only_brings_a_start_is_announced_once() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let known = conversation();
    relay_storage::Store::open(&path, &[3; 32])
        .unwrap()
        .upsert_conversation(&relay_storage::ConversationRow {
            peer_deleted: false,
            id: known.id,
            peer_user_id: known.peer.user_id,
            peer_handle: known.peer.handle,
            last_sequence: known.last_sequence,
            last_activity: "2026-06-01T00:00:00Z".into(),
            created_at: None,
            reported: relay_storage::ReportedCursors::default(),
            contact_state: None,
        })
        .unwrap();
    let store = StoreHandle::open(path, [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let api = SummaryChat(Arc::new(std::sync::Mutex::new(conversation())));
    let service = ChatService::new(api, account, support::stored("").user_id, store);
    let mut changes = service.subscribe_changes();
    let start = async || {
        let row = service.overview(conversation().id).await.unwrap().unwrap();
        row.conversation.created_at
    };
    assert_eq!(start().await, None);
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert_eq!(start().await.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert!(changes.try_recv().is_err());
}

// Catches a missing summary mapping, clearing on a legacy answer, and repeated timeline notices.
#[tokio::test]
async fn open_and_list_keep_and_announce_contact_state() {
    use relay_core::chat::sync_driver::ChatChange;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = StoreHandle::open(path.clone(), [3; 32]).await.unwrap();
    let account = Arc::new(AccountService::new(support::Fake::default()));
    account.restore(support::stored("saved")).await.unwrap();
    let api = SummaryChat(Arc::new(std::sync::Mutex::new(conversation())));
    let service = ChatService::new(api.clone(), account, support::stored("").user_id, store);
    service.open_direct("bob".into()).await.unwrap();
    let mut changes = service.subscribe_changes();
    let state = ContactState {
        blocked_by_me: false,
        ended_by_me: true,
        can_block: true,
        can_report: false,
    };
    api.0.lock().unwrap().contact_state = Some(state.clone());
    service.open_direct("bob".into()).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation().id)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    api.0.lock().unwrap().contact_state = None;
    service.open_direct("bob".into()).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert_eq!(
        relay_storage::Store::open(&path, &[3; 32])
            .unwrap()
            .conversations()
            .unwrap()[0]
            .contact_state,
        Some(relay_storage::ContactState {
            blocked_by_me: false,
            ended_by_me: true,
            can_block: true,
            can_report: false,
        })
    );
    let mut changed = state.clone();
    changed.can_block = false;
    api.0.lock().unwrap().contact_state = Some(changed);
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation().id)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    api.0.lock().unwrap().contact_state = None;
    service.refresh_conversations().await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::ConversationsChanged
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        relay_storage::Store::open(&path, &[3; 32])
            .unwrap()
            .conversations()
            .unwrap()[0]
            .contact_state,
        Some(relay_storage::ContactState {
            blocked_by_me: false,
            ended_by_me: true,
            can_block: false,
            can_report: false,
        })
    );
}
