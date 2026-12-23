use std::io::{self, IsTerminal, Write};

use crate::{Error, read_stdin_line};

pub(crate) enum PasswordRead {
    Line(String),
    Signal(u8),
}

#[cfg(unix)]
pub(crate) struct SignalWatch {
    sigint: tokio::signal::unix::Signal,
    sigterm: tokio::signal::unix::Signal,
}

#[cfg(not(unix))]
pub(crate) struct SignalWatch;

#[cfg(unix)]
impl SignalWatch {
    fn install() -> Result<Self, Error> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            sigint: signal(SignalKind::interrupt()).map_err(|_| Error::Password)?,
            sigterm: signal(SignalKind::terminate()).map_err(|_| Error::Password)?,
        })
    }

    pub(crate) async fn wait(&mut self) -> u8 {
        use tokio::signal::unix::SignalKind;
        let kind = tokio::select! {
            biased;
            _ = self.sigint.recv() => SignalKind::interrupt(),
            _ = self.sigterm.recv() => SignalKind::terminate(),
        };
        u8::try_from(kind.as_raw_value()).unwrap_or(1)
    }
}

pub(crate) async fn read_password() -> Result<(PasswordRead, Option<SignalWatch>), Error> {
    if !io::stdin().is_terminal() {
        eprint!("Password (stdin): ");
        io::stderr().flush().map_err(|_| Error::Password)?;
        return read_stdin_line()
            .map(|line| (PasswordRead::Line(line), None))
            .map_err(|_| Error::Password);
    }
    #[cfg(unix)]
    {
        unix::read_hidden_password().await
    }
    #[cfg(not(unix))]
    {
        // Fail closed rather than reading a password with echo enabled.
        Err(Error::Password)
    }
}

#[cfg(unix)]
mod unix {
    use std::{
        io::{self, Write},
        os::fd::AsFd,
    };

    use rustix::termios::{self, LocalModes, OptionalActions, SpecialCodeIndex, Termios};

    use super::{PasswordRead, SignalWatch};
    use crate::{Error, StdinError, read_stdin_line};

    // `_POSIX_VDISABLE` is 0xff on BSD/Apple/AIX and 0 on Linux/Solaris/illumos.
    const VDISABLE: u8 = if cfg!(any(
        target_vendor = "apple",
        target_os = "freebsd",
        target_os = "dragonfly",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "aix",
    )) {
        0xff
    } else {
        0
    };

    const SUSPEND_CODES: &[SpecialCodeIndex] = &[
        SpecialCodeIndex::VSUSP,
        #[cfg(any(
            target_vendor = "apple",
            target_os = "freebsd",
            target_os = "dragonfly",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "solaris",
            target_os = "illumos",
            target_os = "aix",
            target_os = "hurd",
            target_os = "nto",
        ))]
        SpecialCodeIndex::VDSUSP,
    ];

    struct EchoGuard<Fd: AsFd> {
        fd: Fd,
        original: Termios,
        restored: bool,
        flush_on_drop: bool,
        restore_error_reported: bool,
    }

    impl<Fd: AsFd> EchoGuard<Fd> {
        fn disable(fd: Fd) -> io::Result<Self> {
            let original = termios::tcgetattr(&fd)?;
            let mut hidden = original.clone();
            hidden.local_modes.remove(LocalModes::ECHO);
            for &idx in SUSPEND_CODES {
                hidden.special_codes[idx] = VDISABLE;
            }
            termios::tcsetattr(&fd, OptionalActions::Now, &hidden)?;
            let guard = Self {
                fd,
                original,
                restored: false,
                flush_on_drop: false,
                restore_error_reported: false,
            };
            let current = termios::tcgetattr(&guard.fd)?;
            if current.local_modes.contains(LocalModes::ECHO)
                || SUSPEND_CODES
                    .iter()
                    .any(|&idx| current.special_codes[idx] != VDISABLE)
            {
                return Err(io::Error::other(
                    "terminal echo or suspend remained enabled",
                ));
            }
            Ok(guard)
        }

        fn restore(&mut self, actions: OptionalActions) -> io::Result<()> {
            if !self.restored {
                if actions == OptionalActions::Flush {
                    self.flush_on_drop = true;
                }
                termios::tcsetattr(&self.fd, actions, &self.original)?;
                self.restored = true;
            }
            Ok(())
        }

        fn report_restore_error(&mut self, err: &io::Error, out: &mut dyn Write) {
            if !self.restore_error_reported {
                self.restore_error_reported = true;
                let _ = writeln!(out, "{}: {err}", Error::TerminalRestore);
            }
        }

        fn drop_restore(&mut self, err_out: &mut dyn Write) {
            let actions = if self.flush_on_drop {
                OptionalActions::Flush
            } else {
                OptionalActions::Now
            };
            if let Err(err) = self.restore(actions) {
                self.report_restore_error(&err, err_out);
            }
        }
    }

    impl<Fd: AsFd> Drop for EchoGuard<Fd> {
        fn drop(&mut self) {
            let mut stderr = io::stderr();
            self.drop_restore(&mut stderr);
        }
    }

    fn restore_and_newline<Fd: AsFd>(
        guard: &mut EchoGuard<Fd>,
        actions: OptionalActions,
    ) -> io::Result<()> {
        let res = guard.restore(actions);
        let _ = io::stderr().write_all(b"\n");
        let _ = io::stderr().flush();
        res
    }

    fn finish_error<Fd: AsFd>(guard: &mut EchoGuard<Fd>, err: Error) -> Error {
        if let Err(restore_err) = restore_and_newline(guard, OptionalActions::Now) {
            let mut stderr = io::stderr();
            guard.report_restore_error(&restore_err, &mut stderr);
        }
        err
    }

    pub(super) async fn read_hidden_password() -> Result<(PasswordRead, Option<SignalWatch>), Error>
    {
        // Install signal listeners before changing termios so SIGINT/SIGTERM
        // cannot leave ECHO or suspend characters disabled.
        let mut watch = SignalWatch::install()?;
        let stdin = io::stdin();
        let mut guard = EchoGuard::disable(&stdin).map_err(|_| Error::Password)?;

        eprint!("Password (stdin): ");
        if io::stderr().flush().is_err() {
            return Err(finish_error(&mut guard, Error::Password));
        }

        let (tx, rx) = tokio::sync::oneshot::channel();
        // Run blocking stdin read on a detached OS thread rather than `spawn_blocking`
        // so `Runtime::drop` never hangs waiting for input after a signal.
        if std::thread::Builder::new()
            .name("relay-stdin".into())
            .spawn(move || {
                let _ = tx.send(read_stdin_line());
            })
            .is_err()
        {
            return Err(finish_error(&mut guard, Error::Password));
        }

        let outcome = tokio::select! {
            biased;
            sig = watch.wait() => Err(sig),
            res = rx => Ok(res),
        };

        match outcome {
            Err(sig) => {
                if let Err(err) = restore_and_newline(&mut guard, OptionalActions::Flush) {
                    let mut stderr = io::stderr();
                    guard.report_restore_error(&err, &mut stderr);
                }
                Ok((PasswordRead::Signal(sig), Some(watch)))
            }
            Ok(Ok(Ok(line))) if line.contains('\x1a') => {
                Err(finish_error(&mut guard, Error::PasswordCtrlZ))
            }
            Ok(Ok(Ok(line))) => {
                if restore_and_newline(&mut guard, OptionalActions::Now).is_err() {
                    guard.restore_error_reported = true;
                    return Err(Error::TerminalRestore);
                }
                Ok((PasswordRead::Line(line), Some(watch)))
            }
            Ok(Ok(Err(StdinError::Eof | StdinError::Io)) | Err(_)) => {
                Err(finish_error(&mut guard, Error::Password))
            }
        }
    }

    #[cfg(test)]
    #[allow(clippy::unwrap_used)]
    mod tests {
        use std::{
            ffi::OsStr,
            fs::OpenOptions,
            io::{BufRead, BufReader, Write},
            os::unix::ffi::OsStrExt,
            path::Path,
        };

        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};

        use super::*;

        #[test]
        fn echo_guard_disables_only_echo_and_suspend_and_restores_on_restore_and_drop() {
            let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
            grantpt(&master).unwrap();
            unlockpt(&master).unwrap();
            let path = ptsname(&master, Vec::new()).unwrap();
            let slave = OpenOptions::new()
                .read(true)
                .write(true)
                .open(Path::new(OsStr::from_bytes(path.as_bytes())))
                .unwrap();

            let mut initial = termios::tcgetattr(&slave).unwrap();
            initial
                .local_modes
                .insert(LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG);
            initial.special_codes[SpecialCodeIndex::VSUSP] = 0x1a;
            #[cfg(any(
                target_vendor = "apple",
                target_os = "freebsd",
                target_os = "dragonfly",
                target_os = "openbsd",
                target_os = "netbsd",
                target_os = "solaris",
                target_os = "illumos",
                target_os = "aix",
                target_os = "hurd",
                target_os = "nto",
            ))]
            {
                initial.special_codes[SpecialCodeIndex::VDSUSP] = 0x19;
            }
            termios::tcsetattr(&slave, OptionalActions::Now, &initial).unwrap();

            let mut guard = EchoGuard::disable(&slave).unwrap();
            let during = termios::tcgetattr(&slave).unwrap();
            assert!(!during.local_modes.contains(LocalModes::ECHO));
            assert_eq!(during.local_modes | LocalModes::ECHO, initial.local_modes);
            assert!(during.local_modes.contains(LocalModes::ICANON));
            assert!(during.local_modes.contains(LocalModes::ISIG));
            for &idx in SUSPEND_CODES {
                assert_eq!(during.special_codes[idx], VDISABLE);
            }

            guard.restore(OptionalActions::Now).unwrap();
            let after = termios::tcgetattr(&slave).unwrap();
            assert_eq!(after.local_modes, initial.local_modes);
            for &idx in SUSPEND_CODES {
                assert_eq!(after.special_codes[idx], initial.special_codes[idx]);
            }

            {
                let _drop_guard = EchoGuard::disable(&slave).unwrap();
                let drop_during = termios::tcgetattr(&slave).unwrap();
                assert!(!drop_during.local_modes.contains(LocalModes::ECHO));
                for &idx in SUSPEND_CODES {
                    assert_eq!(drop_during.special_codes[idx], VDISABLE);
                }
            }
            let after_drop = termios::tcgetattr(&slave).unwrap();
            assert_eq!(after_drop.local_modes, initial.local_modes);
            for &idx in SUSPEND_CODES {
                assert_eq!(after_drop.special_codes[idx], initial.special_codes[idx]);
            }

            // Failed restore keeps `restored == false` so Drop retries once more,
            // reporting the error once without panicking even if stderr fails.
            let null = OpenOptions::new().read(true).open("/dev/null").unwrap();
            let mut failing = EchoGuard {
                fd: null,
                original: initial,
                restored: false,
                flush_on_drop: false,
                restore_error_reported: false,
            };
            assert!(failing.restore(OptionalActions::Now).is_err());
            assert!(!failing.restored);

            let mut err_buf = Vec::new();
            failing.drop_restore(&mut err_buf);
            let first = String::from_utf8(err_buf).unwrap();
            assert!(first.contains(&Error::TerminalRestore.to_string()));
            assert_eq!(first.lines().count(), 1);

            let mut second_buf = Vec::new();
            failing.drop_restore(&mut second_buf);
            assert!(second_buf.is_empty());

            struct BrokenWriter;
            impl Write for BrokenWriter {
                fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
                    Err(io::Error::new(io::ErrorKind::BrokenPipe, "broken"))
                }

                fn flush(&mut self) -> io::Result<()> {
                    Ok(())
                }
            }

            failing.restore_error_reported = false;
            failing.drop_restore(&mut BrokenWriter);
            assert!(failing.restore_error_reported);
        }

        fn read_slave_line(slave: &std::fs::File) -> String {
            let mut reader = BufReader::new(slave.try_clone().unwrap());
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let mut line = String::new();
                let res = reader.read_line(&mut line).map(|_| line);
                let _ = tx.send(res);
            });
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .unwrap()
                .unwrap()
        }

        #[test]
        fn echo_guard_restore_flush_discards_unread_input_while_now_keeps_it() {
            let master_fd = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
            grantpt(&master_fd).unwrap();
            unlockpt(&master_fd).unwrap();
            let path = ptsname(&master_fd, Vec::new()).unwrap();
            let slave = OpenOptions::new()
                .read(true)
                .write(true)
                .open(Path::new(OsStr::from_bytes(path.as_bytes())))
                .unwrap();
            let mut master = std::fs::File::from(master_fd);

            let mut initial = termios::tcgetattr(&slave).unwrap();
            initial
                .local_modes
                .insert(LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG);
            termios::tcsetattr(&slave, OptionalActions::Now, &initial).unwrap();

            let mut guard = EchoGuard::disable(&slave).unwrap();
            master.write_all(b"typed-ahead\n").unwrap();
            master.flush().unwrap();
            guard.restore(OptionalActions::Now).unwrap();
            assert_eq!(read_slave_line(&slave), "typed-ahead\n");

            let mut guard = EchoGuard::disable(&slave).unwrap();
            // One write is handed over in one piece under the terminal lock, so a
            // readable first line means the partial rest is in the input queue too.
            master.write_all(b"discard-line\ndiscard-me").unwrap();
            master.flush().unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            loop {
                if rustix::io::ioctl_fionread(&slave).unwrap() > 0 {
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "timed out waiting for PTY input to reach slave line discipline"
                );
                std::thread::yield_now();
            }
            guard.restore(OptionalActions::Flush).unwrap();
            master.write_all(b"fresh\n").unwrap();
            master.flush().unwrap();
            assert_eq!(read_slave_line(&slave), "fresh\n");
        }

        #[test]
        fn echo_guard_fails_closed_on_non_terminal() {
            let file = OpenOptions::new().read(true).open("/dev/null").unwrap();
            assert!(EchoGuard::disable(&file).is_err());
        }
    }
}
