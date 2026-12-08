mod args;
mod commands;
mod session;

use std::{
    io::{self, Write},
    process::ExitCode,
};

use args::Command;

#[derive(Debug, thiserror::Error)]
pub(crate) enum Error {
    #[error("{0}")]
    Usage(&'static str),
    #[error(transparent)]
    Network(#[from] relay_network::Error),
    #[error(
        "could not read or save the private session file; check the config directory and permissions"
    )]
    Storage,
    #[error("no saved session; run relay login <handle>")]
    SessionRequired,
    #[error("could not read a password line from stdin")]
    Password,
    #[error("the server returned an invalid access expiry; log in again")]
    Expiry,
    #[error("could not start the client runtime")]
    Runtime,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            if let Error::Network(relay_network::Error::Api(api)) = &error {
                eprintln!("{}: {}", api.code.as_str(), friendly_error(api.code));
            } else {
                eprintln!("{error}");
            }
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Error> {
    let command = args::parse(std::env::args().skip(1)).map_err(Error::Usage)?;
    if command == Command::Help {
        println!("{}", commands::HELP);
        return Ok(());
    }
    let password = if matches!(
        command,
        Command::Register(..) | Command::Login(..) | Command::ResetPassword(..)
    ) {
        eprint!("Password (stdin): ");
        io::stderr().flush().map_err(|_| Error::Password)?;
        let mut password = String::new();
        if io::stdin()
            .read_line(&mut password)
            .map_err(|_| Error::Password)?
            == 0
        {
            return Err(Error::Password);
        }
        if password.ends_with('\n') {
            password.pop();
            if password.ends_with('\r') {
                password.pop();
            }
        }
        Some(password)
    } else {
        None
    };
    let store = session::Store::from_env()?;
    let mut state = store.load()?;
    // File I/O stays on this CLI thread, outside Tokio's worker threads.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| Error::Runtime)?;
    runtime.block_on(commands::execute(command, password, &store, &mut state))
}

fn friendly_error(code: relay_protocol::http::HttpErrorCode) -> &'static str {
    use relay_protocol::http::HttpErrorCode::*;
    match code {
        InvalidRequest => "Check the supplied fields and try again.",
        InvalidToken => "The verification or reset link is invalid or expired.",
        InvalidCredentials => "Check your handle and password.",
        Unauthorized | TokenReused => "Your session is no longer valid; log in again.",
        EmailNotVerified => "Verify your email before logging in.",
        NotFound => "The requested user, device or chat was not found.",
        HandleTaken => "Choose another handle.",
        DeviceLimit => "Revoke an existing device before logging in.",
        _ => "The server could not complete the request; try again later.",
    }
}
