#!/usr/bin/env bash
# Increment 1a live smoke run on an arm64 Android device over adb.
# The relay CLI runs on the phone; the server and Mailpit stay on this Mac.
# Usage: run from repo root while scripts/dev.sh is running on the Mac.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

ADB_BIN="${ADB:-$HOME/Library/Android/sdk/platform-tools/adb}"
SERIAL="${RELAY_PHONE_SERIAL:-00015364S000882}"
NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Library/Android/sdk/ndk/28.2.13676358}"
MAILPIT="${MAILPIT_URL:-http://127.0.0.1:8025}"
SERVER_URL="${RELAY_SERVER_URL:-http://127.0.0.1:8080}"
PHONE_SERVER_URL="${RELAY_PHONE_SERVER_URL:-http://127.0.0.1:8080}"
PHONE_DIR="/data/local/tmp/relay-smoke"
PHONE_RELAY="$PHONE_DIR/relay"
PHONE_CONFIG="$PHONE_DIR/config"
LOCAL_WORK="$ROOT_DIR/.scratch/phone-smoke-increment-1a"
REVERSE_PORT="8080"
CLEANED=0

pass() { printf 'PASS %s\n' "$1"; }
fail() { printf 'FAIL %s\n' "$1" >&2; exit 1; }

need_cmd() { command -v "$1" >/dev/null 2>&1 || fail "missing command: $1"; }

adb_cmd() { "$ADB_BIN" -s "$SERIAL" "$@"; }

cleanup() {
  [ "$CLEANED" -eq 1 ] && return
  CLEANED=1
  adb_cmd shell "rm -rf '$PHONE_DIR'" >/dev/null 2>&1 || true
  if [ "$PHONE_SERVER_URL" = "http://127.0.0.1:8080" ]; then
    adb_cmd reverse --remove "tcp:$REVERSE_PORT" >/dev/null 2>&1 || true
  fi
}
trap cleanup EXIT

need_cmd python3
need_cmd curl
need_cmd cargo
[ -x "$ADB_BIN" ] || fail "adb not found at $ADB_BIN"
[ -d "$NDK_HOME" ] || fail "ANDROID_NDK_HOME not found: $NDK_HOME"

mkdir -p "$LOCAL_WORK"
chmod 700 "$LOCAL_WORK"

export ANDROID_NDK_HOME="$NDK_HOME"
cargo ndk -t arm64-v8a build -p relay-cli

RELAY_BIN="$ROOT_DIR/target/aarch64-linux-android/debug/relay"
[ -x "$RELAY_BIN" ] || fail "android relay binary not found: $RELAY_BIN"

adb_cmd get-state >/dev/null 2>&1 || fail "adb device not available: $SERIAL"
adb_cmd shell "rm -rf '$PHONE_DIR' && mkdir -p '$PHONE_CONFIG' && chmod 700 '$PHONE_DIR' '$PHONE_CONFIG'" >/dev/null
adb_cmd push "$RELAY_BIN" "$PHONE_RELAY" >/dev/null
adb_cmd shell "chmod 755 '$PHONE_RELAY'" >/dev/null

if [ "$PHONE_SERVER_URL" = "http://127.0.0.1:8080" ]; then
  adb_cmd reverse "tcp:$REVERSE_PORT" "tcp:$REVERSE_PORT" >/dev/null
fi

http_code="$(curl -s -o /dev/null -w '%{http_code}' "$SERVER_URL/healthz" || true)"
[ "$http_code" = "200" ] || fail "server healthz (got $http_code)"
pass "server healthz"

run_phone() {
  # Runs relay on the phone with a password on stdin when provided as first arg.
  # Password travels over stdin, never in the adb shell command string.
  # Stdin forwarding verified on this device via `adb shell` (adb exec-in did not).
  local pw="${1-}"
  shift
  local remote_cmd
  remote_cmd="RELAY_CONFIG_DIR='$PHONE_CONFIG' '$PHONE_RELAY'"
  local arg
  for arg in "$@"; do
    remote_cmd+=" $(printf '%q' "$arg")"
  done
  if [ -n "$pw" ]; then
    printf '%s\n' "$pw" | adb_cmd shell "$remote_cmd"
  else
    adb_cmd shell "$remote_cmd"
  fi
}

fetch_email_code() {
  # Prints the six-digit code for a recipient from the newest matching email; codes stay out of logs.
  local recipient="$1" where="$2" subject="$3"
  python3 -I - "$MAILPIT" "$recipient" "$where" "$subject" <<'PY'
import json, re, sys, time, urllib.request

base = sys.argv[1].rstrip('/')
recipient = sys.argv[2]
where = sys.argv[3]
wanted = sys.argv[4]
code_re = re.compile(r'(?<![0-9])([0-9]{6})(?![0-9])')

def get_json(url):
    with urllib.request.urlopen(url, timeout=5) as r:
        return json.load(r)

def wanted_subject(subject):
    if wanted == 'is your Relay code':
        return subject.endswith('is your Relay code')
    return subject == wanted

for _ in range(30):
    try:
        listing = get_json(base + '/api/v1/messages?limit=100')
    except Exception:
        time.sleep(1)
        continue
    newest = None
    for msg in listing.get('messages', []):
        addresses = {t.get('Address', '') for t in (msg.get('To') or []) if isinstance(t, dict)}
        if recipient not in addresses:
            continue
        if not wanted_subject(msg.get('Subject') or ''):
            continue
        created = msg.get('Created') or ''
        if newest is None or created > newest[0]:
            newest = (created, msg.get('ID'))
    if newest and newest[1]:
        try:
            detail = get_json(base + '/api/v1/message/' + newest[1])
        except Exception:
            time.sleep(1)
            continue
        if where == 'subject':
            text = detail.get('Subject') or ''
        else:
            lines = (detail.get('Text') or '').splitlines()
            text = lines[0] if lines else ''
        m = code_re.search(text)
        if m:
            print(m.group(1))
            sys.exit(0)
    time.sleep(1)
sys.exit(2)
PY
}

expect_output() {
  local name="$1" pattern="$2" output="$3"
  if printf '%s' "$output" | grep -Fq "$pattern"; then
    pass "$name"
  else
    printf 'expected pattern not found for %s\n' "$name" >&2
    fail "$name"
  fi
}

expect_fail_contains() {
  local name="$1" pattern="$2"
  shift 2
  local output rc
  set +e
  output="$("$@" 2>&1)"
  rc=$?
  set -e
  if [ "$rc" -eq 0 ]; then
    printf 'command unexpectedly succeeded for %s\n' "$name" >&2
    fail "$name"
  fi
  if printf '%s' "$output" | grep -Fq "$pattern"; then
    pass "$name"
  else
    printf 'expected failure pattern not found for %s\n' "$name" >&2
    fail "$name"
  fi
}

rand_suffix() { python3 -I -c 'import secrets; print(secrets.token_hex(4))'; }

SUFFIX="$(rand_suffix)"
USER1="smoke${SUFFIX}a"
USER2="smoke${SUFFIX}b"
EMAIL1="${USER1}@example.test"
EMAIL2="${USER2}@example.test"
PW1="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
PW2="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
WRONG_PW="wrong-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(8))')"

out="$(run_phone "" server "$PHONE_SERVER_URL" 2>&1)" || fail "set server"
expect_output "set server" "Server saved." "$out"

out="$(run_phone "$PW1" register "$USER1" "$EMAIL1" 2>&1)" || fail "register user 1"
expect_output "register user 1" "Registration accepted." "$out"

out="$(run_phone "$PW2" register "$USER2" "$EMAIL2" 2>&1)" || fail "register user 2"
expect_output "register user 2" "Registration accepted." "$out"

CODE1="$(fetch_email_code "$EMAIL1" subject 'is your Relay code' 2>/dev/null)" || fail "fetch verification code for user 1"
[ -n "$CODE1" ] || fail "fetch verification code for user 1"
pass "fetch verification code for user 1"

CODE2="$(fetch_email_code "$EMAIL2" subject 'is your Relay code' 2>/dev/null)" || fail "fetch verification code for user 2"
[ -n "$CODE2" ] || fail "fetch verification code for user 2"
pass "fetch verification code for user 2"

out="$(run_phone "$PW1" verify --email "$EMAIL1" "$CODE1" 2>&1)" || fail "verify user 1"
expect_output "verify user 1" "Email verified." "$out"

out="$(run_phone "$PW2" verify --email "$EMAIL2" "$CODE2" 2>&1)" || fail "verify user 2"
expect_output "verify user 2" "Email verified." "$out"

out="$(run_phone "$PW1" login "$USER1" 2>&1)" || fail "login user 1"
expect_output "login user 1" "Logged in." "$out"

out="$(run_phone "" whoami 2>&1)" || fail "whoami"
expect_output "whoami" "user " "$out"

out="$(run_phone "" devices 2>&1)" || fail "devices"
expect_output "devices" "relay-cli" "$out"

out="$(run_phone "" lookup "$USER2" 2>&1)" || fail "lookup user 2"
expect_output "lookup user 2" "$USER2" "$out"

# Wrong password must fail with invalid_credentials and not mutate the saved session.
SESSION_HASH_BEFORE="$(adb_cmd shell "sha256sum '$PHONE_CONFIG/session.json'" | awk '{print $1}')"
[ -n "$SESSION_HASH_BEFORE" ] || fail "hash session before wrong password"
expect_fail_contains "wrong password login" "invalid_credentials" run_phone "$WRONG_PW" login "$USER1"
SESSION_HASH_AFTER="$(adb_cmd shell "sha256sum '$PHONE_CONFIG/session.json'" | awk '{print $1}')"
[ "$SESSION_HASH_BEFORE" = "$SESSION_HASH_AFTER" ] || fail "wrong password mutated session"
pass "wrong password did not mutate session"

out="$(run_phone "" refresh 2>&1)" || fail "refresh"
expect_output "refresh" "Session refreshed." "$out"

# Keep a copy of the logged-in session so we can prove server-side logout revoked it.
SESSION_SNAPSHOT="$PHONE_DIR/session.snapshot.json"
adb_cmd shell "cp '$PHONE_CONFIG/session.json' '$SESSION_SNAPSHOT'" >/dev/null

out="$(run_phone "" logout 2>&1)" || fail "logout"
expect_output "logout" "Logged out." "$out"

# Restore the pre-logout session: local creds exist but server session is revoked.
adb_cmd shell "cp '$SESSION_SNAPSHOT' '$PHONE_CONFIG/session.json'" >/dev/null
expect_fail_contains "devices after logout unauthorized" "unauthorized" run_phone "" devices

# Log in again: logout must have removed the device, not only its session.
out="$(run_phone "$PW1" login "$USER1" 2>&1)" || fail "login after logout"
expect_output "login after logout" "Logged in." "$out"

out="$(run_phone "" devices 2>&1)" || fail "devices after logout"
ACTIVE_DEVICES="$(printf '%s\n' "$out" | grep -c 'relay-cli' || true)"
[ "${ACTIVE_DEVICES:-0}" -eq 1 ] || fail "logout left ${ACTIVE_DEVICES:-0} active devices"
pass "logout freed the device"

# Forgot/reset password: the new password replaces the old one and ends sessions.
out="$(run_phone "" forgot-password "$EMAIL1" 2>&1)" || fail "forgot-password"
expect_output "forgot-password" "If that email has an account" "$out"

RESET_CODE="$(fetch_email_code "$EMAIL1" body 'Reset your Relay password' 2>/dev/null)" || fail "fetch reset code"
[ -n "$RESET_CODE" ] || fail "fetch reset code"
pass "fetch reset code"

NEW_PW="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
out="$(run_phone "$NEW_PW" reset-password --email "$EMAIL1" "$RESET_CODE" 2>&1)" || fail "reset-password"
expect_output "reset-password" "Password changed. Log in again." "$out"

expect_fail_contains "old password after reset" "invalid_credentials" run_phone "$PW1" login "$USER1"

out="$(run_phone "$NEW_PW" login "$USER1" 2>&1)" || fail "login with new password"
expect_output "login with new password" "Logged in." "$out"

printf 'ALL PASS\n'
