//! Socket-independent connection lifecycle; callers supply authenticated identities and I/O.

mod authentication;
mod connection;
pub mod handler;
pub mod kicker;
mod rate_limit;
mod registry;
mod upgrade;

pub use connection::{
    FrameSink, FrameSource, HEARTBEAT_INTERVAL, IDLE_TIMEOUT, InboundHandler, WsFrame, spawn,
    spawn_with,
};
pub use handler::{EventSyncer, MessageSender, WsHandler};
pub use rate_limit::SendLimiter;
pub use registry::{ConnectionHandle, ConnectionIdentity, ConnectionRegistry};
pub use upgrade::{UpgradeHook, UpgradeStage, WsState, router};

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::transport::ws::{ConnectionIdentity, ConnectionRegistry};
    use relay_protocol::{CloseCode, limits::OUTBOUND_BUFFER_FRAMES};
    use std::{io, time::Duration};
    use tokio::{sync::mpsc, task::JoinSet, time::advance};
    use tokio_util::sync::CancellationToken;

    struct Source(mpsc::Receiver<io::Result<WsFrame>>);

    impl FrameSource for Source {
        async fn next(&mut self) -> io::Result<Option<WsFrame>> {
            self.0.recv().await.transpose()
        }
    }

    struct Sink {
        frames: mpsc::Sender<WsFrame>,
        blocked: bool,
    }

    impl FrameSink for Sink {
        async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
            if self.blocked {
                std::future::pending::<()>().await;
            }
            self.frames.send(frame).await.map_err(io::Error::other)
        }

        async fn close(&mut self, code: CloseCode) -> io::Result<()> {
            self.frames
                .send(WsFrame::Close(Some(code.as_u16())))
                .await
                .map_err(io::Error::other)
        }
    }

    struct Echo;

    impl InboundHandler for Echo {
        async fn handle(&mut self, text: String) -> io::Result<Option<WsFrame>> {
            Ok(Some(WsFrame::Text(text)))
        }
    }

    struct Fixture {
        registry: ConnectionRegistry,
        tasks: JoinSet<io::Result<()>>,
        drain: CancellationToken,
    }

    fn identity(n: u128) -> ConnectionIdentity {
        ConnectionIdentity {
            user_id: "00000000-0000-7000-8000-000000000001".parse().unwrap(),
            device_id: format!("00000000-0000-7000-8000-{n:012x}").parse().unwrap(),
            session_id: format!("00000000-0000-7000-8000-{n:012x}").parse().unwrap(),
            family: None,
        }
    }

    impl Fixture {
        fn new() -> Self {
            Self {
                registry: ConnectionRegistry::default(),
                tasks: JoinSet::new(),
                drain: CancellationToken::new(),
            }
        }

        fn connect(
            &mut self,
            id: ConnectionIdentity,
            blocked: bool,
        ) -> (
            ConnectionHandle,
            mpsc::Sender<io::Result<WsFrame>>,
            mpsc::Receiver<WsFrame>,
        ) {
            let (in_tx, in_rx) = mpsc::channel(8);
            let (out_tx, out_rx) = mpsc::channel(16);
            let handle = spawn(
                &mut self.tasks,
                self.registry.clone(),
                id,
                Source(in_rx),
                Sink {
                    frames: out_tx,
                    blocked,
                },
                Echo,
                self.drain.clone(),
            );
            (handle, in_tx, out_rx)
        }

        async fn finish(&mut self) {
            self.drain.cancel();
            while let Some(result) = self.tasks.join_next().await {
                result.unwrap().unwrap();
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_heartbeat_ping_ws_idle_timeout_ping_every_twenty_seconds_and_idle_normal_close_at_sixty()
     {
        let mut f = Fixture::new();
        let (_, _input, mut output) = f.connect(identity(1), false);
        tokio::task::yield_now().await;
        assert!(output.try_recv().is_err());
        advance(Duration::from_secs(19)).await;
        assert!(output.try_recv().is_err());
        advance(Duration::from_secs(1)).await;
        assert_eq!(output.recv().await, Some(WsFrame::Ping(vec![])));
        advance(HEARTBEAT_INTERVAL).await;
        assert_eq!(output.recv().await, Some(WsFrame::Ping(vec![])));
        advance(HEARTBEAT_INTERVAL).await;
        assert_eq!(output.recv().await, Some(WsFrame::Close(Some(1000))));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert!(f.registry.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ws_all_inbound_activity_resets_idle_and_text_uses_handler() {
        for frame in [
            WsFrame::Text("hello".into()),
            WsFrame::Pong(vec![1]),
            WsFrame::Ping(vec![2]),
        ] {
            let mut f = Fixture::new();
            let (_, input, mut output) = f.connect(identity(1), false);
            tokio::task::yield_now().await;
            advance(Duration::from_secs(40)).await;
            assert_eq!(output.recv().await, Some(WsFrame::Ping(vec![])));
            input.send(Ok(frame.clone())).await.unwrap();
            tokio::task::yield_now().await;
            match frame {
                WsFrame::Text(text) => assert_eq!(output.recv().await, Some(WsFrame::Text(text))),
                WsFrame::Ping(data) => assert_eq!(output.recv().await, Some(WsFrame::Pong(data))),
                _ => {}
            }
            advance(Duration::from_secs(20)).await;
            tokio::task::yield_now().await;
            while let Ok(frame) = output.try_recv() {
                assert!(matches!(frame, WsFrame::Ping(_)));
            }
            assert!(!f.tasks.is_empty());
            advance(Duration::from_secs(40)).await;
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            let mut close = None;
            while let Some(frame) = output.recv().await {
                if let WsFrame::Close(code) = frame {
                    close = code;
                }
            }
            assert_eq!(close, Some(1000));
            assert!(f.registry.is_empty());
        }
    }

    fn envelope(n: u128) -> String {
        format!(
            r#"{{"version":1,"type":"sync.ack","request_id":"00000000-0000-7000-8000-{n:012x}","payload":{{"cursor":0}}}}"#
        )
    }

    async fn next_text(output: &mut mpsc::Receiver<WsFrame>) -> String {
        loop {
            let frame = output.recv().await.unwrap();
            if let WsFrame::Text(text) = frame {
                return text;
            }
            assert!(matches!(frame, WsFrame::Ping(_)), "unexpected {frame:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_frame_rate_limit_rejects_once_per_streak_isolates_connections_and_recovers() {
        let mut f = Fixture::new();
        let (_, abuser, mut abused) = f.connect(identity(1), false);
        let (_, neighbour, mut unaffected) = f.connect(identity(2), false);
        // Burst 100 (SEC-022) at one instant, then five more frames.
        for n in 0..105 {
            abuser.send(Ok(WsFrame::Text(envelope(n)))).await.unwrap();
        }
        for n in 0..100 {
            assert_eq!(next_text(&mut abused).await, envelope(n));
        }
        // PRO-025: the first refused frame gets `rate_limited` echoing its request id.
        let error: serde_json::Value = serde_json::from_str(&next_text(&mut abused).await).unwrap();
        assert_eq!(error["type"], "error");
        assert_eq!(error["request_id"], "00000000-0000-7000-8000-000000000064");
        assert_eq!(error["payload"]["code"], "rate_limited");
        assert_eq!(error["payload"]["retryable"], true);
        assert_eq!(error["payload"]["retry_after_ms"], 20);
        // Another connection of the same user keeps its own frame bucket.
        neighbour
            .send(Ok(WsFrame::Text(envelope(500))))
            .await
            .unwrap();
        assert_eq!(next_text(&mut unaffected).await, envelope(500));
        // Frames 101..104 were dropped without replies; after `retry_after_ms` one is admitted.
        advance(Duration::from_millis(20)).await;
        abuser.send(Ok(WsFrame::Text(envelope(200)))).await.unwrap();
        assert_eq!(next_text(&mut abused).await, envelope(200));
        // Control frames count too; a refused ping gets no pong, only the error reply.
        abuser.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
        let error: serde_json::Value = serde_json::from_str(&next_text(&mut abused).await).unwrap();
        assert_eq!(error["payload"]["code"], "rate_limited");
        assert!(error.get("request_id").is_none());
        tokio::task::yield_now().await;
        assert!(abused.try_recv().is_err());
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_slow_consumer_4008_queue_is_256_frames_and_overflow_closes() {
        let mut f = Fixture::new();
        let (handle, _input, mut output) = f.connect(identity(1), false);
        for _ in 0..OUTBOUND_BUFFER_FRAMES {
            handle.try_send(WsFrame::Text("queued".into())).unwrap();
        }
        assert!(matches!(
            handle.try_send(WsFrame::Text("overflow".into())),
            Err(mpsc::error::TrySendError::Full(_))
        ));
        assert_eq!(output.recv().await, Some(WsFrame::Close(Some(4008))));
        f.finish().await;
        assert!(f.registry.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ws_drain_closes_4010_and_unregisters() {
        let mut f = Fixture::new();
        let (_, _input, mut output) = f.connect(identity(1), false);
        f.drain.cancel();
        f.finish().await;
        assert_eq!(output.recv().await, Some(WsFrame::Close(Some(4010))));
        assert!(f.registry.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ws_session_revocation_4002_revocation_closes_only_matching_session_or_device() {
        for revoke_device in [false, true] {
            let mut f = Fixture::new();
            let (_, _in1, mut out1) = f.connect(identity(1), false);
            let (_, _in2, mut out2) = f.connect(identity(2), false);
            if revoke_device {
                f.registry.revoke_device(identity(1).device_id);
            } else {
                f.registry.revoke_session(identity(1).session_id);
            }
            assert_eq!(out1.recv().await, Some(WsFrame::Close(Some(4002))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert_eq!(f.registry.len(), 1);
            assert!(out2.try_recv().is_err());
            f.finish().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_user_revocation_closes_all_of_that_users_connections_4002() {
        let mut f = Fixture::new();
        let (_, _in1, mut out1) = f.connect(identity(1), false);
        let (_, _in2, mut out2) = f.connect(identity(2), false);
        let mut other = identity(3);
        other.user_id = "00000000-0000-7000-8000-000000000002".parse().unwrap();
        let (_, _in3, mut out3) = f.connect(other, false);
        f.registry.revoke_user(identity(1).user_id);
        assert_eq!(out1.recv().await, Some(WsFrame::Close(Some(4002))));
        assert_eq!(out2.recv().await, Some(WsFrame::Close(Some(4002))));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert_eq!(f.registry.len(), 1);
        assert!(out3.try_recv().is_err());
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_registry_fans_out_only_to_users_devices() {
        let mut f = Fixture::new();
        let (_, _in1, mut out1) = f.connect(identity(1), false);
        let (_, _in2, mut out2) = f.connect(identity(2), false);
        let mut other = identity(3);
        other.user_id = "00000000-0000-7000-8000-000000000002".parse().unwrap();
        let (_, _in3, mut out3) = f.connect(other, false);
        f.registry
            .send_to_user(identity(1).user_id, WsFrame::Text("event".into()));
        assert_eq!(out1.recv().await, Some(WsFrame::Text("event".into())));
        assert_eq!(out2.recv().await, Some(WsFrame::Text("event".into())));
        assert!(out3.try_recv().is_err());
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_registry_overflow_closes_only_slow_connection_even_during_send() {
        let mut f = Fixture::new();
        let (slow, _in1, mut out1) = f.connect(identity(1), true);
        let (_, _in2, mut out2) = f.connect(identity(2), false);
        slow.try_send(WsFrame::Text("blocked".into())).unwrap();
        tokio::task::yield_now().await;
        for _ in 0..OUTBOUND_BUFFER_FRAMES {
            slow.try_send(WsFrame::Text("queued".into())).unwrap();
        }
        f.registry
            .send_to_user(identity(1).user_id, WsFrame::Text("fan-out".into()));
        assert_eq!(out1.recv().await, Some(WsFrame::Close(Some(4008))));
        assert_eq!(out2.recv().await, Some(WsFrame::Text("fan-out".into())));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_revocation_interrupts_blocked_send() {
        let mut f = Fixture::new();
        let (handle, _input, mut output) = f.connect(identity(1), true);
        handle.try_send(WsFrame::Text("blocked".into())).unwrap();
        tokio::task::yield_now().await;
        f.registry.revoke_session(identity(1).session_id);
        assert_eq!(output.recv().await, Some(WsFrame::Close(Some(4002))));
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_peer_close_and_eof_unregister() {
        for peer_close in [false, true] {
            let mut f = Fixture::new();
            let (handle, input, mut output) = f.connect(identity(1), false);
            if peer_close {
                input.send(Ok(WsFrame::Close(Some(1000)))).await.unwrap();
            }
            drop(input);
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert!(f.registry.is_empty());
            assert!(matches!(
                handle.try_send(WsFrame::Text("closed".into())),
                Err(mpsc::error::TrySendError::Closed(_))
            ));
            if peer_close {
                assert_eq!(output.recv().await, Some(WsFrame::Close(Some(1000))));
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_io_failure_is_observed_and_unregisters() {
        let mut f = Fixture::new();
        let (_, input, _output) = f.connect(identity(1), false);
        input
            .send(Err(io::Error::other("read failed")))
            .await
            .unwrap();
        let error = f.tasks.join_next().await.unwrap().unwrap().unwrap_err();
        assert_eq!(error.to_string(), "read failed");
        assert!(f.registry.is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn ws_reconnect_cleanup_does_not_unregister_new_connection() {
        let mut f = Fixture::new();
        let (_, _old_in, mut old_out) = f.connect(identity(1), false);
        let (_, _new_in, mut new_out) = f.connect(identity(1), false);
        assert_eq!(old_out.recv().await, Some(WsFrame::Close(Some(4002))));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert_eq!(f.registry.len(), 1);
        f.registry
            .send_to_user(identity(1).user_id, WsFrame::Text("new".into()));
        assert_eq!(new_out.recv().await, Some(WsFrame::Text("new".into())));
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_abort_before_first_poll_unregisters() {
        let mut f = Fixture::new();
        let (_, _input, _output) = f.connect(identity(1), false);
        f.tasks.abort_all();
        assert!(
            f.tasks
                .join_next()
                .await
                .unwrap()
                .unwrap_err()
                .is_cancelled()
        );
        assert!(f.registry.is_empty());
    }
    #[tokio::test(start_paused = true)]
    async fn ws_auth_expiry_interrupts_blocked_handler_and_send() {
        struct Expiring(tokio::time::Instant);
        impl InboundHandler for Expiring {
            async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
                std::future::pending().await
            }
            fn auth_deadline(&self) -> Option<tokio::time::Instant> {
                Some(self.0)
            }
        }
        for blocked in [false, true] {
            let mut f = Fixture::new();
            let (input, source) = mpsc::channel(8);
            let (sink, mut output) = mpsc::channel(16);
            let handle = spawn(
                &mut f.tasks,
                f.registry.clone(),
                identity(1),
                Source(source),
                Sink {
                    frames: sink,
                    blocked,
                },
                Expiring(tokio::time::Instant::now() + Duration::from_secs(5)),
                f.drain.clone(),
            );
            if blocked {
                handle.try_send(WsFrame::Text("blocked".into())).unwrap();
            } else {
                input
                    .send(Ok(WsFrame::Text("blocked".into())))
                    .await
                    .unwrap();
            }
            tokio::task::yield_now().await;
            advance(Duration::from_secs(5)).await;
            assert_eq!(output.recv().await, Some(WsFrame::Close(Some(4001))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert!(f.registry.is_empty());
        }
    }
}
