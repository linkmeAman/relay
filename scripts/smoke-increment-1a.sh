#!/usr/bin/env bash
# Live smoke for Increment 1a against a running local server + Mailpit.
# Usage: run from repo root after scripts/dev.sh has started the server.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

RELAY="${RELAY_CLI:-$ROOT_DIR/target/debug/relay}"
MAILPIT="${MAILPIT_URL:-http://127.0.0.1:8025}"
SERVER_URL="${RELAY_SERVER_URL:-http://127.0.0.1:8080}"
WORK_DIR="$ROOT_DIR/.scratch/smoke-increment-1a"
mkdir -p "$WORK_DIR"
chmod 700 "$WORK_DIR"
export RELAY_CONFIG_DIR="$WORK_DIR/config"
mkdir -p "$RELAY_CONFIG_DIR"
chmod 700 "$RELAY_CONFIG_DIR"

pass() { printf 'PASS %s\n' "$1"; }
fail() { printf 'FAIL %s\n' "$1" >&2; exit 1; }

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "missing command: $1"
}

need_cmd python3
need_cmd curl
[ -x "$RELAY" ] || fail "relay binary not found (build with: cargo build -p relay-cli)"

run_cli() {
  # Runs relay with a password on stdin when provided as first arg; never echoes secrets.
  local pw="${1-}"
  shift
  if [ -n "$pw" ]; then
    printf '%s\n' "$pw" | "$RELAY" "$@"
  else
    "$RELAY" "$@"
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

rand_suffix() {
  python3 -I -c 'import secrets; print(secrets.token_hex(4))'
}

SUFFIX="$(rand_suffix)"
USER1="smoke${SUFFIX}a"
USER2="smoke${SUFFIX}b"
EMAIL1="${USER1}@example.test"
EMAIL2="${USER2}@example.test"
PW1="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
PW2="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
WRONG_PW="wrong-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(8))')"

# Server reachability
http_code="$(curl -s -o /dev/null -w '%{http_code}' "$SERVER_URL/healthz" || true)"
[ "$http_code" = "200" ] || fail "server healthz (got $http_code)"
pass "server healthz"

out="$(run_cli "" server "$SERVER_URL" 2>&1)" || fail "set server"
expect_output "set server" "Server saved." "$out"

out="$(run_cli "$PW1" register "$USER1" "$EMAIL1" 2>&1)" || fail "register user 1"
expect_output "register user 1" "Registration accepted." "$out"

out="$(run_cli "$PW2" register "$USER2" "$EMAIL2" 2>&1)" || fail "register user 2"
expect_output "register user 2" "Registration accepted." "$out"

CODE1="$(fetch_email_code "$EMAIL1" subject 'is your Relay code' 2>/dev/null)" || fail "fetch verification code for user 1"
[ -n "$CODE1" ] || fail "fetch verification code for user 1"
pass "fetch verification code for user 1"

CODE2="$(fetch_email_code "$EMAIL2" subject 'is your Relay code' 2>/dev/null)" || fail "fetch verification code for user 2"
[ -n "$CODE2" ] || fail "fetch verification code for user 2"
pass "fetch verification code for user 2"

out="$(run_cli "$PW1" verify --email "$EMAIL1" "$CODE1" 2>&1)" || fail "verify user 1"
expect_output "verify user 1" "Email verified." "$out"

out="$(run_cli "$PW2" verify --email "$EMAIL2" "$CODE2" 2>&1)" || fail "verify user 2"
expect_output "verify user 2" "Email verified." "$out"

out="$(run_cli "$PW1" login "$USER1" 2>&1)" || fail "login user 1"
expect_output "login user 1" "Logged in." "$out"

out="$(run_cli "" whoami 2>&1)" || fail "whoami"
expect_output "whoami" "user " "$out"

out="$(run_cli "" devices 2>&1)" || fail "devices"
expect_output "devices" "relay-cli" "$out"

out="$(run_cli "" lookup "$USER2" 2>&1)" || fail "lookup user 2"
expect_output "lookup user 2" "$USER2" "$out"

# Wrong password must fail with invalid_credentials and not mutate the saved session.
SESSION_BEFORE="$WORK_DIR/session.before_wrong_pw.json"
cp "$RELAY_CONFIG_DIR/session.json" "$SESSION_BEFORE"
expect_fail_contains "wrong password login" "invalid_credentials" run_cli "$WRONG_PW" login "$USER1"
cmp -s "$SESSION_BEFORE" "$RELAY_CONFIG_DIR/session.json" || fail "wrong password mutated session"
pass "wrong password did not mutate session"

out="$(run_cli "" refresh 2>&1)" || fail "refresh"
expect_output "refresh" "Session refreshed." "$out"

# Keep a copy of the logged-in session so we can prove server-side logout revoked it.
SESSION_SNAPSHOT="$WORK_DIR/session.snapshot.json"
cp "$RELAY_CONFIG_DIR/session.json" "$SESSION_SNAPSHOT"

out="$(run_cli "" logout 2>&1)" || fail "logout"
expect_output "logout" "Logged out." "$out"

# Restore the pre-logout session: local creds exist but server session is revoked.
cp "$SESSION_SNAPSHOT" "$RELAY_CONFIG_DIR/session.json"
expect_fail_contains "devices after logout unauthorized" "unauthorized" run_cli "" devices

# Log in again: logout must have removed the device, not only its session.
out="$(run_cli "$PW1" login "$USER1" 2>&1)" || fail "login after logout"
expect_output "login after logout" "Logged in." "$out"

out="$(run_cli "" devices 2>&1)" || fail "devices after logout"
ACTIVE_DEVICES="$(printf '%s\n' "$out" | grep -c 'relay-cli' || true)"
[ "${ACTIVE_DEVICES:-0}" -eq 1 ] || fail "logout left ${ACTIVE_DEVICES:-0} active devices"
pass "logout freed the device"

# Forgot/reset password: the new password replaces the old one and ends sessions.
out="$(run_cli "" forgot-password "$EMAIL1" 2>&1)" || fail "forgot-password"
expect_output "forgot-password" "If that email has an account" "$out"

RESET_CODE="$(fetch_email_code "$EMAIL1" body 'Reset your Relay password' 2>/dev/null)" || fail "fetch reset code"
[ -n "$RESET_CODE" ] || fail "fetch reset code"
pass "fetch reset code"

NEW_PW="pw-$(python3 -I -c 'import secrets; print(secrets.token_urlsafe(12))')"
out="$(run_cli "$NEW_PW" reset-password --email "$EMAIL1" "$RESET_CODE" 2>&1)" || fail "reset-password"
expect_output "reset-password" "Password changed. Log in again." "$out"

expect_fail_contains "old password after reset" "invalid_credentials" run_cli "$PW1" login "$USER1"

out="$(run_cli "$NEW_PW" login "$USER1" 2>&1)" || fail "login with new password"
expect_output "login with new password" "Logged in." "$out"

printf 'ALL PASS\n'
