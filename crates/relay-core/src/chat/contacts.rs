//! Contact stop operations, independent of the chat transport port.
use super::{ChatService, network::NetworkChatApi, ports::ChatApi, sync_driver::ChatChange};
use crate::{AccountApi, CoreError};
use relay_domain::{ConversationId, UserId};
use relay_protocol::http::BlockedPeopleResponse;
use std::future::Future;

/// One authenticated attempt at a contact operation.
pub trait ContactApi: Send + Sync {
    /// Change the caller's block.
    fn set_blocked(
        &self,
        access: String,
        user: UserId,
        blocked: bool,
    ) -> impl Future<Output = Result<(), CoreError>> + Send;
    /// Read a page of blocks.
    fn blocked_people(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> impl Future<Output = Result<BlockedPeopleResponse, CoreError>> + Send;
}

impl ContactApi for NetworkChatApi {
    async fn set_blocked(
        &self,
        access: String,
        user: UserId,
        blocked: bool,
    ) -> Result<(), CoreError> {
        Ok(self.0.set_blocked(&access, user, blocked).await?)
    }
    async fn blocked_people(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> Result<BlockedPeopleResponse, CoreError> {
        Ok(self.0.blocked_people(&access, cursor.as_deref()).await?)
    }
}

impl<A: ChatApi + ContactApi, B: AccountApi> ChatService<A, B> {
    /// Set a block and, for a chat, store the confirmed summary before returning.
    pub async fn set_blocked(
        &self,
        user: UserId,
        conversation: Option<ConversationId>,
        blocked: bool,
    ) -> Result<(), CoreError> {
        let stamp = self.account.active_stamp().await?;
        if stamp.identity.user_id != self.self_user_id {
            return Err(CoreError::NotSignedIn);
        }
        let changed = self
            .request(|access| self.api.set_blocked(access, user, blocked))
            .await;
        if self.account.active_stamp().await.ok() != Some(stamp) {
            return Err(CoreError::NotSignedIn);
        }
        if changed.is_err()
            && (conversation.is_none()
                || !matches!(
                    changed,
                    Err(CoreError::Network
                        | CoreError::Internal
                        | CoreError::Api(relay_protocol::http::HttpErrorCode::Internal))
                ))
        {
            return changed;
        }
        if let Some(id) = conversation {
            let summary = match self
                .request(|access| self.api.conversation(access, id))
                .await
            {
                Ok(summary) => summary,
                Err(CoreError::NotSignedIn) => return Err(CoreError::NotSignedIn),
                Err(error) => return Err(changed.err().unwrap_or(error)),
            };
            if self.account.active_stamp().await.ok() != Some(stamp) {
                return Err(CoreError::NotSignedIn);
            }
            if summary.id != id || summary.peer.user_id != user {
                return Err(CoreError::InvalidInput);
            }
            let confirmed = summary
                .contact_state
                .as_ref()
                .is_some_and(|state| state.blocked_by_me == blocked);
            self.save_conversation(summary).await?;
            let _ = self.changes.send(ChatChange::ConversationsChanged);
            if !confirmed {
                return Err(changed.err().unwrap_or(CoreError::Internal));
            }
        }
        Ok(())
    }

    /// Read one server page; the caller controls pagination.
    pub async fn blocked_people(
        &self,
        cursor: Option<String>,
    ) -> Result<BlockedPeopleResponse, CoreError> {
        self.request(|access| self.api.blocked_people(access, cursor.clone()))
            .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{
        AccountService,
        chat::store::StoreHandle,
        chat_runtime::support::{Fake, stored},
    };
    use relay_protocol::http::{
        ConversationListResponse, ConversationMessagesResponse, ConversationSummary,
        DirectConversationResponse, HistoryQuery,
    };
    use std::sync::Arc;

    struct Api {
        change: Result<(), CoreError>,
        summary: Result<ConversationSummary, CoreError>,
        logout: Option<Arc<AccountService<Fake>>>,
        overlap: Option<
            Arc<(
                tokio::sync::Notify,
                tokio::sync::Notify,
                std::sync::atomic::AtomicUsize,
            )>,
        >,
    }
    impl ChatApi for Api {
        async fn conversation(
            &self,
            _: String,
            _: ConversationId,
        ) -> Result<ConversationSummary, CoreError> {
            if let Some(gate) = &self.overlap
                && gate.2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0
            {
                gate.0.notify_one();
                gate.1.notified().await;
            }
            self.summary.clone()
        }
        async fn open_direct(
            &self,
            _: String,
            _: String,
        ) -> Result<ConversationSummary, CoreError> {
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
    impl ContactApi for Api {
        async fn set_blocked(&self, _: String, _: UserId, _: bool) -> Result<(), CoreError> {
            if let Some(account) = self.logout.clone() {
                let (started, received) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _ = started.send(());
                    let _ = account.logout().await;
                });
                let _ = received.await;
            }
            self.change
        }
        async fn blocked_people(
            &self,
            _: String,
            _: Option<String>,
        ) -> Result<BlockedPeopleResponse, CoreError> {
            unreachable!()
        }
    }

    #[tokio::test]
    async fn lost_answer_is_resolved_only_by_the_server_summary() {
        for (change, server_blocked, expected) in [
            (Ok(()), true, Ok(())),
            (Err(CoreError::Network), true, Ok(())),
            (Err(CoreError::Network), false, Err(CoreError::Network)),
            (Ok(()), false, Err(CoreError::Internal)),
            (Err(CoreError::Internal), true, Ok(())),
            (Err(CoreError::Internal), false, Err(CoreError::Internal)),
            (
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::Internal,
                )),
                true,
                Ok(()),
            ),
            (
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::Internal,
                )),
                false,
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::Internal,
                )),
            ),
            (
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::NotFound,
                )),
                true,
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::NotFound,
                )),
            ),
            (
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::RateLimited,
                )),
                true,
                Err(CoreError::Api(
                    relay_protocol::http::HttpErrorCode::RateLimited,
                )),
            ),
        ] {
            let dir = tempfile::tempdir().unwrap();
            let mut summary: ConversationSummary =
                serde_json::from_str::<DirectConversationResponse>(include_str!(
                    "../../../../docs/protocol/fixtures/http/conversation_single_response.json"
                ))
                .unwrap()
                .conversation;
            summary.contact_state.as_mut().unwrap().blocked_by_me = server_blocked;
            let id = summary.id;
            let peer = summary.peer.user_id;
            let account = Arc::new(AccountService::new(Fake::default()));
            account.restore(stored("refresh")).await.unwrap();
            let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
                .await
                .unwrap();
            let service = ChatService::new(
                Api {
                    change,
                    summary: Ok(summary),
                    logout: None,
                    overlap: None,
                },
                account,
                stored("").user_id,
                store,
            );
            assert_eq!(service.set_blocked(peer, Some(id), true).await, expected);
            let rows = service.conversations().await.unwrap();
            if matches!(
                change,
                Ok(())
                    | Err(CoreError::Network
                        | CoreError::Internal
                        | CoreError::Api(relay_protocol::http::HttpErrorCode::Internal))
            ) {
                assert_eq!(
                    rows[0].contact_state.as_ref().unwrap().blocked_by_me,
                    server_blocked
                );
            } else {
                assert!(rows.is_empty());
            }
        }
    }
    #[tokio::test]
    async fn state_only_changes_reach_the_conversation_stream_once() {
        for can_block_only in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let summary = serde_json::from_str::<DirectConversationResponse>(include_str!(
                "../../../../docs/protocol/fixtures/http/conversation_single_response.json"
            ))
            .unwrap()
            .conversation;
            let id = summary.id;
            let peer = summary.peer.user_id;
            let mut previous = summary.clone();
            if can_block_only {
                previous.contact_state.as_mut().unwrap().can_block = true;
            } else {
                previous.contact_state.as_mut().unwrap().blocked_by_me = false;
            }
            let account = Arc::new(AccountService::new(Fake::default()));
            account.restore(stored("refresh")).await.unwrap();
            let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
                .await
                .unwrap();
            let service = ChatService::new(
                Api {
                    change: Ok(()),
                    summary: Ok(summary),
                    logout: None,
                    overlap: None,
                },
                account,
                stored("").user_id,
                store,
            );
            service.save_conversation(previous).await.unwrap();
            let mut changes = service.subscribe_changes();
            service.set_blocked(peer, Some(id), true).await.unwrap();
            let mut conversations = 0;
            while let Ok(change) = changes.try_recv() {
                if change == ChatChange::ConversationsChanged {
                    conversations += 1;
                }
            }
            assert_eq!(conversations, 1);
            assert!(
                service.conversations().await.unwrap()[0]
                    .contact_state
                    .as_ref()
                    .unwrap()
                    .blocked_by_me
            );
        }
    }
    #[tokio::test]
    async fn sign_out_after_change_does_not_store_a_summary() {
        let dir = tempfile::tempdir().unwrap();
        let summary = serde_json::from_str::<DirectConversationResponse>(include_str!(
            "../../../../docs/protocol/fixtures/http/conversation_single_response.json"
        ))
        .unwrap()
        .conversation;
        let id = summary.id;
        let peer = summary.peer.user_id;
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh")).await.unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
            .await
            .unwrap();
        let service = ChatService::new(
            Api {
                change: Ok(()),
                summary: Ok(summary),
                logout: Some(account.clone()),
                overlap: None,
            },
            account,
            stored("").user_id,
            store,
        );
        assert_eq!(
            service.set_blocked(peer, Some(id), true).await,
            Err(CoreError::NotSignedIn)
        );
        assert!(service.conversations().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn successful_change_with_failed_summary_does_not_store_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        let summary = serde_json::from_str::<DirectConversationResponse>(include_str!(
            "../../../../docs/protocol/fixtures/http/conversation_single_response.json"
        ))
        .unwrap()
        .conversation;
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh")).await.unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
            .await
            .unwrap();
        let service = ChatService::new(
            Api {
                change: Ok(()),
                summary: Err(CoreError::Network),
                logout: None,
                overlap: None,
            },
            account,
            stored("").user_id,
            store,
        );
        assert_eq!(
            service
                .set_blocked(summary.peer.user_id, Some(summary.id), true)
                .await,
            Err(CoreError::Network)
        );
        assert!(service.conversations().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn overlapping_block_and_unblock_store_last_server_summary() {
        let dir = tempfile::tempdir().unwrap();
        let mut summary = serde_json::from_str::<DirectConversationResponse>(include_str!(
            "../../../../docs/protocol/fixtures/http/conversation_single_response.json"
        ))
        .unwrap()
        .conversation;
        summary.contact_state.as_mut().unwrap().blocked_by_me = false;
        let (id, peer) = (summary.id, summary.peer.user_id);
        let gate = Arc::new((
            tokio::sync::Notify::new(),
            tokio::sync::Notify::new(),
            std::sync::atomic::AtomicUsize::new(0),
        ));
        let account = Arc::new(AccountService::new(Fake::default()));
        account.restore(stored("refresh")).await.unwrap();
        let store = StoreHandle::open(dir.path().join("store.db"), [3; 32])
            .await
            .unwrap();
        let service = ChatService::new(
            Api {
                change: Ok(()),
                summary: Ok(summary),
                logout: None,
                overlap: Some(gate.clone()),
            },
            account,
            stored("").user_id,
            store,
        );
        let block = service.set_blocked(peer, Some(id), true);
        let unblock = async {
            gate.0.notified().await;
            let result = service.set_blocked(peer, Some(id), false);
            tokio::pin!(result);
            tokio::select! {
                result = &mut result => panic!("unblock completed before releasing the first summary: {result:?}"),
                _ = tokio::task::yield_now() => {}
            }
            gate.1.notify_one();
            result.await
        };
        let both = async { tokio::join!(block, unblock) };
        let (first, second) = tokio::time::timeout(std::time::Duration::from_secs(10), both)
            .await
            .unwrap();
        assert_eq!(first, Err(CoreError::Internal));
        assert_eq!(second, Ok(()));
        assert!(
            !service.conversations().await.unwrap()[0]
                .contact_state
                .as_ref()
                .unwrap()
                .blocked_by_me
        );
    }
}
