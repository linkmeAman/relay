use crate::CoreError;
use relay_domain::ConversationId;
use relay_protocol::http::{
    ConversationListResponse, ConversationMessagesResponse, ConversationSummary, HistoryQuery,
};
use std::future::Future;

/// One HTTP attempt per call; authentication retries belong to the account service.
pub trait ChatApi: Send + Sync + 'static {
    fn open_direct(
        &self,
        access: String,
        handle: String,
    ) -> impl Future<Output = Result<ConversationSummary, CoreError>> + Send;
    fn list_conversations(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> impl Future<Output = Result<ConversationListResponse, CoreError>> + Send;
    fn history(
        &self,
        access: String,
        conversation_id: ConversationId,
        query: HistoryQuery,
    ) -> impl Future<Output = Result<ConversationMessagesResponse, CoreError>> + Send;
}
