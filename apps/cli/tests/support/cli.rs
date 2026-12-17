#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

//! Shared harness for CLI integration tests: a private config dir per test and the
//! spawned `relay` binary.

use std::{
    fs,
    io::{Read, Write},
    ops::{Deref, DerefMut},
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use serde_json::{Value, json};

pub const USER: &str = "019b0000-0000-7000-8000-000000000010";
pub const DEVICE: &str = "019b0000-0000-7000-8000-000000000020";
pub const SESSION: &str = "019b0000-0000-7000-8000-000000000030";
pub const CONVERSATION: &str = "019b0000-0000-7000-8000-000000000100";
pub const MESSAGE: &str = "019b0000-0000-7000-8000-000000000200";

pub const RUN_TIMEOUT: Duration = Duration::from_secs(10);

/// Kills and reaps a spawned child process on drop unless it already exited cleanly,
/// so early assertion failures never leave orphaned listener processes behind.
pub struct KillOnDrop {
    child: Option<Child>,
    secret_error: Option<Arc<Mutex<Option<String>>>>,
    reader: Option<JoinHandle<()>>,
}

impl KillOnDrop {
    pub fn new(child: Child) -> Self {
        Self {
            child: Some(child),
            secret_error: None,
            reader: None,
        }
    }

    /// Waits up to `timeout` for the child to exit, killing and reaping it if it stalls,
    /// and asserts neither stdout (including streamed lines) nor stderr leaked a secret.
    pub fn wait_with_output_timeout(mut self, timeout: Duration) -> Output {
        let deadline = Instant::now() + timeout;
        let out_handle = self.stdout.take().map(|mut stdout| {
            thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stdout.read_to_end(&mut buf);
                buf
            })
        });
        let err_handle = self.stderr.take().map(|mut stderr| {
            thread::spawn(move || {
                let mut buf = Vec::new();
                let _ = stderr.read_to_end(&mut buf);
                buf
            })
        });
        let status = loop {
            match self.child.as_mut().unwrap().try_wait().unwrap() {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    if let Some(mut child) = self.child.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                    }
                    if let Some(handle) = self.reader.take() {
                        let _ = handle.join();
                    }
                    let out = out_handle.and_then(|h| h.join().ok()).unwrap_or_default();
                    let err = err_handle.and_then(|h| h.join().ok()).unwrap_or_default();
                    if let Some(secret_err) = self
                        .secret_error
                        .take()
                        .and_then(|lock| lock.lock().unwrap().take())
                    {
                        panic!("CLI command timed out after {timeout:?}: {secret_err}");
                    }
                    if let Err(secret_err) = check_no_secrets(&out, &err) {
                        panic!("CLI command timed out after {timeout:?}: {secret_err}");
                    }
                    panic!(
                        "CLI command timed out after {timeout:?} (stdout: {} bytes, stderr: {} bytes; raw output omitted)",
                        out.len(),
                        err.len()
                    );
                }
                None => thread::sleep(Duration::from_millis(10)),
            }
        };
        self.child = None;
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
        if let Some(err) = self
            .secret_error
            .take()
            .and_then(|lock| lock.lock().unwrap().take())
        {
            panic!("{err}");
        }
        let stdout = out_handle.map(|h| h.join().unwrap()).unwrap_or_default();
        let stderr = err_handle.map(|h| h.join().unwrap()).unwrap_or_default();
        assert_no_secrets(&stdout, &stderr);
        Output {
            status,
            stdout,
            stderr,
        }
    }
}

impl Deref for KillOnDrop {
    type Target = Child;

    fn deref(&self) -> &Self::Target {
        self.child.as_ref().unwrap()
    }
}

impl DerefMut for KillOnDrop {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.child.as_mut().unwrap()
    }
}

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(handle) = self.reader.take() {
            let _ = handle.join();
        }
        if !thread::panicking()
            && let Some(err) = self
                .secret_error
                .take()
                .and_then(|lock| lock.lock().unwrap().take())
        {
            panic!("{err}");
        }
    }
}

pub struct Cli {
    pub dir: PathBuf,
}

impl Cli {
    pub fn new(name: &str) -> Self {
        Self {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/cl3-cli-{name}-{}",
                std::process::id()
            )),
        }
    }

    pub fn spawn(&self, args: &[&str], stdin_text: Option<&str>) -> KillOnDrop {
        let mut child = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(args)
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(input) = stdin_text {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
        }
        KillOnDrop::new(child)
    }

    pub fn run_with_timeout(
        &self,
        args: &[&str],
        stdin_text: Option<&str>,
        timeout: Duration,
    ) -> Output {
        self.spawn(args, stdin_text)
            .wait_with_output_timeout(timeout)
    }

    pub fn run(&self, args: &[&str], stdin_text: Option<&str>) -> Output {
        self.run_with_timeout(args, stdin_text, RUN_TIMEOUT)
    }

    pub fn ok(&self, args: &[&str], stdin_text: Option<&str>) -> String {
        let output = self.run(args, stdin_text);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    pub fn configure(&self, server_url: &str, event_cursor: Option<u64>) {
        self.configure_expiring(server_url, event_cursor, "2099-12-08T00:00:00Z");
    }

    /// Saves a signed-in session whose access token expires at `access_expires_at`.
    pub fn configure_expiring(
        &self,
        server_url: &str,
        event_cursor: Option<u64>,
        access_expires_at: &str,
    ) {
        self.ok(&["server", server_url], None);
        let mut state = self.state();
        state["session"] = json!({
            "access_token": "test-access",
            "refresh_token": "test-refresh",
            "user_id": USER,
            "device_id": DEVICE,
            "session_id": SESSION,
            "access_expires_at": access_expires_at,
        });
        if let Some(cursor) = event_cursor {
            state["event_cursor"] = json!(cursor);
        }
        fs::write(self.dir.join("session.json"), state.to_string()).unwrap();
    }

    pub fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("session.json")).unwrap()).unwrap()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn check_no_secrets(stdout: &[u8], stderr: &[u8]) -> Result<(), String> {
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(stdout),
        String::from_utf8_lossy(stderr)
    );
    for secret in [
        "test-access",
        "test-refresh",
        "rotated-access",
        "rotated-refresh",
        "renewed-access",
        "renewed-refresh",
        "fresh-access",
        "fresh-refresh",
        "secret-server-message",
    ] {
        if combined.contains(secret) {
            return Err("CLI leaked a test secret".into());
        }
    }
    Ok(())
}

pub fn assert_no_secrets(stdout: &[u8], stderr: &[u8]) {
    if let Err(err) = check_no_secrets(stdout, stderr) {
        panic!("{err}");
    }
}

pub fn send_sigint(child: &Child) {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Streamed stdout lines with per-line secret checking propagated to the test thread.
pub struct StdoutLines {
    rx: mpsc::Receiver<Result<String, String>>,
    secret_error: Arc<Mutex<Option<String>>>,
}

impl StdoutLines {
    pub fn recv_timeout(&self, timeout: Duration) -> Result<String, mpsc::RecvTimeoutError> {
        match self.rx.recv_timeout(timeout) {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(err)) => {
                let _ = self.secret_error.lock().unwrap().take();
                panic!("{err}");
            }
            Err(err) => Err(err),
        }
    }

    pub fn try_recv(&self) -> Result<String, mpsc::TryRecvError> {
        match self.rx.try_recv() {
            Ok(Ok(line)) => Ok(line),
            Ok(Err(err)) => {
                let _ = self.secret_error.lock().unwrap().take();
                panic!("{err}");
            }
            Err(err) => Err(err),
        }
    }
}

impl Drop for StdoutLines {
    fn drop(&mut self) {
        if !thread::panicking()
            && let Some(err) = self.secret_error.lock().unwrap().take()
        {
            panic!("{err}");
        }
    }
}

/// Forwards each stdout line of `child` to the returned receiver so tests can wait with a
/// timeout instead of blocking forever on a stalled listener, failing on leaked secrets.
pub fn stdout_lines(child: &mut KillOnDrop) -> StdoutLines {
    use std::io::BufRead;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel();
    let secret_error = Arc::new(Mutex::new(None));
    let secret_for_thread = Arc::clone(&secret_error);
    let handle = thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if let Err(err) = check_no_secrets(line.as_bytes(), &[]) {
                *secret_for_thread.lock().unwrap() = Some(err.clone());
                let _ = tx.send(Err(err));
                break;
            }
            if tx.send(Ok(line)).is_err() {
                break;
            }
        }
    });
    child.secret_error = Some(Arc::clone(&secret_error));
    child.reader = Some(handle);
    StdoutLines { rx, secret_error }
}

/// RFC 3339 UTC timestamp `secs` seconds from now (no date crate needed in tests).
pub fn rfc3339_in(secs: u64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + secs;
    let (days, rem) = (now / 86_400, now % 86_400);
    // Civil-from-days (Howard Hinnant), valid for dates after 1970.
    let z = days as i64 + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}
