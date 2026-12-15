use std::time::Duration;

use relay_domain::{ClientMessageId, ConversationId, IdGenerator, UuidV7Generator};
use relay_network::{
    ApiClient,
    ws::{MAX_BODY_BYTES, ServerFrame, WsClient, WsError},
};
use relay_protocol::{ErrorCode, ErrorFrame, MessageAccepted, MessageSend, http::HttpErrorCode};
use time::OffsetDateTime;
use tokio::time::Instant;

use crate::{
    Error,
    args::EMPTY_BODY_USAGE,
    commands::{Renewal, clear_session, refresh, renew},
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
                confirm_revocation(api, store, state).await?;
                return Err(Error::ConnectionReplaced);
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
                confirm_revocation(api, store, state).await?;
                return Err(Error::ConnectionReplaced);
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

/// Decides what a `4002` close means before touching the saved credentials (`SEC-011`).
///
/// The server also closes a socket with `4002` when a newer socket of the same device
/// replaces it (for example `relay send` while `relay listen` runs on the same login), so
/// the close alone does not prove revocation. An authenticated, non-rotating `GET /v1/me`
/// (`ADR-031`) settles it:
/// - credentials rejected: the session really ended, so it is cleared and
///   `SessionRevoked` is returned;
/// - success: the session is valid and was kept; `Ok(())` means "replaced";
/// - any other failure: the session is kept and `RevocationUnconfirmed` is returned.
pub(crate) async fn confirm_revocation(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    // An expired access token would be rejected even for a live session, so renew first.
    let checked = match ensure_fresh_session(api, store, state).await {
        Ok(()) => api
            .me(&access_token(state)?)
            .await
            .map(drop)
            .map_err(Error::from),
        Err(error) => Err(error),
    };
    match checked {
        Ok(()) => Ok(()),
        Err(Error::Network(relay_network::Error::Api(rejected)))
            if credentials_rejected(rejected) =>
        {
            clear_session(store, state).await?;
            Err(Error::Ws(WsError::SessionRevoked))
        }
        Err(Error::Network(_)) => Err(Error::RevocationUnconfirmed),
        Err(error) => Err(error),
    }
}

fn credentials_rejected(error: relay_network::ApiError) -> bool {
    error.status == 401
        || matches!(
            error.code,
            HttpErrorCode::Unauthorized | HttpErrorCode::InvalidToken | HttpErrorCode::TokenReused
        )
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
    use crate::ws_support::{ServerAction, WsMsg, sec_websocket_accept, start_server};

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
            }),
            event_cursor: None,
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
