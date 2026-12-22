#![allow(clippy::unwrap_used)]

use std::{fs, process::Command};

#[test]
fn startup_config_validation() {
    let path =
        std::env::temp_dir().join(format!("relay-invalid-startup-{}.json", std::process::id()));
    fs::write(&path, "invalid key configuration").unwrap();
    let values = [
        ("RELAY_BIND_ADDR", "127.0.0.1:8080"),
        (
            "RELAY_DATABASE_URL",
            "postgres://relay:relay-dev-only@127.0.0.1:55432/relay_b",
        ),
        ("RELAY_DB_MAX_CONNECTIONS", "10"),
        ("RELAY_PUBLIC_BASE_URL", "https://relay.example"),
        ("RELAY_SMTP_URL", "smtp://localhost:1025"),
        ("RELAY_SMTP_FROM", "Relay <no-reply@localhost>"),
        ("RELAY_TOKEN_KEYS_FILE", path.to_str().unwrap()),
    ];
    for (key, _) in values {
        if key == "RELAY_DB_MAX_CONNECTIONS" {
            continue;
        }
        let output = Command::new(env!("CARGO_BIN_EXE_relay-server"))
            .envs(values)
            .env_remove(key)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(key),
            "missing {key}"
        );
        assert!(output.stdout.is_empty());
    }
    for (key, value, expected) in [
        ("RELAY_BIND_ADDR", "invalid", "RELAY_BIND_ADDR"),
        ("RELAY_METRICS_ADDR", "invalid", "RELAY_METRICS_ADDR"),
        ("RELAY_METRICS_ADDR", "", "RELAY_METRICS_ADDR"),
        ("RELAY_DATABASE_URL", "invalid", "RELAY_DATABASE_URL"),
        ("RELAY_DB_MAX_CONNECTIONS", "0", "RELAY_DB_MAX_CONNECTIONS"),
        (
            "RELAY_DB_MAX_CONNECTIONS",
            "201",
            "RELAY_DB_MAX_CONNECTIONS",
        ),
        (
            "RELAY_DB_MAX_CONNECTIONS",
            "abc",
            "RELAY_DB_MAX_CONNECTIONS",
        ),
        (
            "RELAY_PUBLIC_BASE_URL",
            "ftp://example.com",
            "RELAY_PUBLIC_BASE_URL",
        ),
        ("RELAY_SMTP_URL", "invalid", "invalid email configuration"),
        ("RELAY_SMTP_FROM", "invalid", "RELAY_SMTP_FROM"),
        (
            "RELAY_TOKEN_KEYS_FILE",
            path.to_str().unwrap(),
            "invalid token key configuration",
        ),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_relay-server"))
            .envs(values)
            .env(key, value)
            .output()
            .unwrap();
        assert!(!output.status.success());
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected),
            "invalid {key}"
        );
        assert!(output.stdout.is_empty());
    }
    fs::remove_file(path).unwrap();
}
