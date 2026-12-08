//! Axum `/v1/ws` WebSocket upgrade route and socket adapter (`SEC-008`, `SEC-009`, `BE-031`, `BE-034`, `PRO-021`, `PRO-031`).

use std::{
    io,
    sync::{Arc, Mutex},
};

use axum::{
    Extension, Router,
    extract::{
        WebSocketUpgrade,
        ws::{CloseFrame, Message, Utf8Bytes, WebSocket},
    },
    response::Response,
    routing::get,
};
use relay_protocol::{CloseCode, http::paths, limits::MAX_FRAME_BYTES};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
};
use tokio_util::sync::CancellationToken;

use crate::{
    infrastructure::outbox::WakeBus,
    modules::auth::{AuthPorts, AuthenticatedCaller},
    transport::http::state::AppState,
};

use super::{
    ConnectionIdentity, ConnectionRegistry, EventSyncer, FrameSink, FrameSource, MessageSender,
    WsFrame, WsHandler, spawn_with,
};

const INBOUND_CHANNEL_CAPACITY: usize = 16;
const OUTBOUND_CHANNEL_CAPACITY: usize = 16;

/// Shared state for WebSocket upgrades, connection tracking, and graceful shutdown.
pub struct WsState<M, S, W> {
    messaging: Arc<M>,
    sync: Arc<S>,
    wake_bus: Arc<W>,
    registry: ConnectionRegistry,
    drain: CancellationToken,
    tasks: Arc<Mutex<JoinSet<io::Result<()>>>>,
}

impl<M, S, W> Clone for WsState<M, S, W> {
    fn clone(&self) -> Self {
        Self {
            messaging: Arc::clone(&self.messaging),
            sync: Arc::clone(&self.sync),
            wake_bus: Arc::clone(&self.wake_bus),
            registry: self.registry.clone(),
            drain: self.drain.clone(),
            tasks: Arc::clone(&self.tasks),
        }
    }
}

impl<M, S, W> WsState<M, S, W>
where
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    /// Builds WebSocket upgrade state sharing the server's `ConnectionRegistry` and shutdown token.
    pub fn new(
        messaging: Arc<M>,
        sync: Arc<S>,
        wake_bus: Arc<W>,
        registry: ConnectionRegistry,
        drain: CancellationToken,
    ) -> Self {
        Self {
            messaging,
            sync,
            wake_bus,
            registry,
            drain,
            tasks: Arc::new(Mutex::new(JoinSet::new())),
        }
    }

    /// Signals all live WebSocket connections to drain (`4010`) and awaits tracked connection tasks (`BE-031`, `BE-034`).
    pub async fn shutdown(&self) {
        self.drain.cancel();
        let mut tasks = {
            let mut guard = self
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut *guard)
        };
        while let Some(res) = tasks.join_next().await {
            if let Err(err) = res {
                tracing::warn!(error = %err, "websocket connection task failed");
            } else if let Ok(Err(err)) = res {
                tracing::debug!(error = %err, "websocket connection ended with i/o error");
            }
        }
    }

    async fn serve_socket(&self, caller: AuthenticatedCaller, mut socket: WebSocket) {
        let identity = ConnectionIdentity {
            user_id: caller.user_id,
            device_id: caller.device_id,
            session_id: caller.session_id,
        };
        tracing::info!(
            user_id = %identity.user_id,
            device_id = %identity.device_id,
            session_id = %identity.session_id,
            "websocket connected"
        );
        let (in_tx, in_rx) = mpsc::channel(INBOUND_CHANNEL_CAPACITY);
        let (out_tx, mut out_rx) = mpsc::channel::<OutboundItem>(OUTBOUND_CHANNEL_CAPACITY);
        {
            let mut guard = self
                .tasks
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while let Some(res) = guard.try_join_next() {
                if let Err(err) = res {
                    tracing::warn!(error = %err, "completed websocket task panicked or cancelled");
                } else if let Ok(Err(err)) = res {
                    tracing::debug!(error = %err, "completed websocket connection ended with i/o error");
                }
            }
            let messaging = Arc::clone(&self.messaging);
            let sync = Arc::clone(&self.sync);
            let wake_bus = Arc::clone(&self.wake_bus);
            spawn_with(
                &mut guard,
                self.registry.clone(),
                identity,
                AxumSource(in_rx),
                AxumSink(out_tx),
                move |handle| WsHandler::new(identity, messaging, sync, wake_bus, handle),
                self.drain.clone(),
            );
        }

        loop {
            let permit = tokio::select! {
                biased;
                item = out_rx.recv() => {
                    if !send_outbound_item(&mut socket, item).await {
                        break;
                    }
                    continue;
                }
                permit = in_tx.reserve() => {
                    match permit {
                        Ok(permit) => permit,
                        Err(_) => break,
                    }
                }
            };

            tokio::select! {
                biased;
                item = out_rx.recv() => {
                    drop(permit);
                    if !send_outbound_item(&mut socket, item).await {
                        break;
                    }
                }
                inbound = socket.recv() => {
                    match inbound {
                        Some(Ok(msg)) => {
                            let frame = match msg {
                                Message::Text(text) => WsFrame::Text(text.to_string()),
                                // axum/tungstenite already replies to Ping; forward as Pong to reset idle timer.
                                Message::Ping(data) => WsFrame::Pong(data.to_vec()),
                                Message::Pong(data) => WsFrame::Pong(data.to_vec()),
                                Message::Close(frame) => WsFrame::Close(frame.map(|f| f.code)),
                                Message::Binary(_) => WsFrame::Text(String::new()),
                            };
                            permit.send(Ok(frame));
                        }
                        Some(Err(err)) => {
                            permit.send(Err(io::Error::other(err)));
                            break;
                        }
                        None => break,
                    }
                }
            }
        }
    }
}

async fn send_outbound_item(socket: &mut WebSocket, item: Option<OutboundItem>) -> bool {
    match item {
        Some(OutboundItem::Frame(msg)) => socket.send(msg).await.is_ok(),
        Some(OutboundItem::Close(close, ack)) => {
            let _ = socket.send(Message::Close(close)).await;
            let _ = ack.send(());
            false
        }
        None => false,
    }
}

enum OutboundItem {
    Frame(Message),
    Close(Option<CloseFrame>, oneshot::Sender<()>),
}

struct AxumSource(mpsc::Receiver<io::Result<WsFrame>>);

impl FrameSource for AxumSource {
    async fn next(&mut self) -> io::Result<Option<WsFrame>> {
        self.0.recv().await.transpose()
    }
}

struct AxumSink(mpsc::Sender<OutboundItem>);

impl FrameSink for AxumSink {
    async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
        match frame {
            WsFrame::Close(code) => {
                let (ack_tx, ack_rx) = oneshot::channel();
                let close = code.map(|code| CloseFrame {
                    code,
                    reason: Utf8Bytes::default(),
                });
                self.0
                    .send(OutboundItem::Close(close, ack_tx))
                    .await
                    .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed"))?;
                let _ = ack_rx.await;
                Ok(())
            }
            WsFrame::Text(text) => self
                .0
                .send(OutboundItem::Frame(Message::Text(text.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
            WsFrame::Ping(data) => self
                .0
                .send(OutboundItem::Frame(Message::Ping(data.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
            WsFrame::Pong(data) => self
                .0
                .send(OutboundItem::Frame(Message::Pong(data.into())))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "socket closed")),
        }
    }

    async fn close(&mut self, code: CloseCode) -> io::Result<()> {
        self.send(WsFrame::Close(Some(code.as_u16()))).await
    }
}

/// Returns the authenticated `GET /v1/ws` router.
pub fn router<P, M, S, W>(state: AppState<P>, ws: WsState<M, S, W>) -> Router
where
    P: AuthPorts,
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    Router::new()
        .route(paths::WS, get(upgrade::<M, S, W>))
        .layer(Extension(ws))
        .with_state(state)
}

async fn upgrade<M, S, W>(
    caller: AuthenticatedCaller,
    Extension(ws_state): Extension<WsState<M, S, W>>,
    ws: WebSocketUpgrade,
) -> Response
where
    M: MessageSender,
    S: EventSyncer,
    W: WakeBus + 'static,
{
    ws.max_frame_size(MAX_FRAME_BYTES)
        .max_message_size(MAX_FRAME_BYTES)
        .on_upgrade(move |socket| async move {
            ws_state.serve_socket(caller, socket).await;
        })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        infrastructure::outbox::InProcessWakeBus,
        modules::{
            auth::testing::harness,
            messaging::{MessagingError, SendCommand, SendOutcome},
            sync::{EventPage, SyncError},
        },
        transport::http::error::ApiError,
    };
    use axum::{extract::FromRequestParts, http::Request};
    use relay_domain::{DeviceId, EventSeq, UserId};

    struct UnusedSender;
    impl MessageSender for UnusedSender {
        async fn send(
            &self,
            _: UserId,
            _: DeviceId,
            _: SendCommand,
        ) -> Result<SendOutcome, MessagingError> {
            Err(MessagingError::NotFound)
        }
    }

    struct UnusedSyncer;
    impl EventSyncer for UnusedSyncer {
        async fn page(&self, _: UserId, _: EventSeq, _: usize) -> Result<EventPage, SyncError> {
            Err(SyncError::ResetRequired)
        }
    }

    #[tokio::test]
    async fn ws_upgrade_rejects_missing_invalid_and_query_string_tokens() {
        let (auth, _email, _fake) = harness();
        let state = AppState {
            auth: Arc::new(auth),
        };
        let ws_state = WsState::new(
            Arc::new(UnusedSender),
            Arc::new(UnusedSyncer),
            Arc::new(InProcessWakeBus::default()),
            ConnectionRegistry::default(),
            CancellationToken::new(),
        );
        let _router = router(state.clone(), ws_state.clone());

        for uri in ["/v1/ws", "/v1/ws?token=abc"] {
            let mut parts = Request::builder().uri(uri).body(()).unwrap().into_parts().0;
            assert!(matches!(
                AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
                Err(ApiError::Unauthorized)
            ));
            parts.headers.insert(
                axum::http::header::AUTHORIZATION,
                "Bearer invalid-token".parse().unwrap(),
            );
            assert!(matches!(
                AuthenticatedCaller::from_request_parts(&mut parts, &state).await,
                Err(ApiError::Unauthorized)
            ));
        }

        ws_state.shutdown().await;
    }
}
