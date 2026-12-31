#![allow(clippy::unwrap_used)]

use super::*;
use crate::chat::{
    drafts::Drafts,
    local_drafts::tests::{App, conversation},
    ports::ChatApi,
};
use crate::chat_runtime::support::{Fake, stored};
use relay_domain::{EventSeq, SequenceNumber};
use relay_protocol::http::{
    ConversationListResponse, ConversationMessagesResponse, ConversationSummary, MessageSummary,
};
use relay_storage::{ConversationRow, ReportedCursors, Snapshot};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};
use tokio::sync::{Semaphore, mpsc};

type Response = Result<ConversationMessagesResponse, CoreError>;
struct History {
    pages: Mutex<VecDeque<(bool, Response)>>,
    calls: mpsc::UnboundedSender<HistoryQuery>,
    gate: Semaphore,
}

impl ChatApi for Arc<History> {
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
    async fn conversation(
        &self,
        _: String,
        _: ConversationId,
    ) -> Result<ConversationSummary, CoreError> {
        unreachable!()
    }
    async fn history(&self, _: String, _: ConversationId, query: HistoryQuery) -> Response {
        let (wait, result) = self.pages.lock().unwrap().pop_front().unwrap();
        self.calls.send(query).unwrap();
        if wait {
            self.gate.acquire().await.unwrap().forget();
        }
        result
    }
}

fn id<T: std::str::FromStr<Err: std::fmt::Debug>>(n: u64) -> T {
    format!("00000000-0000-0000-0000-{n:012x}").parse().unwrap()
}
fn item(n: u64, parked: bool) -> MessageSummary {
    MessageSummary {
        id: id(1000 + n),
        sequence_number: SequenceNumber(n),
        sender_id: stored("").user_id,
        sender_device_id: id(3),
        client_message_id: id(2000 + n),
        content_type: "text/plain".into(),
        body: (!parked).then(|| "text".into()),
        created_at: "2026-01-01T00:00:00Z".into(),
        parked,
    }
}
fn page(n: u64, parked: bool, more: bool) -> Response {
    Ok(ConversationMessagesResponse {
        messages: vec![item(n, parked)],
        next_before: more.then_some(SequenceNumber(n)),
    })
}
fn chat_row() -> ConversationRow {
    ConversationRow {
        id: conversation(),
        peer_user_id: id(2),
        peer_handle: "peer".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-01-01T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        peer_deleted: false,
        contact_state: None,
    }
}
async fn fixture(
    pages: Vec<(bool, Response)>,
) -> (
    tempfile::TempDir,
    App,
    Arc<ChatService<Arc<History>, Fake>>,
    Arc<History>,
    mpsc::UnboundedReceiver<HistoryQuery>,
) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::offline(dir.path(), &stored("first")).await;
    let base = app.open().await;
    base.store
        .run(|store| store.upsert_conversation(&chat_row()))
        .await
        .unwrap();
    let (calls, receiver) = mpsc::unbounded_channel();
    let api = Arc::new(History {
        pages: Mutex::new(pages.into()),
        calls,
        gate: Semaphore::new(0),
    });
    let stamp = app.account.active_stamp().await.unwrap();
    let service = Arc::new(
        ChatService::new(
            api.clone(),
            app.account.clone(),
            stored("").user_id,
            base.store.clone(),
        )
        .with_drafts(Drafts::new(
            stamp,
            Arc::new(tokio::sync::Mutex::new(())),
            false,
        )),
    );
    (dir, app, service, api, receiver)
}
fn local_row(n: u64, parked: bool) -> ConfirmedMessage {
    let m = item(n, parked);
    ConfirmedMessage {
        id: m.id,
        conversation_id: conversation(),
        sender_id: m.sender_id,
        client_message_id: m.client_message_id,
        sequence_number: m.sequence_number,
        body: m.body.unwrap_or_default().into_bytes(),
        created_at: m.created_at,
        parked,
    }
}
async fn local(service: &ChatService<Arc<History>, Fake>, n: u64, parked: bool) {
    let row = local_row(n, parked);
    service
        .store
        .run(move |store| store.upsert_confirmed(&row, stored("").user_id))
        .await
        .unwrap();
}

#[tokio::test]
async fn finds_second_page_after_reset_and_stores_each_page() {
    let (_dir, _app, service, _api, mut calls) = fixture(vec![
        (false, page(9, false, true)),
        (false, page(8, false, false)),
    ])
    .await;
    local(&service, 8, false).await;
    assert_eq!(
        service
            .save_message(conversation(), id(1008))
            .await
            .unwrap(),
        SaveMessageResult::Saved
    );
    service
        .store
        .run(|store| {
            store.reset_snapshot(
                &Snapshot {
                    conversations: vec![chat_row()],
                    messages: vec![local_row(10, false)],
                },
                EventSeq(1),
            )
        })
        .await
        .unwrap();
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .unavailable
            .len(),
        1
    );
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .unwrap(),
        LoadSavedMessageResult::More
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(10)));
    assert!(calls.try_recv().is_err());
    assert_eq!(
        service
            .store
            .run(|s| s.page(conversation(), None, 20))
            .await
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(9)));
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    assert_eq!(
        service
            .store
            .run(|s| s.page(conversation(), None, 20))
            .await
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn each_call_advances_one_page_until_loaded() {
    let (_dir, _app, service, _api, mut calls) = fixture(vec![
        (false, page(9, false, true)),
        (false, page(8, false, true)),
        (false, page(7, false, false)),
    ])
    .await;
    local(&service, 10, false).await;
    for (boundary, result) in [
        (10, LoadSavedMessageResult::More),
        (9, LoadSavedMessageResult::More),
        (8, LoadSavedMessageResult::Loaded),
    ] {
        assert_eq!(
            service.load_saved_message(conversation(), id(1007)).await,
            Ok(result)
        );
        assert_eq!(
            calls.try_recv().unwrap().before,
            Some(SequenceNumber(boundary))
        );
        assert!(calls.try_recv().is_err());
    }
    assert_eq!(
        service.load_saved_message(conversation(), id(1007)).await,
        Ok(LoadSavedMessageResult::Loaded)
    );
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn start_parked_and_offline_are_distinct() {
    let (_dir, _app, service, _api, mut calls) = fixture(vec![
        (false, page(2, false, true)),
        (false, page(1, false, false)),
    ])
    .await;
    local(&service, 3, false).await;
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1099))
            .await
            .unwrap(),
        LoadSavedMessageResult::More
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(3)));
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1099))
            .await
            .unwrap(),
        LoadSavedMessageResult::Gone
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(2)));
    local(&service, 4, true).await;
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1004))
            .await
            .unwrap(),
        LoadSavedMessageResult::Gone
    );
    assert!(calls.try_recv().is_err());
    let (_dir, _app, parked, _api, mut parked_calls) =
        fixture(vec![(false, page(2, true, false))]).await;
    local(&parked, 3, false).await;
    assert_eq!(
        parked
            .load_saved_message(conversation(), id(1002))
            .await
            .unwrap(),
        LoadSavedMessageResult::Gone
    );
    assert_eq!(
        parked_calls.try_recv().unwrap().before,
        Some(SequenceNumber(3))
    );
    let (_dir, _app, offline, _api, mut offline_calls) =
        fixture(vec![(false, Err(CoreError::Network))]).await;
    assert_eq!(
        offline.load_saved_message(conversation(), id(1099)).await,
        Err(CoreError::Network)
    );
    assert_eq!(offline_calls.try_recv().unwrap().before, None);
}

#[tokio::test]
async fn cancellation_keeps_completed_pages() {
    let (_dir, _app, service, _api, mut calls) = fixture(vec![
        (false, page(9, false, true)),
        (true, page(8, false, false)),
        (false, page(8, false, false)),
    ])
    .await;
    local(&service, 10, false).await;
    assert_eq!(
        service.load_saved_message(conversation(), id(1008)).await,
        Ok(LoadSavedMessageResult::More)
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(10)));
    let task = tokio::spawn({
        let service = service.clone();
        async move { service.load_saved_message(conversation(), id(1008)).await }
    });
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(9)));
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(9)));
}

#[tokio::test]
async fn signing_out_between_pages_stops_the_next_request() {
    let (_dir, app, service, _api, mut calls) = fixture(vec![(false, page(9, false, true))]).await;
    local(&service, 10, false).await;
    assert_eq!(
        service.load_saved_message(conversation(), id(1008)).await,
        Ok(LoadSavedMessageResult::More)
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(10)));
    app.account.logout().await.unwrap();
    assert!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .is_err()
    );
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn concurrent_loads_for_a_chat_share_the_result() {
    let (_dir, _app, service, api, mut calls) = fixture(vec![(true, page(9, false, false))]).await;
    local(&service, 10, false).await;
    let first = tokio::spawn({
        let service = service.clone();
        async move { service.load_saved_message(conversation(), id(1009)).await }
    });
    calls.recv().await.unwrap();
    let second = tokio::spawn({
        let service = service.clone();
        async move { service.load_saved_message(conversation(), id(1009)).await }
    });
    tokio::task::yield_now().await;
    assert!(calls.try_recv().is_err());
    api.gate.add_permits(1);
    assert_eq!(
        first.await.unwrap().unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert_eq!(
        second.await.unwrap().unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn sparse_history_is_filled_before_loading_or_opening() {
    let response = || {
        Ok(ConversationMessagesResponse {
            messages: (1..100).rev().map(|n| item(n, false)).collect(),
            next_before: None,
        })
    };
    let (_dir, _app, service, _api, mut calls) = fixture(vec![(false, response())]).await;
    for n in (1..=20).chain(100..=120) {
        local(&service, n, false).await;
    }
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1050))
            .await
            .unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert_eq!(
        calls.recv().await.unwrap().before,
        Some(SequenceNumber(100))
    );
    let rows = service
        .messages_back_to(conversation(), id(1015))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(rows.len(), 120);
    assert!(calls.try_recv().is_err());

    let (_dir, _app, service, _api, mut calls) = fixture(vec![(false, response())]).await;
    for n in (1..=20).chain(100..=120) {
        local(&service, n, false).await;
    }
    let (rows, _) = service
        .messages_back_to_with_receipts(conversation(), id(1015))
        .await
        .unwrap();
    assert_eq!(rows.unwrap().len(), 120);
    assert_eq!(
        calls.recv().await.unwrap().before,
        Some(SequenceNumber(100))
    );
}

#[tokio::test]
async fn opening_a_gap_offline_is_unavailable_and_server_absences_are_remembered() {
    let (_dir, _app, offline, _api, _calls) = fixture(vec![(false, Err(CoreError::Network))]).await;
    local(&offline, 10, false).await;
    local(&offline, 8, false).await;
    assert!(
        offline
            .messages_back_to(conversation(), id(1008))
            .await
            .unwrap()
            .is_none()
    );

    let (_dir, _app, service, _api, mut calls) =
        fixture(vec![(false, page(8, false, false))]).await;
    local(&service, 10, false).await;
    local(&service, 8, false).await;
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(10)));
    assert_eq!(
        service
            .messages_back_to(conversation(), id(1008))
            .await
            .unwrap()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        service
            .load_saved_message(conversation(), id(1008))
            .await
            .unwrap(),
        LoadSavedMessageResult::Loaded
    );
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn large_gap_walks_every_history_page() {
    let response = |start: u64, end: u64, more: bool| {
        Ok(ConversationMessagesResponse {
            messages: (start..=end).rev().map(|n| item(n, false)).collect(),
            next_before: more.then_some(SequenceNumber(start)),
        })
    };
    let (_dir, _app, service, _api, mut calls) = fixture(vec![
        (false, response(150, 249, true)),
        (false, response(50, 149, true)),
        (false, response(1, 49, false)),
    ])
    .await;
    local(&service, 250, false).await;
    local(&service, 1, false).await;
    assert_eq!(
        service
            .messages_back_to(conversation(), id(1001))
            .await
            .unwrap()
            .unwrap()
            .len(),
        250
    );
    for boundary in [250, 150, 50] {
        assert_eq!(
            calls.recv().await.unwrap().before,
            Some(SequenceNumber(boundary))
        );
    }
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn history_refresh_notifies_when_a_saved_message_is_parked() {
    let response = Ok(ConversationMessagesResponse {
        messages: vec![item(2, false), item(1, true)],
        next_before: None,
    });
    let (_dir, _app, service, _api, _calls) = fixture(vec![(false, response)]).await;
    local(&service, 3, false).await;
    local(&service, 1, false).await;
    assert_eq!(
        service
            .save_message(conversation(), id(1001))
            .await
            .unwrap(),
        SaveMessageResult::Saved
    );
    let mut changes = service.subscribe_changes();
    service.messages(conversation(), None, 3).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation())
    );
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .unavailable
            .len(),
        1
    );
}

#[tokio::test]
async fn history_refresh_notifies_before_a_later_malformed_row() {
    let mut malformed = item(1, false);
    malformed.body = None;
    let response = Ok(ConversationMessagesResponse {
        messages: vec![item(2, true), malformed],
        next_before: None,
    });
    let (_dir, _app, service, _api, _calls) = fixture(vec![(false, response)]).await;
    local(&service, 3, false).await;
    local(&service, 2, false).await;
    service
        .save_message(conversation(), id(1002))
        .await
        .unwrap();
    let mut changes = service.subscribe_changes();

    assert_eq!(
        service.messages(conversation(), None, 3).await,
        Err(CoreError::Internal)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation())
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .unavailable
            .len(),
        1
    );
}

#[tokio::test]
async fn history_refresh_only_notifies_when_a_missing_saved_message_becomes_readable() {
    let (_dir, _app, service, _api, mut calls) =
        fixture((0..6).map(|_| (false, page(8, false, false))).collect()).await;
    local(&service, 8, false).await;
    assert_eq!(
        service
            .save_message(conversation(), id(1008))
            .await
            .unwrap(),
        SaveMessageResult::Saved
    );
    service
        .store
        .run(|store| {
            store.reset_snapshot(
                &Snapshot {
                    conversations: vec![chat_row()],
                    messages: vec![local_row(10, false)],
                },
                EventSeq(1),
            )
        })
        .await
        .unwrap();
    let mut changes = service.subscribe_changes();
    service.messages(conversation(), None, 3).await.unwrap();
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation())
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .items
            .len(),
        1
    );
    service.messages(conversation(), None, 3).await.unwrap();
    assert!(changes.try_recv().is_err());
    for _ in 0..6 {
        assert_eq!(calls.try_recv().unwrap().before, Some(SequenceNumber(10)));
    }
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn history_refresh_does_not_notify_when_a_parked_saved_message_stays_parked() {
    let (_dir, _app, service, _api, _calls) =
        fixture((0..3).map(|_| (false, page(8, false, false))).collect()).await;
    local(&service, 10, false).await;
    local(&service, 8, false).await;
    service
        .save_message(conversation(), id(1008))
        .await
        .unwrap();
    local(&service, 8, true).await;
    let mut changes = service.subscribe_changes();
    service.messages(conversation(), None, 3).await.unwrap();
    assert!(changes.try_recv().is_err());
    assert_eq!(
        service
            .saved_messages(None, None)
            .await
            .unwrap()
            .unavailable
            .len(),
        1
    );
}

#[tokio::test]
async fn an_empty_nonterminal_page_stops_the_walk() {
    let response = Ok(ConversationMessagesResponse {
        messages: Vec::new(),
        next_before: Some(SequenceNumber(9)),
    });
    let (_dir, _app, service, _api, mut calls) = fixture(vec![(false, response)]).await;
    local(&service, 10, false).await;
    assert_eq!(
        service.load_saved_message(conversation(), id(1001)).await,
        Err(CoreError::Internal)
    );
    assert_eq!(calls.recv().await.unwrap().before, Some(SequenceNumber(10)));
    assert!(calls.try_recv().is_err());
}

#[tokio::test]
async fn an_empty_terminal_page_does_not_notify() {
    let response = Ok(ConversationMessagesResponse {
        messages: Vec::new(),
        next_before: None,
    });
    let (_dir, _app, service, _api, mut calls) = fixture(vec![(false, response)]).await;
    local(&service, 10, false).await;
    let mut changes = service.subscribe_changes();

    assert_eq!(
        service.load_saved_message(conversation(), id(1001)).await,
        Ok(LoadSavedMessageResult::Gone)
    );
    assert_eq!(calls.try_recv().unwrap().before, Some(SequenceNumber(10)));
    assert!(changes.try_recv().is_err());
}

#[tokio::test]
async fn saved_history_failed_page_can_retry_and_notify() {
    let mut malformed = item(8, false);
    malformed.body = None;
    let failed = Ok(ConversationMessagesResponse {
        messages: vec![item(9, false), malformed],
        next_before: None,
    });
    let retry = Ok(ConversationMessagesResponse {
        messages: vec![item(9, false), item(8, false)],
        next_before: None,
    });
    let (_dir, _app, service, _api, _calls) = fixture(vec![(false, failed), (false, retry)]).await;
    local(&service, 10, false).await;
    let mut changes = service.subscribe_changes();
    assert_eq!(
        service.load_saved_message(conversation(), id(1008)).await,
        Err(CoreError::Internal)
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        service
            .store
            .run(|s| s.page(conversation(), None, 20))
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        service.load_saved_message(conversation(), id(1008)).await,
        Ok(LoadSavedMessageResult::Loaded)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation())
    );
    assert!(changes.try_recv().is_err());
    assert_eq!(
        service
            .store
            .run(|s| s.page(conversation(), None, 20))
            .await
            .unwrap()
            .len(),
        3
    );
}

#[tokio::test]
async fn saved_history_storage_error_does_not_notify_and_retry_does() {
    let mut invalid = item(1, false);
    invalid.sequence_number = SequenceNumber(u64::MAX);
    let failed = Ok(ConversationMessagesResponse {
        messages: vec![invalid],
        next_before: None,
    });
    let (_dir, _app, service, _api, _calls) =
        fixture(vec![(false, failed), (false, page(1, false, false))]).await;
    let mut changes = service.subscribe_changes();
    assert!(
        service
            .load_saved_message(conversation(), id(1001))
            .await
            .is_err()
    );
    assert!(changes.try_recv().is_err());
    assert!(
        service
            .store
            .run(|s| s.page(conversation(), None, 20))
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        service.load_saved_message(conversation(), id(1001)).await,
        Ok(LoadSavedMessageResult::Loaded)
    );
    assert_eq!(
        changes.try_recv().unwrap(),
        ChatChange::MessagesChanged(conversation())
    );
    assert!(changes.try_recv().is_err());
}
