//! Socket-independent connection lifecycle; callers supply authenticated identities and I/O.

mod authentication;
mod connection;
pub mod handler;
pub mod kicker;
mod rate_limit;
mod registry;
mod upgrade;

pub use connection::{
    FrameSink, FrameSource, HEARTBEAT_INTERVAL, IDLE_TIMEOUT, InboundHandler, ReplaceHook,
    ReplaceStage, WsFrame, spawn, spawn_with,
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
        // ADR-040: a displaced connection without a prior revocation closes with 4012.
        assert_eq!(old_out.recv().await, Some(WsFrame::Close(Some(4012))));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert_eq!(f.registry.len(), 1);
        assert_eq!(f.registry.closing_len(), 0);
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

    struct ReplaceBarrier {
        armed: std::sync::Mutex<Option<ArmedReplace>>,
    }

    struct ArmedReplace {
        stage: ReplaceStage,
        reached: tokio::sync::oneshot::Sender<()>,
        release: tokio::sync::oneshot::Receiver<()>,
    }

    impl ReplaceBarrier {
        fn new() -> std::sync::Arc<Self> {
            std::sync::Arc::new(Self {
                armed: std::sync::Mutex::new(None),
            })
        }

        fn hook(self: &std::sync::Arc<Self>) -> ReplaceHook {
            let this = std::sync::Arc::clone(self);
            std::sync::Arc::new(move |stage| {
                let held = {
                    let mut armed = this.armed.lock().unwrap();
                    if armed.as_ref().is_some_and(|a| a.stage == stage) {
                        armed.take()
                    } else {
                        None
                    }
                };
                Box::pin(async move {
                    if let Some(held) = held {
                        let _ = held.reached.send(());
                        let _ = held.release.await;
                    }
                })
            })
        }

        fn arm(
            &self,
            stage: ReplaceStage,
        ) -> (
            tokio::sync::oneshot::Receiver<()>,
            tokio::sync::oneshot::Sender<()>,
        ) {
            let (reached, reached_rx) = tokio::sync::oneshot::channel();
            let (release_tx, release) = tokio::sync::oneshot::channel();
            *self.armed.lock().unwrap() = Some(ArmedReplace {
                stage,
                reached,
                release,
            });
            (reached_rx, release_tx)
        }
    }

    fn device_session(device: u128, session: u128, family: u128) -> ConnectionIdentity {
        use crate::modules::auth::SessionFamily;
        use relay_domain::{DeviceId, SessionId, UserId};
        use sqlx::types::Uuid;
        ConnectionIdentity {
            user_id: UserId(Uuid::from_u128(1)),
            device_id: DeviceId(Uuid::from_u128(device)),
            session_id: SessionId(Uuid::from_u128(session)),
            family: Some(SessionFamily(Uuid::from_u128(family))),
        }
    }

    impl Fixture {
        fn connect_with_replace_hook(
            &mut self,
            id: ConnectionIdentity,
            hook: ReplaceHook,
        ) -> (
            ConnectionHandle,
            mpsc::Sender<io::Result<WsFrame>>,
            mpsc::Receiver<WsFrame>,
        ) {
            let (in_tx, in_rx) = mpsc::channel(8);
            let (out_tx, out_rx) = mpsc::channel(16);
            let handle = connection::spawn_with_replace_hook(
                &mut self.tasks,
                self.registry.clone(),
                id,
                Source(in_rx),
                Sink {
                    frames: out_tx,
                    blocked: false,
                },
                |_| Echo,
                self.drain.clone(),
                hook,
            );
            (handle, in_tx, out_rx)
        }
    }

    /// M3 cases 1, 2, 3, 5, 6 (transport/registry level):
    /// 1. replace then revoke before commit -> 4002
    /// 2. revoke then replace -> 4002 (successor stays live)
    /// 3. both signalled before poll -> 4002
    /// 5. revoke after commit, before frame is sent -> 4012
    /// 6. revoke after frame is sent -> 4012 already sent
    #[tokio::test(start_paused = true)]
    async fn ws_m3_replace_vs_revoke_race_semantics() {
        // Case 1: replace then revoke before close-commit -> 4002; successor stays live.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
            let (_, _in_a, mut out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier.hook());
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            reached.await.unwrap();
            assert_eq!(f.registry.closing_len(), 1);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            release.send(()).unwrap();
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4002))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(out_b.recv().await, Some(WsFrame::Text("ok".into())));
            f.finish().await;
        }

        // Case 2: revoke then replace -> 4002 for displaced A; new session B stays live.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4002))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(out_b.recv().await, Some(WsFrame::Text("ok".into())));
            f.finish().await;
        }

        // Case 3: both replace and revoke signalled before task polls select -> 4002.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, _out_b) = f.connect(device_session(2, 11, 101), false);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4002))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            f.finish().await;
        }

        // Case 5: revoke after commit, before frame is sent -> 4012.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeSend);
            let (_, _in_a, mut out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier.hook());
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            reached.await.unwrap();
            // Commit already removed A from closing.
            assert_eq!(f.registry.closing_len(), 0);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            release.send(()).unwrap();
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4012))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(out_b.recv().await, Some(WsFrame::Text("ok".into())));
            f.finish().await;
        }

        // Case 6: revoke after frame is sent -> 4012 already sent, successor stays live.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4012))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(out_b.recv().await, Some(WsFrame::Text("ok".into())));
            f.finish().await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_every_revocation_scope_hits_displaced_connection_before_commit() {
        use crate::modules::auth::SessionFamily;
        use relay_domain::{DeviceId, SessionId, UserId};
        use sqlx::types::Uuid;

        type ScopeCase = (
            &'static str,
            fn(&ConnectionRegistry, ConnectionIdentity),
            bool,
        );
        let scopes: [ScopeCase; 5] = [
            ("session", |r, id| r.revoke_session(id.session_id), true),
            ("family", |r, id| r.revoke_family(id.family.unwrap()), true),
            ("device", |r, id| r.revoke_device(id.device_id), true),
            ("user", |r, id| r.revoke_user(id.user_id), true),
            (
                "unrelated",
                |r, _| {
                    r.revoke_session(SessionId(Uuid::from_u128(999)));
                    r.revoke_family(SessionFamily(Uuid::from_u128(999)));
                    r.revoke_device(DeviceId(Uuid::from_u128(999)));
                    r.revoke_user(UserId(Uuid::from_u128(999)));
                },
                false,
            ),
        ];

        for (name, revoke, expect_revoked) in scopes {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
            let old = device_session(2, 10, 100);
            let (_, _in_a, mut out_a) = f.connect_with_replace_hook(old, barrier.hook());
            let (_, _in_b, _out_b) = f.connect(device_session(2, 11, 101), false);
            reached.await.unwrap();
            assert_eq!(f.registry.closing_len(), 1, "{name}");
            revoke(&f.registry, old);
            release.send(()).unwrap();
            let expected = if expect_revoked { 4002 } else { 4012 };
            assert_eq!(
                out_a.recv().await,
                Some(WsFrame::Close(Some(expected))),
                "{name}"
            );
            f.finish().await;
            assert_eq!(f.registry.closing_len(), 0);
        }
    }

    /// M3 case 4: chained replacement A -> B -> C with and without revocation.
    #[tokio::test(start_paused = true)]
    async fn ws_chained_replacement_covers_closing_entries_and_4012() {
        // Without revocation: A and B close with 4012; C stays live.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 100), false);
            let (_, _in_c, mut out_c) = f.connect(device_session(2, 12, 100), false);
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4012))));
            assert_eq!(out_b.recv().await, Some(WsFrame::Close(Some(4012))));
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.registry.closing_len(), 0);
            f.registry.send_to_user(
                device_session(2, 12, 100).user_id,
                WsFrame::Text("c".into()),
            );
            assert_eq!(out_c.recv().await, Some(WsFrame::Text("c".into())));
            f.finish().await;
        }

        // With revocation while both A and B are paused in closing before commit:
        // A, B, and live C all close with 4002.
        {
            let mut f = Fixture::new();
            let barrier_a = ReplaceBarrier::new();
            let barrier_b = ReplaceBarrier::new();
            let (reached_a, release_a) = barrier_a.arm(ReplaceStage::BeforeCommit);
            let (reached_b, release_b) = barrier_b.arm(ReplaceStage::BeforeCommit);
            let (_, _in_a, mut out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier_a.hook());
            let (_, _in_b, mut out_b) =
                f.connect_with_replace_hook(device_session(2, 11, 100), barrier_b.hook());
            reached_a.await.unwrap();
            let (_, _in_c, mut out_c) = f.connect(device_session(2, 12, 100), false);
            reached_b.await.unwrap();
            assert_eq!(f.registry.closing_len(), 2);
            f.registry
                .revoke_device(device_session(2, 12, 100).device_id);
            release_a.send(()).unwrap();
            release_b.send(()).unwrap();
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4002))));
            assert_eq!(out_b.recv().await, Some(WsFrame::Close(Some(4002))));
            assert_eq!(out_c.recv().await, Some(WsFrame::Close(Some(4002))));
            while let Some(res) = f.tasks.join_next().await {
                res.unwrap().unwrap();
            }
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }
    }

    /// Proves `closing` needs no independent cap: every entry is owned by a live
    /// connection task (`Registration`) and is reclaimed immediately on abort or exit.
    #[tokio::test(start_paused = true)]
    async fn ws_closing_entries_are_owned_by_live_tasks_and_cleared_on_abort() {
        // Case A: abort displaced tasks before they are even polled (before commit).
        {
            let mut f = Fixture::new();
            for session in 1..=5_u128 {
                let (_, _in, _out) = f.connect(device_session(2, session, 100), false);
            }
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.registry.closing_len(), 4);
            assert!(f.registry.closing_len() <= f.tasks.len());

            f.tasks.abort_all();
            while let Some(res) = f.tasks.join_next().await {
                assert!(res.unwrap_err().is_cancelled());
            }
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }

        // Case B: abort displaced tasks while paused inside BeforeCommit in closing.
        {
            let mut f = Fixture::new();
            let barrier_a = ReplaceBarrier::new();
            let barrier_b = ReplaceBarrier::new();
            let (reached_a, _release_a) = barrier_a.arm(ReplaceStage::BeforeCommit);
            let (reached_b, _release_b) = barrier_b.arm(ReplaceStage::BeforeCommit);
            let (_, _in_a, _out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier_a.hook());
            let (_, _in_b, _out_b) =
                f.connect_with_replace_hook(device_session(2, 11, 100), barrier_b.hook());
            reached_a.await.unwrap();
            let (_, _in_c, _out_c) = f.connect(device_session(2, 12, 100), false);
            reached_b.await.unwrap();
            assert_eq!(f.registry.closing_len(), 2);
            assert!(f.registry.closing_len() < f.tasks.len());

            f.tasks.abort_all();
            while let Some(res) = f.tasks.join_next().await {
                assert!(res.unwrap_err().is_cancelled());
            }
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_drain_during_replacement_completes_cleanly() {
        // Subcase A: A is held post-commit (BeforeSend) while B is live; drain closes B
        // with 4010 and awaits A's 4012 close completion.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeSend);
            let (_, _in_a, mut out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier.hook());
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 100), false);
            reached.await.unwrap();
            f.drain.cancel();
            assert_eq!(out_b.recv().await, Some(WsFrame::Close(Some(4010))));
            release.send(()).unwrap();
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4012))));
            while let Some(res) = f.tasks.join_next().await {
                res.unwrap().unwrap();
            }
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }

        // Subcase B: drain and replacement are both pending before poll -> biased drain
        // wins (4010) and Registration::drop clears closing.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 100), false);
            assert_eq!(f.registry.closing_len(), 1);
            f.drain.cancel();
            while let Some(res) = f.tasks.join_next().await {
                res.unwrap().unwrap();
            }
            assert_eq!(out_a.recv().await, Some(WsFrame::Close(Some(4010))));
            assert_eq!(out_b.recv().await, Some(WsFrame::Close(Some(4010))));
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }
    }
}
