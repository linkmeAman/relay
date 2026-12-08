#!/usr/bin/env bash
# Build the Rust relay-bridge native library for arm64-v8a, build the debug
# Android APK, install it on the target device, forward port 8080, and launch
# dev.relay.app (APP3, CE-017, CE-048).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "missing command: $1"
}

if [ -z "${CARGO_HOME:-}" ] && [ -d /Users/tr/.cargo ]; then
  export CARGO_HOME=/Users/tr/.cargo
fi
if [ -z "${RUSTUP_HOME:-}" ] && [ -d /Users/tr/.rustup ]; then
  export RUSTUP_HOME=/Users/tr/.rustup
fi
if [ -z "${PUB_CACHE:-}" ] && [ -d /Users/tr/.pub-cache ]; then
  export PUB_CACHE=/Users/tr/.pub-cache
fi
export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
if [ -n "${CARGO_HOME:-}" ] && [ -d "$CARGO_HOME/bin" ]; then
  export PATH="$CARGO_HOME/bin:$PATH"
fi

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -d "$HOME/Library/Android/sdk/ndk/28.2.13676358" ]; then
    ANDROID_NDK_HOME="$HOME/Library/Android/sdk/ndk/28.2.13676358"
  elif [ -d /Users/tr/Library/Android/sdk/ndk/28.2.13676358 ]; then
    ANDROID_NDK_HOME=/Users/tr/Library/Android/sdk/ndk/28.2.13676358
  fi
fi
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-}"
[ -d "$ANDROID_NDK_HOME" ] || fail "ANDROID_NDK_HOME not found: $ANDROID_NDK_HOME"

ADB_BIN="${ADB:-}"
if [ -z "$ADB_BIN" ]; then
  if command -v adb >/dev/null 2>&1; then
    ADB_BIN="$(command -v adb)"
  elif [ -x "$HOME/Library/Android/sdk/platform-tools/adb" ]; then
    ADB_BIN="$HOME/Library/Android/sdk/platform-tools/adb"
  elif [ -x /Users/tr/Library/Android/sdk/platform-tools/adb ]; then
    ADB_BIN=/Users/tr/Library/Android/sdk/platform-tools/adb
  fi
fi
[ -x "$ADB_BIN" ] || fail "adb not found"

need_cmd cargo
need_cmd cargo-ndk
need_cmd flutter

[ -f crates/relay-bridge/src/frb_generated.rs ] || fail "missing generated Rust bridge"
[ -f apps/mobile/lib/bridge/generated/frb_generated.dart ] || fail "missing generated Dart bridge"

cargo ndk -t arm64-v8a -o apps/mobile/android/app/src/main/jniLibs build -p relay-bridge
[ -f apps/mobile/android/app/src/main/jniLibs/arm64-v8a/librelay_bridge.so ] || \
  fail "missing compiled librelay_bridge.so"

(
  cd apps/mobile
  flutter pub get --offline
  flutter build apk --debug
)

APK_PATH="$ROOT_DIR/apps/mobile/build/app/outputs/flutter-apk/app-debug.apk"
[ -f "$APK_PATH" ] || fail "APK not found at $APK_PATH"

SERIAL="${ANDROID_SERIAL:-00015364S000882}"
if [ -z "${ANDROID_SERIAL:-}" ] && ! "$ADB_BIN" -s "$SERIAL" get-state >/dev/null 2>&1; then
  wireless_serial="$("$ADB_BIN" devices | awk '$2 == "device" && $1 ~ /^adb-00015364S000882-/' | head -n 1 | awk '{print $1}')"
  if [ -n "$wireless_serial" ]; then
    SERIAL="$wireless_serial"
  fi
fi

"$ADB_BIN" -s "$SERIAL" get-state >/dev/null 2>&1 || fail "adb device not connected: $SERIAL"
"$ADB_BIN" -s "$SERIAL" install -r "$APK_PATH"
"$ADB_BIN" -s "$SERIAL" reverse tcp:8080 tcp:8080
"$ADB_BIN" -s "$SERIAL" shell am start -W -n dev.relay.app/.MainActivity
