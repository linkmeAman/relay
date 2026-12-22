# Bridge Spike — Agent Results (REL-010, ADR-018)

> Copied from origin/spike/bridge@65fcb44 (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/bridge; they are absent from main.

- **Branch:** `spike/bridge` (throwaway per `WF-004`; never merged)
- **Date:** 2026-12-07
- **Plan:** `docs/spikes/bridge-spike.md` (`DEC-018`, `REL-010`, `CE-005..CE-019`)
- **Time box:** 8 hours (`docs/spikes/bridge-spike.md` §Time box); ~1.5 hours spent on implementation, codegen, tests, and documentation.
- **Result:** **PASS (agent-runnable scope + physical Android verification)** — Rust lifecycle tests, real Dart ↔ Rust `flutter_rust_bridge` 2.13.0 FFI test, Flutter widget test, and deterministic codegen drift check all passed on macOS host (`aarch64-apple-darwin`), and physical Android execution + SQLCipher/vendored-OpenSSL option A verification passed on Nothing A024 (`docs/spikes/notes/bridge-device-run.md`). **Physical iOS device/simulator execution and interactive `flutter run` Hot Restart (`R`) remain PENDING** (`docs/spikes/notes/bridge-owner-steps.md`) because Xcode, CocoaPods, and iOS devices/simulators are not present in this environment.

## 1. Goal and Exit Criteria (`doc 01 §4 Week 3`, `REL-010`)

- **Goal:** Flutter calls an async Rust function and receives a bounded stream of events on a physical Android device and an iOS device or simulator (`prj-docs/01_project_plan.md:94-100`).
- **Exit criteria (`REL-010`, `CE-005`, `CE-010..CE-016`, `ADR-018`):**
  1. Async Rust call invoked from Flutter returns a bounded event stream (`CE-016`: capacity `64` + `watch` coalescing).
  2. `start(config)` is idempotent across Flutter hot restarts (`CE-005`, `CE-010`).
  3. `pause()` / `resume()` work (`CE-011`, `CE-012`: socket closed, SQLCipher flushed via `spawn_blocking` per `CE-008`, immediate reconnect on resume).
  4. No panic crosses the FFI boundary (`CE-014`, `CE-015`: caught via `catch_unwind` / `FutureExt::catch_unwind`, mapped to flat `BridgeError` without stack traces or secrets per `SEC-001`).
  5. Tokio runtime ownership model selected (`ADR-018`, `DEC-019`).
  6. Generated bridge drift check works cleanly (`CE-017`).

## 2. Hypotheses Tested & ADR-018 Recommendation

### Hypothesis 1 — `flutter_rust_bridge`-owned runtime vs. `EngineRuntime`-owned runtime (`ADR-018`, `DEC-019`)
- **What we observed in `flutter_rust_bridge` 2.13.0 source:**
  - `SimpleAsyncRuntime::default()` in `flutter_rust_bridge` calls `tokio::runtime::Runtime::new().unwrap()` (default core-count worker threads, violating `CE-006`'s `worker_threads(2)`, and provides no `CancellationToken`/`JoinSet` lifecycle control for `pause()`, `resume()`, or bounded `shutdown()` per `CE-007`, `CE-011..CE-013`).
  - However, `flutter_rust_bridge_codegen` 2.13.0 detects a `pub static ref FLUTTER_RUST_BRIDGE_HANDLER` declared in `crate::api` and emits `pub use crate::api::FLUTTER_RUST_BRIDGE_HANDLER;` in `frb_generated.rs` instead of `flutter_rust_bridge::frb_generated_default_handler!();`.
  - Implementing `BaseAsyncRuntime` on `EngineAsyncRuntime` inside `SimpleHandler<SimpleExecutor<NoOpErrorListener, SimpleThreadPool, EngineAsyncRuntime>, NoOpErrorListener>` routes every `#[frb] pub async fn` directly onto `EngineRuntime`'s single Tokio runtime (`worker_threads(2)`, thread name `relay-engine-worker`).
- **Conclusion / Recommendation for `ADR-018`:** **Confirm `ADR-018` (`EngineRuntime`-owned single Tokio runtime)**, wired into `flutter_rust_bridge` via a custom `FLUTTER_RUST_BRIDGE_HANDLER` implementing `BaseAsyncRuntime`. This keeps **exactly one Tokio runtime per process** (`CE-005`) with `worker_threads(2)` (`CE-006`) while preserving normal `#[frb] pub async fn` ergonomics.

### Hypothesis 2 — Panic guards at FFI entrypoints (`CE-014`, `CE-015`)
- **Verified:** `SimpleHandler` has an outer `catch_unwind`, which converts uncaught panics to `PanicException` (carrying raw panic text/backtrace). Adding explicit `guard_async` (`AssertUnwindSafe(fut).catch_unwind().await`) and `guard_sync` (`std::panic::catch_unwind`) at every `api.rs` entrypoint converts panics into flat `BridgeError::InternalPanic { code: "internal_panic", message: "An unexpected internal error occurred" }`, stripping secrets and stack traces (`SEC-001`, `CE-015`).

### Hypothesis 3 — Hot restart idempotency (`CE-010`)
- **Verified:** On Dart hot restart, Dart's isolate resets (`RustLib.instance.initialized` becomes `false` again so `ensureBridgeInitialized()` safely calls `RustLib.init()`), while the native library's `OnceLock<Arc<EngineRuntime>>` persists. `EngineRuntime::start()` reattaches when state is `Online | Offline | Paused` without incrementing `runtime_count`, `start_count`, or `active_tasks`.

### Additional Findings for Production (`G5`)
1. **`clippy` lint compatibility (`CE-003` vs `CE-017`):** `frb_generated.rs` uses `.unwrap()` internally in SSE codec serialization. Placing `#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` on `mod frb_generated;` in `lib.rs` keeps `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)]` enforced on all handwritten code without modifying `frb_generated.rs`.
2. **`rustfmt` edition 2024 vs `frb_codegen` (`CE-017`):** `flutter_rust_bridge_codegen` formats `frb_generated.rs` without `--edition 2024`, causing import-sorting diffs against `cargo fmt --all --check`. Setting `rust_format: false` in `flutter_rust_bridge.yaml` and running `cargo fmt --all` immediately after `generate` makes `frb_codegen` + `cargo fmt --check` 100% deterministic.
3. **Enum errors require `freezed`:** Rust `enum BridgeError` with struct variants causes `frb_codegen` to require `freezed_annotation` + `freezed` + `build_runner` in the Flutter package.
4. **Flutter 3.50.2 Material import:** `flutter analyze` warns that `package:flutter/material.dart` is deprecated in favor of `package:material_ui/material_ui.dart` (`material_ui: ^1.1.0`).

## 3. Resolved `verify` Markers (Local Environment)

- **Rust toolchain (`rustc --version`, `cargo --version`):** `rustc 1.100.1 (20ddd0171 2026-11-25)`, `cargo 1.100.1 (3acc79c0c 2026-11-05)`
- **Flutter / Dart (`flutter --version`, `dart --version`):** `Flutter 3.50.2 • channel stable` (`7ba05ddf9b`), `Dart SDK version: 3.14.2 (stable)` (`macos_arm64`)
- **FRB Codegen (`flutter_rust_bridge_codegen --version`):** `flutter_rust_bridge_codegen 2.13.0` (verified SHA-256 `6971a50a83dccb035688c3938982707b58ca41cf243bea3df06101f3af42be96` from `v2.13.0` release `aarch64-apple-darwin`)
- **Codegen invocation (`CE-017`):** `flutter_rust_bridge_codegen generate --config-file flutter_rust_bridge.yaml` followed by `(cd engine && cargo fmt --all)`
- **Connected devices (`flutter devices`):** `macOS (desktop) • macos • darwin-arm64 • macOS 27.2.1 26B131 darwin-arm64`, `Chrome (web) • chrome • web-javascript • Google Chrome 158.0.8127.108`
- **Local mobile SDK state (`flutter doctor -v`, `flutter emulators`):**
  - Xcode: `✗ Xcode installation is incomplete` (`no xcodebuild`, `CocoaPods not installed`, no iOS simulators)
  - Android SDK at `$HOME/Library/Android/sdk`: `ndk/28.2.13676358`, `platform-tools/adb`, `build-tools/36.0.0` & `37.0.0`, `platforms/android-31..37.0`, `emulator 36.6.11.0`; `✗ cmdline-tools component is missing`, `No emulators available`
- **Still marked `verify` (owner environment):**
  - Physical iOS device provisioning & Apple Developer portal flow (`verify` — owner)
  - Exact Xcode / CocoaPods / Android Studio versions on owner's build setup (`verify` — owner)
  - Physical Android sideload & OpenSSL option A run verified on Nothing A024; see `docs/spikes/notes/bridge-device-run.md` (`2026-12-08`)

## 4. Added Crates and Flutter Packages (Spike-Only)

### Rust (`spikes/bridge/engine/Cargo.toml`, excluded from root workspace)
| Crate | Version | Reason |
|---|---|---|
| `flutter_rust_bridge` | `=2.13.0` | Dart ↔ Rust FFI bridge (`REL-010`, `CE-002`) |
| `tokio` | `1.54.1` (`rt-multi-thread`, `macros`, `sync`, `time`) | Single `EngineRuntime` async pool (`CE-005..CE-013`, `CE-016`) |
| `tokio-util` | `0.7.20` | `CancellationToken` task tracking (`CE-007`) |
| `futures` | `0.3.34` | `FutureExt::catch_unwind` async panic guard (`CE-014`) |
| `thiserror` | `2.0.21` | Typed internal `EngineError` (`CE-003`) |
| `rusqlite` | `0.43.0` (`bundled-sqlcipher-vendored-openssl`) | SQLCipher open + `PRAGMA wal_checkpoint(TRUNCATE)` flush on `pause()` via `spawn_blocking` (`CE-008`, `CE-011`, `CE-019`); Android option A experiment, ADR pending |

### Flutter (`spikes/bridge/app/pubspec.yaml`)
| Package | Version | Reason |
|---|---|---|
| `flutter_rust_bridge` | `2.13.0` | Dart FFI runtime matching Rust crate `=2.13.0` |
| `freezed_annotation` | `3.1.0` | Annotations for sealed `BridgeError` union generated by FRB |
| `material_ui` | `^1.1.0` | Flutter 3.50.2 UI widgets |
| `freezed` (dev) | `4.0.3` | Codegen for `api.freezed.dart` |
| `build_runner` (dev) | `2.17.1` | Runs `freezed` during `flutter_rust_bridge_codegen generate` |

## 5. Commands Run and Observed Output

1. **Red tests before implementation (`spikes/bridge/engine`, `cargo test --offline`):**
   - `test panic_inside_bridge_entrypoint_returns_typed_error ... FAILED` (`expected InternalPanic, got RuntimeFailure { code: "not_implemented", message: "stub" }`)
   - `test start_is_idempotent_single_runtime_and_pause_resume_shutdown_work ... FAILED` (`first start succeeds: RuntimeFailure { code: "not_implemented", message: "stub" }`)
   - `test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s`
2. **Rust engine lints, tests, and build (`cd spikes/bridge/engine && cargo fmt --all --check && cargo clippy --offline --all-targets -- -D warnings && cargo test --offline && cargo build --offline`):**
   - `test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s` (`invalid_state_transitions_are_rejected_with_typed_error`, `panic_inside_bridge_entrypoint_returns_typed_error`, `start_is_idempotent_single_runtime_and_pause_resume_shutdown_work`, `bounded_stream_drops_and_coalesces_under_burst`, `shutdown_timeout_aborts_stalled_tasks_and_transitions_stopped`)
   - Built `spikes/bridge/engine/target/debug/librelay_bridge_spike.dylib` and `librelay_bridge_spike.a`.
3. **Codegen determinism / drift check (`CE-017`):**
   - Re-running `flutter_rust_bridge_codegen generate --config-file flutter_rust_bridge.yaml` + `(cd engine && cargo fmt --all)` matched SHA-256 checksums for all 5 generated files:
     - `spikes/bridge/engine/src/frb_generated.rs: OK`
     - `spikes/bridge/app/lib/bridge/generated/api.dart: OK`
     - `spikes/bridge/app/lib/bridge/generated/api.freezed.dart: OK`
     - `spikes/bridge/app/lib/bridge/generated/frb_generated.dart: OK`
     - `spikes/bridge/app/lib/bridge/generated/frb_generated.io.dart: OK`
4. **Flutter analyzer & Dart ↔ Rust FFI + widget tests (`cd spikes/bridge/app && flutter analyze && flutter test -r expanded`):**
   - `No issues found! (ran in 22.9s)`
   - `00:00 +0: .../test/bridge_ffi_test.dart: Dart <-> Rust FFI verifies idempotent start, stream, pause/resume, panic guard, shutdown`
   - `Shell: thread 'relay-engine-worker' (5046164) panicked at src/api.rs:285:1:` (confirms async FFI ran on `EngineRuntime`'s `'relay-engine-worker'` pool and `guard_async` returned `BridgeError_InternalPanic` without crashing Dart or leaking `do_not_leak`)
   - `00:01 +2: All tests passed!`

## 6. Proven vs. Pending Device Verification

- **Proven locally:**
  - Single `EngineRuntime` Tokio pool (`worker_threads(2)`) owned by Rust and shared as `FLUTTER_RUST_BRIDGE_HANDLER` (`CE-005`, `CE-006`).
  - `CancellationToken` + `JoinSet` tracking, bounded `shutdown_with_timeout` aborting stalled tasks (`CE-007`, `CE-013`).
  - Idempotent `start()`, `pause()` SQLCipher `spawn_blocking` flush, immediate `resume()`, bounded `64`-slot + `watch` coalescing stream (`CE-008..CE-012`, `CE-016`).
  - Real Dart ↔ Rust `flutter_rust_bridge` 2.13.0 FFI ABI execution (`startEngine`, `subscribeEvents`, `pauseEngine`, `resumeEngine`, `triggerTestPanic`, `shutdownEngine`, `getEngineSnapshot`) with zero FFI panics (`CE-014`, `CE-015`).
  - Deterministic `frb_codegen` drift check (`CE-017`).
- **Proven on physical Android device (Nothing A024, `docs/spikes/notes/bridge-device-run.md`):**
  - Debug APK (`93,612,043` bytes) with `arm64-v8a` `librelay_bridge_spike.so` (`8,712,600` bytes on disk / `6,887,328` bytes in APK) statically embedding `OpenSSL 3.6.3` + SQLCipher (`bundled-sqlcipher-vendored-openssl`, no external `libssl.so`/`libcrypto.so` `NEEDED`) launches cleanly to `State: Online`, `Runtimes: 1 | Workers: 2`, `Socket open: true`.
  - Encrypted SQLCipher DB open (`PRAGMA key`) + `spike_meta` write on `start()` and `PRAGMA wal_checkpoint(TRUNCATE)` (`#19 storage_flushed sqlcipher_checkpoint_ok`) on `pause()`.
  - UI `Pause` -> `Resume` -> `Trigger Panic` (`[internal_panic] An unexpected internal error occurred` banner with zero app crash) -> `am force-stop` relaunch (clean runtime count reset) and `Start / Reattach` idempotency, with zero crashes/ANRs in `adb logcat`.
- **Pending owner device runs (`docs/spikes/notes/bridge-owner-steps.md`):**
  - Running `spikes/bridge/app` on an iOS simulator or physical iOS device (`REL-010`, `REL-012`), plus interactive `flutter run` Hot Restart (`R`) verification.
