#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "support/ws.rs"]
mod ws_support;

use std::{sync::Arc, time::Duration};

use futures_util::{SinkExt, StreamExt};
use relay_domain::{ClientMessageId, ConversationId, EventSeq, MessageId, SequenceNumber};
use relay_network::ws::{ServerFrame, WsClient, WsError, WsTimings};
use relay_protocol::{
    AuthRefresh, CloseCode, ConversationRead, ErrorFrame, Event, EventType, FrameType,
    MessageAccepted, MessageSend, PROTOCOL_VERSION, SyncAck, SyncCaughtUp, SyncHello,
    SyncResetRequired, limits,
};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::sync::{Notify, mpsc};
use tokio_tungstenite::tungstenite::{
    Message,
    protocol::{CloseFrame, frame::coding::CloseCode as WsCloseCode},
};
use uuid::Uuid;
use ws_support::{TestWsServer, UpgradeDecision, UpgradeInfo};

fn uuid(n: u128) -> Uuid {
    Uuid::from_u128(0x019b_0000_0000_7000_8000_0000_0000_0000 + n)
}

/// A stalled upgrade (TCP accepted, handshake never answered) fails with a
/// retryable transport error once `CONNECT_TIMEOUT` elapses. Virtual time is
/// used after the real TCP handshake so the suite does not wait 15 real
/// seconds.
#[tokio::test]
async fn stalled_upgrade_fails_with_transport_error_after_connect_timeout() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { WsClient::connect(&url, "test").await });

    // The server accepts the TCP connection and reads the first byte of the
    // upgrade request in real time, then never answers so the handshake stalls.
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut request = [0; 1];
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), socket.read(&mut request))
            .await
            .unwrap()
            .unwrap(),
        1
    );

    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(5)).await;
    for _ in 0..5 {
        tokio::task::yield_now().await;
    }
    assert!(!handle.is_finished());

    tokio::time::advance(Duration::from_secs(11)).await;
    let err = tokio::time::timeout(Duration::from_secs(60), handle)
        .await
        .expect("stalled upgrade did not time out within 60s")
        .unwrap()
        .err()
        .unwrap();
    tokio::time::resume();
    assert_eq!(err, WsError::Transport);
    drop((socket, listener));
}

/// Dropping or cancelling a connect attempt drops the underlying socket and
/// leaves no background task holding the connection open.
#[tokio::test]
async fn cancelled_connect_attempt_leaves_no_task_behind() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move { WsClient::connect(&url, "test").await });

    // Let the TCP handshake complete and the upgrade request start, then
    // cancel before the server responds.
    let (mut socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut request = [0; 1];
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), socket.read(&mut request))
            .await
            .unwrap()
            .unwrap(),
        1
    );

    handle.abort();
    assert!(handle.await.err().unwrap().is_cancelled());

    // If a leaked background task still owned the socket, reading to EOF/reset
    // would block until the watchdog expires.
    let mut drain = Vec::new();
    let closed = tokio::time::timeout(Duration::from_secs(5), socket.read_to_end(&mut drain))
        .await
        .expect("aborted connect attempt kept the server socket open");
    let closed_cleanly = match closed {
        Ok(_) => true,
        Err(ref err) => matches!(
            err.kind(),
            std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::UnexpectedEof
        ),
    };
    assert!(
        closed_cleanly,
        "unexpected socket result after abort: {closed:?}"
    );
}

#[tokio::test]
async fn upgrade_sends_bearer_header_never_query_string_and_maps_401() {
    let mut server = TestWsServer::start(
        |info: &UpgradeInfo| {
            if info.authorization.as_deref() == Some("Bearer valid-access-token") {
                UpgradeDecision::Accept
            } else {
                UpgradeDecision::RejectUnauthorized
            }
        },
        |mut ws| async move {
            let _ = ws.next().await;
        },
    )
    .await;

    // Rejected token returns Unauthorized.
    let err = WsClient::connect(&server.http_origin(), "wrong-token")
        .await
        .err()
        .unwrap();
    assert_eq!(err, WsError::Unauthorized);
    let rejected_upgrade = server.upgrades.recv().await.unwrap();
    assert_eq!(rejected_upgrade.path_and_query, "/v1/ws");
    assert_eq!(
        rejected_upgrade.authorization.as_deref(),
        Some("Bearer wrong-token")
    );

    // Valid token sends Bearer header on /v1/ws with no query string.
    let (sender, receiver) = WsClient::connect(&server.ws_origin(), "valid-access-token")
        .await
        .unwrap();
    let accepted_upgrade = server.upgrades.recv().await.unwrap();
    assert_eq!(accepted_upgrade.path_and_query, "/v1/ws");
    assert!(!accepted_upgrade.path_and_query.contains("token"));
    assert_eq!(
        accepted_upgrade.authorization.as_deref(),
        Some("Bearer valid-access-token")
    );

    sender.close().await.unwrap();
    receiver.close().await;

    // URLs with query strings or credentials are rejected locally before dialing.
    assert_eq!(
        WsClient::connect("ws://127.0.0.1:8080/v1/ws?token=secret", "tok")
            .await
            .err(),
        Some(WsError::InvalidUrl)
    );
    assert_eq!(
        WsClient::connect("http://user:pass@127.0.0.1:8080", "tok")
            .await
            .err(),
        Some(WsError::InvalidUrl)
    );
}

#[tokio::test]
async fn typed_frames_round_trip() {
    let (client_seen_tx, mut client_seen_rx) = mpsc::unbounded_channel::<Value>();
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        move |mut ws| {
            let client_seen_tx = client_seen_tx.clone();
            async move {
                while let Some(Ok(msg)) = ws.next().await {
                    let Message::Text(text) = msg else {
                        continue;
                    };
                    let raw: Value = serde_json::from_str(&text).unwrap();
                    client_seen_tx.send(raw.clone()).unwrap();

                    let req_id = raw["request_id"].as_str().unwrap();
                    let reply = match raw["type"].as_str().unwrap() {
                        "sync.hello" => json!({
                            "version": 1,
                            "type": "sync.caught_up",
                            "request_id": req_id,
                            "payload": { "head": 42 }
                        }),
                        "message.send" => json!({
                            "version": 1,
                            "type": "message.accepted",
                            "request_id": req_id,
                            "payload": {
                                "message_id": uuid(10).to_string(),
                                "conversation_id": raw["payload"]["conversation_id"],
                                "sequence_number": 7,
                                "created_at": "2026-12-08T12:00:00Z"
                            }
                        }),
                        "sync.ack" => json!({
                            "version": 1,
                            "type": "event",
                            "payload": {
                                "event_seq": 43,
                                "event_type": "message.new",
                                "conversation_id": uuid(20).to_string(),
                                "message_id": uuid(10).to_string(),
                                "sequence_number": 7
                            }
                        }),
                        "auth.refresh" => json!({
                            "version": 1,
                            "type": "sync.reset_required",
                            "request_id": req_id,
                            "payload": {}
                        }),
                        "conversation.read" => json!({
                            "version": 1,
                            "type": "error",
                            "request_id": req_id,
                            "payload": {
                                "code": "rate_limited",
                                "message": "slow down",
                                "retryable": true,
                                "retry_after_ms": 1500
                            }
                        }),
                        _ => return,
                    };
                    ws.send(Message::Text(reply.to_string().into()))
                        .await
                        .unwrap();
                }
            }
        },
    )
    .await;

    let (sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok-1")
        .await
        .unwrap();

    let hello_id = sender
        .send_sync_hello(SyncHello {
            cursor: EventSeq(40),
            whole_author_parked: None,
        })
        .await
        .unwrap();
    assert_eq!(hello_id.get_version_num(), 7);
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncCaughtUp {
            request_id: Some(hello_id),
            payload: SyncCaughtUp { head: EventSeq(42) },
        }
    );

    let conv_id = ConversationId(uuid(20));
    let send_id = sender
        .send_message(MessageSend {
            client_message_id: ClientMessageId(uuid(30)),
            conversation_id: conv_id,
            content_type: "text/plain".into(),
            body: "hello".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::MessageAccepted {
            request_id: Some(send_id),
            payload: MessageAccepted {
                message_id: MessageId(uuid(10)),
                conversation_id: conv_id,
                sequence_number: SequenceNumber(7),
                created_at: "2026-12-08T12:00:00Z".into(),
            },
        }
    );

    let _ack_id = sender
        .send_sync_ack(SyncAck {
            cursor: EventSeq(42),
        })
        .await
        .unwrap();
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::Event(Event {
            event_seq: EventSeq(43),
            event_type: EventType::MessageNew,
            conversation_id: conv_id,
            message_id: Some(MessageId(uuid(10))),
            sequence_number: Some(SequenceNumber(7)),
            actor_id: None,
        })
    );

    let refresh_id = sender
        .send_auth_refresh(AuthRefresh {
            access_token: "fresh-secret-token".into(),
        })
        .await
        .unwrap();
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncResetRequired {
            request_id: Some(refresh_id),
            payload: SyncResetRequired::default(),
        }
    );

    let read_id = sender
        .send_conversation_read(ConversationRead {
            conversation_id: conv_id,
            last_read_sequence: SequenceNumber(7),
        })
        .await
        .unwrap();
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::Error {
            request_id: Some(read_id),
            payload: ErrorFrame::rate_limited("slow down", 1500),
        }
    );

    // Verify all outgoing wire envelopes carried version=1 and UUIDv7 request_id.
    for expected_type in [
        "sync.hello",
        "message.send",
        "sync.ack",
        "auth.refresh",
        "conversation.read",
    ] {
        let frame = client_seen_rx.recv().await.unwrap();
        assert_eq!(frame["version"], json!(PROTOCOL_VERSION));
        assert_eq!(frame["type"], json!(expected_type));
        let req_id: Uuid = frame["request_id"].as_str().unwrap().parse().unwrap();
        assert_eq!(req_id.get_version_num(), 7);
    }

    sender.close().await.unwrap();
    receiver.close().await;
}

/// ADR-040 (`CE-043`, `PRO-020`): a real close frame with `4012` decodes to the typed
/// replacement error, with its reason text ignored.
#[tokio::test]
async fn close_4012_decodes_to_replaced() {
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        |mut ws| async move {
            ws.send(Message::Close(Some(CloseFrame {
                code: WsCloseCode::from(CloseCode::ConnectionReplaced.as_u16()),
                reason: "replaced".into(),
            })))
            .await
            .unwrap();
        },
    )
    .await;

    let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
        .await
        .unwrap();
    assert_eq!(receiver.recv().await, Err(WsError::Replaced));
    receiver.close().await;
}

#[tokio::test]
async fn close_codes_map_4001_4002_4003_and_others() {
    for (code, expected) in [
        (CloseCode::Unauthorized.as_u16(), WsError::Unauthorized),
        (CloseCode::SessionRevoked.as_u16(), WsError::SessionRevoked),
        (
            CloseCode::ProtocolViolation.as_u16(),
            WsError::UnsupportedVersion,
        ),
        (CloseCode::SlowConsumer.as_u16(), WsError::Closed(4008)),
        (CloseCode::RateLimited.as_u16(), WsError::Closed(4009)),
        (CloseCode::ServerDraining.as_u16(), WsError::Closed(4010)),
        (1000, WsError::Closed(1000)),
    ] {
        let server = TestWsServer::start(
            |_| UpgradeDecision::Accept,
            move |mut ws| async move {
                ws.send(Message::Close(Some(CloseFrame {
                    code: WsCloseCode::from(code),
                    reason: "closing".into(),
                })))
                .await
                .unwrap();
            },
        )
        .await;

        let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
            .await
            .unwrap();
        assert_eq!(receiver.recv().await, Err(expected));
        receiver.close().await;
    }
}

#[tokio::test]
async fn mismatched_unsupported_version_error_then_close_4003_gives_unsupported_version() {
    // `PRO-016` fixture: version 2 (≠ client version 1) error envelope.
    const FUTURE_UNSUPPORTED_VERSION: &str =
        include_str!("../../../docs/protocol/fixtures/ws/error_unsupported_version.json");
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        |mut ws| async move {
            ws.send(Message::Text(FUTURE_UNSUPPORTED_VERSION.to_string().into()))
                .await
                .unwrap();
            ws.send(Message::Close(Some(CloseFrame {
                code: WsCloseCode::from(CloseCode::ProtocolViolation.as_u16()),
                reason: "closing".into(),
            })))
            .await
            .unwrap();
        },
    )
    .await;

    let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
        .await
        .unwrap();
    assert_eq!(receiver.recv().await, Err(WsError::UnsupportedVersion));
    receiver.close().await;
}

#[tokio::test]
async fn mismatched_frames_other_than_unsupported_version_error_are_rejected() {
    for frame in [
        // Other type at a mismatched version.
        json!({ "version": 2, "type": "sync.caught_up", "payload": { "head": 1 } }),
        // Error envelope at a mismatched version with any other code.
        json!({ "version": 2, "type": "error",
                "payload": { "code": "internal", "message": "x", "retryable": true } }),
        // Exact-code requirement: casing must not be folded.
        json!({ "version": 2, "type": "error",
                "payload": { "code": "Unsupported_Version", "message": "x", "retryable": false } }),
    ] {
        let text = frame.to_string();
        let server = TestWsServer::start(
            |_| UpgradeDecision::Accept,
            move |mut ws| {
                let text = text.clone();
                async move {
                    ws.send(Message::Text(text.into())).await.unwrap();
                }
            },
        )
        .await;

        let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
            .await
            .unwrap();
        assert_eq!(receiver.recv().await, Err(WsError::Decode), "{frame}");
        receiver.close().await;
    }
}

#[tokio::test]
async fn silence_marks_connection_dead_after_timeout() {
    let hold = Arc::new(Notify::new());
    let hold_server = Arc::clone(&hold);
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        move |ws| {
            let hold = Arc::clone(&hold_server);
            async move {
                // Keep socket open without reading or sending frames (half-open/silent peer).
                let _ws = ws;
                hold.notified().await;
            }
        },
    )
    .await;

    let timings = WsTimings {
        heartbeat_interval: Duration::from_millis(50),
        dead_after: Duration::from_millis(300),
    };
    let started = tokio::time::Instant::now();
    let (_sender, mut receiver) =
        WsClient::connect_with_timings(&server.http_origin(), "tok", timings)
            .await
            .unwrap();

    // Still alive before dead_after elapses.
    assert!(
        tokio::time::timeout(Duration::from_millis(50), receiver.recv())
            .await
            .is_err()
    );

    // Reaching dead_after of silence triggers Dead error.
    let res = tokio::time::timeout(Duration::from_secs(2), receiver.recv())
        .await
        .expect("timed out waiting for WsError::Dead");
    assert_eq!(res, Err(WsError::Dead));
    assert!(started.elapsed() >= timings.dead_after);

    hold.notify_waiters();
    receiver.close().await;
}

#[tokio::test]
async fn heartbeat_pings_and_inbound_frames_reset_silence_timer() {
    let (ping_seen_tx, mut ping_seen_rx) = mpsc::unbounded_channel::<()>();
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        move |mut ws| {
            let ping_seen_tx = ping_seen_tx.clone();
            async move {
                while let Some(Ok(msg)) = ws.next().await {
                    if matches!(msg, Message::Ping(_)) {
                        let _ = ping_seen_tx.send(());
                    }
                }
            }
        },
    )
    .await;

    let timings = WsTimings {
        heartbeat_interval: Duration::from_millis(50),
        dead_after: Duration::from_millis(300),
    };
    let started = tokio::time::Instant::now();
    let (_sender, mut receiver) =
        WsClient::connect_with_timings(&server.http_origin(), "tok", timings)
            .await
            .unwrap();

    // Client emits a heartbeat ping every 50 ms; server's automatic pong resets the 300 ms timer.
    // Waiting for 7 pings takes >= 350 ms, taking total uptime past dead_after (300 ms).
    for _ in 0..7 {
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), ping_seen_rx.recv())
                .await
                .expect("timed out waiting for heartbeat ping"),
            Some(())
        );
    }

    // Past dead_after total uptime, connection remains alive because pings/pongs occurred.
    assert!(started.elapsed() >= timings.dead_after);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), receiver.recv())
            .await
            .is_err()
    );

    receiver.close().await;
}

#[tokio::test]
async fn oversize_outbound_and_inbound_frames_are_rejected() {
    let (server_rx_tx, mut server_rx_rx) = mpsc::unbounded_channel::<Message>();
    let send_oversize = Arc::new(Notify::new());
    let send_oversize_srv = Arc::clone(&send_oversize);

    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        move |mut ws| {
            let server_rx_tx = server_rx_tx.clone();
            let send_oversize_srv = Arc::clone(&send_oversize_srv);
            async move {
                tokio::select! {
                    _ = send_oversize_srv.notified() => {
                        let huge = "x".repeat(limits::MAX_FRAME_BYTES + 1);
                        let frame = json!({
                            "version": 1,
                            "type": "error",
                            "payload": {
                                "code": "internal",
                                "message": huge,
                                "retryable": true
                            }
                        });
                        let _ = ws.send(Message::Text(frame.to_string().into())).await;
                    }
                    msg = ws.next() => {
                        if let Some(Ok(m)) = msg {
                            let _ = server_rx_tx.send(m);
                        }
                    }
                }
            }
        },
    )
    .await;

    let (sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
        .await
        .unwrap();

    // Outbound message body > 8 KiB is rejected before sending on the wire.
    let err = sender
        .send_message(MessageSend {
            client_message_id: ClientMessageId(uuid(1)),
            conversation_id: ConversationId(uuid(2)),
            content_type: "text/plain".into(),
            body: "a".repeat(limits::MAX_BODY_BYTES + 1),
        })
        .await
        .unwrap_err();
    assert_eq!(err, WsError::FrameTooLarge);

    // Outbound frame > 64 KiB (even with empty body) is rejected before sending on the wire.
    let err = sender
        .send_auth_refresh(AuthRefresh {
            access_token: "t".repeat(limits::MAX_FRAME_BYTES + 1),
        })
        .await
        .unwrap_err();
    assert_eq!(err, WsError::FrameTooLarge);

    // Nothing was transmitted to the server.
    assert!(server_rx_rx.try_recv().is_err());

    // Inbound frame > 64 KiB from server is rejected before JSON parsing.
    send_oversize.notify_one();
    assert_eq!(receiver.recv().await, Err(WsError::FrameTooLarge));

    receiver.close().await;
}

#[tokio::test]
async fn unknown_frame_types_unknown_event_types_and_unknown_fields_are_tolerated() {
    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        |mut ws| async move {
            // 1. Unknown top-level frame type + extra field.
            let future_frame = json!({
                "version": 1,
                "type": "future.frame",
                "extra_top": "ignored",
                "payload": { "anything": [1, 2, 3] }
            });
            ws.send(Message::Text(future_frame.to_string().into()))
                .await
                .unwrap();

            // 2. Event frame with unknown event_type and extra payload fields.
            let future_event = json!({
                "version": 1,
                "type": "event",
                "payload": {
                    "event_seq": 99,
                    "event_type": "future.event",
                    "conversation_id": uuid(1).to_string(),
                    "message_id": uuid(2).to_string(),
                    "sequence_number": 5,
                    "extra_payload": true
                }
            });
            ws.send(Message::Text(future_event.to_string().into()))
                .await
                .unwrap();

            // 3. Normal sync.caught_up with extra field still parses cleanly afterwards.
            let caught_up = json!({
                "version": 1,
                "type": "sync.caught_up",
                "request_id": uuid(3).to_string(),
                "payload": { "head": 99, "extra": "ok" }
            });
            ws.send(Message::Text(caught_up.to_string().into()))
                .await
                .unwrap();
        },
    )
    .await;

    let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
        .await
        .unwrap();

    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::Unknown {
            frame_type: FrameType::Unknown
        }
    );
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::Event(Event {
            event_seq: EventSeq(99),
            event_type: EventType::Unknown,
            conversation_id: ConversationId(uuid(1)),
            message_id: Some(MessageId(uuid(2))),
            sequence_number: Some(SequenceNumber(5)),
            actor_id: None,
        })
    );
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncCaughtUp {
            request_id: Some(uuid(3)),
            payload: SyncCaughtUp { head: EventSeq(99) },
        }
    );

    receiver.close().await;
}

#[tokio::test]
async fn sync_reset_required_network_preserves_head() {
    let req_with_head = uuid(101);
    let req_zero_head = uuid(102);
    let req_missing_head = uuid(103);
    let req_null_head = uuid(104);

    let server = TestWsServer::start(
        |_| UpgradeDecision::Accept,
        move |mut ws| async move {
            for frame in [
                json!({
                    "version": 1,
                    "type": "sync.reset_required",
                    "request_id": req_with_head.to_string(),
                    "payload": { "head": 1017 }
                }),
                json!({
                    "version": 1,
                    "type": "sync.reset_required",
                    "request_id": req_zero_head.to_string(),
                    "payload": { "head": 0 }
                }),
                json!({
                    "version": 1,
                    "type": "sync.reset_required",
                    "request_id": req_missing_head.to_string(),
                    "payload": {}
                }),
                json!({
                    "version": 1,
                    "type": "sync.reset_required",
                    "request_id": req_null_head.to_string(),
                    "payload": { "head": null }
                }),
            ] {
                ws.send(Message::Text(frame.to_string().into()))
                    .await
                    .unwrap();
            }
        },
    )
    .await;

    let (_sender, mut receiver) = WsClient::connect(&server.http_origin(), "tok")
        .await
        .unwrap();

    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncResetRequired {
            request_id: Some(req_with_head),
            payload: SyncResetRequired {
                head: Some(EventSeq(1017)),
            },
        }
    );
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncResetRequired {
            request_id: Some(req_zero_head),
            payload: SyncResetRequired {
                head: Some(EventSeq(0)),
            },
        }
    );
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncResetRequired {
            request_id: Some(req_missing_head),
            payload: SyncResetRequired { head: None },
        }
    );
    assert_eq!(
        receiver.recv().await.unwrap(),
        ServerFrame::SyncResetRequired {
            request_id: Some(req_null_head),
            payload: SyncResetRequired { head: None },
        }
    );

    receiver.close().await;
}
