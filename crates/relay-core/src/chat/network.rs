use super::ports::ChatApi;
use crate::CoreError;
use relay_domain::ConversationId;
use relay_network::ApiClient;
use relay_protocol::http::{
    ConversationListQuery, ConversationListResponse, ConversationMessagesResponse,
    ConversationSummary, HistoryQuery,
};

/// Adapter to the shared HTTP client.
pub struct NetworkChatApi(pub ApiClient);

impl ChatApi for NetworkChatApi {
    async fn open_direct(
        &self,
        access: String,
        handle: String,
    ) -> Result<ConversationSummary, CoreError> {
        Ok(self.0.open_direct(&access, &handle).await?.0)
    }
    async fn list_conversations(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> Result<ConversationListResponse, CoreError> {
        Ok(self
            .0
            .list_conversations(
                &access,
                &ConversationListQuery {
                    cursor,
                    limit: None,
                },
            )
            .await?)
    }
    async fn history(
        &self,
        access: String,
        id: ConversationId,
        query: HistoryQuery,
    ) -> Result<ConversationMessagesResponse, CoreError> {
        Ok(self.0.history(&access, id, &query).await?)
    }
}
