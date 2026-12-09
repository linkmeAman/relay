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

/// WebSocket connection halves supplied by the transport adapter.
pub trait SyncTransport: Send + Sync + 'static {
    type Sender: SyncSender;
    type Receiver: SyncReceiver;
    fn connect(
        &self,
        access: String,
    ) -> impl Future<Output = Result<(Self::Sender, Self::Receiver), relay_network::ws::WsError>> + Send;
}

/// Typed outbound frames; message sends return the wire request ID for correlation.
pub trait SyncSender: Send + Sync {
    fn send_message(
        &self,
        message: relay_protocol::MessageSend,
    ) -> impl Future<Output = Result<String, relay_network::ws::WsError>> + Send;
    fn send_hello(
        &self,
        hello: relay_protocol::SyncHello,
    ) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
    fn send_ack(
        &self,
        ack: relay_protocol::SyncAck,
    ) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
    fn close(&self) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
}

/// Decoded inbound frames.
pub trait SyncReceiver: Send {
    fn recv(
        &mut self,
    ) -> impl Future<Output = Result<relay_network::ws::ServerFrame, relay_network::ws::WsError>> + Send;
    fn close(self) -> impl Future<Output = ()> + Send;
}
