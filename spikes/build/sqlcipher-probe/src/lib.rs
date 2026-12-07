//! Minimal SQLCipher probe crate for the Relay Week 3 build spike (REL-012).
//!
//! Verifies that `rusqlite` with `bundled-sqlcipher` compiles, links without
//! OpenSSL, encrypts a SQLite database on disk, and rejects unkeyed or
//! wrong-key readers.

use std::path::Path;

use rusqlite::{Connection, Result};

/// Opens (or creates) a SQLCipher-encrypted database at `path` using `key`,
/// ensures the probe table exists, and returns the runtime `cipher_version`.
pub fn open_encrypted(path: &Path, key: &str) -> Result<(Connection, String)> {
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "key", key)?;
    let cipher_version: String =
        conn.pragma_query_value(None, "cipher_version", |row| row.get(0))?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS probe (id INTEGER PRIMARY KEY, note TEXT NOT NULL);",
    )?;
    Ok((conn, cipher_version))
}

#[cfg(test)]
mod tests {
    use super::open_encrypted;
    use rusqlite::Connection;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempDb {
        path: PathBuf,
    }

    impl TempDb {
        fn new(label: &str) -> Self {
            let n = COUNTER.fetch_add(1, Ordering::Relaxed);
            let mut path = std::env::temp_dir();
            path.push(format!(
                "relay-sqlcipher-probe-{label}-{}-{n}.db",
                std::process::id()
            ));
            let _ = std::fs::remove_file(&path);
            Self { path }
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
        }
    }

    #[test]
    fn encrypted_db_roundtrips_and_rejects_wrong_or_missing_key()
    -> Result<(), Box<dyn std::error::Error>> {
        let db = TempDb::new("roundtrip");
        let correct_key = "spike-probe-passphrase-not-a-prod-secret";

        let (conn, cipher_version) = open_encrypted(&db.path, correct_key)?;
        assert!(
            !cipher_version.trim().is_empty(),
            "PRAGMA cipher_version must return a non-empty SQLCipher version"
        );
        conn.execute("INSERT INTO probe (note) VALUES (?1)", ["hello-sqlcipher"])?;
        drop(conn);

        // Plaintext magic header must NOT be present on disk.
        let bytes = std::fs::read(&db.path)?;
        assert!(
            !bytes.starts_with(b"SQLite format 3\0"),
            "encrypted database must not start with plaintext SQLite header"
        );

        // Opening without a key must fail when querying schema/data.
        let unkeyed = Connection::open(&db.path)?;
        assert!(
            unkeyed
                .query_row("SELECT note FROM probe LIMIT 1", [], |r| {
                    r.get::<_, String>(0)
                })
                .is_err(),
            "reading encrypted database without a key must fail"
        );

        // Opening with a wrong key must fail.
        assert!(
            open_encrypted(&db.path, "wrong-key").is_err(),
            "opening encrypted database with wrong key must fail"
        );

        // Re-opening with the correct key succeeds and returns the stored row.
        let (reopened, _) = open_encrypted(&db.path, correct_key)?;
        let note: String =
            reopened.query_row("SELECT note FROM probe LIMIT 1", [], |r| r.get(0))?;
        assert_eq!(note, "hello-sqlcipher");
        Ok(())
    }
}
