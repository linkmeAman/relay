use std::time::Duration;

use relay_domain::{
    ClientMessageId, ConversationId, EventSeq, IdGenerator, SequenceNumber, UserId, UuidV7Generator,
};
use relay_network::{
    ApiClient,
    ws::{MAX_BODY_BYTES, ServerFrame, WsClient, WsError, WsReceiver, WsSender},
};
use relay_protocol::http::HttpErrorCode;
use relay_protocol::{
    ConversationRead, ErrorCode, ErrorFrame, Event, EventType, MessageAccepted, MessageSend,
    SyncHello,
};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::{
    Error,
    args::EMPTY_BODY_USAGE,
    commands::{Renewal, clear_session, conversation_summary, refresh, renew},
    session::{State, Store, needs_refresh},
};

const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const SEND_MAX_ATTEMPTS: usize = 2;

pub(crate) async fn send(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    conversation_id: ConversationId,
    body: String,
) -> Result<(), Error> {
    send_with_timeout(api, store, state, conversation_id, body, SEND_TIMEOUT).await
}

async fn send_with_timeout(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    conversation_id: ConversationId,
    body: String,
    timeout_duration: Duration,
) -> Result<(), Error> {
    if body.trim().is_empty() {
        return Err(Error::Usage(EMPTY_BODY_USAGE));
    }
    if body.len() > MAX_BODY_BYTES {
        return Err(Error::Ws(WsError::FrameTooLarge));
    }

    let client_message_id = ClientMessageId(UuidV7Generator.new_id());
    let mut timeout_attempts = 0usize;
    let mut refreshed_for_4001 = false;

    loop {
        ensure_fresh_session(api, store, state).await?;
        let token = access_token(state)?;
        let (sender, mut receiver) = match tokio::time::timeout(
            timeout_duration,
            WsClient::connect(&state.server_url, &token),
        )
        .await
        {
            Err(_) => {
                timeout_attempts += 1;
                if timeout_attempts >= SEND_MAX_ATTEMPTS {
                    return Err(Error::SendTimeout);
                }
                continue;
            }
            Ok(Ok(pair)) => pair,
            Ok(Err(WsError::Unauthorized)) if !refreshed_for_4001 => {
                refresh(api, store, state).await?;
                refreshed_for_4001 = true;
                continue;
            }
            Ok(Err(WsError::SessionRevoked)) => {
                clear_session(store, state).await?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            Ok(Err(err)) => return Err(Error::Ws(err)),
        };

        let request_id = match sender
            .send_message(MessageSend {
                client_message_id,
                conversation_id,
                content_type: "text/plain".into(),
                body: body.clone(),
            })
            .await
        {
            Ok(id) => id,
            Err(err) => {
                receiver.close().await;
                return Err(Error::Ws(err));
            }
        };

        let deadline = Instant::now() + timeout_duration;
        let reply = loop {
            match tokio::time::timeout_at(deadline, receiver.recv()).await {
                Err(_) => break SendReply::Timeout,
                Ok(Ok(ServerFrame::MessageAccepted {
                    request_id: id,
                    payload,
                })) if id == Some(request_id) => break SendReply::Accepted(payload),
                Ok(Ok(ServerFrame::Error {
                    request_id: id,
                    payload,
                })) if id == Some(request_id) => break SendReply::ServerError(payload),
                Ok(Ok(ServerFrame::Error {
                    request_id: None,
                    payload,
                })) => {
                    if payload.code == ErrorCode::Unauthorized {
                        break SendReply::Ws(WsError::Unauthorized);
                    }
                    break SendReply::ServerError(payload);
                }
                Ok(Ok(_)) => continue,
                Ok(Err(err)) => break SendReply::Ws(err),
            }
        };
        let _ = sender.close().await;
        receiver.close().await;

        match reply {
            SendReply::Accepted(accepted) => {
                println!(
                    "sent\t#{}\t{}",
                    accepted.sequence_number.0, accepted.message_id
                );
                return Ok(());
            }
            SendReply::ServerError(payload) => {
                if payload.code == ErrorCode::Forbidden {
                    return Err(Error::SendForbidden);
                }
                return Err(Error::WsFrame {
                    code: payload.code,
                    retry_after_ms: payload.retry_after_ms,
                });
            }
            SendReply::Timeout => {
                timeout_attempts += 1;
                if timeout_attempts >= SEND_MAX_ATTEMPTS {
                    return Err(Error::SendTimeout);
                }
            }
            SendReply::Ws(WsError::Unauthorized) if !refreshed_for_4001 => {
                refresh(api, store, state).await?;
                refreshed_for_4001 = true;
            }
            SendReply::Ws(WsError::SessionRevoked) => {
                clear_session(store, state).await?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            // `4012`: another connection of this device took over. Keep the session and
            // do not retry automatically (`CE-043`, `PRO-020`, ADR-040).
            SendReply::Ws(WsError::Replaced) => return Err(Error::Ws(WsError::Replaced)),
            SendReply::Ws(err) => return Err(Error::Ws(err)),
        }
    }
}

pub(crate) async fn read(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    conversation_id: ConversationId,
    sequence: SequenceNumber,
) -> Result<(), Error> {
    read_with_timeout(api, store, state, conversation_id, sequence, SEND_TIMEOUT).await
}

async fn read_with_timeout(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    conversation_id: ConversationId,
    sequence: SequenceNumber,
    timeout_duration: Duration,
) -> Result<(), Error> {
    let deadline = Instant::now() + timeout_duration;
    let mut refreshed = false;
    loop {
        // Renewals run outside the limit: the server takes a refresh token once (`ADR-017`),
        // so a sent one has to finish and save its result. The HTTP client limits it.
        ensure_fresh_session(api, store, state).await?;
        if Instant::now() >= deadline {
            return Err(Error::SendTimeout);
        }
        let token = access_token(state)?;
        let connected =
            tokio::time::timeout_at(deadline, WsClient::connect(&state.server_url, &token)).await;
        let result = match connected {
            Err(_) => return Err(Error::SendTimeout),
            Ok(Err(err)) => Err(Error::Ws(err)),
            Ok(Ok(connection)) => {
                limit_then_close(
                    deadline,
                    connection,
                    async |(sender, receiver)| {
                        confirm_read(api, state, sender, receiver, conversation_id, sequence).await
                    },
                    async |(sender, receiver)| {
                        let _ = sender.close().await;
                        receiver.close().await;
                    },
                )
                .await
            }
        };
        match result {
            Err(Error::Network(relay_network::Error::Api(ref error)))
                if error.code == HttpErrorCode::Unauthorized && !refreshed =>
            {
                renew(api, store, state, Renewal::UnlessRotatedFrom(&token)).await?;
                refreshed = true;
            }
            Err(Error::Ws(WsError::Unauthorized)) if !refreshed => {
                renew(api, store, state, Renewal::UnlessRotatedFrom(&token)).await?;
                refreshed = true;
            }
            Err(Error::Ws(WsError::SessionRevoked)) => {
                clear_session(store, state).await?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            Ok(()) => {
                println!("read\t#{}", sequence.0);
                return Ok(());
            }
            Err(error) => return Err(error),
        }
    }
}

/// Runs `exchange` until `deadline`, then `close` without it, so a slow close never turns a
/// confirmed read into a timeout.
async fn limit_then_close<C>(
    deadline: Instant,
    mut connection: C,
    exchange: impl AsyncFnOnce(&mut C) -> Result<(), Error>,
    close: impl AsyncFnOnce(C),
) -> Result<(), Error> {
    let result = tokio::time::timeout_at(deadline, exchange(&mut connection))
        .await
        .unwrap_or(Err(Error::SendTimeout));
    close(connection).await;
    result
}

/// Sends the read after catch-up and waits until an own event or the summary confirms it.
///
/// Any `sync.reset_required` ends the command: only `relay listen` fetches the snapshot that
/// has to follow it (`CE-033`, `PRO-038`). Nothing is acknowledged or saved here.
async fn confirm_read(
    api: &ApiClient,
    state: &State,
    sender: &WsSender,
    receiver: &mut WsReceiver,
    conversation_id: ConversationId,
    sequence: SequenceNumber,
) -> Result<(), Error> {
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    let hello = sender
        .send_sync_hello(SyncHello {
            cursor: state.event_cursor.unwrap_or(EventSeq(0)),
            whole_author_parked: Some(true),
        })
        .await?;
    let head = loop {
        match receiver.recv().await? {
            ServerFrame::SyncCaughtUp { payload, .. } => break payload.head,
            ServerFrame::SyncResetRequired { .. } => return Err(Error::ReadNeedsListen),
            ServerFrame::Error {
                request_id,
                payload,
            } if request_id.is_none() || request_id == Some(hello) => {
                return Err(read_frame_error(payload));
            }
            _ => {}
        }
    };
    let request = sender
        .send_conversation_read(ConversationRead {
            conversation_id,
            last_read_sequence: sequence,
        })
        .await?;
    let summary = conversation_summary(api, &session.access_token, conversation_id);
    tokio::pin!(summary);
    let mut checking = true;
    loop {
        tokio::select! {
            result = &mut summary, if checking => {
                checking = false;
                // A chat missing from the pages is not confirmed yet: wait for the event.
                if let Some(item) = result? {
                    let confirmed = item.last_read_sequence.ok_or(Error::ReadUnavailable)?;
                    if confirmed >= sequence {
                        return Ok(());
                    }
                }
            }
            frame = receiver.recv() => match frame? {
                ServerFrame::Event(event)
                    if confirms_read(&event, head, conversation_id, session.user_id, sequence) =>
                {
                    return Ok(());
                }
                ServerFrame::SyncResetRequired { .. } => return Err(Error::ReadNeedsListen),
                // The frame itself is valid, so only the sequence can be wrong.
                ServerFrame::Error { request_id, payload }
                    if request_id == Some(request) && payload.code == ErrorCode::InvalidFrame =>
                {
                    return Err(Error::ReadPastEnd);
                }
                ServerFrame::Error { request_id, payload }
                    if request_id.is_none() || request_id == Some(request) =>
                {
                    return Err(read_frame_error(payload));
                }
                _ => {}
            }
        }
    }
}

fn read_frame_error(payload: ErrorFrame) -> Error {
    if payload.code == ErrorCode::Unauthorized {
        Error::Ws(WsError::Unauthorized)
    } else {
        Error::WsFrame {
            code: payload.code,
            retry_after_ms: payload.retry_after_ms,
        }
    }
}

fn confirms_read(
    event: &Event,
    head: EventSeq,
    conversation_id: ConversationId,
    user_id: UserId,
    sequence: SequenceNumber,
) -> bool {
    event.event_seq > head
        && event.event_type == EventType::MessageRead
        && event.conversation_id == conversation_id
        && event.actor_id == Some(user_id)
        && event.sequence_number.is_some_and(|value| value >= sequence)
}

enum SendReply {
    Accepted(MessageAccepted),
    ServerError(ErrorFrame),
    Timeout,
    Ws(WsError),
}

pub(crate) async fn ensure_fresh_session(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    if needs_refresh(session, OffsetDateTime::now_utc())? {
        renew(api, store, state, Renewal::UnlessNewerOnDisk).await?;
    }
    Ok(())
}

pub(crate) fn access_token(state: &State) -> Result<String, Error> {
    state
        .session
        .as_ref()
        .map(|s| s.access_token.clone())
        .ok_or(Error::SessionRequired)
}

pub(crate) fn random_jitter_ms(max_ms: u64) -> u64 {
    if max_ms == 0 {
        return 0;
    }
    let rand_62 = (UuidV7Generator.new_id().as_u128() as u64) & 0x3FFF_FFFF_FFFF_FFFF;
    if max_ms == u64::MAX {
        rand_62
    } else {
        rand_62 % (max_ms + 1)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use crate::ws_support::{
        ServerAction, ServerHandle, WsConn, WsMsg, sec_websocket_accept, start_server,
        start_stoppable_server,
    };

    use super::*;
    use relay_domain::{DeviceId, SessionId, UserId};
    use relay_protocol::http::LoginResponse;
    use serde_json::{Value, json};
    use std::{
        fs,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    fn test_state(server_url: String) -> State {
        State {
            server_url,
            session: Some(LoginResponse {
                access_token: "test-access".into(),
                refresh_token: "test-refresh".into(),
                user_id: "019b0000-0000-7000-8000-000000000010"
                    .parse::<UserId>()
                    .unwrap(),
                device_id: "019b0000-0000-7000-8000-000000000020"
                    .parse::<DeviceId>()
                    .unwrap(),
                session_id: "019b0000-0000-7000-8000-000000000030"
                    .parse::<SessionId>()
                    .unwrap(),
                access_expires_at: "2099-12-08T00:00:00Z".into(),
                push_enabled: false,
            }),
            event_cursor: None,
        }
    }

    #[test]
    fn read_confirmation_requires_a_fresh_matching_own_event() {
        let conversation_id = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        let user_id = "019b0000-0000-7000-8000-000000000010".parse().unwrap();
        let mut event = Event {
            event_seq: EventSeq(11),
            event_type: EventType::MessageRead,
            conversation_id,
            message_id: None,
            sequence_number: Some(SequenceNumber(5)),
            actor_id: Some(user_id),
        };
        let matches = |event: &Event| {
            confirms_read(
                event,
                EventSeq(10),
                conversation_id,
                user_id,
                SequenceNumber(5),
            )
        };
        assert!(matches(&event));
        event.sequence_number = Some(SequenceNumber(6));
        assert!(matches(&event));
        event.sequence_number = Some(SequenceNumber(4));
        assert!(!matches(&event));
        event.sequence_number = Some(SequenceNumber(5));
        event.event_seq = EventSeq(10);
        assert!(!matches(&event));
        event.event_seq = EventSeq(11);
        event.actor_id = None;
        assert!(!matches(&event));
        event.actor_id = Some("019b0000-0000-7000-8000-000000000021".parse().unwrap());
        assert!(!matches(&event));
        event.actor_id = Some(user_id);
        event.conversation_id = "019b0000-0000-7000-8000-000000000101".parse().unwrap();
        assert!(!matches(&event));
    }

    #[tokio::test]
    async fn read_waits_for_own_event_after_catchup_and_preserves_cursor() {
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let ready_rx = Mutex::new(Some(ready_rx));
        let (url, thread) = start_server(2, move |_, info| {
            if info.is_ws_upgrade {
                let ready_rx = ready_rx.lock().unwrap().take().unwrap();
                ServerAction::Ws(Box::new(move |mut conn| {
                    conn.set_read_timeout(Duration::from_secs(2));
                    let Some(WsMsg::Text(hello)) = conn.recv() else {
                        panic!("expected hello")
                    };
                    let hello: Value = serde_json::from_str(&hello).unwrap();
                    assert_eq!(hello["payload"]["cursor"], 7);
                    conn.send_json(
                        &json!({"version": 1, "type": "sync.caught_up", "payload": {"head": 10}}),
                    );
                    let Some(WsMsg::Text(read)) = conn.recv() else {
                        panic!("expected read")
                    };
                    let read: Value = serde_json::from_str(&read).unwrap();
                    assert_eq!(read["type"], "conversation.read");
                    assert_eq!(read["payload"]["last_read_sequence"], 5);
                    ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
                    for (event_seq, actor, sequence) in [
                        (11, "019b0000-0000-7000-8000-000000000021", 5),
                        (12, "019b0000-0000-7000-8000-000000000010", 4),
                        (13, "019b0000-0000-7000-8000-000000000010", 5),
                    ] {
                        conn.send_json(&json!({"version": 1, "type": "event", "payload": {
                            "event_seq": event_seq, "event_type": "message.read", "conversation_id": "019b0000-0000-7000-8000-000000000100", "actor_id": actor, "sequence_number": sequence
                        }}));
                    }
                    let _ = conn.recv();
                }))
            } else {
                ready_tx.send(()).unwrap();
                ServerAction::Http { status: 200, body: json!({"conversations": [{
                    "id": "019b0000-0000-7000-8000-000000000100", "kind": "direct",
                    "peer": {"user_id": "019b0000-0000-7000-8000-000000000021", "handle": "peer"},
                    "last_sequence": 5, "last_read_sequence": 0, "created_at": "2026-12-08T00:00:00Z"
                }]}).to_string() }
            }
        });
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-event-unused"),
        };
        let mut state = test_state(url.clone());
        state.event_cursor = Some(EventSeq(7));
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        read_with_timeout(
            &api,
            &store,
            &mut state,
            conv,
            SequenceNumber(5),
            Duration::from_secs(3),
        )
        .await
        .unwrap();
        assert_eq!(state.event_cursor, Some(EventSeq(7)));
        thread.join().unwrap();
    }

    #[tokio::test]
    async fn read_accepts_equal_or_higher_fresh_summary() {
        for confirmed in [5, 6] {
            let (url, thread) = start_server(2, move |_, info| {
                if info.is_ws_upgrade {
                    ServerAction::Ws(Box::new(move |mut conn| {
                        conn.set_read_timeout(Duration::from_secs(2));
                        assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                        conn.send_json(&json!({"version": 1, "type": "sync.caught_up", "payload": {"head": 10}}));
                        assert!(matches!(conn.recv(), Some(WsMsg::Text(_))));
                        let _ = conn.recv();
                    }))
                } else {
                    ServerAction::Http { status: 200, body: json!({"conversations": [{
                        "id": "019b0000-0000-7000-8000-000000000100", "kind": "direct",
                        "peer": {"user_id": "019b0000-0000-7000-8000-000000000021", "handle": "peer"},
                        "last_sequence": 6, "last_read_sequence": confirmed, "created_at": "2026-12-08T00:00:00Z"
                    }]}).to_string() }
                }
            });
            let store = Store {
                dir: PathBuf::from("/tmp/relay-read-summary-unused"),
            };
            let mut state = test_state(url.clone());
            let api = ApiClient::new(url).unwrap();
            let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
            read_with_timeout(
                &api,
                &store,
                &mut state,
                conv,
                SequenceNumber(5),
                Duration::from_secs(3),
            )
            .await
            .unwrap();
            thread.join().unwrap();
        }
    }

    #[tokio::test]
    async fn read_ignores_unrelated_errors_and_reports_correlated_error() {
        let (url, thread) = start_server(1, |_, _| {
            ServerAction::Ws(Box::new(|mut conn| {
                conn.set_read_timeout(Duration::from_secs(2));
                let Some(WsMsg::Text(hello)) = conn.recv() else {
                    panic!("expected hello")
                };
                let hello: Value = serde_json::from_str(&hello).unwrap();
                let payload = json!({"code": "forbidden", "message": "denied", "retryable": false});
                conn.send_json(&json!({"version": 1, "type": "error", "request_id": "019b0000-0000-7000-8000-000000000999", "payload": payload}));
                conn.send_json(&json!({"version": 1, "type": "error", "request_id": hello["request_id"], "payload": payload}));
                let _ = conn.recv();
            }))
        });
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-error-unused"),
        };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        let result = read_with_timeout(
            &api,
            &store,
            &mut state,
            conv,
            SequenceNumber(5),
            Duration::from_secs(3),
        )
        .await;
        assert!(matches!(
            result,
            Err(Error::WsFrame {
                code: ErrorCode::Forbidden,
                ..
            })
        ));
        thread.join().unwrap();
    }

    /// A store in its own directory that already holds `state` in `session.json`.
    async fn saved_store(name: &str, state: &State) -> Store {
        let store = Store {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/cl3-unit-read-{name}-{}",
                std::process::id()
            )),
        };
        let lock = store.lock().await.unwrap();
        store.persist(&lock, state).unwrap();
        store
    }

    /// The server takes a refresh token once (`ADR-017`), so the answer to a sent refresh is
    /// saved even when it arrives after the limit: for a refresh before connecting and for
    /// one after a rejected upgrade.
    #[tokio::test]
    async fn read_saves_a_refresh_that_is_answered_after_the_limit() {
        let limit = Duration::from_secs(5);
        for (name, expires_at) in [
            ("expired", "2020-12-08T00:00:00Z"),
            ("rejected", "2099-12-08T00:00:00Z"),
        ] {
            let (seen_tx, mut seen_rx) = tokio::sync::mpsc::unbounded_channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            let release_rx = Mutex::new(release_rx);
            let (url, server) = start_stoppable_server(2, move |_, info| {
                if info.is_ws_upgrade {
                    return ServerAction::Http {
                        status: 401,
                        body: String::new(),
                    };
                }
                assert_eq!(info.path_and_query, "/v1/auth/refresh");
                seen_tx.send(()).unwrap();
                release_rx
                    .lock()
                    .unwrap()
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                ServerAction::Http {
                    status: 200,
                    body: json!({
                        "access_token": "rotated-access",
                        "refresh_token": "rotated-refresh",
                        "access_expires_at": "2099-12-08T00:00:00Z"
                    })
                    .to_string(),
                }
            });
            let mut state = test_state(url.clone());
            state.session.as_mut().unwrap().access_expires_at = expires_at.into();
            state.event_cursor = Some(EventSeq(7));
            let store = saved_store(name, &state).await;
            let api = ApiClient::new(url).unwrap();
            let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
            let read = read_with_timeout(&api, &store, &mut state, conv, SequenceNumber(5), limit);
            tokio::pin!(read);
            let limit_passes = async {
                seen_rx.recv().await.unwrap();
                tokio::time::pause();
                tokio::time::advance(limit).await;
                tokio::time::resume();
            };
            let early = tokio::select! {
                result = &mut read => Some(result),
                () = limit_passes => None,
            };
            release_tx.send(()).unwrap();
            let result = match early {
                Some(result) => result,
                None => read.await,
            };
            assert!(matches!(result, Err(Error::SendTimeout)), "{name}");
            let saved = store.load().unwrap();
            assert!(
                saved.session.unwrap().refresh_token == "rotated-refresh",
                "{name}: the new refresh token was lost"
            );
            assert_eq!(saved.event_cursor, Some(EventSeq(7)));
            server.shutdown();
            fs::remove_dir_all(&store.dir).unwrap();
        }
    }

    type ReadScript = Box<dyn FnOnce(WsConn, std::sync::mpsc::Receiver<()>) + Send>;

    /// Serves `conversations` to every list request and runs `script` on the one socket.
    /// The script's receiver reports each list request once the server has read it.
    fn read_server(conversations: Value, script: ReadScript) -> (String, ServerHandle) {
        let (listed_tx, listed_rx) = std::sync::mpsc::channel();
        let socket = Mutex::new(Some((script, listed_rx)));
        start_stoppable_server(3, move |_, info| {
            if info.is_ws_upgrade {
                let (script, listed_rx) = socket.lock().unwrap().take().unwrap();
                ServerAction::Ws(Box::new(move |conn| {
                    conn.set_read_timeout(Duration::from_secs(5));
                    script(conn, listed_rx);
                }))
            } else {
                let _ = listed_tx.send(());
                ServerAction::Http {
                    status: 200,
                    body: json!({ "conversations": conversations }).to_string(),
                }
            }
        })
    }

    fn unread_chat() -> Value {
        json!([{
            "id": "019b0000-0000-7000-8000-000000000100", "kind": "direct",
            "peer": {"user_id": "019b0000-0000-7000-8000-000000000021", "handle": "peer"},
            "last_sequence": 5, "last_read_sequence": 0, "created_at": "2026-12-08T00:00:00Z"
        }])
    }

    /// The next client frame, which must be of `frame_type`.
    fn expect_frame(conn: &mut WsConn, frame_type: &str) -> Value {
        let Some(WsMsg::Text(raw)) = conn.recv() else {
            panic!("expected {frame_type}")
        };
        let frame: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(frame["type"], frame_type);
        if frame_type == "sync.hello" {
            assert_eq!(frame["payload"]["whole_author_parked"], true);
        }
        frame
    }

    /// Waits until the client leaves; it must not send another frame, such as `sync.ack`.
    fn expect_end(conn: &mut WsConn) {
        assert!(!matches!(conn.recv(), Some(WsMsg::Text(_))));
    }

    fn send_caught_up(conn: &mut WsConn, head: u64) {
        conn.send_json(&json!({"version": 1, "type": "sync.caught_up", "payload": {"head": head}}));
    }

    fn send_read_event(conn: &mut WsConn, event_seq: u64, actor: &str, sequence: u64) {
        conn.send_json(&json!({"version": 1, "type": "event", "payload": {
            "event_seq": event_seq, "event_type": "message.read",
            "conversation_id": "019b0000-0000-7000-8000-000000000100",
            "actor_id": actor, "sequence_number": sequence
        }}));
    }

    const ME: &str = "019b0000-0000-7000-8000-000000000010";
    const PEER: &str = "019b0000-0000-7000-8000-000000000021";
    const WAIT: Duration = Duration::from_secs(5);

    /// Runs `read` and stops the clock once the server reports over `waiting` that it has
    /// nothing more to send. The runtime is then idle and jumps to the end of the limit.
    async fn run_to_the_limit(
        read: impl Future<Output = Result<(), Error>>,
        waiting: tokio::sync::oneshot::Receiver<()>,
    ) -> Result<(), Error> {
        tokio::pin!(read);
        tokio::select! {
            result = &mut read => result,
            seen = waiting => {
                seen.unwrap();
                tokio::time::pause();
                read.await
            }
        }
    }

    /// The production limit of `relay read`: 10 seconds.
    #[tokio::test]
    async fn read_times_out_when_server_ignores_read() {
        let (waiting_tx, waiting_rx) = tokio::sync::oneshot::channel();
        let (url, server) = read_server(
            unread_chat(),
            Box::new(|mut conn, listed| {
                expect_frame(&mut conn, "sync.hello");
                send_caught_up(&mut conn, 0);
                expect_frame(&mut conn, "conversation.read");
                listed.recv_timeout(WAIT).unwrap();
                waiting_tx.send(()).unwrap();
                expect_end(&mut conn);
            }),
        );
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-timeout-unused"),
        };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        let started = Instant::now();
        let result = run_to_the_limit(
            read(&api, &store, &mut state, conv, SequenceNumber(5)),
            waiting_rx,
        )
        .await;
        assert!(matches!(result, Err(Error::SendTimeout)));
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_secs(10), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(15), "{elapsed:?}");
        assert_eq!(state.event_cursor, None);
        server.shutdown();
    }

    #[tokio::test]
    async fn read_keeps_waiting_after_a_peer_event_and_a_lower_own_event() {
        let (waiting_tx, waiting_rx) = tokio::sync::oneshot::channel();
        let (url, server) = read_server(
            unread_chat(),
            Box::new(|mut conn, listed| {
                expect_frame(&mut conn, "sync.hello");
                send_caught_up(&mut conn, 10);
                expect_frame(&mut conn, "conversation.read");
                listed.recv_timeout(WAIT).unwrap();
                send_read_event(&mut conn, 11, PEER, 5);
                send_read_event(&mut conn, 12, ME, 4);
                // The client is still there: it sends nothing and does not close.
                conn.set_read_timeout(Duration::from_millis(300));
                assert!(conn.recv().is_none());
                conn.set_read_timeout(WAIT);
                waiting_tx.send(()).unwrap();
                expect_end(&mut conn);
            }),
        );
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-other-events-unused"),
        };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        let result = run_to_the_limit(
            read(&api, &store, &mut state, conv, SequenceNumber(5)),
            waiting_rx,
        )
        .await;
        assert!(matches!(result, Err(Error::SendTimeout)));
        server.shutdown();
    }

    #[tokio::test]
    async fn read_waits_for_the_event_when_the_chat_is_not_in_the_summary() {
        let (url, server) = read_server(
            json!([]),
            Box::new(|mut conn, listed| {
                expect_frame(&mut conn, "sync.hello");
                send_caught_up(&mut conn, 10);
                expect_frame(&mut conn, "conversation.read");
                listed.recv_timeout(WAIT).unwrap();
                // The client has the empty list by now and is still there.
                conn.set_read_timeout(Duration::from_millis(300));
                assert!(conn.recv().is_none());
                conn.set_read_timeout(WAIT);
                send_read_event(&mut conn, 11, ME, 5);
                expect_end(&mut conn);
            }),
        );
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-missing-chat-unused"),
        };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        read(&api, &store, &mut state, conv, SequenceNumber(5))
            .await
            .unwrap();
        server.shutdown();
    }

    #[tokio::test]
    async fn read_past_the_end_of_the_chat_has_its_own_message() {
        let (url, server) = read_server(
            unread_chat(),
            Box::new(|mut conn, listed| {
                expect_frame(&mut conn, "sync.hello");
                send_caught_up(&mut conn, 10);
                let read = expect_frame(&mut conn, "conversation.read");
                listed.recv_timeout(WAIT).unwrap();
                conn.send_json(&json!({
                    "version": 1, "type": "error", "request_id": read["request_id"],
                    "payload": {"code": "invalid_frame", "message": "secret-server-message", "retryable": false}
                }));
                expect_end(&mut conn);
            }),
        );
        let store = Store {
            dir: PathBuf::from("/tmp/relay-read-past-end-unused"),
        };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
        let error = read(&api, &store, &mut state, conv, SequenceNumber(6))
            .await
            .unwrap_err();
        assert!(matches!(error, Error::ReadPastEnd));
        let message = error.to_string();
        assert!(message.contains("after the last message"), "{message}");
        server.shutdown();
    }

    /// `CE-033`, `PRO-038`: a reset needs the snapshot that only `listen` fetches. With or
    /// without a head, as the answer to the hello or while waiting, it ends the command: no
    /// second hello, and the saved state stays as it was.
    #[tokio::test]
    async fn read_points_to_listen_after_any_reset_and_saves_nothing() {
        for (name, payload, while_waiting) in [
            ("head", json!({"head": 4000}), false),
            ("no-head", json!({}), false),
            ("head-waiting", json!({"head": 4000}), true),
            ("no-head-waiting", json!({}), true),
        ] {
            let (url, server) = read_server(
                unread_chat(),
                Box::new(move |mut conn, listed| {
                    let hello = expect_frame(&mut conn, "sync.hello");
                    assert_eq!(hello["payload"]["cursor"], 7);
                    if while_waiting {
                        send_caught_up(&mut conn, 10);
                        expect_frame(&mut conn, "conversation.read");
                        listed.recv_timeout(WAIT).unwrap();
                    }
                    conn.send_json(&json!({
                        "version": 1, "type": "sync.reset_required", "payload": payload
                    }));
                    expect_end(&mut conn);
                }),
            );
            let mut state = test_state(url.clone());
            state.event_cursor = Some(EventSeq(7));
            let store = saved_store(name, &state).await;
            let before = fs::read(store.dir.join("session.json")).unwrap();
            let api = ApiClient::new(url).unwrap();
            let conv = "019b0000-0000-7000-8000-000000000100".parse().unwrap();
            let error = read(&api, &store, &mut state, conv, SequenceNumber(5))
                .await
                .unwrap_err();
            assert!(matches!(error, Error::ReadNeedsListen), "{name}");
            assert!(error.to_string().contains("run relay listen"), "{name}");
            assert_eq!(state.event_cursor, Some(EventSeq(7)));
            assert!(fs::read(store.dir.join("session.json")).unwrap() == before);
            server.shutdown();
            fs::remove_dir_all(&store.dir).unwrap();
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_close_does_not_turn_a_confirmed_read_into_a_timeout() {
        for (exchange_secs, confirmed) in [(9, true), (11, false)] {
            let mut closed = false;
            let result = limit_then_close(
                Instant::now() + Duration::from_secs(10),
                (),
                async |_: &mut ()| {
                    tokio::time::sleep(Duration::from_secs(exchange_secs)).await;
                    Ok(())
                },
                async |()| {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    closed = true;
                },
            )
            .await;
            if confirmed {
                assert!(result.is_ok());
            } else {
                assert!(matches!(result, Err(Error::SendTimeout)));
            }
            assert!(closed);
        }
    }

    #[test]
    fn random_jitter_stays_within_bounds() {
        assert_eq!(random_jitter_ms(0), 0);
        for _ in 0..32 {
            assert!(random_jitter_ms(500) <= 500);
        }
        // Verify RFC 6455 test vector in ws_support.
        assert_eq!(
            sec_websocket_accept("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
    }

    #[tokio::test]
    async fn send_timeout_retry_reuses_client_message_id_with_fresh_request_id() {
        let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
        let seen_srv = Arc::clone(&seen);
        let (url, thread) = start_server(2, move |idx, info| {
            assert!(info.is_ws_upgrade);
            let seen_srv = Arc::clone(&seen_srv);
            ServerAction::Ws(Box::new(move |mut conn| {
                let Some(WsMsg::Text(raw)) = conn.recv() else {
                    panic!("expected message.send");
                };
                let frame: Value = serde_json::from_str(&raw).unwrap();
                let req_id = frame["request_id"].as_str().unwrap().to_owned();
                let client_msg_id = frame["payload"]["client_message_id"]
                    .as_str()
                    .unwrap()
                    .to_owned();
                seen_srv
                    .lock()
                    .unwrap()
                    .push((client_msg_id, req_id.clone()));
                if idx == 0 {
                    // First attempt times out without responding; drain until closed.
                    let _ = conn.recv();
                } else {
                    conn.send_json(&json!({
                        "version": 1,
                        "type": "message.accepted",
                        "request_id": req_id,
                        "payload": {
                            "message_id": "019b0000-0000-7000-8000-000000000201",
                            "conversation_id": frame["payload"]["conversation_id"],
                            "sequence_number": 9,
                            "created_at": "2026-12-09T00:00:00Z"
                        }
                    }));
                    let _ = conn.recv();
                }
            }))
        });

        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/cl3-unit-send-{}",
            std::process::id()
        ));
        let store = Store { dir: dir.clone() };
        let mut state = test_state(url.clone());
        let api = ApiClient::new(url).unwrap();
        let conv = "019b0000-0000-7000-8000-000000000100"
            .parse::<ConversationId>()
            .unwrap();

        send_with_timeout(
            &api,
            &store,
            &mut state,
            conv,
            "idempotent retry".into(),
            Duration::from_millis(80),
        )
        .await
        .unwrap();

        thread.join().unwrap();
        let recorded = seen.lock().unwrap();
        assert_eq!(recorded.len(), 2);
        assert_eq!(recorded[0].0, recorded[1].0, "client_message_id must match");
        assert_ne!(recorded[0].1, recorded[1].1, "request_id must be fresh");
        let _ = fs::remove_dir_all(dir);
    }
}
