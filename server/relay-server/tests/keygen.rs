#![allow(clippy::unwrap_used, clippy::expect_used)]

use relay_server::modules::auth::TokenKeyring;
use std::{fs, os::unix::fs::PermissionsExt, process::Command};

#[test]
fn keygen_creates_private_loadable_file_without_overwriting() {
    let path = std::env::temp_dir().join(format!("relay-keygen-{}.json", std::process::id()));
    let output = Command::new(env!("CARGO_BIN_EXE_relay-server"))
        .arg("keygen")
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    assert!(TokenKeyring::from_file(&path).is_ok());
    let original = fs::read(&path).unwrap();
    let second = Command::new(env!("CARGO_BIN_EXE_relay-server"))
        .arg("keygen")
        .arg(&path)
        .output()
        .unwrap();
    assert!(!second.status.success());
    assert_eq!(fs::read(&path).unwrap(), original);
    fs::remove_file(path).unwrap();
}
