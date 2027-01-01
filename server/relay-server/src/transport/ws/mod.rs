//! Socket-independent connection lifecycle; callers supply authenticated identities and I/O.

mod authentication;
mod connection;
pub mod handler;
pub mod kicker;
mod metrics;
mod rate_limit;
mod receipts;
mod registry;
mod upgrade;

pub use connection::{
    CLOSE_TIMEOUT, FrameSink, FrameSource, HEARTBEAT_INTERVAL, IDLE_TIMEOUT, InboundHandler,
    WsFrame, spawn, spawn_with,
};
pub use handler::{EventSyncer, MessageSender, WsHandler};
pub use metrics::{
    CloseOutcome, CloseReason, InMemoryCloseMetrics, SafetyPollMetrics, SafetyPollOutcome,
    WsCloseMetrics,
};
pub use rate_limit::SendLimiter;
pub use receipts::{
    InMemoryReceiptMetrics, MeteredReceipts, ReceiptMetrics, ReceiptOperation, ReceiptOutcome,
    ReceiptWriter,
};
pub use registry::{ConnectionHandle, ConnectionIdentity, ConnectionRegistry};
pub use upgrade::{UpgradeHook, UpgradeStage, WsState, router};

#[cfg(test)]
mod test_wait;

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::test_wait::{Bounded as _, run_with_paused_limit};
    use super::*;
    use crate::transport::ws::{ConnectionIdentity, ConnectionRegistry};
    use relay_protocol::{CloseCode, limits::OUTBOUND_BUFFER_FRAMES};
    use std::{io, sync::Arc, time::Duration};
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
        block_close: bool,
        close_delay: Option<Duration>,
    }

    impl FrameSink for Sink {
        async fn send(&mut self, frame: WsFrame) -> io::Result<()> {
            if matches!(frame, WsFrame::Close(_)) {
                if self.block_close {
                    std::future::pending::<()>().await;
                }
                if let Some(delay) = self.close_delay {
                    tokio::time::sleep(delay).await;
                }
            } else if self.blocked {
                std::future::pending::<()>().await;
            }
            self.frames.send(frame).await.map_err(io::Error::other)
        }

        async fn close(&mut self, code: CloseCode) -> io::Result<()> {
            if self.block_close {
                std::future::pending::<()>().await;
            }
            if let Some(delay) = self.close_delay {
                tokio::time::sleep(delay).await;
            }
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

        async fn catch_up(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    struct Fixture {
        registry: ConnectionRegistry,
        tasks: JoinSet<io::Result<()>>,
        drain: CancellationToken,
        metrics: Arc<InMemoryCloseMetrics>,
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
                metrics: Arc::new(InMemoryCloseMetrics::default()),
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
            self.connect_with_sink(id, blocked, false, None)
        }

        fn connect_with_sink(
            &mut self,
            id: ConnectionIdentity,
            blocked: bool,
            block_close: bool,
            close_delay: Option<Duration>,
        ) -> (
            ConnectionHandle,
            mpsc::Sender<io::Result<WsFrame>>,
            mpsc::Receiver<WsFrame>,
        ) {
            let (in_tx, in_rx) = mpsc::channel(8);
            let (out_tx, out_rx) = mpsc::channel(16);
            let handle = connection::spawn_with_metrics(
                &mut self.tasks,
                self.registry.clone(),
                id,
                Source(in_rx),
                Sink {
                    frames: out_tx,
                    blocked,
                    block_close,
                    close_delay,
                },
                |_| Echo,
                self.drain.clone(),
                Arc::clone(&self.metrics) as Arc<dyn WsCloseMetrics>,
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
    async fn ws_frame_rate_limit_warns_then_closes_and_isolates_connections() {
        let mut f = Fixture::new();
        let (_, abuser, mut abused) = f.connect(identity(1), false);
        let (_, neighbour, mut unaffected) = f.connect(identity(2), false);
        // Burst 100 (SEC-022) at one instant, then the first refused frame.
        for n in 0..101 {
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
        // A second refused frame, including a control frame, closes with 4009.
        abuser.send(Ok(WsFrame::Ping(vec![7]))).await.unwrap();
        let error: serde_json::Value = serde_json::from_str(&next_text(&mut abused).await).unwrap();
        assert_eq!(error["payload"]["code"], "rate_limited");
        assert_eq!(error["payload"]["retry_after_ms"], 20);
        assert_eq!(abused.recv().await, Some(WsFrame::Close(Some(4009))));
        tokio::task::yield_now().await;
        assert_eq!(
            f.metrics
                .attempts(CloseReason::RateLimited, CloseOutcome::Completed),
            1
        );
        f.finish().await;
    }

    #[tokio::test(start_paused = true)]
    async fn ws_frame_limit_burst_sends_second_warning_before_close() {
        let mut f = Fixture::new();
        struct Burst(std::collections::VecDeque<WsFrame>);
        impl FrameSource for Burst {
            async fn next(&mut self) -> io::Result<Option<WsFrame>> {
                Ok(self.0.pop_front())
            }
        }
        let mut frames = std::collections::VecDeque::new();
        for _ in 0..100 {
            frames.push_back(WsFrame::Pong(vec![]));
        }
        frames.push_back(WsFrame::Text(envelope(100)));
        frames.push_back(WsFrame::Text(envelope(101)));
        let (out_tx, mut output) = mpsc::channel(16);
        connection::spawn_with_metrics(
            &mut f.tasks,
            f.registry.clone(),
            identity(1),
            Burst(frames),
            Sink {
                frames: out_tx,
                blocked: false,
                block_close: false,
                close_delay: None,
            },
            |_| Echo,
            f.drain.clone(),
            Arc::clone(&f.metrics) as Arc<dyn WsCloseMetrics>,
        );
        let error: serde_json::Value = serde_json::from_str(&next_text(&mut output).await).unwrap();
        assert_eq!(error["request_id"], "00000000-0000-7000-8000-000000000065");
        assert_eq!(error["payload"]["code"], "rate_limited");
        assert_eq!(error["payload"]["retry_after_ms"], 20);
        assert_eq!(output.recv().await, Some(WsFrame::Close(Some(4009))));
        f.tasks.join_next().await.unwrap().unwrap().unwrap();
        assert_eq!(
            f.metrics
                .attempts(CloseReason::RateLimited, CloseOutcome::Completed),
            1
        );
    }

    #[tokio::test(start_paused = true)]
    async fn ws_frame_limit_close_interrupts_blocked_write_and_discards_queue() {
        let mut f = Fixture::new();
        let (handle, input, mut output) = f.connect(identity(1), true);
        handle.try_send(WsFrame::Text("blocked".into())).unwrap();
        tokio::task::yield_now().await;
        handle.try_send(WsFrame::Text("queued".into())).unwrap();
        for _ in 0..102 {
            input.send(Ok(WsFrame::Pong(vec![]))).await.unwrap();
        }
        tokio::task::yield_now().await;
        advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
        tokio::task::yield_now().await;
        assert!(f.tasks.try_join_next().is_none());
        advance(Duration::from_millis(1)).await;
        f.tasks
            .join_next()
            .bounded()
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert!(output.recv().await.is_none());
        assert_eq!(f.metrics.deadline_expiries(CloseReason::RateLimited), 1);
        assert_eq!(
            f.metrics
                .last_duration(CloseReason::RateLimited, CloseOutcome::DeadlineExpired),
            Some(CLOSE_TIMEOUT)
        );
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
        assert_eq!(
            old_out.recv().bounded().await,
            Some(WsFrame::Close(Some(4012)))
        );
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
            async fn catch_up(&mut self) -> io::Result<()> {
                Ok(())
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
                    block_close: false,
                    close_delay: None,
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

    use connection::{ReplaceHook, ReplaceStage};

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
            self.connect_with_replace_hook_sink(id, hook, false, false)
        }

        fn connect_with_replace_hook_sink(
            &mut self,
            id: ConnectionIdentity,
            hook: ReplaceHook,
            blocked: bool,
            block_close: bool,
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
                    blocked,
                    block_close,
                    close_delay: None,
                },
                |_| Echo,
                self.drain.clone(),
                Arc::clone(&self.metrics) as Arc<dyn WsCloseMetrics>,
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
            reached.bounded().await.unwrap();
            assert_eq!(f.registry.closing_len(), 1);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            release.send(()).unwrap();
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Text("ok".into()))
            );
            f.finish().bounded().await;
        }

        // Case 2: revoke then replace -> 4002 for displaced A; new session B stays live.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Text("ok".into()))
            );
            f.finish().bounded().await;
        }

        // Case 3: both replace and revoke signalled before task polls select -> 4002.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, _out_b) = f.connect(device_session(2, 11, 101), false);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            f.finish().bounded().await;
        }

        // Case 5: revoke after commit, before frame is sent -> 4012.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeSend);
            let (_, _in_a, mut out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier.hook());
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            reached.bounded().await.unwrap();
            // Commit already removed A from closing.
            assert_eq!(f.registry.closing_len(), 0);
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            release.send(()).unwrap();
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4012)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Text("ok".into()))
            );
            f.finish().bounded().await;
        }

        // Case 6: revoke after frame is sent -> 4012 already sent, successor stays live.
        {
            let mut f = Fixture::new();
            let (_, _in_a, mut out_a) = f.connect(device_session(2, 10, 100), false);
            let (_, _in_b, mut out_b) = f.connect(device_session(2, 11, 101), false);
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4012)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            f.registry.send_to_user(
                device_session(2, 11, 101).user_id,
                WsFrame::Text("ok".into()),
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Text("ok".into()))
            );
            f.finish().bounded().await;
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
            reached.bounded().await.unwrap();
            assert_eq!(f.registry.closing_len(), 1, "{name}");
            revoke(&f.registry, old);
            release.send(()).unwrap();
            let expected = if expect_revoked { 4002 } else { 4012 };
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(expected))),
                "{name}"
            );
            f.finish().bounded().await;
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
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4012)))
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Close(Some(4012)))
            );
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.registry.closing_len(), 0);
            f.registry.send_to_user(
                device_session(2, 12, 100).user_id,
                WsFrame::Text("c".into()),
            );
            assert_eq!(
                out_c.recv().bounded().await,
                Some(WsFrame::Text("c".into()))
            );
            f.finish().bounded().await;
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
            reached_a.bounded().await.unwrap();
            let (_, _in_c, mut out_c) = f.connect(device_session(2, 12, 100), false);
            reached_b.bounded().await.unwrap();
            assert_eq!(f.registry.closing_len(), 2);
            f.registry
                .revoke_device(device_session(2, 12, 100).device_id);
            release_a.send(()).unwrap();
            release_b.send(()).unwrap();
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            assert_eq!(
                out_c.recv().bounded().await,
                Some(WsFrame::Close(Some(4002)))
            );
            while let Some(res) = f.tasks.join_next().bounded().await {
                res.unwrap().unwrap();
            }
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }
    }

    /// Proves `closing` stays bounded under the 2-second deadline without task aborts when
    /// a non-reading peer blocks close sends and the same device reconnects repeatedly (`ADR-052`).
    #[tokio::test(start_paused = true)]
    async fn ws_closing_set_stays_bounded_when_non_reading_peer_blocks_close_and_device_reconnects_repeatedly()
     {
        // Case A: non-reading peer blocks close sends while the same device reconnects in bursts.
        {
            let mut f = Fixture::new();
            let mut keep_alive = Vec::new();
            for burst in 0..3_u128 {
                for step in 0..4_u128 {
                    let session = burst * 10 + step + 1;
                    let conn =
                        f.connect_with_sink(device_session(2, session, 100), true, true, None);
                    keep_alive.push(conn);
                    tokio::task::yield_now().await;
                }
                // Before the 2s deadline, only the latest connection is live; prior ones are closing.
                assert_eq!(f.registry.len(), 1);
                advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
                let expected_tasks = if burst == 0 { 4 } else { 5 };
                assert_eq!(f.tasks.len(), expected_tasks);

                // At the 2s deadline, every displaced connection exits cleanly without aborts.
                advance(Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
                while let Some(res) = f.tasks.try_join_next() {
                    res.unwrap().unwrap();
                }
                assert_eq!(f.tasks.len(), 1);
                assert_eq!(f.registry.len(), 1);
                assert_eq!(f.registry.closing_len(), 0);
            }
            assert_eq!(
                f.metrics.deadline_expiries(CloseReason::ConnectionReplaced),
                11
            );
            f.finish().bounded().await;
        }

        // Case B: already-closing (4008) non-reading connections are displaced repeatedly and sit
        // in `closing` until their 2-second deadline expires without task aborts.
        {
            let mut f = Fixture::new();
            let mut keep_alive = Vec::new();
            for session in 1..=5_u128 {
                let (h, in_tx, out_rx) =
                    f.connect_with_sink(device_session(2, session, 100), true, true, None);
                tokio::task::yield_now().await;
                if session < 5 {
                    for _ in 0..=OUTBOUND_BUFFER_FRAMES {
                        let _ = h.try_send(WsFrame::Text("fill".into()));
                    }
                    tokio::task::yield_now().await;
                }
                keep_alive.push((h, in_tx, out_rx));
            }
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.registry.closing_len(), 4);

            advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            assert_eq!(f.registry.closing_len(), 4);

            advance(Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            while let Some(res) = f.tasks.try_join_next() {
                res.unwrap().unwrap();
            }
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.tasks.len(), 1);
            assert_eq!(f.metrics.deadline_expiries(CloseReason::SlowConsumer), 4);
            f.finish().bounded().await;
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
            reached.bounded().await.unwrap();
            f.drain.cancel();
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Close(Some(4010)))
            );
            release.send(()).unwrap();
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4012)))
            );
            while let Some(res) = f.tasks.join_next().bounded().await {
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
            while let Some(res) = f.tasks.join_next().bounded().await {
                res.unwrap().unwrap();
            }
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4010)))
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Close(Some(4010)))
            );
            assert!(f.registry.is_empty());
            assert_eq!(f.registry.closing_len(), 0);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_every_close_reason_completes_before_deadline_and_expires_at_two_seconds() {
        struct ScriptedHandler {
            auth_at: Option<tokio::time::Instant>,
            reply_close: Option<u16>,
        }
        impl InboundHandler for ScriptedHandler {
            async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
                Ok(self.reply_close.map(|c| WsFrame::Close(Some(c))))
            }
            async fn catch_up(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn auth_deadline(&self) -> Option<tokio::time::Instant> {
                self.auth_at
            }
        }

        let cases = [
            (CloseReason::Unauthorized, Some(4001)),
            (CloseReason::SessionRevoked, Some(4002)),
            (CloseReason::ProtocolViolation, Some(4003)),
            (CloseReason::SlowConsumer, Some(4008)),
            (CloseReason::RateLimited, Some(4009)),
            (CloseReason::ServerDraining, Some(4010)),
            (CloseReason::ConnectionReplaced, Some(4012)),
            (CloseReason::IdleTimeout, Some(1000)),
            (CloseReason::PeerClosed, Some(1000)),
        ];

        for (reason, expected_code) in cases {
            for expire in [false, true] {
                let mut f = Fixture::new();
                let id = device_session(2, 10, 100);
                let (in_tx, in_rx) = mpsc::channel(8);
                let (out_tx, mut out_rx) = mpsc::channel(16);
                let auth_at = (reason == CloseReason::Unauthorized)
                    .then(|| tokio::time::Instant::now() + Duration::from_secs(5));
                let reply_close = (reason == CloseReason::RateLimited).then_some(4009);
                let close_delay = (!expire).then(|| Duration::from_millis(500));
                let handle = connection::spawn_with_metrics(
                    &mut f.tasks,
                    f.registry.clone(),
                    id,
                    Source(in_rx),
                    Sink {
                        frames: out_tx,
                        blocked: false,
                        block_close: expire,
                        close_delay,
                    },
                    |_| ScriptedHandler {
                        auth_at,
                        reply_close,
                    },
                    f.drain.clone(),
                    Arc::clone(&f.metrics) as Arc<dyn WsCloseMetrics>,
                );
                tokio::task::yield_now().await;

                let mut _replacement = None;
                match reason {
                    CloseReason::Unauthorized => advance(Duration::from_secs(5)).await,
                    CloseReason::SessionRevoked => f.registry.revoke_session(id.session_id),
                    CloseReason::ProtocolViolation => handle.trigger_close_with_preface(
                        WsFrame::Text(r#"{"type":"error"}"#.into()),
                        CloseCode::ProtocolViolation,
                    ),
                    CloseReason::SlowConsumer => {
                        for _ in 0..=OUTBOUND_BUFFER_FRAMES {
                            let _ = handle.try_send(WsFrame::Text("x".into()));
                        }
                    }
                    CloseReason::RateLimited => {
                        in_tx
                            .send(Ok(WsFrame::Text("flood".into())))
                            .bounded()
                            .await
                            .unwrap();
                    }
                    CloseReason::ServerDraining => f.drain.cancel(),
                    CloseReason::ConnectionReplaced => {
                        _replacement = Some(f.connect(device_session(2, 11, 101), false));
                    }
                    CloseReason::IdleTimeout => advance(IDLE_TIMEOUT).await,
                    CloseReason::PeerClosed => {
                        in_tx
                            .send(Ok(WsFrame::Close(Some(1000))))
                            .bounded()
                            .await
                            .unwrap();
                    }
                }
                tokio::task::yield_now().await;

                if expire {
                    advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
                    tokio::task::yield_now().await;
                    assert!(
                        f.tasks.try_join_next().is_none(),
                        "{reason:?} expired too early"
                    );
                    advance(Duration::from_millis(1)).await;
                    tokio::task::yield_now().await;
                    let completed = f.tasks.try_join_next().expect("must exit at 2s");
                    completed.unwrap().unwrap();
                    assert_eq!(f.metrics.deadline_expiries(reason), 1, "{reason:?}");
                    assert_eq!(
                        f.metrics
                            .last_duration(reason, CloseOutcome::DeadlineExpired),
                        Some(CLOSE_TIMEOUT),
                        "{reason:?}"
                    );
                } else {
                    advance(Duration::from_millis(499)).await;
                    tokio::task::yield_now().await;
                    assert!(
                        f.tasks.try_join_next().is_none(),
                        "{reason:?} completed before 500ms"
                    );
                    advance(Duration::from_millis(1)).await;
                    tokio::task::yield_now().await;
                    let completed = f.tasks.try_join_next().expect("must exit at 500ms");
                    completed.unwrap().unwrap();
                    let mut saw_close = None;
                    while let Ok(frame) = out_rx.try_recv() {
                        if let WsFrame::Close(code) = frame {
                            saw_close = code;
                        }
                    }
                    assert_eq!(saw_close, expected_code, "{reason:?}");
                    assert_eq!(
                        f.metrics.attempts(reason, CloseOutcome::Completed),
                        1,
                        "{reason:?}"
                    );
                    assert_eq!(f.metrics.deadline_expiries(reason), 0, "{reason:?}");
                    assert_eq!(
                        f.metrics.last_duration(reason, CloseOutcome::Completed),
                        Some(Duration::from_millis(500)),
                        "{reason:?}"
                    );
                }
                assert_eq!(f.registry.closing_len(), 0, "{reason:?}");
                f.finish().bounded().await;
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_4003_blocked_preface_or_close_send_expires_at_two_seconds() {
        // Blocked preface send expires at 2s.
        {
            let mut f = Fixture::new();
            let (handle, _in, mut out) =
                f.connect_with_sink(device_session(2, 10, 100), true, false, None);
            tokio::task::yield_now().await;
            handle.trigger_close_with_preface(
                WsFrame::Text("unsupported".into()),
                CloseCode::ProtocolViolation,
            );
            advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            assert!(f.tasks.try_join_next().is_none());
            advance(Duration::from_millis(1)).await;
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert!(out.try_recv().is_err());
            assert_eq!(
                f.metrics.deadline_expiries(CloseReason::ProtocolViolation),
                1
            );
        }
        // Preface succeeds, then blocked 4003 close send expires at 2s.
        {
            let mut f = Fixture::new();
            let (handle, _in, mut out) =
                f.connect_with_sink(device_session(2, 11, 100), false, true, None);
            tokio::task::yield_now().await;
            handle.trigger_close_with_preface(
                WsFrame::Text("unsupported".into()),
                CloseCode::ProtocolViolation,
            );
            assert_eq!(
                out.recv().bounded().await,
                Some(WsFrame::Text("unsupported".into()))
            );
            advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            assert!(f.tasks.try_join_next().is_none());
            advance(Duration::from_millis(1)).await;
            f.tasks
                .join_next()
                .bounded()
                .await
                .unwrap()
                .unwrap()
                .unwrap();
            assert_eq!(
                f.metrics.deadline_expiries(CloseReason::ProtocolViolation),
                1
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_ordinary_writes_have_no_deadline_and_close_trigger_interrupts_blocked_write() {
        // An in-flight ordinary data write stays blocked for 10 seconds without timing out,
        // then is immediately interrupted by a close trigger and delivers the close code
        // (or expires 2 seconds after the trigger if close itself is blocked).
        for block_close in [false, true] {
            let mut f = Fixture::new();
            let id = device_session(2, 10, 100);
            let (handle, in_tx, mut out) = f.connect_with_sink(id, true, block_close, None);
            handle
                .try_send(WsFrame::Text("blocked-write".into()))
                .unwrap();
            tokio::task::yield_now().await;

            // Ordinary write stays open across 10s (with inbound pongs keeping idle reset).
            for _ in 0..5 {
                advance(Duration::from_secs(2)).await;
                in_tx
                    .send(Ok(WsFrame::Pong(vec![1])))
                    .bounded()
                    .await
                    .unwrap();
                tokio::task::yield_now().await;
            }
            assert_eq!(f.registry.len(), 1);
            assert!(f.tasks.try_join_next().is_none());
            assert_eq!(f.metrics.total_attempts(), 0);

            // Now fire a close trigger at t = 10s.
            f.registry.revoke_session(id.session_id);
            tokio::task::yield_now().await;
            if block_close {
                advance(CLOSE_TIMEOUT - Duration::from_millis(1)).await;
                tokio::task::yield_now().await;
                assert!(f.tasks.try_join_next().is_none());
                advance(Duration::from_millis(1)).await;
                f.tasks
                    .join_next()
                    .bounded()
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                assert_eq!(f.metrics.deadline_expiries(CloseReason::SessionRevoked), 1);
                assert_eq!(
                    f.metrics
                        .last_duration(CloseReason::SessionRevoked, CloseOutcome::DeadlineExpired),
                    Some(CLOSE_TIMEOUT)
                );
            } else {
                assert_eq!(out.recv().bounded().await, Some(WsFrame::Close(Some(4002))));
                f.tasks
                    .join_next()
                    .bounded()
                    .await
                    .unwrap()
                    .unwrap()
                    .unwrap();
                assert_eq!(
                    f.metrics
                        .attempts(CloseReason::SessionRevoked, CloseOutcome::Completed),
                    1
                );
            }
            assert!(f.registry.is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn ws_replacement_after_another_close_does_not_restart_deadline_or_override_code() {
        // Case A: 4008 slow-consumer close starts at t = 0 (blocked); B replaces A at t = 1.2s.
        // A's deadline still expires at t = 2.0s (0.8s after B), not t = 3.2s.
        {
            let mut f = Fixture::new();
            let (h_a, _in_a, _out_a) =
                f.connect_with_sink(device_session(2, 10, 100), true, true, None);
            tokio::task::yield_now().await;
            for _ in 0..=OUTBOUND_BUFFER_FRAMES {
                let _ = h_a.try_send(WsFrame::Text("fill".into()));
            }
            tokio::task::yield_now().await;

            advance(Duration::from_millis(1200)).await;
            let (_h_b, _in_b, mut out_b) = f.connect(device_session(2, 11, 100), false);
            assert_eq!(f.registry.closing_len(), 1);

            advance(Duration::from_millis(799)).await;
            tokio::task::yield_now().await;
            assert_eq!(f.registry.closing_len(), 1);

            advance(Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            f.tasks
                .try_join_next()
                .expect("A must finish at t=2s")
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            assert_eq!(f.metrics.deadline_expiries(CloseReason::SlowConsumer), 1);
            assert_eq!(
                f.metrics
                    .attempts(CloseReason::ConnectionReplaced, CloseOutcome::Completed),
                0
            );
            f.registry.send_to_user(
                device_session(2, 11, 100).user_id,
                WsFrame::Text("b".into()),
            );
            assert_eq!(
                out_b.recv().bounded().await,
                Some(WsFrame::Text("b".into()))
            );
            f.finish().bounded().await;
        }

        // Case B: 4008 close completes at t = 1.5s after B displaced A at t = 1.2s -> A still
        // emits its original 4008 (not 4012) and clears `closing`.
        {
            let mut f = Fixture::new();
            let (h_a, _in_a, mut out_a) = f.connect_with_sink(
                device_session(2, 10, 100),
                false,
                false,
                Some(Duration::from_millis(1500)),
            );
            tokio::task::yield_now().await;
            for _ in 0..=OUTBOUND_BUFFER_FRAMES {
                let _ = h_a.try_send(WsFrame::Text("fill".into()));
            }
            tokio::task::yield_now().await;

            advance(Duration::from_millis(1200)).await;
            let (_h_b, _in_b, _out_b) = f.connect(device_session(2, 11, 100), false);
            assert_eq!(f.registry.closing_len(), 1);

            advance(Duration::from_millis(300)).await;
            tokio::task::yield_now().await;
            assert_eq!(
                out_a.recv().bounded().await,
                Some(WsFrame::Close(Some(4008)))
            );
            f.tasks
                .try_join_next()
                .expect("A finishes at 1.5s")
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            f.finish().bounded().await;
        }

        // Case C: Replacement starts at t = 0, held in BeforeCommit until t = 1.0s when revocation
        // arrives; revocation does NOT extend the deadline (still expires at t = 2.0s) and wins
        // as 4002 when writable.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, release) = barrier.arm(ReplaceStage::BeforeCommit);
            let (_, _in_a, _out_a) = f.connect_with_replace_hook_sink(
                device_session(2, 10, 100),
                barrier.hook(),
                false,
                true,
            );
            let (_, _in_b, _out_b) = f.connect(device_session(2, 11, 101), false);
            reached.bounded().await.unwrap();
            advance(Duration::from_millis(1000)).await;
            f.registry
                .revoke_session(device_session(2, 10, 100).session_id);
            release.send(()).unwrap();
            advance(Duration::from_millis(999)).await;
            tokio::task::yield_now().await;
            assert!(f.tasks.try_join_next().is_none());
            advance(Duration::from_millis(1)).await;
            tokio::task::yield_now().await;
            f.tasks
                .try_join_next()
                .expect("must expire at t=2s")
                .unwrap()
                .unwrap();
            assert_eq!(f.metrics.deadline_expiries(CloseReason::SessionRevoked), 1);
            assert_eq!(f.registry.closing_len(), 0);
            f.finish().bounded().await;
        }

        // Case D: BeforeCommit itself stalls past 2s -> expires at t = 2.0s and clears closing.
        {
            let mut f = Fixture::new();
            let barrier = ReplaceBarrier::new();
            let (reached, _release) = barrier.arm(ReplaceStage::BeforeCommit);
            let (_, _in_a, _out_a) =
                f.connect_with_replace_hook(device_session(2, 10, 100), barrier.hook());
            let (_, _in_b, _out_b) = f.connect(device_session(2, 11, 101), false);
            reached.bounded().await.unwrap();
            assert_eq!(f.registry.closing_len(), 1);
            advance(CLOSE_TIMEOUT).await;
            tokio::task::yield_now().await;
            f.tasks
                .try_join_next()
                .expect("BeforeCommit stall expires at 2s")
                .unwrap()
                .unwrap();
            assert_eq!(f.registry.closing_len(), 0);
            assert_eq!(f.registry.len(), 1);
            assert_eq!(
                f.metrics.deadline_expiries(CloseReason::ConnectionReplaced),
                1
            );
            f.finish().bounded().await;
        }
    }

    /// Both inputs of the read loop are ready at every look, in the loop itself (BE-014, BE-026).
    #[test]
    fn ws_read_loop_strictly_alternates_between_ready_frames_and_owed_pages() {
        const TURNS: usize = 10_000;
        type Turns = Arc<std::sync::Mutex<Vec<char>>>;

        struct ReadyFrames(Turns);
        impl FrameSource for ReadyFrames {
            async fn next(&mut self) -> io::Result<Option<WsFrame>> {
                let mut turns = self.0.lock().unwrap();
                if turns.len() >= TURNS {
                    return Ok(None);
                }
                turns.push('f');
                Ok(Some(WsFrame::Pong(Vec::new())))
            }
        }
        struct ReadyPages(Turns);
        impl InboundHandler for ReadyPages {
            async fn handle(&mut self, _: String) -> io::Result<Option<WsFrame>> {
                Ok(None)
            }
            fn poll_phase(&self) -> Duration {
                Duration::from_secs(1_000)
            }
            async fn next_wake(&mut self) -> io::Result<()> {
                Ok(())
            }
            async fn catch_up(&mut self) -> io::Result<()> {
                let len = {
                    let mut turns = self.0.lock().unwrap();
                    turns.push('p');
                    turns.len()
                };
                if len > TURNS {
                    return Err(io::Error::other("no frame got a turn"));
                }
                // Refill the real frame bucket while both inputs remain ready.
                advance(Duration::from_millis(20)).await;
                Ok(())
            }
        }

        run_with_paused_limit(Duration::from_secs(120), async {
            let mut f = Fixture::new();
            let turns = Turns::default();
            let (sink, _output) = mpsc::channel(16);
            spawn(
                &mut f.tasks,
                f.registry.clone(),
                identity(1),
                ReadyFrames(Arc::clone(&turns)),
                Sink {
                    frames: sink,
                    blocked: false,
                    block_close: false,
                    close_delay: None,
                },
                ReadyPages(Arc::clone(&turns)),
                f.drain.clone(),
            );
            f.tasks.join_next().await.unwrap().unwrap().unwrap();
            let turns = turns.lock().unwrap();
            assert_eq!(turns.len(), TURNS);
            for pair in turns.chunks(2) {
                assert_eq!(pair, ['f', 'p']);
            }
        });
    }
}
