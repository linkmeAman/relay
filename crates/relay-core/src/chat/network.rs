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

/// Production WebSocket transport for sync.
pub struct NetworkSyncTransport(String);

impl NetworkSyncTransport {
    /// Targets `base_url`; each connect performs its own upgrade handshake.
    pub fn new(base_url: String) -> Self {
        Self(base_url)
    }
}

impl super::ports::SyncTransport for NetworkSyncTransport {
    type Sender = relay_network::ws::WsSender;
    type Receiver = relay_network::ws::WsReceiver;

    async fn connect(
        &self,
        access: String,
    ) -> Result<(Self::Sender, Self::Receiver), relay_network::ws::WsError> {
        relay_network::ws::WsClient::connect_with_timings(&self.0, &access, Default::default())
            .await
    }
}

impl super::ports::SyncSender for relay_network::ws::WsSender {
    async fn send_message(
        &self,
        message: relay_protocol::MessageSend,
    ) -> Result<String, relay_network::ws::WsError> {
        Ok(self.send_message(message).await?.to_string())
    }
    async fn send_hello(
        &self,
        hello: relay_protocol::SyncHello,
    ) -> Result<(), relay_network::ws::WsError> {
        self.send_sync_hello(hello).await.map(|_| ())
    }
    async fn send_ack(
        &self,
        ack: relay_protocol::SyncAck,
    ) -> Result<(), relay_network::ws::WsError> {
        self.send_sync_ack(ack).await.map(|_| ())
    }
    async fn send_conversation_read(
        &self,
        read: relay_protocol::ConversationRead,
    ) -> Result<String, relay_network::ws::WsError> {
        Ok(self.send_conversation_read(read).await?.to_string())
    }
    async fn send_auth_refresh(
        &self,
        refresh: relay_protocol::AuthRefresh,
    ) -> Result<(), relay_network::ws::WsError> {
        self.send_auth_refresh(refresh).await.map(|_| ())
    }
    async fn close(&self) -> Result<(), relay_network::ws::WsError> {
        self.close().await
    }
}

impl super::ports::SyncReceiver for relay_network::ws::WsReceiver {
    async fn recv(&mut self) -> Result<relay_network::ws::ServerFrame, relay_network::ws::WsError> {
        self.recv().await
    }
    async fn close(self) {
        self.close().await;
    }
}
