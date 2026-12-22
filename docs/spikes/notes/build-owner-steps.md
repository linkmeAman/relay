# Build Spike — Owner Steps (`spike/build`, `REL-012`)

> Copied from origin/spike/build@8708519 (throwaway branch, WF-004). Historical spike record; not updated since.
>
> Spike code paths and commands below are on origin/spike/build; they are absent from main.

Everything below requires the project owner's GitHub remote, local Xcode/Android NDK installation, or architectural sign-off (`DEC-020`). Copy-paste commands are scoped to the `spike/build` throwaway branch (`WF-004`: never merge `spike/build` into `main`).

## 1. Push `spike/build` to GitHub and Run Spike CI (`REL-012`)

Once a GitHub remote is configured (`origin`), push `spike/build` so `.github/workflows/spike-build.yml` runs on `ubuntu-latest` (Android) and `macos-latest` (iOS):

```sh
git push -u origin spike/build
```

Then check the GitHub Actions run (`Spike Build (Android & iOS SQLCipher)`):

```sh
gh run list --branch spike/build --workflow spike-build.yml --limit 5
gh run watch   # select the latest Spike Build run
```

**Expected output:**
- Job `ios-sqlcipher` (`macos-latest`):
  - `cargo check` / `cargo build --locked --release` succeeds for `aarch64-apple-ios`, `aarch64-apple-ios-sim`, and `x86_64-apple-ios`.
  - `nm -gU` shows `_sqlcipher_cc_setup` and `_sqlcipherCodecAttach` in `libsqlcipher_probe.a`.
  - Record Xcode version, iOS SDK versions, `.a` sizes, and the green CI run URL (`verify`).
- Job `android-sqlcipher` (`ubuntu-latest`):
  - **Expected failure risk (verified in `libsqlite3-sys-0.40.0/build.rs:271`):** `libsqlite3-sys` emits `cargo:rustc-link-lib=dylib=crypto` on non-Apple targets when `OPENSSL_DIR` is unset, so `cargo ndk` will likely fail during C compilation (`openssl/evp.h` missing) or linking (`-lcrypto` not found).
  - If it fails as predicted, record the exact CI run URL and compiler/linker error, then halt `relay-storage` SQLCipher work per `DEC-020` and accept an ADR choosing one of the fallbacks in §3 below.

## 2. Optional: Local Cross-Compile on Your Mac (if reproducing locally)

Only run this if you want to reproduce CI locally on macOS (these toolchains are not installed in the agent sandbox):

### 2a. Install rustup mobile targets and `cargo-ndk`
```sh
rustup target add \
  aarch64-linux-android armv7-linux-androideabi x86_64-linux-android \
  aarch64-apple-ios aarch64-apple-ios-sim x86_64-apple-ios
cargo install cargo-ndk --locked
```
Expected output:
```text
info: component 'rust-std' for target '...' is up to date (or downloaded)
...
Installed package `cargo-ndk v...`
```

### 2b. Verify Xcode (for iOS targets)
Ensure full Xcode (not just CommandLineTools) is installed and selected:
```sh
sudo xcode-select -s /Applications/Xcode.app/Contents/Developer
sudo xcodebuild -license accept
xcodebuild -version
xcrun --sdk iphoneos --show-sdk-version
xcrun --sdk iphonesimulator --show-sdk-version
```
Then build iOS targets from `spikes/build/sqlcipher-probe`:
```sh
(cd spikes/build/sqlcipher-probe && \
  cargo build --locked --release --target aarch64-apple-ios && \
  cargo build --locked --release --target aarch64-apple-ios-sim && \
  cargo build --locked --release --target x86_64-apple-ios)
```
Expected output: `Finished 'release' profile [optimized] target(s) in ...` for all three targets, producing `target/<triple>/release/libsqlcipher_probe.a` (size `verify`).

### 2c. Verify Android NDK & licenses (for Android targets)
Install Android NDK via Android Studio SDK Manager (`SDK Tools -> NDK (Side by side)`), accept licenses, export `ANDROID_NDK_HOME`, and build:
```sh
yes | sdkmanager --licenses   # verify: sdkmanager path on your Mac
export ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/<installed-version>"
(cd spikes/build/sqlcipher-probe && \
  cargo ndk -t arm64-v8a -t armeabi-v7a -t x86_64 build --locked --release && \
  cargo ndk -t arm64-v8a test --no-run --locked)
```

## 3. Owner Decisions Needed After CI Run (`DEC-020`, `REL-012`)

1. **Android SQLCipher crypto backend (if `android-sqlcipher` fails on `-lcrypto`):**
   - **Option 1 (vendored OpenSSL):** enable `rusqlite` `bundled-sqlcipher-vendored-openssl` for Android targets and amend `deny.toml` (`openssl-sys` ban) via an `Accepted` ADR (`DEC-001`).
   - **Option 2 (libtomcrypt):** compile `sqlcipher-src::LIBTOMCRYPT_SOURCES` with `-DSQLCIPHER_CRYPTO_LIBTOMCRYPT` in a dedicated build setup (note `sqlcipher-src` uses `WTFPL`/`blessing` for libtomcrypt, requiring a `deny.toml` license decision via ADR).
   - **Option 3 (`docs/spikes/build-spike.md:41` fallback):** defer SQLCipher on Android to Phase 2 or vendor prebuilt SQLCipher/SQLite binaries via an `Accepted` ADR.
2. **Main-line CI wiring (`docs/spikes/build-spike.md:37`, `REL-012`):**
   - Once the Android crypto choice is resolved and `spike-build.yml` passes, add a `mobile-cross-compile` job to main-line CI (`.github/workflows/rust-ci.yml` or `mobile-ci.yml`) on a standard branch (`chore/ci-mobile-cross-compile`), update `rust-toolchain.toml` (`WF-022`), and link the green CI run URLs and both spike notes files in `docs/gates/G1.md`.
