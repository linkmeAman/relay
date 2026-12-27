#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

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
            "chosen-verify-pw-1",
            "chosen-verify-pw-2",
            "provisional-reg-pw",
            "chosen-new-pw",
            "test-access",
            "test-refresh",
            "rotated-access",
            "rotated-refresh",
            "test-verification",
            "secret-server-message",
            "secret-server-detail",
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
            json!({"email":"alice@example.test","code":"483920","new_password":"chosen-verify-pw-1"}),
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
    cli.ok(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("chosen-verify-pw-1\n"),
    );
    cli.ok(&["resend", "--email", "alice@example.test"], None);
    cli.ok(&["login", "alice"], Some(&format!("{PASSWORD}\n")));
    let me = cli.ok(&["me"], None);
    assert!(me.contains("alice") && me.contains(USER));
    let mut expected_session = login("2099-12-08T00:00:00Z");
    expected_session["push_enabled"] = json!(false);
    assert_eq!(cli.state()["session"], expected_session);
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

/// ADR-051: only `relay verify` has a code that stays usable after `handle_taken`, so
/// `relay register` must not send the user there.
#[test]
fn register_handle_taken_only_asks_for_another_handle() {
    let (url, thread) = server(vec![exchange(
        "POST",
        "/v1/auth/register",
        json!({"handle":"alice","email":"alice@example.test","password":PASSWORD}),
        None,
        409,
        json!({"code":"handle_taken","message":"secret-server-detail"}),
    )]);
    let cli = Cli::new("register-handle-taken");
    cli.ok(&["server", &url], None);
    let taken = cli.run(
        &["register", "alice", "alice@example.test"],
        Some(&format!("{PASSWORD}\n")),
    );
    assert!(!taken.status.success());
    let stderr = String::from_utf8_lossy(&taken.stderr);
    assert!(
        stderr.contains("handle_taken: Choose another handle."),
        "{stderr}"
    );
    for wrong in ["code", "relay verify", "--handle"] {
        assert!(
            !stderr.replace("handle_taken", "").contains(wrong),
            "{stderr}"
        );
    }
    assert!(!stderr.contains("secret-server-detail"), "{stderr}");
    thread.join().unwrap();
}

#[test]
fn client_verify_contract() {
    use std::net::TcpListener;

    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":"chosen-verify-pw-1"}),
            None,
            204,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":"chosen-verify-pw-1"}),
            None,
            409,
            json!({"code":"handle_taken","message":"secret-server-detail"}),
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":"chosen-verify-pw-2","handle":"alice_2"}),
            None,
            204,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":"chosen-verify-pw-1"}),
            None,
            400,
            json!({"code":"invalid_code","message":"secret-server-detail"}),
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":"short"}),
            None,
            400,
            json!({"code":"invalid_request","message":"secret-server-detail"}),
        ),
    ]);

    let cli = Cli::new("verify-contract");
    // Help text and DOC-1 check.
    let help = cli.ok(&["help"], None);
    assert!(help.contains("relay verify --email <e> <code> [--handle <replacement>]"));
    assert!(help.contains("3 authentication rejections after refreshing the session"));
    assert!(!help.contains("3 connection attempts in a row"));

    cli.ok(&["server", &url], None);

    // 1. Success without --handle.
    let ok_out = cli.ok(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("chosen-verify-pw-1\n"),
    );
    assert!(ok_out.contains("Email verified."));
    assert!(cli.state()["session"].is_null());

    // 2. 409 handle_taken explains retry with --handle, code stays usable, and password is read again.
    let conflict = cli.run(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("chosen-verify-pw-1\r\n"),
    );
    assert!(!conflict.status.success());
    let conflict_err = String::from_utf8_lossy(&conflict.stderr);
    assert!(conflict_err.contains("handle_taken"), "{conflict_err}");
    assert!(conflict_err.contains("--handle"), "{conflict_err}");
    assert!(
        conflict_err.contains("usable") || conflict_err.contains("valid"),
        "{conflict_err}"
    );
    assert!(conflict_err.contains("password"), "{conflict_err}");
    assert!(
        !conflict_err.contains("secret-server-detail"),
        "{conflict_err}"
    );
    assert!(cli.state()["session"].is_null());

    // 3. Retry with --handle and a different password succeeds.
    let retry_out = cli.ok(
        &[
            "verify",
            "--email",
            "alice@example.test",
            "483920",
            "--handle",
            "alice_2",
        ],
        Some("chosen-verify-pw-2\n"),
    );
    assert!(retry_out.contains("Email verified."));
    assert!(cli.state()["session"].is_null());

    // 4. Distinct 400 invalid_code vs 400 invalid_request.
    let bad_code = cli.run(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("chosen-verify-pw-1\n"),
    );
    assert!(!bad_code.status.success());
    assert!(String::from_utf8_lossy(&bad_code.stderr).contains("invalid_code"));

    let bad_req = cli.run(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("short\n"),
    );
    assert!(!bad_req.status.success());
    assert!(String::from_utf8_lossy(&bad_req.stderr).contains("invalid_request"));

    // 5. Missing stdin fails before making any HTTP request.
    let unused = TcpListener::bind("127.0.0.1:0").unwrap();
    unused.set_nonblocking(true).unwrap();
    let unused_url = format!("http://{}", unused.local_addr().unwrap());
    let offline_cli = Cli::new("verify-missing-stdin");
    offline_cli.ok(&["server", &unused_url], None);
    let missing_stdin =
        offline_cli.run(&["verify", "--email", "alice@example.test", "483920"], None);
    assert!(!missing_stdin.status.success());
    assert!(
        String::from_utf8_lossy(&missing_stdin.stderr)
            .contains("could not read a password line from stdin")
    );
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );

    // 6. Rejects extra/secret positional password argument without echoing it.
    let secret_arg = cli.run(
        &[
            "verify",
            "--email",
            "alice@example.test",
            "483920",
            "chosen-verify-pw-1",
        ],
        None,
    );
    assert!(!secret_arg.status.success());
    let secret_arg_err = String::from_utf8_lossy(&secret_arg.stderr);
    assert!(secret_arg_err.contains("usage: relay verify"));
    assert!(!secret_arg_err.contains("chosen-verify-pw-1"));

    thread.join().unwrap();
}

#[test]
fn new_client_against_old_server_shows_ignored_new_password_and_old_client_gets_invalid_request() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        sync::{Arc, Mutex},
        thread,
    };

    // Part 1: New client (C) against an old server that ignores unknown `new_password`
    // (PRO-014) and activates the provisional registration password P instead of Q.
    #[derive(serde::Deserialize)]
    struct OldVerifyBody {
        email: String,
        code: String,
    }
    #[derive(serde::Deserialize)]
    struct RegBody {
        handle: String,
        email: String,
        password: String,
    }
    #[derive(serde::Deserialize)]
    struct LoginBody {
        handle: String,
        password: String,
    }

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let old_url = format!("http://{}", listener.local_addr().unwrap());
    let stored_pw = Arc::new(Mutex::new(None::<(String, String, bool)>));
    let state_bg = stored_pw.clone();
    let old_server = thread::spawn(move || {
        // 4 requests: register(P), verify(Q -> ignored, 204), login(Q -> 401), login(P -> 200).
        for _ in 0..4 {
            let (mut socket, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut req_line = String::new();
            reader.read_line(&mut req_line).unwrap();
            let mut len = 0usize;
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line == "\r\n" {
                    break;
                }
                if let Some((k, v)) = line.trim_end().split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    len = v.trim().parse().unwrap();
                }
            }
            let mut buf = vec![0u8; len];
            reader.read_exact(&mut buf).unwrap();
            let path = req_line.split_whitespace().nth(1).unwrap();
            let (status, body) = match path {
                "/v1/auth/register" => {
                    let reg: RegBody = serde_json::from_slice(&buf).unwrap();
                    *state_bg.lock().unwrap() = Some((reg.handle, reg.email, false));
                    // Old server keeps provisional registration password P.
                    let _ = reg.password;
                    (202, String::new())
                }
                "/v1/auth/verify-email" => {
                    // Old server ignores `new_password` and verifies using old schema `{email, code}`.
                    let v: OldVerifyBody = serde_json::from_slice(&buf).unwrap();
                    assert_eq!(v.code, "483920");
                    let mut guard = state_bg.lock().unwrap();
                    let row = guard.as_mut().unwrap();
                    assert_eq!(row.1, v.email);
                    row.2 = true;
                    (204, String::new())
                }
                "/v1/auth/login" => {
                    let l: LoginBody = serde_json::from_slice(&buf).unwrap();
                    let guard = state_bg.lock().unwrap();
                    let row = guard.as_ref().unwrap();
                    if row.0 == l.handle && row.2 && l.password == "provisional-reg-pw" {
                        (200, login("2099-12-08T00:00:00Z").to_string())
                    } else {
                        (
                            401,
                            json!({"code":"invalid_credentials","message":"invalid credentials"})
                                .to_string(),
                        )
                    }
                }
                other => panic!("unexpected path {other}"),
            };
            write!(
                socket,
                "HTTP/1.1 {status} Test\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    });

    let cli = Cli::new("old-server-danger");
    cli.ok(&["server", &old_url], None);
    cli.ok(
        &["register", "alice", "alice@example.test"],
        Some("provisional-reg-pw\n"),
    );
    // New client sends `new_password = chosen-new-pw`, receives 204, and thinks Q was set!
    let verify_out = cli.ok(
        &["verify", "--email", "alice@example.test", "483920"],
        Some("chosen-new-pw\n"),
    );
    assert!(verify_out.contains("Email verified."));
    // Danger demonstrated: logging in with chosen Q fails, while provisional P still succeeds!
    let login_q = cli.run(&["login", "alice"], Some("chosen-new-pw\n"));
    assert!(!login_q.status.success());
    assert!(String::from_utf8_lossy(&login_q.stderr).contains("invalid_credentials"));
    let login_p = cli.ok(&["login", "alice"], Some("provisional-reg-pw\n"));
    assert!(login_p.contains("Logged in."));
    old_server.join().unwrap();

    // Part 2: Old client omitting `new_password` against the new server contract gets invalid_request.
    let old_client_payload = br#"{"email":"alice@example.test","code":"483920"}"#;
    let err =
        serde_json::from_slice::<relay_protocol::http::VerifyEmailRequest>(old_client_payload)
            .unwrap_err();
    assert!(err.to_string().contains("new_password"));
}

#[test]
fn piped_password_preserves_lf_crlf_whitespace_and_eof_across_all_four_commands() {
    use std::net::TcpListener;

    let lf_pw = "  inner  lf\tpw  ";
    let crlf_pw = "\t outer  crlf  ";
    let eof_pw = "  no-newline  pw ";

    let (url, thread) = server(vec![
        exchange(
            "POST",
            "/v1/auth/register",
            json!({"handle":"alice","email":"alice@example.test","password":lf_pw}),
            None,
            202,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/login",
            json!({"handle":"alice","password":crlf_pw,"device":{"platform":"android","name":"relay-cli"}}),
            None,
            200,
            login("2099-12-08T00:00:00Z"),
        ),
        exchange(
            "POST",
            "/v1/auth/verify-email",
            json!({"email":"alice@example.test","code":"483920","new_password":lf_pw}),
            None,
            204,
            Value::Null,
        ),
        exchange(
            "POST",
            "/v1/auth/password-reset/confirm",
            json!({"email":"alice@example.test","code":"720145","new_password":eof_pw}),
            None,
            204,
            Value::Null,
        ),
    ]);

    let cli = Cli::new("piped-passwords");
    cli.ok(&["server", &url], None);
    for (args, input) in [
        (
            vec!["register", "alice", "alice@example.test"],
            format!("{lf_pw}\n"),
        ),
        (vec!["login", "alice"], format!("{crlf_pw}\r\n")),
        (
            vec!["verify", "--email", "alice@example.test", "483920"],
            format!("{lf_pw}\nsecond line ignored\n"),
        ),
        (
            vec!["reset-password", "--email", "alice@example.test", "720145"],
            eof_pw.to_owned(),
        ),
    ] {
        let out = cli.run(&args, Some(&input));
        assert!(out.status.success());
        assert_eq!(out.stderr, b"Password (stdin): ");
    }
    thread.join().unwrap();

    // Empty piped stdin (EOF) fails with zero HTTP requests for all four commands.
    let unused = TcpListener::bind("127.0.0.1:0").unwrap();
    unused.set_nonblocking(true).unwrap();
    let unused_url = format!("http://{}", unused.local_addr().unwrap());
    let eof_cli = Cli::new("piped-eof");
    eof_cli.ok(&["server", &unused_url], None);
    for args in [
        vec!["register", "alice", "alice@example.test"],
        vec!["login", "alice"],
        vec!["verify", "--email", "alice@example.test", "483920"],
        vec!["reset-password", "--email", "alice@example.test", "720145"],
    ] {
        let out = eof_cli.run(&args, Some(""));
        assert!(!out.status.success());
        assert_eq!(
            out.stderr,
            b"Password (stdin): could not read a password line from stdin\n"
        );
    }
    assert_eq!(
        unused.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
