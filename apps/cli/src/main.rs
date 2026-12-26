mod args;
mod commands;
mod listen;
mod live;
mod session;
mod snapshot;
mod terminal;
/// Fake HTTP/WebSocket server shared by the unit tests of `live` and `listen`.
#[cfg(test)]
#[path = "../tests/support/ws.rs"]
mod ws_support;

use std::{io, process::ExitCode};

use args::{Command, SendBody};
use relay_network::ws::WsError;
use relay_protocol::ErrorCode;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{0}")]
    Usage(&'static str),
    #[error(transparent)]
    Network(#[from] relay_network::Error),
    #[error(transparent)]
    Ws(#[from] WsError),
    #[error("server error")]
    WsFrame {
        code: ErrorCode,
        retry_after_ms: Option<u64>,
    },
    #[error("forbidden: Not sent.")]
    SendForbidden,
    #[error("timed out waiting for server confirmation; try again")]
    SendTimeout,
    #[error("read confirmation unavailable; the server may need an upgrade")]
    ReadUnavailable,
    #[error(
        "the server asked for a history reset, so the read could not be confirmed; run relay listen to recover, then run relay read again (the saved cursor is unchanged)"
    )]
    ReadNeedsListen,
    #[error(
        "that sequence is after the last message of the chat; run relay history <chat-id> to see the last one"
    )]
    ReadPastEnd,
    #[error("could not reconnect after 5 attempts; try again later")]
    ReconnectExhausted,
    #[error("server repeatedly requested a history reset; run relay chats and relay history")]
    ResetLoop,
    #[error(
        "the server asked for a history reset without an event head; upgrade the server, then run relay listen again (the saved cursor is unchanged)"
    )]
    ResetNeedsServerUpgrade,
    #[error(
        "can't connect: the server rejected the refreshed session 3 times in a row; the saved session is kept. Run relay listen again to retry, or relay login if it keeps failing"
    )]
    ConnectionFailed,
    #[error("another relay command replaced or removed the saved session; run relay listen again")]
    SessionChanged,
    #[error(
        "relay listen (or another relay send) is connected with this config directory, and the server allows one connection per device; nothing was sent; send from a second device profile: set RELAY_CONFIG_DIR to another directory and log in there"
    )]
    ListenerRunning,
    #[error(
        "another relay listen or send is connected with this config directory, and the server allows one connection per device; stop it first, or listen from a second device profile (another RELAY_CONFIG_DIR)"
    )]
    ConnectionInUse,
    #[error("could not read message from stdin")]
    BodyInput,
    #[error(
        "could not read or save the private session file; check the config directory and permissions"
    )]
    Storage,
    #[error("no saved session; run relay login <handle>")]
    SessionRequired,
    #[error("could not read a password line from stdin")]
    Password,
    #[error("terminal password input cannot contain Ctrl-Z")]
    PasswordCtrlZ,
    #[error("could not restore terminal settings")]
    TerminalRestore,
    #[error("interrupted by signal {0}")]
    Signal(u8),
    /// `relay verify` had a correct code but lost the handle; only there is a code left
    /// to use again (ADR-050, ADR-051).
    #[error(
        "handle_taken: Choose another handle; the code remains usable until it expires. Retry relay verify with --handle <replacement> and enter the password again."
    )]
    VerifyHandleTaken,
    #[error("the server returned an invalid access expiry; log in again")]
    Expiry,
    #[error("could not start the client runtime")]
    Runtime,
}

/// Exit status when a newer connection of this device replaced this one (close `4012`,
/// ADR-040), so scripts can tell it from other failures and reconnect deliberately.
const EXIT_REPLACED: u8 = 3;

/// Exit status when `listen` stopped after three rejected connection attempts that used
/// a refreshed token (ADR-042); the saved session is kept, so running it again retries.
const EXIT_CONNECTION_FAILED: u8 = 4;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            match &error {
                Error::Network(relay_network::Error::Api(api)) => {
                    eprintln!("{}: {}", api.code.as_str(), friendly_error(api.code));
                }
                Error::Ws(ws) => {
                    eprintln!("{}", friendly_ws_error(*ws));
                }
                Error::WsFrame {
                    code,
                    retry_after_ms,
                } => {
                    eprintln!("{}", friendly_ws_frame_error(*code, *retry_after_ms));
                }
                Error::Signal(_) => {}
                _ => {
                    eprintln!("{error}");
                }
            }
            exit_code(&error)
        }
    }
}

fn exit_code(error: &Error) -> ExitCode {
    match error {
        Error::Ws(WsError::Replaced) => ExitCode::from(EXIT_REPLACED),
        Error::ConnectionFailed => ExitCode::from(EXIT_CONNECTION_FAILED),
        Error::Signal(sig) => ExitCode::from(128u8.saturating_add(*sig)),
        _ => ExitCode::FAILURE,
    }
}

fn run() -> Result<(), Error> {
    let command = args::parse(std::env::args().skip(1)).map_err(Error::Usage)?;
    if command == Command::Help {
        println!("{}", commands::HELP);
        return Ok(());
    }
    // File I/O stays on this CLI thread, outside Tokio's worker threads; build the
    // runtime first so terminal password reads can install signal handlers.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Runtime)?;
    let (stdin_input, signal_watch) = match &command {
        Command::Register(..)
        | Command::Login(..)
        | Command::ResetPassword { .. }
        | Command::Verify { .. } => match runtime.block_on(terminal::read_password())? {
            (terminal::PasswordRead::Line(line), watch) => (Some(line), watch),
            (terminal::PasswordRead::Signal(sig), _) => return Err(Error::Signal(sig)),
        },
        Command::Send(_, SendBody::Stdin) => {
            let line = match read_stdin_line() {
                Ok(line) => line,
                Err(StdinError::Eof) => return Err(Error::Usage(args::EMPTY_BODY_USAGE)),
                Err(StdinError::Io) => return Err(Error::BodyInput),
            };
            if line.trim().is_empty() {
                return Err(Error::Usage(args::EMPTY_BODY_USAGE));
            }
            if line.len() > relay_network::ws::MAX_BODY_BYTES {
                return Err(Error::Ws(WsError::FrameTooLarge));
            }
            (Some(line), None)
        }
        Command::Send(_, SendBody::Text(text)) => {
            if text.len() > relay_network::ws::MAX_BODY_BYTES {
                return Err(Error::Ws(WsError::FrameTooLarge));
            }
            (None, None)
        }
        _ => (None, None),
    };
    let verifying = matches!(command, Command::Verify { .. });
    let result = match signal_watch {
        #[cfg(unix)]
        Some(mut watch) => runtime.block_on(async {
            tokio::select! {
                biased;
                sig = watch.wait() => Err(Error::Signal(sig)),
                res = async {
                    let store = session::Store::from_env()?;
                    let mut state = store.load()?;
                    commands::execute(command, stdin_input, &store, &mut state).await
                } => res,
            }
        }),
        _ => {
            let store = session::Store::from_env()?;
            let mut state = store.load()?;
            runtime.block_on(commands::execute(command, stdin_input, &store, &mut state))
        }
    };
    result.map_err(|error| match error {
        Error::Network(relay_network::Error::Api(api))
            if verifying && api.code == relay_protocol::http::HttpErrorCode::HandleTaken =>
        {
            Error::VerifyHandleTaken
        }
        other => other,
    })
}

enum StdinError {
    Eof,
    Io,
}

fn read_stdin_line() -> Result<String, StdinError> {
    let mut line = String::new();
    if io::stdin()
        .read_line(&mut line)
        .map_err(|_| StdinError::Io)?
        == 0
    {
        return Err(StdinError::Eof);
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    Ok(line)
}

fn friendly_ws_error(error: WsError) -> &'static str {
    match error {
        WsError::Unauthorized => "unauthorized: Your session is no longer valid; log in again.",
        WsError::SessionRevoked => "session_revoked: Your session was revoked; log in again.",
        WsError::FrameTooLarge => "invalid_frame: Message is empty or too long.",
        WsError::UnsupportedVersion => {
            "unsupported_version: Client protocol version is unsupported; update relay."
        }
        WsError::Replaced => {
            "replaced: This device connected elsewhere; the saved session is kept. Run the command again to reconnect."
        }
        WsError::InvalidUrl => "invalid_url: Invalid server URL; check relay server.",
        _ => "disconnected: WebSocket connection lost; try again.",
    }
}

fn friendly_ws_frame_error(code: ErrorCode, retry_after_ms: Option<u64>) -> String {
    match code {
        ErrorCode::Forbidden => "forbidden: You are not in that chat.".into(),
        ErrorCode::InvalidFrame => "invalid_frame: Message is empty or too long.".into(),
        ErrorCode::IdempotencyConflict => {
            "idempotency_conflict: A different message already used that client ID.".into()
        }
        ErrorCode::RateLimited => match retry_after_ms {
            Some(ms) => format!("rate_limited: Rate limited; retry after {ms} ms."),
            None => "rate_limited: Rate limited; try again shortly.".into(),
        },
        ErrorCode::Internal => "internal: Server error; try again.".into(),
        ErrorCode::Unavailable => "unavailable: Server error; try again.".into(),
        ErrorCode::Unauthorized => {
            "unauthorized: Your session is no longer valid; log in again.".into()
        }
        ErrorCode::UnsupportedVersion => {
            "unsupported_version: Client protocol version is unsupported; update relay.".into()
        }
        _ => "error: The server rejected the request; try again.".into(),
    }
}

fn friendly_error(code: relay_protocol::http::HttpErrorCode) -> &'static str {
    use relay_protocol::http::HttpErrorCode::*;
    match code {
        InvalidRequest => "Check the supplied fields and try again.",
        InvalidCode => {
            "The code is wrong or expired. For verification, run relay resend --email <email>; for a password reset, request a new code with relay forgot-password <email>."
        }
        InvalidToken => "The verification or reset link is invalid or expired.",
        InvalidCredentials => "Check your handle and password.",
        Unauthorized | TokenReused => "Your session is no longer valid; log in again.",
        EmailNotVerified => "Verify your email before logging in.",
        NotFound => "The requested user, device or chat was not found.",
        HandleTaken => "Choose another handle.",
        DeviceLimit => {
            "Remove a device from another signed-in phone, or run relay forgot-password <email>, then relay reset-password --email <email> <code> to sign out every device and free the slots."
        }
        _ => "The server could not complete the request; try again later.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_and_device_limit_errors_explain_recovery() {
        use relay_protocol::http::HttpErrorCode;
        let code = friendly_error(HttpErrorCode::InvalidCode);
        assert!(code.contains("wrong or expired"));
        assert!(code.contains("relay resend --email <email>"));
        assert!(code.contains("relay forgot-password <email>"));
        assert_eq!(
            args::parse(["forgot-password", "<email>"].map(str::to_owned)),
            Ok(Command::ForgotPassword("<email>".into()))
        );
        assert_eq!(
            args::parse(["resend", "--email", "<email>"].map(str::to_owned)),
            Ok(Command::Resend("<email>".into()))
        );
        let limit = friendly_error(HttpErrorCode::DeviceLimit);
        assert!(limit.contains("another signed-in phone"));
        assert!(limit.contains("relay reset-password --email <email>"));
        assert!(limit.contains("relay forgot-password <email>"));
        assert!(limit.find("forgot-password") < limit.find("reset-password"));
        assert_eq!(
            args::parse(["reset-password", "--email", "<email>", "<code>"].map(str::to_owned)),
            Ok(Command::ResetPassword {
                email: "<email>".into(),
                code: "<code>".into(),
            })
        );
        assert!(limit.contains("sign out every device and free the slots"));
    }

    /// ADR-040: a replaced connection has its own message and exit status, never the
    /// sign-out text or the generic failure status.
    #[test]
    fn replaced_has_its_own_message_and_exit_status() {
        let message = friendly_ws_error(WsError::Replaced);
        assert!(message.starts_with("replaced: "));
        assert!(message.contains("session is kept"));
        assert!(!message.contains("log in again"));
        assert_eq!(
            exit_code(&Error::Ws(WsError::Replaced)),
            ExitCode::from(EXIT_REPLACED)
        );
        assert_eq!(
            exit_code(&Error::Ws(WsError::SessionRevoked)),
            ExitCode::FAILURE
        );
    }

    /// ADR-042: the auth-failure stop keeps the session, says how to retry and has
    /// its own exit status, distinct from replaced and from generic failures.
    #[test]
    fn connection_failed_has_its_own_message_and_exit_status() {
        let message = Error::ConnectionFailed.to_string();
        assert!(message.starts_with("can't connect: "), "{message}");
        assert!(message.contains("session is kept"), "{message}");
        assert!(message.contains("relay listen again"), "{message}");
        assert_eq!(
            exit_code(&Error::ConnectionFailed),
            ExitCode::from(EXIT_CONNECTION_FAILED)
        );
        assert_ne!(EXIT_CONNECTION_FAILED, EXIT_REPLACED);
    }

    #[test]
    fn maps_ws_error_codes_to_friendly_messages() {
        assert_eq!(
            friendly_ws_frame_error(ErrorCode::Forbidden, None),
            "forbidden: You are not in that chat."
        );
        assert_eq!(Error::SendForbidden.to_string(), "forbidden: Not sent.");
        assert_eq!(
            friendly_ws_frame_error(ErrorCode::InvalidFrame, None),
            "invalid_frame: Message is empty or too long."
        );
        assert!(
            friendly_ws_frame_error(ErrorCode::IdempotencyConflict, None)
                .contains("idempotency_conflict")
        );
        assert_eq!(
            friendly_ws_frame_error(ErrorCode::RateLimited, Some(1500)),
            "rate_limited: Rate limited; retry after 1500 ms."
        );
        assert!(friendly_ws_frame_error(ErrorCode::Internal, None).contains("try again"));
        assert!(friendly_ws_frame_error(ErrorCode::Unavailable, None).contains("try again"));
    }
}
