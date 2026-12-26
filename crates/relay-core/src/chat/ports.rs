use crate::CoreError;
use relay_domain::ConversationId;
use relay_protocol::http::{
    ConversationListResponse, ConversationMessagesResponse, ConversationSummary, HistoryQuery,
};
use std::future::Future;

/// One HTTP attempt per call; authentication retries belong to the account service.
pub trait ChatApi: Send + Sync + 'static {
    /// Opens or returns the direct conversation with a verified handle.
    fn open_direct(
        &self,
        access: String,
        handle: String,
    ) -> impl Future<Output = Result<ConversationSummary, CoreError>> + Send;
    /// Lists conversation summaries, newest first, using the server cursor.
    fn list_conversations(
        &self,
        access: String,
        cursor: Option<String>,
    ) -> impl Future<Output = Result<ConversationListResponse, CoreError>> + Send;
    /// Reads one conversation summary without holding the account session lock.
    fn conversation(
        &self,
        access: String,
        id: ConversationId,
    ) -> impl Future<Output = Result<ConversationSummary, CoreError>> + Send;
    /// Fetches one page of confirmed messages for a conversation.
    fn history(
        &self,
        access: String,
        conversation_id: ConversationId,
        query: HistoryQuery,
    ) -> impl Future<Output = Result<ConversationMessagesResponse, CoreError>> + Send;
}

/// WebSocket connection halves supplied by the transport adapter.
pub trait SyncTransport: Send + Sync + 'static {
    /// Outbound half of a connection.
    type Sender: SyncSender;
    /// Inbound half of a connection.
    type Receiver: SyncReceiver;
    /// Authenticates and returns the two halves of a live connection.
    fn connect(
        &self,
        access: String,
    ) -> impl Future<Output = Result<(Self::Sender, Self::Receiver), relay_network::ws::WsError>> + Send;
}

/// Typed outbound frames; message sends return the wire request ID for correlation.
pub trait SyncSender: Send + Sync {
    /// Sends one message and returns the wire request id for correlation.
    fn send_message(
        &self,
        message: relay_protocol::MessageSend,
    ) -> impl Future<Output = Result<String, relay_network::ws::WsError>> + Send;
    /// Starts catch-up from a durable cursor with `sync.hello`.
    fn send_hello(
        &self,
        hello: relay_protocol::SyncHello,
    ) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
    /// Acknowledges a durably applied cursor.
    fn send_ack(
        &self,
        ack: relay_protocol::SyncAck,
    ) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
    /// Advances a conversation read cursor with `conversation.read` and returns the wire request id.
    fn send_conversation_read(
        &self,
        read: relay_protocol::ConversationRead,
    ) -> impl Future<Output = Result<String, relay_network::ws::WsError>> + Send;
    /// Reauthorizes the live socket after HTTPS token rotation.
    fn send_auth_refresh(
        &self,
        refresh: relay_protocol::AuthRefresh,
    ) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
    /// Closes the socket; safe to call once per connection.
    fn close(&self) -> impl Future<Output = Result<(), relay_network::ws::WsError>> + Send;
}

/// Decoded inbound frames.
pub trait SyncReceiver: Send {
    /// Waits for the next decoded frame, or the disconnect reason.
    fn recv(
        &mut self,
    ) -> impl Future<Output = Result<relay_network::ws::ServerFrame, relay_network::ws::WsError>> + Send;
    /// Releases the receive half without waiting for another frame.
    fn close(self) -> impl Future<Output = ()> + Send;
}
