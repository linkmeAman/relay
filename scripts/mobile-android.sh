#!/usr/bin/env bash
# Build the Rust relay-bridge native library for arm64-v8a, build the debug
# Android APK, and (unless --no-install is passed) install it on the target
# device, forward port 8080, and launch dev.relay.app (APP3, CE-017, CE-048).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

usage() {
  cat <<'EOF'
Usage: scripts/mobile-android.sh [OPTIONS]

Build the Rust relay-bridge library (arm64-v8a) and Flutter debug APK, then
install, forward tcp:8080, and launch dev.relay.app on a connected device.

Options:
  --no-install    Build the native library and debug APK only; skip adb steps
  -h, --help      Show this help message and exit

Environment variables:
  ANDROID_HOME      Android SDK root (default: $HOME/Library/Android/sdk)
  ANDROID_NDK_HOME  Android NDK root (default: newest dir under $ANDROID_HOME/ndk/)
  ANDROID_SERIAL    Target adb device serial (required if multiple devices)
  ADB               Path to adb executable
  CARGO_NET_OFFLINE Cargo offline mode (default: true)
EOF
}

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "missing command: $1"
}

NO_INSTALL=false
while [ $# -gt 0 ]; do
  case "$1" in
    --no-install)
      NO_INSTALL=true
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      fail "unknown option: $1 (try --help)"
      ;;
  esac
done

export CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}"
if [ -n "${CARGO_HOME:-}" ] && [ -d "$CARGO_HOME/bin" ]; then
  export PATH="$CARGO_HOME/bin:$PATH"
fi

SDK_DIR="${ANDROID_HOME:-$HOME/Library/Android/sdk}"

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if [ -d "$SDK_DIR/ndk" ]; then
    ANDROID_NDK_HOME="$(
      find "$SDK_DIR/ndk" -mindepth 1 -maxdepth 1 -type d 2>/dev/null \
        | sort -V \
        | tail -n 1 \
        || true
    )"
  fi
  [ -n "${ANDROID_NDK_HOME:-}" ] || \
    fail "no Android NDK found under $SDK_DIR/ndk/ (set ANDROID_NDK_HOME or ANDROID_HOME)"
fi
export ANDROID_NDK_HOME
[ -d "$ANDROID_NDK_HOME" ] || fail "ANDROID_NDK_HOME not found: $ANDROID_NDK_HOME"

resolve_adb() {
  local adb_bin="${ADB:-}"
  if [ -n "$adb_bin" ]; then
    if [ -x "$adb_bin" ] || command -v "$adb_bin" >/dev/null 2>&1; then
      printf '%s\n' "$adb_bin"
      return 0
    fi
    fail "adb not executable: $adb_bin"
  fi
  if command -v adb >/dev/null 2>&1; then
    command -v adb
    return 0
  fi
  if [ -x "$SDK_DIR/platform-tools/adb" ]; then
    printf '%s\n' "$SDK_DIR/platform-tools/adb"
    return 0
  fi
  fail "adb not found (set ADB or ANDROID_HOME)"
}

select_device() {
  local adb_bin="$1"
  if [ -n "${ANDROID_SERIAL:-}" ]; then
    printf '%s\n' "$ANDROID_SERIAL"
    return 0
  fi

  local devices_out serial rc=0
  devices_out="$("$adb_bin" devices)"
  serial="$(printf '%s\n' "$devices_out" | awk '
    { gsub(/\r/, "") }
    $2 == "device" {
      s = $1
      if (!(s in seen)) {
        seen[s] = 1
        order[++n] = s
      }
    }
    END {
      count = 0
      chosen = ""
      for (i = 1; i <= n; i++) {
        s = order[i]
        is_twin = 0
        for (j = 1; j <= n; j++) {
          if (i == j) continue
          u = order[j]
          if (u ~ /^adb-.*\._adb-tls-connect\._tcp$/) continue
          prefix = "adb-" u "-"
          if (index(s, prefix) == 1) {
            rest = substr(s, length(prefix) + 1)
            if (rest ~ /^[^-]+\._adb-tls-connect\._tcp$/) {
              is_twin = 1
              break
            }
          }
        }
        if (!is_twin) {
          count++
          if (chosen == "") chosen = s
        }
      }
      if (count == 0) exit 2
      if (count > 1) exit 3
      print chosen
    }
  ')" || rc=$?

  case "$rc" in
    0) printf '%s\n' "$serial" ;;
    2) fail "no device" ;;
    3) fail "several devices; set ANDROID_SERIAL" ;;
    *) fail "failed to select adb device" ;;
  esac
}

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

if [ "$NO_INSTALL" = true ]; then
  exit 0
fi

ADB_BIN="$(resolve_adb)"
SERIAL="$(select_device "$ADB_BIN")"

"$ADB_BIN" -s "$SERIAL" get-state >/dev/null 2>&1 || fail "adb device not connected: $SERIAL"
"$ADB_BIN" -s "$SERIAL" install -r "$APK_PATH"
"$ADB_BIN" -s "$SERIAL" reverse tcp:8080 tcp:8080
"$ADB_BIN" -s "$SERIAL" shell am start -W -n dev.relay.app/.MainActivity
