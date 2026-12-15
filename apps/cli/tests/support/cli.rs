#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, dead_code)]

//! Shared harness for CLI integration tests: a private config dir per test and the
//! spawned `relay` binary.

use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Child, Command, Output, Stdio},
};

use serde_json::{Value, json};

pub const USER: &str = "019b0000-0000-7000-8000-000000000010";
pub const DEVICE: &str = "019b0000-0000-7000-8000-000000000020";
pub const SESSION: &str = "019b0000-0000-7000-8000-000000000030";
pub const CONVERSATION: &str = "019b0000-0000-7000-8000-000000000100";
pub const MESSAGE: &str = "019b0000-0000-7000-8000-000000000200";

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

    pub fn spawn(&self, args: &[&str], stdin_text: Option<&str>) -> Child {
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
        child
    }

    pub fn run(&self, args: &[&str], stdin_text: Option<&str>) -> Output {
        let output = self.spawn(args, stdin_text).wait_with_output().unwrap();
        assert_no_secrets(&output.stdout, &output.stderr);
        output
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

pub fn assert_no_secrets(stdout: &[u8], stderr: &[u8]) {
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
        assert!(!combined.contains(secret), "CLI leaked a test secret");
    }
}

pub fn send_sigint(child: &Child) {
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .unwrap();
    assert!(status.success());
}

/// Forwards each stdout line of `child` to the returned channel so tests can wait with a
/// timeout instead of blocking forever on a stalled listener.
pub fn stdout_lines(child: &mut Child) -> std::sync::mpsc::Receiver<String> {
    use std::io::BufRead;
    let stdout = child.stdout.take().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::BufReader::new(stdout).lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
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
