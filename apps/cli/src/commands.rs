use relay_domain::{ConversationId, UserId};
use relay_network::ApiClient;
use relay_protocol::http::*;
use time::OffsetDateTime;

use crate::{
    Error,
    args::{Command, EMPTY_BODY_USAGE, SendBody},
    listen, live,
    session::{SessionLock, State, Store, needs_refresh},
};

pub(crate) const HELP: &str = "Relay development account client
  relay server <url>             Set server (default http://127.0.0.1:8080)
  relay register <handle> <email> Read password from stdin
  relay verify --email <e> <code> [--handle <replacement>]  Read chosen password from stdin
  relay resend --email <e>       Send a new verification code
  relay me                      Show your handle and email
  relay login <handle>           Read password from stdin (the handle, not the email)
  relay whoami                  Show saved user, device and session IDs
  relay devices                 List active devices
  relay revoke-device <id>       Revoke a device
  relay lookup <handle>          Look up a user
  relay open <handle>            Open (or find) a 1:1 chat
  relay chats [cursor]           List your chats
  relay history <chat-id> [seq]  Show messages (older pages with seq)
  relay send <chat-id> <text..>  Send a message (or - for one stdin line)
  relay read <chat-id> <seq>    Mark messages read through seq
  relay listen [cursor]          Stream live events over WebSocket
  relay forgot-password <email>  Request a password reset email
  relay reset-password --email <e> <code>  Read the new password from stdin
  relay logout                  Sign this device out and clear the session
  relay refresh                 Rotate and save session tokens
  relay help                    Show this help

Login uses platform android and device name relay-cli (server accepts android|ios).
Passwords are read as one stdin line (without echo and with Ctrl-Z suspend disabled on an interactive terminal).
Dev-only credentials: RELAY_CONFIG_DIR/session.json, otherwise
$XDG_CONFIG_HOME/relay/session.json or $HOME/.config/relay/session.json.
The directory is 0700 and the file is 0600 on Unix. Session updates take a lock
(session.lock), so commands such as history can run while listen runs.
The server keeps one WebSocket per device, so send refuses to run while listen
(connection.lock) runs with the same config directory: send from a second device
profile instead (another RELAY_CONFIG_DIR, logged in there).
If another connection of this device replaces this one (close 4012), listen
prints replaced and exits with status 3, keeping the saved session; run it again.
After 3 authentication rejections after refreshing the session,
listen prints connection failed and exits with status 4, keeping the saved session;
run it again to retry.
Plain HTTP is for local development on a trusted LAN; use HTTPS when deployed.";

pub(crate) async fn execute(
    command: Command,
    stdin_input: Option<String>,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    match command {
        Command::Help => println!("{HELP}"),
        Command::Server(url) => {
            ApiClient::new(url.clone())?;
            let lock = store.lock().await?;
            *state = store.load()?;
            state.select_server(url);
            store.persist(&lock, state)?;
            println!("Server saved.");
        }
        Command::Register(handle, email) => {
            let api = ApiClient::new(state.server_url.clone())?;
            api.register(&RegisterRequest {
                handle,
                email,
                password: stdin_input.ok_or(Error::Password)?,
            })
            .await?;
            println!("Registration accepted. Check your verification email.");
        }
        Command::Verify {
            email,
            code,
            handle,
        } => {
            ApiClient::new(state.server_url.clone())?
                .verify_email(&VerifyEmailRequest {
                    email,
                    code,
                    new_password: stdin_input.ok_or(Error::Password)?,
                    handle,
                })
                .await?;
            println!("Email verified.");
        }
        Command::Resend(email) => {
            ApiClient::new(state.server_url.clone())?
                .resend_verification(&VerifyEmailResendRequest { email })
                .await?;
            println!("If that email needs a code, a new one is on its way.");
        }
        Command::Login(handle) => {
            let login_server = state.server_url.clone();
            let initial_session_id = state.session.as_ref().map(|s| s.session_id);
            let api = ApiClient::new(login_server.clone())?;
            let session = api
                .login(&LoginRequest {
                    handle,
                    password: stdin_input.ok_or(Error::Password)?,
                    device: DeviceInfo {
                        platform: "android".into(),
                        name: Some("relay-cli".into()),
                    },
                })
                .await?;
            let lock = store.lock().await?;
            let disk = store.load()?;
            if disk.server_url.trim_end_matches('/') != login_server.trim_end_matches('/')
                || disk.session.as_ref().map(|s| s.session_id) != initial_session_id
            {
                state.session = None;
                state.event_cursor = None;
                return Err(Error::SessionChanged);
            }
            *state = disk;
            if state.session.as_ref().map(|s| s.user_id) != Some(session.user_id) {
                state.event_cursor = None;
            }
            state.session = Some(session);
            store.persist(&lock, state)?;
            println!("Logged in.");
        }
        Command::ForgotPassword(email) => {
            ApiClient::new(state.server_url.clone())?
                .request_password_reset(&PasswordResetRequest { email })
                .await?;
            println!("If that email has an account, a reset email is on its way.");
        }
        Command::ResetPassword { email, code } => {
            ApiClient::new(state.server_url.clone())?
                .confirm_password_reset(&PasswordResetConfirm {
                    email,
                    code,
                    new_password: stdin_input.ok_or(Error::Password)?,
                })
                .await?;
            println!("Password changed. Log in again.");
        }
        authenticated => execute_authenticated(authenticated, stdin_input, store, state).await?,
    }
    Ok(())
}

pub(crate) fn render_message_sender_and_body(
    message: &MessageSummary,
    my_user_id: UserId,
) -> (&'static str, String) {
    let sender = if message.sender_id == my_user_id {
        "me"
    } else {
        "them"
    };
    let text = if message.parked {
        "[removed]".to_owned()
    } else {
        message
            .body
            .as_deref()
            .unwrap_or("[no content]")
            .escape_default()
            .to_string()
    };
    (sender, text)
}

/// Clears the saved session after this process's session ended (revoked, logged out, or
/// refresh rejected).
///
/// Holds the session lock and leaves a different session saved by another command (for
/// example a fresh `relay login`) untouched (`ADR-025`, `REL-015`, `CE-043`).
pub(crate) async fn clear_session(store: &Store, state: &mut State) -> Result<(), Error> {
    let lock = store.lock().await?;
    clear_matching_session(store, &lock, state)
}

fn clear_matching_session(
    store: &Store,
    lock: &SessionLock,
    state: &mut State,
) -> Result<(), Error> {
    match store.adopt_newer(lock, state) {
        Ok(_) => {
            state.session = None;
            state.event_cursor = None;
            store.persist(lock, state)
        }
        Err(Error::SessionChanged) => {
            state.session = None;
            state.event_cursor = None;
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn is_credential_rejection(error: &relay_network::Error) -> bool {
    matches!(
        error,
        relay_network::Error::Api(api)
            if matches!(
                api.code,
                HttpErrorCode::Unauthorized
                    | HttpErrorCode::TokenReused
                    | HttpErrorCode::InvalidToken
            )
    )
}

/// Rotates the session tokens over HTTP and saves them (`ADR-017`, `REL-015`).
pub(crate) async fn refresh(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    renew(api, store, state, Renewal::Always).await
}

/// When [`renew`] performs the HTTP rotation.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renewal<'a> {
    /// Rotate even if another command already saved a newer session (`relay refresh`).
    Always,
    /// Reuse a newer session another command saved if its access token is still fresh;
    /// rotate only when it is not (`listen` renewals).
    UnlessNewerOnDisk,
    /// Reuse a session whose access token already changed since the given token was used,
    /// even if it is close to expiry (`listen` recovery after in-band or external rotation).
    UnlessRotatedFrom(&'a str),
}

/// Whether [`renew_with_outcome`] rotated over HTTP or reused an already-rotated token.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RenewOutcome {
    Refreshed,
    ReusedExisting,
}

/// Rotates the session under the cross-process lock: re-reads the saved session first and
/// rotates whichever refresh token is newest, so two commands never present the same refresh
/// token twice (`ADR-017` family revocation) and the newest pair always survives on disk.
/// Confirmed credential rejections clear the saved session only if it is still the same one.
pub(crate) async fn renew(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    mode: Renewal<'_>,
) -> Result<(), Error> {
    renew_with_outcome(api, store, state, mode)
        .await
        .map(|_| ())
}

pub(crate) async fn renew_with_outcome(
    api: &ApiClient,
    store: &Store,
    state: &mut State,
    mode: Renewal<'_>,
) -> Result<RenewOutcome, Error> {
    let lock = store.lock().await?;
    let adopted = store.adopt_newer(&lock, state)?;
    let session = state.session.as_mut().ok_or(Error::SessionRequired)?;
    let reuse = match mode {
        Renewal::Always => false,
        Renewal::UnlessNewerOnDisk => {
            adopted && !needs_refresh(session, OffsetDateTime::now_utc())?
        }
        Renewal::UnlessRotatedFrom(used_access) => session.access_token != used_access,
    };
    if reuse {
        return Ok(RenewOutcome::ReusedExisting);
    }
    let response = match api
        .refresh(&RefreshRequest {
            refresh_token: session.refresh_token.clone(),
        })
        .await
    {
        Ok(response) => response,
        Err(error) => {
            if is_credential_rejection(&error) {
                clear_matching_session(store, &lock, state)?;
            }
            return Err(error.into());
        }
    };
    let session = state.session.as_mut().ok_or(Error::SessionRequired)?;
    session.access_token = response.access_token;
    session.refresh_token = response.refresh_token;
    session.access_expires_at = response.access_expires_at;
    // Save rotation before any subsequent call can fail or the process can exit.
    store.persist(&lock, state)?;
    Ok(RenewOutcome::Refreshed)
}

async fn execute_authenticated(
    command: Command,
    stdin_input: Option<String>,
    store: &Store,
    state: &mut State,
) -> Result<(), Error> {
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    // Claimed before any request, so a refused command opens no socket (see
    // `Store::try_lock_connection`); held until the command returns.
    let _connection = match command {
        Command::Send(..) | Command::Read(..) => {
            Some(store.try_lock_connection()?.ok_or(Error::ListenerRunning)?)
        }
        Command::Listen(_) => Some(store.try_lock_connection()?.ok_or(Error::ConnectionInUse)?),
        _ => None,
    };
    let api = ApiClient::new(state.server_url.clone())?;
    // `listen` creates its persistent `Shutdown` listener before `ensure_fresh_listen_session`,
    // so skipping the preflight refresh keeps the very first startup refresh Ctrl-C safe.
    if command == Command::Refresh
        || (!matches!(command, Command::Listen(_) | Command::Read(..))
            && needs_refresh(session, OffsetDateTime::now_utc())?)
    {
        refresh(&api, store, state).await?;
    }
    let session = state.session.as_ref().ok_or(Error::SessionRequired)?;
    match command {
        Command::Whoami => println!(
            "user {}\ndevice {}\nsession {}",
            session.user_id, session.device_id, session.session_id
        ),
        Command::Me => {
            let me = api.me(&session.access_token).await?;
            println!(
                "{}\t{}\t{}",
                me.user_id,
                me.handle.escape_default(),
                me.email.escape_default()
            );
        }
        Command::Devices => {
            for device in api.list_devices(&session.access_token).await?.devices {
                println!(
                    "{}\t{}\t{}\t{}",
                    device.id,
                    device.platform.escape_default(),
                    device.name.as_deref().unwrap_or("").escape_default(),
                    if device.current { "current" } else { "" }
                );
            }
        }
        Command::RevokeDevice(id) => {
            api.revoke_device(&session.access_token, id).await?;
            if id == session.device_id {
                clear_session(store, state).await?;
            }
            println!("Device revoked.");
        }
        Command::Lookup(handle) => {
            let user = api.lookup_user(&session.access_token, &handle).await?;
            println!("{}\t{}", user.user_id, user.handle.escape_default());
        }
        Command::Open(handle) => {
            let (conversation, created) = api.open_direct(&session.access_token, &handle).await?;
            println!(
                "{}\t{}\t{}",
                conversation.id,
                conversation.peer.handle.escape_default(),
                if created { "new" } else { "existing" }
            );
        }
        Command::Chats(cursor) => {
            let page = api
                .list_conversations(
                    &session.access_token,
                    &ConversationListQuery {
                        limit: Some(50),
                        cursor,
                    },
                )
                .await?;
            if page.conversations.is_empty() {
                println!("No chats yet. Start one with: relay open <handle>");
            }
            for conversation in &page.conversations {
                println!(
                    "{}\t{}\t{}\t{}",
                    conversation.id,
                    conversation.peer.handle.escape_default(),
                    conversation.last_sequence.0,
                    conversation.created_at
                );
            }
            if let Some(cursor) = page.next_cursor {
                println!("more: relay chats {cursor}");
            }
        }
        Command::History(id, before) => {
            let page = api
                .history(
                    &session.access_token,
                    id,
                    &HistoryQuery {
                        before,
                        limit: Some(50),
                    },
                )
                .await?;
            let summary = match conversation_summary(&api, &session.access_token, id).await {
                Ok(Some(summary)) => Some(summary),
                _ => {
                    eprintln!("receipt status unavailable");
                    None
                }
            };
            let mut messages = page.messages;
            messages.sort_by_key(|message| message.sequence_number);
            if messages.is_empty() {
                println!("No messages yet.");
            }
            for message in &messages {
                let (sender, text) = render_message_sender_and_body(message, session.user_id);
                println!(
                    "#{}\t{}\t{}\t{}\t{}",
                    message.sequence_number.0,
                    message.created_at,
                    sender,
                    text,
                    receipt_status(message, session.user_id, summary.as_ref())
                );
            }
            if let Some(next_before) = page.next_before {
                println!("more: relay history {id} {}", next_before.0);
            }
        }
        Command::Send(conversation_id, body_arg) => {
            let body = match body_arg {
                SendBody::Text(text) => text,
                SendBody::Stdin => stdin_input.ok_or(Error::BodyInput)?,
            };
            if body.trim().is_empty() {
                return Err(Error::Usage(EMPTY_BODY_USAGE));
            }
            live::send(&api, store, state, conversation_id, body).await?;
        }
        Command::Read(conversation_id, sequence) => {
            live::read(&api, store, state, conversation_id, sequence).await?;
        }
        Command::Listen(cursor) => {
            listen::listen(&api, store, state, cursor).await?;
        }
        Command::Logout => {
            match api
                .revoke_device(&session.access_token, session.device_id)
                .await
            {
                Ok(()) => {
                    clear_session(store, state).await?;
                    println!("Logged out.");
                }
                Err(relay_network::Error::Api(api))
                    if matches!(
                        api.code,
                        HttpErrorCode::Unauthorized | HttpErrorCode::NotFound
                    ) =>
                {
                    clear_session(store, state).await?;
                    println!("Logged out (the server had already ended this session).");
                }
                Err(error) => return Err(error.into()),
            }
        }
        Command::Refresh => println!("Session refreshed."),
        _ => return Err(Error::Usage("invalid command; run relay help")),
    }
    Ok(())
}

pub(crate) async fn conversation_summary(
    api: &ApiClient,
    token: &str,
    id: ConversationId,
) -> Result<Option<ConversationSummary>, relay_network::Error> {
    let mut cursor = None;
    let mut seen = std::collections::HashSet::new();
    loop {
        let page = api
            .list_conversations(
                token,
                &ConversationListQuery {
                    limit: Some(50),
                    cursor,
                },
            )
            .await?;
        if let Some(summary) = page.conversations.into_iter().find(|item| item.id == id) {
            return Ok(Some(summary));
        }
        match page.next_cursor {
            Some(next) if seen.insert(next.clone()) => cursor = Some(next),
            _ => return Ok(None),
        }
    }
}

fn receipt_status(
    message: &MessageSummary,
    user_id: UserId,
    summary: Option<&ConversationSummary>,
) -> &'static str {
    if message.sender_id != user_id {
        return "-";
    }
    let Some(summary) = summary else {
        return "-";
    };
    let sequence = message.sequence_number;
    if summary
        .peer_read_sequence
        .is_some_and(|cursor| cursor.0 > 0 && sequence <= cursor)
    {
        "read"
    } else if summary
        .peer_delivered_sequence
        .is_some_and(|cursor| cursor.0 > 0 && sequence <= cursor)
    {
        "delivered"
    } else {
        "sent"
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod receipt_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn status_uses_peer_cursors_only_for_outgoing_messages() {
        let me: UserId = "019b0000-0000-7000-8000-000000000010".parse().unwrap();
        let mut summary: ConversationSummary = serde_json::from_value(json!({
            "id": "019b0000-0000-7000-8000-000000000100", "kind": "direct",
            "peer": {"user_id": "019b0000-0000-7000-8000-000000000021", "handle": "peer"},
            "last_sequence": 9, "last_read_sequence": 9, "peer_read_sequence": 2,
            "peer_delivered_sequence": 4, "created_at": "t"
        }))
        .unwrap();
        let mut message: MessageSummary = serde_json::from_value(json!({
            "id": "019b0000-0000-7000-8000-000000000201", "sequence_number": 1,
            "sender_id": me, "sender_device_id": "019b0000-0000-7000-8000-000000000020",
            "client_message_id": "019b0000-0000-7000-8000-000000000202", "content_type": "text/plain", "body": "a",
            "parked": false, "created_at": "t"
        }))
        .unwrap();
        for (seq, status) in [
            (1, "read"),
            (2, "read"),
            (3, "delivered"),
            (4, "delivered"),
            (5, "sent"),
        ] {
            message.sequence_number = relay_domain::SequenceNumber(seq);
            assert_eq!(receipt_status(&message, me, Some(&summary)), status);
        }
        summary.peer_read_sequence = Some(relay_domain::SequenceNumber(5));
        assert_eq!(receipt_status(&message, me, Some(&summary)), "read");
        summary.peer_read_sequence = None;
        summary.peer_delivered_sequence = None;
        assert_eq!(receipt_status(&message, me, Some(&summary)), "sent");
        assert_eq!(receipt_status(&message, me, None), "-");
        message.sender_id = "019b0000-0000-7000-8000-000000000021".parse().unwrap();
        assert_eq!(receipt_status(&message, me, Some(&summary)), "-");
    }
}
