# Bridge Spike — Owner Steps (Physical Devices & Mobile Toolchains)

> Copied from origin/spike/bridge@65fcb44 (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/bridge; they are absent from main.

Run these commands on a machine with full **Xcode + CocoaPods** and **Android Studio / SDK cmdline-tools + physical Android / iOS devices** (`REL-010`, `DEC-018`).

## 1. Prerequisites (Owner Toolchain Setup)

1. **iOS / macOS:**
   - Install full Xcode from the App Store (`verify` exact version), then run:
     ```sh
     sudo xcode-select --switch /Applications/Xcode.app/Contents/Developer
     sudo xcodebuild -runFirstLaunch
     brew install cocoapods
     rustup target add aarch64-apple-ios aarch64-apple-ios-sim
     ```
2. **Android:**
   - Install Android SDK `cmdline-tools` (via Android Studio SDK Manager), accept licenses, and install `cargo-ndk` + Rust targets:
     ```sh
     flutter doctor --android-licenses
     rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
     cargo install cargo-ndk
     ```
3. **Verify tools and connected devices:**
   ```sh
   flutter doctor -v
   flutter devices
   ```
   Expected: at least one physical Android device (`adb devices`) and an iOS simulator or physical iOS device appear under `flutter devices`.

## 2. Optional: Quick macOS Desktop Smoke Run (once Xcode is installed)

```sh
cd spikes/bridge/engine && cargo build --release && cd ../app
flutter run -d macos
```
Expected: Window opens showing `State: Online`, `Runtimes: 1 | Workers: 2`, `Start count: 1`, `Socket open: true`. Press `R` in the terminal for **Hot Restart**: `Runtimes` stays `1`, `Start count` stays `1`, `Active tasks` stays `1`.

## 3. Physical Android Device Run (`REL-010`)

1. **Build the Android `.so` libraries into `jniLibs/` (using existing NDK `28.2.13676358`):**
   ```sh
   export ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/28.2.13676358"
   cd spikes/bridge/engine
   cargo ndk -t arm64-v8a -t x86_64 -o ../app/android/app/src/main/jniLibs build --release
   ```
   Expected: `librelay_bridge_spike.so` written under `spikes/bridge/app/android/app/src/main/jniLibs/arm64-v8a/` (and `x86_64/`).

2. **Run on connected Android device (`adb devices` shows device in `device` state):**
   ```sh
   cd spikes/bridge/app
   flutter run -d android
   ```
   Expected:
   - App launches showing `State: Online`, `Runtimes: 1 | Workers: 2`, `Socket open: true`.
   - Tap **Pause** → `State: Paused`, `Socket open: false`, `Active tasks: 0`, event log appends `storage_flushed` and `state_changed (Paused)`.
   - Tap **Resume** → `State: Online`, `Socket open: true`, `Reconnects: 1`, `Active tasks: 1`.
   - Tap **Trigger Panic** → red/banner message `[internal_panic] An unexpected internal error occurred`; app does **not** crash.
   - Press `R` (Hot Restart) in the `flutter run` terminal → `Runtimes: 1`, `Start count: 1`, `Active tasks: 1` (no duplicate runtimes or tasks).

## 4. iOS Simulator / Physical iOS Device Run (`REL-010`)

1. **Build the static library for iOS Simulator (`aarch64-apple-ios-sim`) or Device (`aarch64-apple-ios`):**
   ```sh
   cd spikes/bridge/engine
   # For iOS Simulator:
   cargo build --release --target aarch64-apple-ios-sim
   # Or for physical iPhone (`verify` signing & Apple Developer Team in Xcode):
   cargo build --release --target aarch64-apple-ios
   ```
2. **Link `librelay_bridge_spike.a` in Xcode (`spikes/bridge/app/ios/Runner.xcworkspace`) and run:**
   - (`verify`: exact Apple Developer Team / Provisioning Profile selection in Xcode *Runner -> Signing & Capabilities*, and add `-force_load` / `librelay_bridge_spike.a` under *Build Phases -> Link Binary With Libraries* plus `SystemConfiguration.framework` / `Security.framework` if required by `libsqlite3-sys` / `oslog`).
   - Run via:
     ```sh
     cd spikes/bridge/app
     flutter run -d ios
     ```
   Expected: Same lifecycle + hot-restart (`R`) + panic-guard banner verification as Android above, with zero host crashes.

## 5. Record Results for Gate G1

- Save device model, OS version, timestamps, and terminal output to `docs/spikes/notes/bridge-run-log.txt` (or append to `docs/spikes/notes/bridge-agent-results.md`), confirm `ADR-018` as `Accepted` with the `EngineRuntime`-owned + custom `FLUTTER_RUST_BRIDGE_HANDLER` model (`DEC-019`), and link in `docs/gates/G1.md`.
