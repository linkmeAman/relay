# SQLCipher dependency review

WF-018 review for the `relay-storage` encrypted local database (CE-019, SEC-026). Accepted ADR-026 selects `rusqlite` with `bundled-sqlcipher` on Apple and `bundled-sqlcipher-vendored-openssl` on Android (WF-019). `sqlcipher-src` supplies the bundled database sources; `openssl-src` supplies Android's statically linked SQLCipher crypto provider, not network TLS (ARC-014, CE-048).

| Dependency | Locked version | Licence and maintenance |
|---|---|---|
| `rusqlite` | 0.43.0 | MIT; maintained at [rusqlite/rusqlite](https://github.com/rusqlite/rusqlite). |
| `sqlcipher-src` | 420.0.0+sqlcipher-4.20.0-sqlite-3.54.1-libtomcrypt-1.18.2 | MIT AND BSD-3-Clause AND blessing AND WTFPL; maintained at [LucaCappelletti94/sqlcipher-src](https://github.com/LucaCappelletti94/sqlcipher-src). `blessing` is SQLite's public-domain dedication and WTFPL covers bundled libtomcrypt. |
| `openssl-src` | 300.6.1+3.6.3 | Crate MIT/Apache-2.0; bundled OpenSSL 3 Apache-2.0. Maintained at [alexcrichton/openssl-src-rs](https://github.com/alexcrichton/openssl-src-rs). |

Versions are from `Cargo.lock`; ongoing upstream activity has not been independently verified in this offline review. On 2026-12-09 the owner approved the crate-scoped `sqlcipher-src` licence exception for `blessing` and `WTFPL` in both deny configurations; the exception is not a global allowance. The remaining licences are covered by the existing policy (WF-020, SEC-041).

**Advisories:** `cargo deny check advisories` could not acquire the advisory database lock: advisory DB not writable in sandbox, captain verifies. `cargo audit --no-fetch` exited successfully using the cached database, with two workspace-wide unmaintained warnings (`astral-tokio-tar` and `chrono`) and a crates.io index lock warning; it does not replace the captain's current advisory check (WF-020, SEC-041).

**Mobile support:** Android uses the NDK `arm64-v8a` cross-compile and vendored OpenSSL; Apple uses CommonCrypto through `bundled-sqlcipher`, as recorded and tested in ADR-026. Android build results are reported with this change; on-device verification remains a release gate.
