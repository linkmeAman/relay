# ADR-026: Android SQLCipher Crypto Provider = Vendored OpenSSL

- **Status:** Accepted (by the project owner, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner

## Context

ADR-010 requires the device database to use SQLCipher with the key managed by platform secure storage, and CE-019/SEC-026 require SQLCipher-backed `relay-storage`. The G1 build spike (`spike/build`, `docs/spikes/notes/build-agent-results.md`) proved the Apple path and exposed an Android blocker:

- On Apple targets, `rusqlite 0.43.0` `bundled-sqlcipher` compiles and links SQLCipher via CommonCrypto (`-DSQLCIPHER_CRYPTO_CC`, `Security.framework`/`CoreFoundation`), with no OpenSSL dependency; the local host build, SQLCipher round-trip test, and CI `ios-sqlcipher` job passed (build-agent-results.md:100, 109).
- On Android/non-Apple targets, `libsqlite3-sys 0.40.0` defaults SQLCipher to the OpenSSL crypto provider and emits `-lcrypto`; there is no OpenSSL-free bundled feature in `rusqlite 0.43.0` (only `bundled-sqlcipher` and `bundled-sqlcipher-vendored-openssl`, and the latter enables `openssl-sys/vendored`) (build-agent-results.md:100, 112-114, 132-134). The blanket OpenSSL ban in `deny.toml` therefore blocked the Android SQLCipher path.
- CI run `47864126493` confirmed `ios-sqlcipher` passed while `android-sqlcipher` failed before compile due an invalid `cargo-ndk` action ref; the workflow ref was fixed on the spike branch, but the Android crypto-provider choice remained an owner decision (build-agent-results.md:7, 101-103, 118-135).
- On-device bridge spike run evidence: `docs/spikes/notes/bridge-device-run.md` on `spike/bridge` is pending PV1 results (file not present at time of this ADR).

The owner decision was required to unblock Android SQLCipher without weakening transport TLS policy (SEC-023, CE-048) or crate ownership (ARC-014).

## Decision

Owner decision (FINAL, 2026-12-08; recorded, not re-decided):

1. On Android, SQLCipher in `relay-storage` uses `rusqlite` feature `bundled-sqlcipher-vendored-openssl`. OpenSSL is compiled from source via `openssl-src` and statically linked into the app's native library.
2. On Apple platforms, `relay-storage` keeps `bundled-sqlcipher` (CommonCrypto).
3. OpenSSL (`openssl` / `openssl-sys`) is allowed ONLY as SQLCipher's crypto provider inside `relay-storage` for Android targets (the `libsqlite3-sys` build dependency chain). Network TLS stays rustls everywhere (SEC-023, CE-048). No other crate may use `openssl` or `openssl-sys`.
4. `deny.toml` (root and governance enforcement copy) replaces the blanket OpenSSL ban with wrappers that allow `openssl-sys` only under `libsqlite3-sys` and `openssl` only under `openssl-sys`, with an ADR-026 comment. Every other TLS/crypto ban remains.
5. Governance rules are updated minimally to record the platform-specific SQLCipher provider: SEC-026 and CE-019 name the approved per-platform `rusqlite` feature; ARC-014 records the Android-only OpenSSL build-dependency exception while keeping network TLS rustls-only.

## Consequences

- **Positive:** Unblocks Android SQLCipher using the upstream `rusqlite`/`libsqlite3-sys`/`openssl-sys` build path; keeps Apple on CommonCrypto with no OpenSSL; preserves rustls-only network TLS and narrow crate ownership.
- **Negative:** Android builds require a C toolchain capable of compiling OpenSSL from source (`perl`/`make` via `openssl-src`), increasing build time and CI image requirements. Statically linked OpenSSL increases Android native binary size and adds OpenSSL CVE surface that must be monitored via `cargo audit`/advisories.
- **Licensing:** OpenSSL 3 is Apache-2.0 (already allowed by `deny.toml`); `openssl-src` license must remain in the allow list when the dependency is added (verify at G5 when `relay-storage` is created). The `sqlcipher-src` license note from the build spike (`MIT AND BSD-3-Clause AND blessing AND WTFPL`, not currently in the allow list) is a G5 item; do not widen the license allow list in this ADR.
- **Follow-up:** G5 `relay-storage` crate creation must use the platform-conditional `rusqlite` feature, keep `openssl-sys` out of direct deps, and confirm the deny/license audit passes in CI with the real dependency graph.

## Alternatives considered

- **Option A (chosen shape):** `bundled-sqlcipher-vendored-openssl` / vendored OpenSSL for Android. Chosen by owner; uses upstream support, static link, no system OpenSSL.
- **Option B:** Prebuilt/vendor OpenSSL or BoringSSL for Android NDK (`OPENSSL_DIR`) or custom libtomcrypt build. Rejected for now: more bespoke build plumbing and/or license/policy surface.
- **Option C:** Evaluate `sqlx-sqlite` or defer Android SQLCipher to a later phase. Rejected: would delay or weaken the G1/G5 storage path.

## Revisit when

- A rustls-compatible SQLCipher crypto backend becomes supported by `rusqlite`/`libsqlite3-sys` on Android, allowing removal of the OpenSSL exception.
- OpenSSL CVE or build-toolchain cost becomes unacceptable for Android release builds.
- `relay-storage` is created at G5 and the real dependency/license graph is audited.

## Related rules

- `docs/governance/02_architecture.md` (`ARC-014`, `ARC-005`)
- `docs/governance/06_client_engine.md` (`CE-002`, `CE-019`, `CE-048`)
- `docs/governance/09_security_privacy.md` (`SEC-023`, `SEC-026`)
- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-009`)
