# Build Spike — Agent Results (`spike/build`, `REL-012`, `REL-013`, `DEC-018`)

> Copied from origin/spike/build@8708519 (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/build; they are absent from main.

- **Spike:** Week 3 Build Spike (`docs/spikes/build-spike.md`)
- **Branch:** `spike/build` (`WF-004`: throwaway branch, never merged to `main`)
- **Date:** 2026-12-07
- **Time box:** 6 hours total (`docs/spikes/build-spike.md:48`); agent implementation & local verification ~35 minutes
- **Result:** **PARTIAL (local host build + SQLCipher test + linkage inspection PASS; Android/iOS CI cross-compile pending push to remote; critical Android OpenSSL linkage risk identified in `libsqlite3-sys` 0.40.0)**

## 1. Goal & Exit Criteria (`prj-docs/01_project_plan.md:94-100`, `docs/governance/12_release_gates.md:113-128`)

- **Goal:** Prove Rust cross-compiles for Android and iOS targets in CI, including SQLCipher (`REL-012`), ahead of `relay-core` / `relay-storage` production code (`DEC-018`). (`ADR-018` / `REL-013` runtime ownership is owned by the bridge spike.)
- **Exit criteria (`REL-012`):**
  - CI cross-compiles client engine / SQLCipher probe crate for Android + iOS targets without errors.
  - Build spike notes linked in `docs/gates/G1.md` (captain-owned at Gate G1).
  - `ADR-018` confirmed or superseded as `Accepted` (`REL-013`, `DEC-019`).

## 2. Deliverables Created on `spike/build`

1. `spikes/build/sqlcipher-probe/Cargo.toml` & `spikes/build/sqlcipher-probe/Cargo.lock`
   - Standalone crate with its own `[workspace]` table so it stays outside root `Cargo.toml` (`members = ["crates/*", "server/*"]`) and never breaks `check_architecture.py` or workspace builds.
   - Crates added for spike (outside root workspace, `SBU.md` authorized):
     - `rusqlite = "0.43.0"` (`features = ["bundled-sqlcipher"]`): SQLite + bundled SQLCipher probe per `prj-docs/03_technology_stack.md:48` and `SBU.md`.
     - Transitive locked crates (`Cargo.lock`, 23 packages total, offline-cached): `libsqlite3-sys = "0.40.0"`, `sqlcipher-src = "420.0.0+sqlcipher-4.20.0-sqlite-3.54.1-libtomcrypt-1.18.2"`, `cc = "1.13.0"`, `hashlink = "0.12.2"`, `bitflags = "2.13.2"`, `fallible-iterator = "0.3.0"`, `fallible-streaming-iterator = "0.1.9"`, `smallvec = "1.16.6"`, `sqlite-wasm-rs = "0.6.3"` (declared in lockfile from `rusqlite`'s default feature graph; unused on native targets).
   - Enforces `#![forbid(unsafe_code)]`, `unwrap_used = "deny"`, `expect_used = "deny"`, `panic = "deny"` (`CE-003`).
2. `spikes/build/sqlcipher-probe/src/lib.rs`
   - `open_encrypted(path, key)` opens a SQLCipher database via `PRAGMA key`, reads `PRAGMA cipher_version`, and creates a `probe` table.
   - Unit test `encrypted_db_roundtrips_and_rejects_wrong_or_missing_key` verifies:
     - `PRAGMA cipher_version` is non-empty.
     - On-disk database bytes do NOT start with plaintext `SQLite format 3\0`.
     - Querying without a key fails.
     - Opening with a wrong key fails.
     - Re-opening with the correct key reads back the inserted row.
3. `.github/workflows/spike-build.yml`
   - Triggered on `push` to `spike/build` and `workflow_dispatch`.
   - Pins Rust `1.100.1` (`WF-022`, matching `rust-toolchain.toml`).
   - `android-sqlcipher` (`ubuntu-latest`): installs targets `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`, installs `cargo-ndk`, checks fmt/clippy/host test, runs `cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 check/build --locked --release` and `cargo ndk -t arm64-v8a test --no-run --locked`, and inspects sizes & `readelf -d` for absence of OpenSSL.
   - `ios-sqlcipher` (`macos-latest`): installs targets `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios`, checks fmt/clippy/host test, runs `cargo check/build --locked --release --target ...`, and inspects staticlib sizes, `xcrun lipo -info`, and `nm -gU` SQLCipher symbols.

## 3. Commands Run Locally & Real Output

### Toolchain & Environment Checks
```text
$ rustc --version
rustc 1.100.1 (20ddd0171 2026-11-25)
$ cargo --version
cargo 1.100.1 (3acc79c0c 2026-11-05)
$ rustup target list --installed
aarch64-apple-darwin
$ which cargo-ndk cargo-deny sqlx flutter xcrun xcodebuild
cargo-ndk not found
$HOME/.cargo/bin/cargo-deny
$HOME/.cargo/bin/sqlx
<redacted>/flutter/bin/flutter
/usr/bin/xcrun
/usr/bin/xcodebuild
$ xcodebuild -version
xcode-select: error: tool 'xcodebuild' requires Xcode, but active developer directory '/Library/Developer/CommandLineTools' is a command line tools instance
$ flutter --version
Flutter 3.50.2 • channel stable • https://github.com/flutter/flutter.git
Tools • Dart 3.14.2 • DevTools 2.61.0
```

### Offline Build, Lint, Test & Artifact Inspection (`spikes/build/sqlcipher-probe`)
```text
$ CARGO_NET_OFFLINE=true cargo fmt --check
(exit 0)
$ CARGO_NET_OFFLINE=true cargo clippy --locked --all-targets -- -D warnings
    Checking sqlcipher-probe v0.1.0 (<workspace>/spikes/build/sqlcipher-probe)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.47s
$ CARGO_NET_OFFLINE=true cargo test --locked -- --nocapture
running 1 test
test tests::encrypted_db_roundtrips_and_rejects_wrong_or_missing_key ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.51s
$ CARGO_NET_OFFLINE=true cargo build --locked --release
    Finished `release` profile [optimized] target(s) in 2.75s
$ ls -lh target/release/libsqlcipher_probe*
-rw-r--r--@ 1 <redacted>  staff    21M Dec  7 21:35 target/release/libsqlcipher_probe.a
-rw-r--r--@ 1 <redacted>  staff    44K Dec  7 21:35 target/release/libsqlcipher_probe.rlib
$ otool -L target/debug/build/sqlcipher-probe/66331a771a1536d7/out/sqlcipher_probe-66331a771a1536d7
	/System/Library/Frameworks/Security.framework/Versions/A/Security (compatibility version 1.0.0, current version 62460.40.78)
	/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation (compatibility version 150.0.0, current version 5027.1.8)
	/usr/lib/libSystem.B.dylib (compatibility version 1.0.0, current version 1359.40.3)
$ nm -gU target/release/libsqlcipher_probe.a | grep -E "sqlcipher|sqlite3_key|ltc_" | head -n 20
66162a3122f1a88d-sqlcipher.o:
000000000001eec0 T _sqlcipherCodecAttach
000000000000c5fc T _sqlcipherCodecGetKey
000000000000c008 T _sqlcipherPagerCodec
000000000000c000 T _sqlcipherPagerGetCodec
000000000000beec T _sqlcipherPagerSetCodec
0000000000019104 T _sqlcipher_cc_setup
...
```

## 4. Hypotheses & `verify` Marker Resolution

| Plan item (`docs/spikes/build-spike.md`) | Status | Evidence |
|---|---|---|
| Hypothesis 1: Mobile targets install offline (`verify: cached rustup targets`) | **DISPROVEN locally** | `rustup target list --installed` has only `aarch64-apple-darwin`. All 6 mobile triples (`aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`, `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios`) are confirmed present in `rustup target list` on Rust `1.100.1`, but must be downloaded by CI/owner. |
| Hypothesis 2: `rusqlite` `bundled-sqlcipher` cross-links without OpenSSL (`verify: linker flags; OpenSSL not required`) | **PROVEN on Apple; CRITICAL RISK on Android** | Inspected `libsqlite3-sys-0.40.0/build.rs:190-273`: on Apple (`host.contains("apple") && target.contains("apple")`), it passes `-DSQLCIPHER_CRYPTO_CC` and links `-framework Security` and `-framework CoreFoundation` (confirmed by `_sqlcipher_cc_setup` and `otool -L`). On non-Apple targets (Android) without `OPENSSL_DIR` or `bundled-sqlcipher-vendored-openssl`, `build.rs:271` emits `cargo:rustc-link-lib=dylib=crypto` and `sqlcipher.c:110888` defaults to `SQLCIPHER_CRYPTO_OPENSSL`. Android NDK has no system `libcrypto.so`, so `android-sqlcipher` in CI is expected to fail unless a fallback decision is made (see §5). Also note `sqlcipher-src` declares license `MIT AND BSD-3-Clause AND blessing AND WTFPL`, which is not in root `deny.toml` allowlist yet (`G5` item when `relay-storage` joins workspace). |
| Hypothesis 3: macOS runner with Xcode for iOS CI (`verify: gate-w0.sh / CI job`) | **PARTIAL (`verify` in CI)** | `.github/workflows/spike-build.yml` defines `ios-sqlcipher` on `macos-latest` and `android-sqlcipher` on `ubuntu-latest`. Cannot verify until pushed to GitHub remote (`origin` currently has no remote URL / CI run). |
| Procedure 1: Exact rustup triples (`verify: exact triples`) | **RESOLVED** | Confirmed via `rustup target list`: `aarch64-linux-android`, `armv7-linux-androideabi`, `x86_64-linux-android`, `aarch64-apple-ios`, `aarch64-apple-ios-sim`, `x86_64-apple-ios`. |
| Procedure 2: Android NDK & Xcode versions (`verify: versions`) | **PARTIAL (`verify`)** | Locally: `cargo-ndk` absent; Xcode.app absent (`CommandLineTools` only). CI runner NDK (`$ANDROID_NDK_LATEST_HOME`) and Xcode versions remain `verify` from first CI run. |
| Procedure 3: Workspace members (`verify: workspace members`) | **RESOLVED** | Root `Cargo.toml` has `members = ["crates/*", "server/*"]` (`relay-domain`, `relay-protocol`, `relay-server`). `relay-storage` does not exist yet. |
| Procedure 4: SQLCipher compiler flags & binary size (`verify: flags`) | **RESOLVED locally; `verify` on targets** | Flags in `libsqlite3-sys-0.40.0/build.rs:191-280`: `-DSQLITE_HAS_CODEC`, `-DSQLITE_TEMP_STORE=2` (`=3` on Android), `-DSQLITE_EXTRA_INIT=sqlcipher_extra_init`, `-DSQLITE_EXTRA_SHUTDOWN=sqlcipher_extra_shutdown`, `-DHAVE_STDINT_H=1`, `-DSQLCIPHER_CRYPTO_CC` (Apple). Local `libsqlcipher_probe.a` = `21M` unstripped. Android/iOS target sizes remain `verify`. |

## 5. Risks, Fallbacks & What Needs Owner / CI Action

- **Proven locally (`aarch64-apple-darwin`):** `rusqlite 0.43.0` (`bundled-sqlcipher`) compiles offline, embeds SQLCipher `4.20.0` (SQLite `3.54.1`) backed by Apple CommonCrypto (`Security.framework`), encrypts DB files on disk without OpenSSL, and rejects unkeyed or wrong-key readers.
- **Not yet proven (needs CI / owner machine):**
  1. Actual cross-compilation on `ubuntu-latest` (`cargo-ndk`, Android NDK) and `macos-latest` (Xcode, iOS SDKs).
  2. **Android crypto-provider blocker (`DEC-020` risk):** Because `libsqlite3-sys` 0.40.0 emits `dylib=crypto` on non-Apple targets instead of compiling `sqlcipher-src`'s `LIBTOMCRYPT_SOURCES`, `android-sqlcipher` in `spike-build.yml` is expected to fail linking `libcrypto` unless the owner decides on a path via ADR (`DEC-001`, `DEC-020`):
     - Option A: Prebuild/vendor OpenSSL or BoringSSL for Android NDK (`OPENSSL_DIR`) or use `bundled-sqlcipher-vendored-openssl` (requires amending `deny.toml` OpenSSL ban via ADR).
     - Option B: Custom `build.rs` or alternative crate compiling `sqlcipher-src` with `-DSQLCIPHER_CRYPTO_LIBTOMCRYPT` (`LIBTOMCRYPT_SOURCES`), and adding `WTFPL`/`blessing` or an exception to `deny.toml` via ADR.
     - Option C: Evaluate `sqlx-sqlite` (`prj-docs/03_technology_stack.md:48`) or defer Android SQLCipher to Phase 2 (`docs/spikes/build-spike.md:41`).
  3. **iOS / Android physical device & simulator execution** (belongs with `bridge` / `mobile` build integration).
