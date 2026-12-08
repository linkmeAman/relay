#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Command {
    Help,
    Server(String),
    Register(String, String),
    Verify(String),
    Login(String),
    Whoami,
    Devices,
    RevokeDevice(relay_domain::DeviceId),
    Lookup(String),
    Logout,
    Refresh,
    ForgotPassword(String),
    ResetPassword(String),
    Open(String),
    Chats(Option<String>),
    History(
        relay_domain::ConversationId,
        Option<relay_domain::SequenceNumber>,
    ),
}

const INVALID: &str = "invalid command; run relay help";
const REGISTER_USAGE: &str = "usage: relay register <handle> <email>  (password on stdin)";
const LOGIN_USAGE: &str = "usage: relay login <handle>  (password on stdin)";

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, &'static str> {
    let args: Vec<String> = args.into_iter().collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let invalid = INVALID;
    Ok(match args.as_slice() {
        [] | ["help"] => Command::Help,
        ["server", url] => Command::Server((*url).into()),
        ["register", handle, email] => Command::Register((*handle).into(), (*email).into()),
        ["register", ..] => return Err(REGISTER_USAGE),
        ["verify", token] => Command::Verify((*token).into()),
        ["login", handle] => Command::Login((*handle).into()),
        ["login", ..] => return Err(LOGIN_USAGE),
        ["whoami"] => Command::Whoami,
        ["devices"] => Command::Devices,
        ["revoke-device", id] => Command::RevokeDevice(id.parse().map_err(|_| invalid)?),
        ["lookup", handle] => Command::Lookup((*handle).into()),
        ["logout"] => Command::Logout,
        ["refresh"] => Command::Refresh,
        ["forgot-password", email] => Command::ForgotPassword((*email).into()),
        ["reset-password", token] => Command::ResetPassword((*token).into()),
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
            command(&["verify", "test-token"]).unwrap(),
            Command::Verify("test-token".into())
        );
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
            command(&["reset-password", "test-token"]).unwrap(),
            Command::ResetPassword("test-token".into())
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
            command(&["history", chat, "5"]).unwrap(),
            Command::History(chat.parse().unwrap(), Some(sequence))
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
            (vec!["verify"], INVALID),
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
        ] {
            let message = command(&args).unwrap_err();
            assert_eq!(message, error);
            assert!(!message.contains("secret"));
        }
    }
}
