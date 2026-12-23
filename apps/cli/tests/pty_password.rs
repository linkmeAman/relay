#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

#[path = "../../../crates/relay-network/tests/support/mod.rs"]
mod support;

use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use rustix::{
    io::{FdFlags, fcntl_setfd},
    process::{Pid, Signal, kill_process},
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{self, LocalModes, OptionalActions, SpecialCodeIndex, Termios},
};
use serde_json::{Value, json};
use support::{Exchange, server};

const PROMPT: &[u8] = b"Password (stdin): ";
const TIMEOUT: Duration = Duration::from_secs(10);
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

struct StderrPipe {
    buf: Vec<u8>,
    rx: mpsc::Receiver<Vec<u8>>,
    done: mpsc::Receiver<()>,
    handle: Option<JoinHandle<()>>,
}

impl StderrPipe {
    fn new(mut stderr: std::process::ChildStderr) -> Self {
        let (tx, rx) = mpsc::channel();
        let (done_tx, done) = mpsc::channel();
        let handle = thread::spawn(move || {
            let mut chunk = [0u8; 256];
            while let Ok(n) = stderr.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if tx.send(chunk[..n].to_vec()).is_err() {
                    break;
                }
            }
            let _ = done_tx.send(());
        });
        Self {
            buf: Vec::new(),
            rx,
            done,
            handle: Some(handle),
        }
    }

    fn read_prompt(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        while self.buf.len() < PROMPT.len() {
            let remaining = deadline
                .checked_duration_since(Instant::now())
                .expect("timed out waiting for password prompt");
            match self.rx.recv_timeout(remaining) {
                Ok(chunk) => self.buf.extend_from_slice(&chunk),
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    panic!("timed out waiting for password prompt");
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    panic!("stderr closed before full prompt: {:?}", self.buf);
                }
            }
        }
        let actual: Vec<u8> = self.buf.drain(..PROMPT.len()).collect();
        assert_eq!(actual.as_slice(), PROMPT);
    }

    fn read_to_end(mut self) -> Vec<u8> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.rx.try_recv() {
                Ok(chunk) => self.buf.extend_from_slice(&chunk),
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {
                    let remaining = deadline
                        .checked_duration_since(Instant::now())
                        .expect("timed out waiting for stderr EOF");
                    match self.rx.recv_timeout(remaining) {
                        Ok(chunk) => self.buf.extend_from_slice(&chunk),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            panic!("timed out waiting for stderr EOF");
                        }
                    }
                }
            }
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("timed out waiting for stderr reader thread");
        self.done
            .recv_timeout(remaining)
            .expect("stderr reader thread did not finish before timeout");
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
        self.buf
    }
}

struct PtyHarness {
    dir: PathBuf,
    master: Option<File>,
    slave_check: Option<File>,
    initial: Termios,
    master_buf: Vec<u8>,
    master_chunks: mpsc::Receiver<Vec<u8>>,
    master_eof: mpsc::Receiver<()>,
    master_rx: Option<JoinHandle<()>>,
}

impl PtyHarness {
    fn new(name: &str) -> Self {
        let master_fd = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        let _ = fcntl_setfd(&master_fd, FdFlags::CLOEXEC);
        grantpt(&master_fd).unwrap();
        unlockpt(&master_fd).unwrap();
        let slave_name = ptsname(&master_fd, Vec::new()).unwrap();
        let slave_check = OpenOptions::new()
            .read(true)
            .write(true)
            .open(Path::new(OsStr::from_bytes(slave_name.as_bytes())))
            .unwrap();
        let _ = fcntl_setfd(&slave_check, FdFlags::CLOEXEC);

        let mut initial = termios::tcgetattr(&slave_check).unwrap();
        initial
            .local_modes
            .insert(LocalModes::ECHO | LocalModes::ICANON | LocalModes::ISIG);
        initial.special_codes[SpecialCodeIndex::VEOF] = 0x04;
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
        termios::tcsetattr(&slave_check, OptionalActions::Now, &initial).unwrap();

        let master = File::from(master_fd);
        let mut reader = master.try_clone().unwrap();
        let (chunk_tx, master_chunks) = mpsc::channel();
        let (eof_tx, master_eof) = mpsc::channel();
        let master_rx = Some(thread::spawn(move || {
            let mut buf = [0u8; 256];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                if chunk_tx.send(buf[..n].to_vec()).is_err() {
                    break;
                }
            }
            let _ = eof_tx.send(());
        }));
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.scratch/cli4-pty-{name}-{}",
            std::process::id()
        ));
        Self {
            dir,
            master: Some(master),
            slave_check: Some(slave_check),
            initial,
            master_buf: Vec::new(),
            master_chunks,
            master_eof,
            master_rx,
        }
    }

    fn spawn(&self, server_url: &str, args: &[&str]) -> (Child, StderrPipe) {
        let mut setup = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(["server", server_url])
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let setup_pid = Pid::from_child(&setup);
        let (tx, rx) = mpsc::channel();
        thread::spawn(move || {
            let _ = tx.send(setup.wait());
        });
        let status = match rx.recv_timeout(TIMEOUT) {
            Ok(res) => res.unwrap(),
            Err(_) => {
                let _ = kill_process(setup_pid, Signal::KILL);
                panic!("relay server setup did not finish before timeout");
            }
        };
        assert!(status.success());

        let mut child = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(args)
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::from(
                self.slave_check.as_ref().unwrap().try_clone().unwrap(),
            ))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = StderrPipe::new(child.stderr.take().unwrap());
        (child, stderr)
    }

    fn assert_echo_and_suspend_off_only(&self) {
        let current = termios::tcgetattr(self.slave_check.as_ref().unwrap()).unwrap();
        assert!(!current.local_modes.contains(LocalModes::ECHO));
        assert_eq!(
            current.local_modes | LocalModes::ECHO,
            self.initial.local_modes
        );
        assert!(current.local_modes.contains(LocalModes::ICANON));
        assert!(current.local_modes.contains(LocalModes::ISIG));
        for &idx in SUSPEND_CODES {
            assert_eq!(current.special_codes[idx], VDISABLE);
        }
    }

    fn assert_restored(&self) {
        let after = termios::tcgetattr(self.slave_check.as_ref().unwrap()).unwrap();
        assert_eq!(after.local_modes, self.initial.local_modes);
        assert_eq!(after.input_modes, self.initial.input_modes);
        assert_eq!(after.output_modes, self.initial.output_modes);
        assert_eq!(after.control_modes, self.initial.control_modes);
        for &idx in SUSPEND_CODES {
            assert_eq!(after.special_codes[idx], self.initial.special_codes[idx]);
        }
        assert_eq!(
            after.special_codes[SpecialCodeIndex::VEOF],
            self.initial.special_codes[SpecialCodeIndex::VEOF]
        );
    }

    fn master(&mut self) -> &mut File {
        self.master.as_mut().unwrap()
    }

    fn slave(&self) -> &File {
        self.slave_check.as_ref().unwrap()
    }

    fn wait_master_echo(&mut self, expected: &[u8]) {
        let deadline = Instant::now() + TIMEOUT;
        while !self
            .master_buf
            .windows(expected.len())
            .any(|w| w == expected)
        {
            match self.master_chunks.try_recv() {
                Ok(chunk) => self.master_buf.extend_from_slice(&chunk),
                Err(mpsc::TryRecvError::Disconnected) => {
                    panic!(
                        "PTY master closed before echo {:?} arrived: {:?}",
                        expected, self.master_buf
                    );
                }
                Err(mpsc::TryRecvError::Empty) => {
                    let remaining = deadline
                        .checked_duration_since(Instant::now())
                        .expect("timed out waiting for PTY master echo");
                    match self.master_chunks.recv_timeout(remaining) {
                        Ok(chunk) => self.master_buf.extend_from_slice(&chunk),
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            panic!("timed out waiting for PTY master echo");
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => {
                            panic!(
                                "PTY master closed before echo {:?} arrived: {:?}",
                                expected, self.master_buf
                            );
                        }
                    }
                }
            }
        }
    }

    fn finish_master(mut self) -> Vec<u8> {
        self.master.take();
        self.slave_check.take();
        let deadline = Instant::now() + TIMEOUT;
        loop {
            match self.master_chunks.try_recv() {
                Ok(chunk) => self.master_buf.extend_from_slice(&chunk),
                Err(mpsc::TryRecvError::Disconnected) => break,
                Err(mpsc::TryRecvError::Empty) => {
                    let remaining = deadline
                        .checked_duration_since(Instant::now())
                        .expect("timed out waiting for PTY master EOF");
                    match self.master_chunks.recv_timeout(remaining) {
                        Ok(chunk) => self.master_buf.extend_from_slice(&chunk),
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            panic!("timed out waiting for PTY master EOF");
                        }
                    }
                }
            }
        }
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .expect("timed out waiting for PTY master reader");
        self.master_eof
            .recv_timeout(remaining)
            .expect("PTY master reader did not finish before timeout");
        self.master_rx.take().unwrap().join().unwrap();
        std::mem::take(&mut self.master_buf)
    }
}

impl Drop for PtyHarness {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn wait_exit(mut child: Child, stderr: StderrPipe) -> (ExitStatus, Vec<u8>, Vec<u8>) {
    let pid = Pid::from_child(&child);
    let mut stdout = child.stdout.take().unwrap();
    let (out_tx, out_rx) = mpsc::channel();
    let out_t = thread::spawn(move || {
        let mut v = Vec::new();
        let _ = stdout.read_to_end(&mut v);
        let _ = out_tx.send(v);
    });
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(child.wait());
    });
    let status = match rx.recv_timeout(TIMEOUT) {
        Ok(res) => res.unwrap(),
        Err(_) => {
            let _ = kill_process(pid, Signal::KILL);
            panic!("CLI did not exit before timeout");
        }
    };
    let out = out_rx
        .recv_timeout(TIMEOUT)
        .expect("stdout reader did not finish before timeout");
    out_t.join().unwrap();
    let err = stderr.read_to_end();
    (status, out, err)
}

fn read_slave_line(slave: &File) -> Vec<u8> {
    let mut reader = BufReader::new(slave.try_clone().unwrap());
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut line = Vec::new();
        let res = reader.read_until(b'\n', &mut line).map(|_| line);
        let _ = tx.send(res);
    });
    rx.recv_timeout(TIMEOUT)
        .expect("slave terminal read did not complete before timeout")
        .unwrap()
}

fn join_timeout(handle: JoinHandle<()>, label: &str) {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(handle.join());
    });
    rx.recv_timeout(TIMEOUT)
        .unwrap_or_else(|_| panic!("{label} did not finish before timeout"))
        .unwrap();
}

fn unused_listener() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    (listener, url)
}

#[test]
fn pty_hides_password_prints_prompt_and_restores_flags_for_all_four_commands() {
    let pw = "pty-hidden-pw-1";
    let (url, thread) = server(vec![
        Exchange {
            method: "POST",
            path: "/v1/auth/register".into(),
            body: json!({"handle":"alice","email":"alice@example.test","password":pw}),
            access: None,
            status: 202,
            response: String::new(),
        },
        Exchange {
            method: "POST",
            path: "/v1/auth/login".into(),
            body: json!({"handle":"alice","password":pw,"device":{"platform":"android","name":"relay-cli"}}),
            access: None,
            status: 200,
            response: json!({"access_token":"a","refresh_token":"r","user_id":"019b0000-0000-7000-8000-000000000010","device_id":"019b0000-0000-7000-8000-000000000020","session_id":"019b0000-0000-7000-8000-000000000030","access_expires_at":"2099-12-08T00:00:00Z"}).to_string(),
        },
        Exchange {
            method: "POST",
            path: "/v1/auth/verify-email".into(),
            body: json!({"email":"alice@example.test","code":"483920","new_password":pw}),
            access: None,
            status: 204,
            response: String::new(),
        },
        Exchange {
            method: "POST",
            path: "/v1/auth/password-reset/confirm".into(),
            body: json!({"email":"alice@example.test","code":"720145","new_password":pw}),
            access: None,
            status: 204,
            response: String::new(),
        },
    ]);

    for (idx, args) in [
        vec!["register", "alice", "alice@example.test"],
        vec!["login", "alice"],
        vec!["verify", "--email", "alice@example.test", "483920"],
        vec!["reset-password", "--email", "alice@example.test", "720145"],
    ]
    .into_iter()
    .enumerate()
    {
        let mut pty = PtyHarness::new(&format!("ok-{idx}"));
        let (child, mut stderr) = pty.spawn(&url, &args);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();
        pty.master()
            .write_all(format!("{pw}\n").as_bytes())
            .unwrap();
        pty.master().flush().unwrap();

        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert!(status.success());
        assert_eq!(stderr_rest, b"\n");
        pty.assert_restored();
        assert!(
            !String::from_utf8_lossy(&stdout).contains(pw),
            "stdout leaked password"
        );
        let echoed = pty.finish_master();
        assert!(
            !String::from_utf8_lossy(&echoed).contains("pty-hidden"),
            "PTY echoed password"
        );
    }
    join_timeout(thread, "four-commands server");
}

#[test]
fn pty_restores_flags_and_prints_newline_on_eof() {
    let (unused, url) = unused_listener();
    let mut pty = PtyHarness::new("eof");
    let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
    stderr.read_prompt();
    pty.assert_echo_and_suspend_off_only();

    let eof = pty.initial.special_codes[SpecialCodeIndex::VEOF];
    pty.master().write_all(&[eof]).unwrap();
    pty.master().flush().unwrap();

    let (status, stdout, stderr_rest) = wait_exit(child, stderr);
    assert!(!status.success());
    assert!(stdout.is_empty());
    assert_eq!(
        stderr_rest,
        b"\ncould not read a password line from stdin\n"
    );
    pty.assert_restored();
    let _ = pty.finish_master();
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn pty_restores_flags_and_exits_128_plus_signal_on_sigint_and_sigterm() {
    let (unused, url) = unused_listener();
    for sig in [Signal::INT, Signal::TERM] {
        let pty = PtyHarness::new(&format!("sig-{}", sig.as_raw()));
        let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
        let pid = Pid::from_child(&child);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();

        kill_process(pid, sig).unwrap();

        // Never send newline or EOF: blocked stdin read must not keep the child alive.
        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert_eq!(status.code(), Some(128 + sig.as_raw()));
        assert!(stdout.is_empty());
        assert_eq!(stderr_rest, b"\n");
        pty.assert_restored();
        let _ = pty.finish_master();
    }
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn pty_ctrl_z_during_read_does_not_stop_is_refused_and_restores_settings() {
    let (unused, url) = unused_listener();
    for (idx, input) in [b"\x1a\n".as_slice(), b"pw\x1a\n".as_slice()]
        .into_iter()
        .enumerate()
    {
        let mut pty = PtyHarness::new(&format!("ctrlz-{idx}"));
        let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();

        pty.master().write_all(input).unwrap();
        pty.master().flush().unwrap();

        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert!(!status.success());
        assert_eq!(status.code(), Some(1));
        assert!(stdout.is_empty());
        assert_eq!(
            stderr_rest,
            b"\nterminal password input cannot contain Ctrl-Z\n"
        );
        pty.assert_restored();
        let echoed = pty.finish_master();
        assert!(!echoed.contains(&b'\x1a'));
        assert!(!String::from_utf8_lossy(&echoed).contains("pw"));
    }
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn pty_signal_during_partial_line_flushes_unread_terminal_input() {
    let (unused, url) = unused_listener();
    for sig in [Signal::INT, Signal::TERM] {
        // a) Typed ahead before the program starts (echo still on): waiting for the
        // echo back on the master proves the bytes reached the slave line discipline
        // before the program disables echo and later flushes on signal.
        let mut pty = PtyHarness::new(&format!("partial-typed-ahead-{}", sig.as_raw()));
        pty.master().write_all(b"typed-ahead-partial").unwrap();
        pty.master().flush().unwrap();
        pty.wait_master_echo(b"typed-ahead-partial");

        let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
        let pid = Pid::from_child(&child);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();

        kill_process(pid, sig).unwrap();

        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert_eq!(status.code(), Some(128 + sig.as_raw()));
        assert!(stdout.is_empty());
        assert_eq!(stderr_rest, b"\n");
        pty.assert_restored();

        // Arrival was proven above, so TCSAFLUSH necessarily discarded the partial line.
        pty.master().write_all(b"after\n").unwrap();
        pty.master().flush().unwrap();
        assert_eq!(read_slave_line(pty.slave()), b"after\n");
        let _ = pty.finish_master();

        // b) On async PTYs, hidden input may arrive after TCSAFLUSH restores ECHO.
        // Late bytes precede "after\n" in the slave queue and are echoed.
        let mut pty = PtyHarness::new(&format!("partial-hidden-{}", sig.as_raw()));
        let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
        let pid = Pid::from_child(&child);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();

        pty.master().write_all(b"partial-secret").unwrap();
        pty.master().flush().unwrap();
        kill_process(pid, sig).unwrap();

        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert_eq!(status.code(), Some(128 + sig.as_raw()));
        assert!(stdout.is_empty());
        assert_eq!(stderr_rest, b"\n");
        pty.assert_restored();

        pty.master().write_all(b"after\n").unwrap();
        pty.master().flush().unwrap();
        let line = read_slave_line(pty.slave());
        assert!(
            line.ends_with(b"after\n"),
            "unexpected slave line: {line:?}"
        );
        let late = &line[..line.len() - b"after\n".len()];
        assert!(
            b"partial-secret".ends_with(late),
            "unexpected prefix before after\\n: {line:?}"
        );

        let echoed = pty.finish_master();
        // Only late bytes and the echoed line belong on the master; stderr is piped.
        assert!(
            echoed == [late, b"after\r\n"].concat() || echoed == [late, b"after\n"].concat(),
            "unexpected PTY output: {echoed:?}"
        );
    }
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn spawn_unanswered_login_server(
    expected_pw: &'static str,
) -> (String, mpsc::Receiver<()>, mpsc::Sender<()>, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (req_tx, req_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut reader = BufReader::new(&mut socket);
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        assert_eq!(line.trim_end(), "POST /v1/auth/login HTTP/1.1");
        let mut len = 0usize;
        loop {
            line.clear();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" {
                break;
            }
            if let Some((k, v)) = line.trim_end().split_once(':')
                && k.eq_ignore_ascii_case("content-length")
            {
                len = v.trim().parse().unwrap();
            }
        }
        let mut body = vec![0u8; len];
        reader.read_exact(&mut body).unwrap();
        let json: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["password"], expected_pw);
        let _ = req_tx.send(());
        let _ = release_rx.recv_timeout(TIMEOUT);
    });
    (url, req_rx, release_tx, handle)
}

#[test]
fn pty_signal_after_password_read_while_request_unanswered_exits_128_plus_signal() {
    let pw = "pty-inflight-pw-1";
    for sig in [Signal::INT, Signal::TERM] {
        let (url, req_rx, release_tx, server_thread) = spawn_unanswered_login_server(pw);
        let mut pty = PtyHarness::new(&format!("inflight-{}", sig.as_raw()));
        let (child, mut stderr) = pty.spawn(&url, &["login", "alice"]);
        let pid = Pid::from_child(&child);
        stderr.read_prompt();
        pty.assert_echo_and_suspend_off_only();

        pty.master()
            .write_all(format!("{pw}\n").as_bytes())
            .unwrap();
        pty.master().flush().unwrap();

        if req_rx.recv_timeout(TIMEOUT).is_err() {
            let _ = kill_process(pid, Signal::KILL);
            panic!("server did not receive login request before timeout");
        }
        pty.assert_restored();

        kill_process(pid, sig).unwrap();

        let (status, stdout, stderr_rest) = wait_exit(child, stderr);
        assert_eq!(status.code(), Some(128 + sig.as_raw()));
        assert!(stdout.is_empty());
        assert_eq!(stderr_rest, b"\n");
        pty.assert_restored();

        let _ = release_tx.send(());
        join_timeout(server_thread, "unanswered login server");
        let echoed = pty.finish_master();
        assert!(!String::from_utf8_lossy(&echoed).contains("pty-inflight-pw"));
    }
}
