#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SendBody {
    Text(String),
    Stdin,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    Server(String),
    Register(String, String),
    Verify {
        email: String,
        code: String,
        handle: Option<String>,
    },
    Resend(String),
    Login(String),
    Whoami,
    Devices,
    RevokeDevice(relay_domain::DeviceId),
    Lookup(String),
    Logout,
    Refresh,
    ForgotPassword(String),
    ResetPassword {
        email: String,
        code: String,
    },
    Me,
    Open(String),
    Chats(Option<String>),
    History(
        relay_domain::ConversationId,
        Option<relay_domain::SequenceNumber>,
    ),
    Send(relay_domain::ConversationId, SendBody),
    Read(relay_domain::ConversationId, relay_domain::SequenceNumber),
    Listen(Option<relay_domain::EventSeq>),
}

const INVALID: &str = "invalid command; run relay help";
const REGISTER_USAGE: &str = "usage: relay register <handle> <email>  (password on stdin)";
const LOGIN_USAGE: &str = "usage: relay login <handle>  (password on stdin)";
const VERIFY_USAGE: &str =
    "usage: relay verify --email <email> <code> [--handle <replacement>]  (password on stdin)";
const RESEND_USAGE: &str = "usage: relay resend --email <email>";
const RESET_USAGE: &str = "usage: relay reset-password --email <email> <code>  (password on stdin)";
pub(crate) const EMPTY_BODY_USAGE: &str = "message body cannot be empty";

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, &'static str> {
    let args: Vec<String> = args.into_iter().collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let invalid = INVALID;
    Ok(match args.as_slice() {
        [] | ["help"] => Command::Help,
        ["server", url] => Command::Server((*url).into()),
        ["register", handle, email] => Command::Register((*handle).into(), (*email).into()),
        ["register", ..] => return Err(REGISTER_USAGE),
        ["verify", "--email", email, code] => Command::Verify {
            email: (*email).into(),
            code: (*code).into(),
            handle: None,
        },
        ["verify", "--email", email, code, "--handle", handle] => Command::Verify {
            email: (*email).into(),
            code: (*code).into(),
            handle: Some((*handle).into()),
        },
        ["verify", ..] => return Err(VERIFY_USAGE),
        ["resend", "--email", email] => Command::Resend((*email).into()),
        ["resend", ..] => return Err(RESEND_USAGE),
        ["login", handle] => Command::Login((*handle).into()),
        ["login", ..] => return Err(LOGIN_USAGE),
        ["whoami"] => Command::Whoami,
        ["devices"] => Command::Devices,
        ["revoke-device", id] => Command::RevokeDevice(id.parse().map_err(|_| invalid)?),
        ["lookup", handle] => Command::Lookup((*handle).into()),
        ["logout"] => Command::Logout,
        ["refresh"] => Command::Refresh,
        ["forgot-password", email] => Command::ForgotPassword((*email).into()),
        ["reset-password", "--email", email, code] => Command::ResetPassword {
            email: (*email).into(),
            code: (*code).into(),
        },
        ["reset-password", ..] => return Err(RESET_USAGE),
        ["me"] => Command::Me,
        ["open", handle] => Command::Open((*handle).into()),
        ["open", ..] => return Err(invalid),
        ["chats"] => Command::Chats(None),
        ["chats", cursor] => Command::Chats(Some((*cursor).into())),
        ["chats", ..] => return Err(invalid),
        ["history", id] => Command::History(id.parse().map_err(|_| invalid)?, None),
        ["history", id, before] => {
            let before: u64 = before.parse().map_err(|_| invalid)?;
            if before == 0 {
                return Err(invalid);
            }
            Command::History(
                id.parse().map_err(|_| invalid)?,
                Some(relay_domain::SequenceNumber(before)),
            )
        }
        ["history", ..] => return Err(invalid),
        ["read", id, seq] => {
            let seq: u64 = seq.parse().map_err(|_| invalid)?;
            if seq == 0 {
                return Err(invalid);
            }
            Command::Read(
                id.parse().map_err(|_| invalid)?,
                relay_domain::SequenceNumber(seq),
            )
        }
        ["read", ..] => return Err(invalid),
        ["send", id, "-"] => Command::Send(id.parse().map_err(|_| invalid)?, SendBody::Stdin),
        ["send", id, rest @ ..] if !rest.is_empty() => {
            let conv_id = id.parse().map_err(|_| invalid)?;
            let body = rest.join(" ");
            if body.trim().is_empty() {
                return Err(EMPTY_BODY_USAGE);
            }
            Command::Send(conv_id, SendBody::Text(body))
        }
        ["send", ..] => return Err(invalid),
        ["listen"] => Command::Listen(None),
        ["listen", cursor] => {
            let cursor: u64 = cursor.parse().map_err(|_| invalid)?;
            Command::Listen(Some(relay_domain::EventSeq(cursor)))
        }
        ["listen", ..] => return Err(invalid),
        _ => return Err(invalid),
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn command(args: &[&str]) -> Result<Command, &'static str> {
        parse(args.iter().map(|s| (*s).to_owned()))
    }

    #[test]
    fn parses_all_commands() {
        assert_eq!(command(&[]).unwrap(), Command::Help);
        assert_eq!(command(&["help"]).unwrap(), Command::Help);
        assert_eq!(
            command(&["server", "http://localhost:8080"]).unwrap(),
            Command::Server("http://localhost:8080".into())
        );
        assert_eq!(
            command(&["register", "alice", "alice@example.test"]).unwrap(),
            Command::Register("alice".into(), "alice@example.test".into())
        );
        assert_eq!(
            command(&["verify", "--email", "alice@example.test", "483920"]).unwrap(),
            Command::Verify {
                email: "alice@example.test".into(),
                code: "483920".into(),
                handle: None,
            }
        );
        assert_eq!(
            command(&["resend", "--email", "alice@example.test"]).unwrap(),
            Command::Resend("alice@example.test".into())
        );
        assert_eq!(command(&["me"]).unwrap(), Command::Me);
        assert_eq!(
            command(&["login", "alice"]).unwrap(),
            Command::Login("alice".into())
        );
        assert_eq!(command(&["whoami"]).unwrap(), Command::Whoami);
        assert_eq!(command(&["devices"]).unwrap(), Command::Devices);
        let id = "00000000-0000-0000-0000-000000000001";
        assert_eq!(
            command(&["revoke-device", id]).unwrap(),
            Command::RevokeDevice(id.parse().unwrap())
        );
        assert_eq!(
            command(&["lookup", "alice"]).unwrap(),
            Command::Lookup("alice".into())
        );
        assert_eq!(command(&["logout"]).unwrap(), Command::Logout);
        assert_eq!(command(&["refresh"]).unwrap(), Command::Refresh);
        assert_eq!(
            command(&["forgot-password", "alice@example.test"]).unwrap(),
            Command::ForgotPassword("alice@example.test".into())
        );
        assert_eq!(
            command(&["reset-password", "--email", "alice@example.test", "720145"]).unwrap(),
            Command::ResetPassword {
                email: "alice@example.test".into(),
                code: "720145".into(),
            }
        );
        assert_eq!(
            command(&["open", "alice"]).unwrap(),
            Command::Open("alice".into())
        );
        assert_eq!(command(&["chats"]).unwrap(), Command::Chats(None));
        assert_eq!(
            command(&["chats", "cursor-1"]).unwrap(),
            Command::Chats(Some("cursor-1".into()))
        );
        let chat = "00000000-0000-0000-0000-000000000002";
        assert_eq!(
            command(&["history", chat]).unwrap(),
            Command::History(chat.parse().unwrap(), None)
        );
        let sequence = relay_domain::SequenceNumber(5);
        assert_eq!(
            command(&["read", chat, "5"]).unwrap(),
            Command::Read(chat.parse().unwrap(), sequence)
        );
        assert_eq!(
            command(&["history", chat, "5"]).unwrap(),
            Command::History(chat.parse().unwrap(), Some(sequence))
        );
        assert_eq!(
            command(&["send", chat, "hello", "world"]).unwrap(),
            Command::Send(chat.parse().unwrap(), SendBody::Text("hello world".into()))
        );
        assert_eq!(
            command(&["send", chat, "-"]).unwrap(),
            Command::Send(chat.parse().unwrap(), SendBody::Stdin)
        );
        assert_eq!(
            command(&["send", chat, "-", "more"]).unwrap(),
            Command::Send(chat.parse().unwrap(), SendBody::Text("- more".into()))
        );
        assert_eq!(command(&["listen"]).unwrap(), Command::Listen(None));
        assert_eq!(
            command(&["listen", "0"]).unwrap(),
            Command::Listen(Some(relay_domain::EventSeq(0)))
        );
        assert_eq!(
            command(&["listen", "42"]).unwrap(),
            Command::Listen(Some(relay_domain::EventSeq(42)))
        );
    }

    #[test]
    fn rejects_extra_missing_and_secret_arguments_without_echoing_them() {
        for (args, error) in [
            (vec!["register", "alice"], REGISTER_USAGE),
            (
                vec!["register", "alice", "a@b.test", "secret-password"],
                REGISTER_USAGE,
            ),
            (vec!["login", "alice", "secret-password"], LOGIN_USAGE),
            (vec!["login"], LOGIN_USAGE),
            (vec!["revoke-device", "invalid"], INVALID),
            (vec!["server"], INVALID),
            (vec!["verify"], VERIFY_USAGE),
            (vec!["verify", "--email", "a@b.test"], VERIFY_USAGE),
            (vec!["resend"], RESEND_USAGE),
            (vec!["reset-password"], RESET_USAGE),
            (vec!["me", "extra"], INVALID),
            (vec!["devices", "extra"], INVALID),
            (vec!["secret-command"], INVALID),
            (vec!["open"], INVALID),
            (vec!["open", "alice", "alice@example.test"], INVALID),
            (vec!["chats", "cursor-1", "extra"], INVALID),
            (vec!["history", "not-a-uuid"], INVALID),
            (
                vec!["history", "00000000-0000-0000-0000-000000000002", "abc"],
                INVALID,
            ),
            (
                vec!["history", "00000000-0000-0000-0000-000000000002", "0"],
                INVALID,
            ),
            (vec!["read"], INVALID),
            (vec!["read", "bad", "1"], INVALID),
            (
                vec!["read", "00000000-0000-0000-0000-000000000002"],
                INVALID,
            ),
            (
                vec!["read", "00000000-0000-0000-0000-000000000002", "0"],
                INVALID,
            ),
            (
                vec!["read", "00000000-0000-0000-0000-000000000002", "abc"],
                INVALID,
            ),
            (
                vec!["read", "00000000-0000-0000-0000-000000000002", "1", "extra"],
                INVALID,
            ),
            (vec!["send"], INVALID),
            (
                vec!["send", "00000000-0000-0000-0000-000000000002"],
                INVALID,
            ),
            (vec!["send", "not-a-uuid", "hello"], INVALID),
            (
                vec!["send", "00000000-0000-0000-0000-000000000002", ""],
                EMPTY_BODY_USAGE,
            ),
            (
                vec!["send", "00000000-0000-0000-0000-000000000002", "   ", "\t"],
                EMPTY_BODY_USAGE,
            ),
            (vec!["listen", "abc"], INVALID),
            (vec!["listen", "-1"], INVALID),
            (vec!["listen", "1", "extra"], INVALID),
        ] {
            let message = command(&args).unwrap_err();
            assert_eq!(message, error);
            assert!(!message.contains("secret"));
        }
    }
}
