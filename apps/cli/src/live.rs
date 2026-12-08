use std::time::Duration;

use relay_domain::{ClientMessageId, ConversationId, EventSeq, IdGenerator, SequenceNumber, UuidV7Generator};
use relay_network::{
    ApiClient,
    ws::{
        MAX_BODY_BYTES, ReconnectSchedule, Reconnector, ServerFrame, WsClient, WsError, WsReceiver,
        WsSender,
    },
};
use relay_protocol::{
    ErrorCode, ErrorFrame, Event, EventType, MessageAccepted, MessageSend, SyncAck, SyncHello,
};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::{
    Error,
    args::EMPTY_BODY_USAGE,
    commands::{clear_session, refresh},
    session::{State, Store, needs_refresh},
};

const SEND_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const SEND_MAX_ATTEMPTS: usize = 2;
const MAX_RECONNECT_ATTEMPTS: u32 = 5;

/// Compatibility bridge until CH10 changes `Event.sequence_number` to `Option<SequenceNumber>`.
trait OptSequence {
    fn into_opt(self) -> Option<SequenceNumber>;
}

impl OptSequence for SequenceNumber {
    fn into_opt(self) -> Option<SequenceNumber> {
        Some(self)
    }
}

impl OptSequence for Option<SequenceNumber> {
    fn into_opt(self) -> Option<SequenceNumber> {
        self
    }
}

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
        let (sender, mut receiver) =
            match tokio::time::timeout(timeout_duration, WsClient::connect(&state.server_url, &token))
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
                    clear_session(store, state)?;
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
                clear_session(store, state)?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            SendReply::Ws(err) => return Err(Error::Ws(err)),
        }
    }
}

enum SendReply {
    Accepted(MessageAccepted),
    ServerError(ErrorFrame),
    Timeout,
    Ws(WsError),
}

pub(crate) async fn listen(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    explicit_cursor: Option<EventSeq>,
) -> Result<(), Error> {
    listen_with_schedule(
        api,
        store,
        state,
        explicit_cursor,
        ReconnectSchedule::default(),
    )
    .await
}

async fn listen_with_schedule(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    explicit_cursor: Option<EventSeq>,
    schedule: ReconnectSchedule,
) -> Result<(), Error> {
    let mut cursor = explicit_cursor.or(state.event_cursor).unwrap_or(EventSeq(0));
    let mut reconnector = Reconnector::new(schedule);
    let mut refreshed_for_4001 = false;
    let mut reset_retried = false;
    let started = Instant::now();

    loop {
        ensure_fresh_session(api, store, state).await?;
        let token = access_token(state)?;

        let (sender, mut receiver) = tokio::select! {
            biased;
            sig = tokio::signal::ctrl_c() => {
                let _ = sig;
                return Ok(());
            }
            res = tokio::time::timeout(CONNECT_TIMEOUT, WsClient::connect(&state.server_url, &token)) => {
                match res {
                    Ok(Ok(pair)) => pair,
                    Ok(Err(WsError::Unauthorized)) if !refreshed_for_4001 => {
                        refresh(api, store, state).await?;
                        refreshed_for_4001 = true;
                        continue;
                    }
                    Ok(Err(WsError::Unauthorized)) => return Err(Error::Ws(WsError::Unauthorized)),
                    Ok(Err(WsError::SessionRevoked)) => {
                        clear_session(store, state)?;
                        return Err(Error::Ws(WsError::SessionRevoked));
                    }
                    Ok(Err(WsError::InvalidUrl)) => return Err(Error::Ws(WsError::InvalidUrl)),
                    Ok(Err(_)) | Err(_) => {
                        if !sleep_reconnect(&mut reconnector, started.elapsed()).await? {
                            return Ok(());
                        }
                        continue;
                    }
                }
            }
        };

        reconnector.on_connected(started.elapsed());
        if sender.send_sync_hello(SyncHello { cursor }).await.is_err() {
            receiver.close().await;
            reconnector.on_disconnected(started.elapsed());
            if !sleep_reconnect(&mut reconnector, started.elapsed()).await? {
                return Ok(());
            }
            continue;
        }

        let step = drive_listen_connection(
            &sender,
            &mut receiver,
            store,
            state,
            &mut cursor,
            &mut refreshed_for_4001,
            &mut reset_retried,
        )
        .await;
        let _ = sender.close().await;
        receiver.close().await;

        match step {
            Ok(ListenStep::CtrlC) => return Ok(()),
            Ok(ListenStep::ResetRequired) => {
                if reset_retried {
                    return Err(Error::ResetLoop);
                }
                reset_retried = true;
            }
            Ok(ListenStep::Unauthorized) => {
                if refreshed_for_4001 {
                    return Err(Error::Ws(WsError::Unauthorized));
                }
                refresh(api, store, state).await?;
                refreshed_for_4001 = true;
            }
            Ok(ListenStep::SessionRevoked) => {
                clear_session(store, state)?;
                return Err(Error::Ws(WsError::SessionRevoked));
            }
            Ok(ListenStep::TransientDrop) => {
                reconnector.on_disconnected(started.elapsed());
                if !sleep_reconnect(&mut reconnector, started.elapsed()).await? {
                    return Ok(());
                }
            }
            Err(err) => return Err(err),
        }
    }
}

enum ListenStep {
    CtrlC,
    ResetRequired,
    Unauthorized,
    SessionRevoked,
    TransientDrop,
}

async fn drive_listen_connection(
    sender: &WsSender,
    receiver: &mut WsReceiver,
    store: &Store,
    state: &mut State,
    cursor: &mut EventSeq,
    refreshed_for_4001: &mut bool,
    reset_retried: &mut bool,
) -> Result<ListenStep, Error> {
    loop {
        tokio::select! {
            biased;
            sig = tokio::signal::ctrl_c() => {
                let _ = sig;
                return Ok(ListenStep::CtrlC);
            }
            frame = receiver.recv() => match frame {
                Ok(ServerFrame::Event(event)) => {
                    *refreshed_for_4001 = false;
                    *reset_retried = false;
                    println!("{}", format_event_line(&event));
                    *cursor = event.event_seq;
                    state.event_cursor = Some(*cursor);
                    store.persist(state)?;
                    if sender.send_sync_ack(SyncAck { cursor: *cursor }).await.is_err() {
                        return Ok(ListenStep::TransientDrop);
                    }
                }
                Ok(ServerFrame::SyncCaughtUp { payload, .. }) => {
                    *refreshed_for_4001 = false;
                    *reset_retried = false;
                    println!("caught up at {}", payload.head.0);
                }
                Ok(ServerFrame::SyncResetRequired { .. }) => {
                    *refreshed_for_4001 = false;
                    println!(
                        "History reset required: run `relay chats` and `relay history`; cursor reset to head."
                    );
                    *cursor = EventSeq(0);
                    state.event_cursor = Some(*cursor);
                    store.persist(state)?;
                    return Ok(ListenStep::ResetRequired);
                }
                Ok(ServerFrame::Error { payload, .. }) => {
                    if payload.code == ErrorCode::Unauthorized {
                        return Ok(ListenStep::Unauthorized);
                    }
                    if !payload.retryable {
                        return Err(Error::WsFrame {
                            code: payload.code,
                            retry_after_ms: payload.retry_after_ms,
                        });
                    }
                    return Ok(ListenStep::TransientDrop);
                }
                Ok(ServerFrame::MessageAccepted { .. } | ServerFrame::Unknown { .. }) | Ok(_) => {}
                Err(WsError::Unauthorized) => return Ok(ListenStep::Unauthorized),
                Err(WsError::SessionRevoked) => return Ok(ListenStep::SessionRevoked),
                Err(WsError::Closed(4003)) => return Err(Error::Ws(WsError::Closed(4003))),
                Err(_) => return Ok(ListenStep::TransientDrop),
            }
        }
    }
}

async fn sleep_reconnect(reconnector: &mut Reconnector, _now: Duration) -> Result<bool, Error> {
    if reconnector.attempt() >= MAX_RECONNECT_ATTEMPTS {
        return Err(Error::ReconnectExhausted);
    }
    let delay = reconnector.next_delay(random_jitter_ms);
    tokio::select! {
        biased;
        sig = tokio::signal::ctrl_c() => {
            let _ = sig;
            Ok(false)
        }
        _ = tokio::time::sleep(delay) => Ok(true),
    }
}

async fn ensure_fresh_session(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    if needs_refresh(session, OffsetDateTime::now_utc())? {
        refresh(api, store, state).await?;
    }
    Ok(())
}

fn access_token(state: &State) -> Result<String, Error> {
    state
        .session
        .as_ref()
        .map(|s| s.access_token.clone())
        .ok_or(Error::SessionRequired)
}

fn random_jitter_ms(max_ms: u64) -> u64 {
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

fn format_event_line(event: &Event) -> String {
    let seq = match event.sequence_number.into_opt() {
        Some(seq) => seq.0.to_string(),
        None => "-".into(),
    };
    format!(
        "event\t{}\t{}\t{}\t#{seq}",
        event.event_seq.0,
        event_type_label(event.event_type),
        event.conversation_id,
    )
}

fn event_type_label(event_type: EventType) -> &'static str {
    match event_type {
        EventType::MessageNew => "message.new",
        EventType::MessageDelivered => "message.delivered",
        EventType::MessageRead => "message.read",
        EventType::ConversationCreated => "conversation.created",
        EventType::MessageParked => "message.parked",
        EventType::MessageRestored => "message.restored",
        _ => "unknown",
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use relay_domain::MessageId;

    #[test]
    fn formats_event_lines_with_some_and_none_sequence() {
        let conv = "019b0000-0000-7000-8000-000000000100"
            .parse::<ConversationId>()
            .unwrap();
        let msg = "019b0000-0000-7000-8000-000000000200"
            .parse::<MessageId>()
            .unwrap();
        let event = Event {
            event_seq: EventSeq(7),
            event_type: EventType::MessageNew,
            conversation_id: conv,
            message_id: msg,
            sequence_number: SequenceNumber(42),
        };
        assert_eq!(
            format_event_line(&event),
            format!("event\t7\tmessage.new\t{conv}\t#42")
        );
        assert_eq!(OptSequence::into_opt(None::<SequenceNumber>), None);
        assert_eq!(
            OptSequence::into_opt(Some(SequenceNumber(5))),
            Some(SequenceNumber(5))
        );
    }

    #[test]
    fn random_jitter_stays_within_bounds() {
        assert_eq!(random_jitter_ms(0), 0);
        for _ in 0..32 {
            assert!(random_jitter_ms(500) <= 500);
        }
    }
}
