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
}

pub(crate) fn parse(args: impl IntoIterator<Item = String>) -> Result<Command, &'static str> {
    let args: Vec<String> = args.into_iter().collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let invalid = "invalid command; run relay help";
    Ok(match args.as_slice() {
        [] | ["help"] => Command::Help,
        ["server", url] => Command::Server((*url).into()),
        ["register", handle, email] => Command::Register((*handle).into(), (*email).into()),
        ["verify", token] => Command::Verify((*token).into()),
        ["login", handle] => Command::Login((*handle).into()),
        ["whoami"] => Command::Whoami,
        ["devices"] => Command::Devices,
        ["revoke-device", id] => Command::RevokeDevice(id.parse().map_err(|_| invalid)?),
        ["lookup", handle] => Command::Lookup((*handle).into()),
        ["logout"] => Command::Logout,
        ["refresh"] => Command::Refresh,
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
    }

    #[test]
    fn rejects_extra_missing_and_secret_arguments_without_echoing_them() {
        for args in [
            vec!["register", "alice"],
            vec!["register", "alice", "a@b.test", "secret-password"],
            vec!["login", "alice", "secret-password"],
            vec!["revoke-device", "invalid"],
            vec!["server"],
            vec!["verify"],
            vec!["devices", "extra"],
            vec!["secret-command"],
        ] {
            let error = command(&args).unwrap_err();
            assert_eq!(error, "invalid command; run relay help");
            assert!(!error.contains("secret"));
        }
    }
}
