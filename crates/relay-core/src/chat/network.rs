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
    async fn conversation(
        &self,
        access: String,
        id: ConversationId,
    ) -> Result<ConversationSummary, CoreError> {
        self.0
            .conversation(&access, id)
            .await
            .map_err(|error| match error {
                relay_network::Error::Api(error)
                    if error.status == 404
                        && error.code == relay_protocol::http::HttpErrorCode::NotFound =>
                {
                    CoreError::Api(relay_protocol::http::HttpErrorCode::NotFound)
                }
                relay_network::Error::Api(error) if error.status == 404 => CoreError::Internal,
                relay_network::Error::Api(error) if error.status == 429 => {
                    CoreError::Api(relay_protocol::http::HttpErrorCode::RateLimited)
                }
                relay_network::Error::Api(error) if error.status == 401 => {
                    CoreError::Api(relay_protocol::http::HttpErrorCode::Unauthorized)
                }
                relay_network::Error::Api(error)
                    if error.code == relay_protocol::http::HttpErrorCode::NotFound =>
                {
                    CoreError::Api(relay_protocol::http::HttpErrorCode::Internal)
                }
                other => other.into(),
            })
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

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[tokio::test]
    async fn only_readable_not_found_404_completes_a_contact_mark() {
        for (status, body, expected) in [
            (
                "404 Not Found",
                r#"{"code":"not_found","message":"missing"}"#,
                CoreError::Api(relay_protocol::http::HttpErrorCode::NotFound),
            ),
            (
                "404 Not Found",
                r#"{"code":"unauthorized","message":"missing"}"#,
                CoreError::Internal,
            ),
            (
                "404 Not Found",
                "<html>proxy error</html>",
                CoreError::Internal,
            ),
            (
                "500 Internal Server Error",
                r#"{"code":"not_found","message":"missing"}"#,
                CoreError::Api(relay_protocol::http::HttpErrorCode::Internal),
            ),
            (
                "401 Unauthorized",
                r#"{"code":"not_found","message":"missing"}"#,
                CoreError::Api(relay_protocol::http::HttpErrorCode::Unauthorized),
            ),
        ] {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let server = std::thread::spawn(move || {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0_u8; 4096];
                let _ = stream.read(&mut request).unwrap();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                stream.write_all(response.as_bytes()).unwrap();
            });
            let api = NetworkChatApi(ApiClient::new(format!("http://{addr}")).unwrap());
            let id = "00000000-0000-0000-0000-000000000001".parse().unwrap();
            assert_eq!(
                api.conversation("token".into(), id).await.unwrap_err(),
                expected
            );
            server.join().unwrap();
        }
    }
}
