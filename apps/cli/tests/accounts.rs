#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "../../../crates/relay-network/tests/support/mod.rs"]
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Output, Stdio},
};
use support::{Exchange, server};

const USER: &str = "019b0000-0000-7000-8000-000000000010";
const DEVICE: &str = "019b0000-0000-7000-8000-000000000020";
const SESSION: &str = "019b0000-0000-7000-8000-000000000030";
const OTHER: &str = "019b0000-0000-7000-8000-000000000021";
const PASSWORD: &str = "test-secret-password";

struct Cli {
    dir: PathBuf,
}

impl Cli {
    fn new(name: &str) -> Self {
        Self {
            dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.scratch/n1-cli-{name}-{}",
                std::process::id()
            )),
        }
    }

    fn run(&self, args: &[&str], password: Option<&str>) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_relay"))
            .args(args)
            .env("RELAY_CONFIG_DIR", &self.dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        if let Some(password) = password {
            child
                .stdin
                .take()
                .unwrap()
                .write_all(password.as_bytes())
                .unwrap();
        }
        let output = child.wait_with_output().unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        for secret in [
            PASSWORD,
            "test-access",
            "test-refresh",
            "rotated-access",
            "rotated-refresh",
            "test-verification",
            "secret-server-message",
            "new-test-password",
            "reset-token",
            "483920",
            "720145",
        ] {
            assert!(!text.contains(secret), "CLI leaked a test secret");
        }
        output
    }

    fn ok(&self, args: &[&str], password: Option<&str>) -> String {
        let output = self.run(args, password);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn state(&self) -> Value {
        serde_json::from_slice(&fs::read(self.dir.join("session.json")).unwrap()).unwrap()
    }
}

impl Drop for Cli {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn exchange(
    method: &'static str,
    path: &str,
    body: Value,
    access: Option<&'static str>,
    status: u16,
    response: Value,
) -> Exchange {
    Exchange {
        method,
        path: path.into(),
        body,
        access,
        status,
        response: if response.is_null() {
            String::new()
        } else {
            response.to_string()
        },
    }
}

fn login(expiry: &str) -> Value {
    json!({"access_token":"test-access", "refresh_token":"test-refresh", "user_id":USER, "device_id":DEVICE, "session_id":SESSION, "access_expires_at":expiry})
}

fn rotated() -> Value {
    json!({"access_token":"rotated-access", "refresh_token":"rotated-refresh", "access_expires_at":"2099-12-08T00:00:00Z"})
}

#[test]
fn account_commands_persist_rotate_and_clear_without_printing_secrets() {
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/register",
            json!({"handle":"alice","email":"alice@example.test","password":PASSWORD}),
            None,
            202,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920"}),
            None,
            204,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email/resend",
            json!({"email":"alice@example.test"}),
            None,
            202,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/login",
            json!({"handle":"alice","password":PASSWORD,"device":{"platform":"android","name":"relay-cli"}}),
            None,
            200,
            login("2099-12-08T00:00:00Z"),
        ),
        exchange(
            "GET",
            "/v1/me",
            Value::Null,
            Some("test-access"),
            200,
            json!({"user_id":USER,"handle":"alice","email":"alice@example.test","email_verified_at":"2026-12-08T09:59:00Z","created_at":"2026-12-08T09:58:00Z"}),
        ),
        exchange(
            "GET",
            "/v1/devices",
            Value::Null,
            Some("test-access"),
            200,
            json!({"devices":[{"id":DEVICE,"platform":"android","name":"relay-cli","created_at":"2026-12-08T00:00:00Z","last_seen_at":null,"current":true}]}),
        ),
        exchange(
            "GET",
            "/v1/users/by-handle/bob",
            Value::Null,
            Some("test-access"),
            200,
            json!({"user_id":USER,"handle":"bob"}),
        ),
        exchange(
            "DELETE",
            &format!("/v1/devices/{OTHER}"),
            Value::Null,
            Some("test-access"),
            204,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/refresh",
            json!({"refresh_token":"test-refresh"}),
            None,
            200,
            rotated(),
        ),
        exchange(
            "DELETE",
            &format!("/v1/devices/{DEVICE}"),
            Value::Null,
            Some("rotated-access"),
            204,
            Value::Null,
        ),
    ]);
    let cli = Cli::new("accounts");
    cli.ok(&["server", &url], None);
    cli.ok(
        &["register", "alice", "alice@example.test"],
        Some(&format!("{PASSWORD}\r\n")),
    );
    cli.ok(&["verify", "--email", "alice@example.test", "483920"], None);
    cli.ok(&["resend", "--email", "alice@example.test"], None);
    cli.ok(&["login", "alice"], Some(&format!("{PASSWORD}\n")));
    let me = cli.ok(&["me"], None);
    assert!(me.contains("alice") && me.contains(USER));
    assert_eq!(cli.state()["session"], login("2099-12-08T00:00:00Z"));
    let whoami = cli.ok(&["whoami"], None);
    for id in [USER, DEVICE, SESSION] {
        assert!(whoami.contains(id));
    }
    assert!(cli.ok(&["devices"], None).contains(DEVICE));
    assert!(cli.ok(&["lookup", "bob"], None).contains("bob"));
    cli.ok(&["revoke-device", OTHER], None);
    cli.ok(&["refresh"], None);
    assert_eq!(cli.state()["session"]["refresh_token"], "rotated-refresh");
    cli.ok(&["logout"], None);
    assert!(cli.state()["session"].is_null());
    thread.join().unwrap();
}

#[test]
fn automatic_refresh_is_saved_before_a_failing_authenticated_request() {
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/refresh",
            json!({"refresh_token":"test-refresh"}),
            None,
            200,
            rotated(),
        ),
        exchange(
            "GET",
            "/v1/users/by-handle/missing",
            Value::Null,
            Some("rotated-access"),
            404,
            json!({"code":"not_found","message":"secret-server-message"}),
        ),
    ]);
    let cli = Cli::new("automatic-refresh");
    cli.ok(&["server", &url], None);
    let mut state = cli.state();
    state["session"] = login("2000-01-01T00:00:00Z");
    fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();
    let output = cli.run(&["lookup", "missing"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("not_found"));
    assert_eq!(cli.state()["session"]["access_token"], "rotated-access");
    assert_eq!(cli.state()["session"]["refresh_token"], "rotated-refresh");
    assert_eq!(cli.state()["session"]["user_id"], USER);
    thread.join().unwrap();
}

#[test]
fn config_override_help_and_invalid_input_need_no_network() {
    let cli = Cli::new("config");
    assert!(cli.ok(&["help"], None).contains("android"));
    assert!(!cli.dir.exists());
    let no_session = cli.run(&["whoami"], None);
    assert!(!no_session.status.success());
    assert!(String::from_utf8_lossy(&no_session.stderr).contains("no saved session"));
    assert!(
        !cli.run(&["login", "alice", PASSWORD], None)
            .status
            .success()
    );
    assert!(!cli.run(&["login", "alice"], None).status.success());
    cli.ok(&["server", "http://127.0.0.1:8080"], None);
    assert_eq!(cli.state()["server_url"], "http://127.0.0.1:8080");
    let before = fs::read(cli.dir.join("session.json")).unwrap();
    assert!(
        !cli.run(&["server", "http://user:secret@localhost"], None)
            .status
            .success()
    );
    assert_eq!(fs::read(cli.dir.join("session.json")).unwrap(), before);
    let mut state = cli.state();
    state["session"] = login("2099-12-08T00:00:00Z");
    fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();
    cli.ok(&["server", "http://localhost:8081"], None);
    assert!(cli.state()["session"].is_null());
}

#[test]
fn logout_frees_this_device_and_survives_an_already_ended_session() {
    for (name, status, response) in [
        (
            "logout-unauthorized",
            401,
            json!({"code":"unauthorized","message":"secret-server-message"}),
        ),
        (
            "logout-not-found",
            404,
            json!({"code":"not_found","message":"secret-server-message"}),
        ),
    ] {
        let (url, thread) = server(vec![exchange(
            "DELETE",
            &format!("/v1/devices/{DEVICE}"),
            Value::Null,
            Some("test-access"),
            status,
            response,
        )]);
        let cli = Cli::new(name);
        cli.ok(&["server", &url], None);
        let mut state = cli.state();
        state["session"] = login("2099-12-08T00:00:00Z");
        fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();
        let output = cli.ok(&["logout"], None);
        assert!(output.contains("Logged out (the server had already ended this session)."));
        assert!(cli.state()["session"].is_null());
        thread.join().unwrap();
    }
}

#[test]
fn logout_keeps_the_local_session_when_the_device_revoke_fails() {
    let (url, thread) = server(vec![exchange(
        "DELETE",
        &format!("/v1/devices/{DEVICE}"),
        Value::Null,
        Some("test-access"),
        500,
        json!({"code":"internal","message":"secret-server-message"}),
    )]);
    let cli = Cli::new("logout-failure");
    cli.ok(&["server", &url], None);
    let mut state = cli.state();
    state["session"] = login("2099-12-08T00:00:00Z");
    fs::write(cli.dir.join("session.json"), state.to_string()).unwrap();
    let output = cli.run(&["logout"], None);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("internal"));
    assert_eq!(cli.state()["session"], login("2099-12-08T00:00:00Z"));
    thread.join().unwrap();
}

#[test]
fn forgot_and_reset_password_use_the_shared_wire_contract() {
    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/password-reset/request",
            json!({"email":"alice@example.test"}),
            None,
            202,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/password-reset/confirm",
            json!({"email":"alice@example.test","code":"720145","new_password":"new-test-password"}),
            None,
            204,
            Value::Null,
        ),
    ]);
    let cli = Cli::new("password-reset");
    cli.ok(&["server", &url], None);
    let output = cli.ok(&["forgot-password", "alice@example.test"], None);
    assert!(output.contains("If that email has an account, a reset email is on its way."));
    let output = cli.ok(
        &["reset-password", "--email", "alice@example.test", "720145"],
        Some("new-test-password\n"),
    );
    assert!(output.contains("Password changed. Log in again."));
    thread.join().unwrap();
}

#[test]
fn login_and_register_errors_name_that_command() {
    let cli = Cli::new("usage");
    let login = cli.run(&["login", "alice", "alice@example.test"], None);
    assert!(!login.status.success());
    let stderr = String::from_utf8_lossy(&login.stderr);
    assert!(stderr.contains("usage: relay login <handle>"));
    assert!(!stderr.contains("invalid command"));
    let register = cli.run(&["register", "alice"], None);
    assert!(!register.status.success());
    let stderr = String::from_utf8_lossy(&register.stderr);
    assert!(stderr.contains("usage: relay register <handle> <email>"));
    assert!(!stderr.contains("invalid command"));
}
