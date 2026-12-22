# Bridge Spike — Physical Android Device Run & OpenSSL Option A Evidence (`REL-010`, `REL-012`)

> Copied from origin/spike/bridge@65fcb44 (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/bridge; they are absent from main.

- **Branch:** `spike/bridge` (throwaway per `WF-004`; never merged)
- **Date:** 2026-12-08
- **Device:** Nothing A024 (`model:A024`, `product:MetroidIND`, `device:Metroid`, TargetSdkVersion `36`)
- **Application ID:** `dev.relay.spike.relay_bridge_spike_app` (`spikes/bridge/app/android/app/build.gradle.kts:19`, on `origin/spike/bridge`)
- **Tool:** `$HOME/Library/Android/sdk/platform-tools/adb -s <redacted>` (`monkey` / `am start`, `am force-stop`, `screencap`, `uiautomator dump`, `input tap`, `logcat`)

## 1. OpenSSL Option A Build Evidence (`REL-012`)

- **Cargo configuration (`spikes/bridge/engine/Cargo.toml:17-18`):** `rusqlite = { version = "0.43.0", features = ["bundled-sqlcipher-vendored-openssl"] }` (`openssl-src` `300.6.1+3.6.3`, `openssl-sys` `0.9.118` in `Cargo.lock`, Android option A experiment, ADR pending).
- **Android NDK toolchain:** `ANDROID_NDK_HOME=~/Library/Android/sdk/ndk/28.2.13676358` via `cargo ndk` targeting `arm64-v8a` (`aarch64-linux-android`).
- **ELF dynamic dependencies (`llvm-readelf -d spikes/bridge/app/android/app/src/main/jniLibs/arm64-v8a/librelay_bridge_spike.so`):**
  - `NEEDED`: `liblog.so`, `libdl.so`, `libm.so`, `libc.so` only (no external `libssl.so` or `libcrypto.so` runtime dependency).
  - Embedded strings confirm statically linked `OpenSSL 3.6.3 9 Jun 2026` and `SQLCipher private heap stats`.
- **Artifact sizes:**
  - Debug APK (`spikes/bridge/app/build/app/outputs/flutter-apk/app-debug.apk`): `93,612,043` bytes (`89 MiB`)
  - Native `.so` on disk (`spikes/bridge/app/android/app/src/main/jniLibs/arm64-v8a/librelay_bridge_spike.so`): `8,712,600` bytes (`8.3 MiB`, ELF 64-bit LSB shared object, ARM aarch64, unstripped)
  - Native `.so` packaged in debug APK (`lib/arm64-v8a/librelay_bridge_spike.so`): `6,887,328` bytes
  - Other `.so` files in debug APK: `libflutter.so` (`38,076,536` bytes), `libVkLayer_khronos_validation.so` (`15,684,360` bytes, debug-only)

## 2. On-Device Verification Results (`REL-010`, `REL-012`)

| Check | Action | Expected (`bridge-owner-steps.md` §3) | Observed on Nothing A024 | Result | Evidence |
|---|---|---|---|---|---|
| Launch & Async Stream | `am force-stop` + `monkey -p dev.relay.spike.relay_bridge_spike_app ...` | `State: Online`, `Runtimes: 1`, `Socket open: true`, bounded event stream ticking | `State: Online`, `Runtimes: 1 \| Workers: 2`, `Start count: 1 \| Active tasks: 1`, `Socket open: true \| Reconnects: 0`, `Event seq: 2 \| Coalesced drops: 0`; stream `#0 snapshot` -> `#1 state_changed (Starting)` -> `#2 state_changed (Online)` -> `#3..#6 heartbeat_tick` | **PASS** | [android-01-launch.png](img/android-01-launch.png) |
| SQLCipher Encrypted DB (`vendored-openssl`) | Exercised automatically in `EngineRuntime::start` + `pause` | Encrypted DB opens with key and flushes WAL checkpoint | `start()` opens `${Directory.systemTemp.path}/relay_bridge_spike.db`, executes `PRAGMA key`, creates/inserts `spike_meta` (`spikes/bridge/engine/src/runtime.rs:249-251,522-533`) before reaching `Online`; `pause()` runs `PRAGMA wal_checkpoint(TRUNCATE)` (`runtime.rs:305,535-542`) and emits `#19 storage_flushed (sqlcipher_checkpoint_ok)` | **PASS** | [android-01-launch.png](img/android-01-launch.png), [android-02-pause.png](img/android-02-pause.png) |
| Pause | `input tap 596 837` (Pause) | `State: Paused`, `Socket open: false`, `Active tasks: 0`, `storage_flushed` + `state_changed (Paused)` | `State: Paused`, `Runtimes: 1 \| Workers: 2`, `Start count: 1 \| Active tasks: 0`, `Socket open: false \| Reconnects: 0`, `Event seq: 20 \| Coalesced drops: 0`; stream `#19 storage_flushed (sqlcipher_checkpoint_ok)`, `#20 state_changed (Paused)` | **PASS** | [android-02-pause.png](img/android-02-pause.png) |
| Resume | `input tap 881 837` (Resume) | `State: Online`, `Socket open: true`, `Reconnects: 1`, `Active tasks: 1` | `State: Online`, `Runtimes: 1 \| Workers: 2`, `Start count: 1 \| Active tasks: 1`, `Socket open: true \| Reconnects: 1`, `Event seq: 21 \| Coalesced drops: 0`; stream `#21 state_changed (Online)`, `#22..#23 heartbeat_tick` | **PASS** | [android-03-resume.png](img/android-03-resume.png) |
| Panic Guard | `input tap 560 1005` (Trigger Panic) | Banner `[internal_panic] An unexpected internal error occurred`; app does not crash | Banner `[internal_panic] An unexpected internal error occurred` shown with `Dismiss`; app stayed `State: Online`, `Active tasks: 1`, `Socket open: true`, heartbeats `#24..#26` kept arriving | **PASS** | [android-04-panic.png](img/android-04-panic.png) |
| Force-Stop Relaunch & Reattach Idempotency | `am force-stop` + `am start -W -n .../.MainActivity`; then `input tap 249 783` (Start / Reattach) | Clean runtime count reset across process restart; idempotent `Start / Reattach` | Relaunch reset cleanly (`State: Online`, `Runtimes: 1 \| Workers: 2`, `Start count: 1 \| Active tasks: 1`, `Reconnects: 0`, `Event seq: 2`); tapping `Start / Reattach` kept `Start count: 1`, `Runtimes: 1`, `Active tasks: 1` | **PASS** | [android-05-relaunch.png](img/android-05-relaunch.png) |
| Crash & Logcat Check (`SEC-001`) | `adb logcat -d` filtered on app PIDs (`24979`, `25715`, `26384`) | Zero crashes, fatal exceptions, ANRs, or leaked keys/tokens | Zero `FATAL EXCEPTION`, zero `ANR`, zero `SIGSEGV`/`SIGABRT`; Flutter Impeller Vulkan + `libflutter.so` loaded cleanly; no sensitive tokens or DB keys logged | **PASS** | `logcat` excerpts below |
| Flutter Hot Restart (`R`) | Interactive `flutter run` session | `Runtimes: 1`, `Start count: 1`, `Active tasks: 1` | Not runnable via `adb`-only sideload (no attached `flutter run` VM service); covered on Android via `am force-stop` + relaunch & `Start / Reattach` button, plus host `test/bridge_ffi_test.dart` | **N/A (adb-only)** | `docs/spikes/notes/bridge-agent-results.md` |

## 3. Observed `logcat` Highlights (Filtered by App PID, `SEC-001` Clean)

- **PID `24979` (interactive run exercising launch, Pause, Resume, Trigger Panic):**
  - `ActivityManager: Start proc 24979:dev.relay.spike.relay_bridge_spike_app/u0a457 for next-top-activity {dev.relay.spike.relay_bridge_spike_app/dev.relay.spike.relay_bridge_spike_app.MainActivity}`
  - Zero `FATAL EXCEPTION`, zero `ANR`, zero native crash signals across all interactions including `Trigger Panic`.
- **PID `26384` (clean `am force-stop` + `am start -W` relaunch):**
  - `nativeloader(26384): Configuring clns-9 for other apk .../base.apk. target_sdk_version=36 ...`
  - `nativeloader(26384): Load .../base.apk!/lib/arm64-v8a/libflutter.so using class loader ns clns-9 ...: ok`
  - `flutter (26384): [IMPORTANT:flutter/shell/platform/android/android_context_vk_impeller.cc(74)] Using the Impeller rendering backend (Vulkan).`
  - `ProfileInstaller(26384): Installing profile for dev.relay.spike.relay_bridge_spike_app`
  - Zero `FATAL EXCEPTION`, zero `ANR`, zero native crash signals.

## 4. Remaining Pending Scope

- Physical iOS device / simulator execution and Xcode build (`REL-010`, `REL-012`) remain pending owner toolchain setup (`docs/spikes/notes/bridge-owner-steps.md` §4).
- Interactive `flutter run` Hot Restart (`R`) check on physical Android/iOS remains pending an interactive `flutter run` session.
- Formal ADR decision recording SQLCipher + OpenSSL option A (`bundled-sqlcipher-vendored-openssl`) vs. alternative TLS/crypto linkage remains pending (`DEC-001`).
