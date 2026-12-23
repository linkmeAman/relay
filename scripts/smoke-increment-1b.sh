#!/usr/bin/env bash
# Self-contained Increment 1b live chat smoke using throwaway Podman Postgres + Mailpit
# and a private relay-server instance on random free localhost ports.
# Usage: ./scripts/smoke-increment-1b.sh
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

pass() { printf 'PASS %s\n' "$1"; }
fail() { printf 'FAIL %s\n' "$1" >&2; exit 1; }

need_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "missing command: $1"
}

need_cmd podman
need_cmd python3
need_cmd curl
need_cmd openssl
need_cmd cargo

RUN_ID="$(openssl rand -hex 6)"
WORK_DIR="$ROOT_DIR/.scratch/smoke-${RUN_ID}"
mkdir -p "$WORK_DIR"
chmod 700 "$WORK_DIR"

PG_CONTAINER="relay-smoke-${RUN_ID}-pg"
MAIL_CONTAINER="relay-smoke-${RUN_ID}-mail"
SERVER_PID=""
LISTEN_PID=""

stop_pid() {
  local pid="$1" sig="${2:-TERM}"
  [ -n "$pid" ] || return 0
  if kill -0 "$pid" 2>/dev/null; then
    kill "-${sig}" "$pid" 2>/dev/null || true
    for _ in $(seq 1 25); do
      if ! kill -0 "$pid" 2>/dev/null; then
        break
      fi
      sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
      kill -KILL "$pid" 2>/dev/null || true
    fi
    wait "$pid" 2>/dev/null || true
  fi
}

cleanup() {
  local rc=$?
  stop_pid "$LISTEN_PID" INT
  stop_pid "$SERVER_PID" TERM
  podman rm -f "$PG_CONTAINER" "$MAIL_CONTAINER" >/dev/null 2>&1 || true
  if [ "$rc" -ne 0 ] && [ -s "$WORK_DIR/server.log" ]; then
    printf '%s\n' '--- private relay-server log tail ---' >&2
    tail -n 30 "$WORK_DIR/server.log" >&2 || true
  fi
  if [ "$rc" -eq 0 ]; then
    rm -rf "$WORK_DIR"
  fi
}
trap cleanup EXIT

RELAY="${RELAY_CLI:-$ROOT_DIR/target/debug/relay}"
RELAY_SERVER="${RELAY_SERVER:-$ROOT_DIR/target/debug/relay-server}"
if [ "${RELAY_SKIP_BUILD:-0}" != "1" ]; then
  if [ "${CARGO_NET_OFFLINE:-false}" = "true" ]; then
    cargo build --quiet --offline -p relay-server -p relay-cli
  else
    cargo build --quiet --offline -p relay-server -p relay-cli 2>/dev/null \
      || cargo build --quiet -p relay-server -p relay-cli
  fi
fi
[ -x "$RELAY" ] || fail "relay binary not found (build with: cargo build -p relay-cli)"
[ -x "$RELAY_SERVER" ] || fail "relay-server binary not found (build with: cargo build -p relay-server)"

read -r PG_PORT SMTP_PORT MAILPIT_PORT SERVER_PORT < <(
  python3 -I -c '
import socket
socks = []
for _ in range(4):
    s = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    s.bind(("127.0.0.1", 0))
    socks.append(s)
ports = [str(s.getsockname()[1]) for s in socks]
for s in socks:
    s.close()
print(" ".join(ports))
'
)

DB_PASSWORD="$(openssl rand -hex 16)"

podman run -d \
  --name "$PG_CONTAINER" \
  -p "127.0.0.1:${PG_PORT}:5432" \
  -e "POSTGRES_USER=relay" \
  -e "POSTGRES_DB=relay" \
  -e "POSTGRES_PASSWORD=${DB_PASSWORD}" \
  docker.io/library/postgres:17-alpine >/dev/null || fail "start throwaway postgres"

podman run -d \
  --name "$MAIL_CONTAINER" \
  -p "127.0.0.1:${SMTP_PORT}:1025" \
  -p "127.0.0.1:${MAILPIT_PORT}:8025" \
  docker.io/axllent/mailpit:v1 >/dev/null || fail "start throwaway mailpit"

pg_ready=0
for _ in $(seq 1 100); do
  if podman exec "$PG_CONTAINER" pg_isready -h 127.0.0.1 -p 5432 -U relay -d relay >/dev/null 2>&1; then
    pg_ready=1
    break
  fi
  sleep 0.2
done
[ "$pg_ready" -eq 1 ] || fail "throwaway postgres readiness"
pass "throwaway postgres ready"

MAILPIT="http://127.0.0.1:${MAILPIT_PORT}"
mail_ready=0
for _ in $(seq 1 100); do
  if curl -sf "${MAILPIT}/readyz" >/dev/null 2>&1; then
    mail_ready=1
    break
  fi
  sleep 0.2
done
[ "$mail_ready" -eq 1 ] || fail "throwaway mailpit readiness"
pass "throwaway mailpit ready"

TOKEN_KEYS_FILE="$WORK_DIR/token-keys.json"
"$RELAY_SERVER" keygen "$TOKEN_KEYS_FILE" >/dev/null || fail "generate signing key"
pass "generate signing key"

DB_URL="postgres://relay:${DB_PASSWORD}@127.0.0.1:${PG_PORT}/relay"
RELAY_DATABASE_URL="$DB_URL" "$RELAY_SERVER" migrate >"$WORK_DIR/migrate.log" 2>&1 \
  || fail "run migrations"
pass "run migrations"

SERVER_URL="http://127.0.0.1:${SERVER_PORT}"
RELAY_BIND_ADDR="127.0.0.1:${SERVER_PORT}" \
RELAY_DATABASE_URL="$DB_URL" \
RELAY_SMTP_URL="smtp://127.0.0.1:${SMTP_PORT}" \
RELAY_SMTP_FROM="Relay <no-reply@localhost>" \
RELAY_PUBLIC_BASE_URL="$SERVER_URL" \
RELAY_TOKEN_KEYS_FILE="$TOKEN_KEYS_FILE" \
"$RELAY_SERVER" >"$WORK_DIR/server.log" 2>&1 &
SERVER_PID=$!

server_ready=0
for _ in $(seq 1 75); do
  if ! kill -0 "$SERVER_PID" 2>/dev/null; then
    fail "private relay-server exited early"
  fi
  if [ "$(curl -s -o /dev/null -w '%{http_code}' "$SERVER_URL/healthz" || true)" = "200" ]; then
    server_ready=1
    break
  fi
  sleep 0.2
done
[ "$server_ready" -eq 1 ] || fail "server healthz timeout"
pass "server healthz"

run_cli_as() {
  # Runs relay with RELAY_CONFIG_DIR and optional stdin password; never echoes secrets.
  local cfg_dir="$1"
  local pw="${2-}"
  shift 2
  if [ -n "$pw" ]; then
    printf '%s\n' "$pw" | RELAY_CONFIG_DIR="$cfg_dir" "$RELAY" "$@"
  else
    RELAY_CONFIG_DIR="$cfg_dir" "$RELAY" "$@"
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

expect_regex() {
  local name="$1" pattern="$2" output="$3"
  if printf '%s\n' "$output" | grep -Eq "$pattern"; then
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

wait_for_log() {
  local file="$1" pattern="$2" pid="${3-}"
  for _ in $(seq 1 100); do
    if grep -Eq "$pattern" "$file" 2>/dev/null; then
      return 0
    fi
    if [ -n "$pid" ] && ! kill -0 "$pid" 2>/dev/null; then
      return 1
    fi
    sleep 0.1
  done
  return 1
}

setup_user() {
  local label="$1" cfg_dir="$2" handle="$3" email="$4" pw="$5"
  local out code
  mkdir -p "$cfg_dir"
  chmod 700 "$cfg_dir"

  out="$(run_cli_as "$cfg_dir" "" server "$SERVER_URL" 2>&1)" || fail "set server for $label"
  expect_output "set server for $label" "Server saved." "$out"

  out="$(run_cli_as "$cfg_dir" "$pw" register "$handle" "$email" 2>&1)" || fail "register $label"
  expect_output "register $label" "Registration accepted." "$out"

  code="$(fetch_email_code "$email" subject 'is your Relay code' 2>/dev/null)" || fail "fetch verification code for $label"
  [ -n "$code" ] || fail "fetch verification code for $label"
  pass "fetch verification code for $label"

  out="$(run_cli_as "$cfg_dir" "$pw" verify --email "$email" "$code" 2>&1)" || fail "verify $label"
  expect_output "verify $label" "Email verified." "$out"

  out="$(run_cli_as "$cfg_dir" "$pw" login "$handle" 2>&1)" || fail "login $label"
  expect_output "login $label" "Logged in." "$out"
}

CFG_A="$WORK_DIR/cfg-a"
CFG_B="$WORK_DIR/cfg-b"
CFG_C="$WORK_DIR/cfg-c"

USER_A="smoke${RUN_ID}a"
USER_B="smoke${RUN_ID}b"
USER_C="smoke${RUN_ID}c"

PW_A="pw-$(openssl rand -hex 12)"
PW_B="pw-$(openssl rand -hex 12)"
PW_C="pw-$(openssl rand -hex 12)"

setup_user "user A" "$CFG_A" "$USER_A" "${USER_A}@example.test" "$PW_A"
setup_user "user B" "$CFG_B" "$USER_B" "${USER_B}@example.test" "$PW_B"
setup_user "user C" "$CFG_C" "$USER_C" "${USER_C}@example.test" "$PW_C"

# Step d: open direct chat and verify chats listing for both users.
out="$(run_cli_as "$CFG_A" "" open "$USER_B" 2>&1)" || fail "open direct chat"
IFS=$'\t' read -r CHAT_ID PEER_HANDLE CHAT_STATUS <<<"$out"
[ -n "${CHAT_ID:-}" ] || fail "open direct chat returned empty id"
[ "${PEER_HANDLE:-}" = "$USER_B" ] || fail "open direct chat peer mismatch"
[ "${CHAT_STATUS:-}" = "new" ] || fail "open direct chat expected new status"
pass "open direct chat ($USER_A -> $USER_B: new)"

out="$(run_cli_as "$CFG_A" "" chats 2>&1)" || fail "chats for user A"
expect_regex "chats lists user B for user A" "^${CHAT_ID}[[:space:]]+${USER_B}[[:space:]]+" "$out"

out="$(run_cli_as "$CFG_B" "" chats 2>&1)" || fail "chats for user B"
expect_regex "chats lists user A for user B" "^${CHAT_ID}[[:space:]]+${USER_A}[[:space:]]+" "$out"

# Step e: B listens in background, A sends hello-1, B receives #1 live.
LISTEN_LOG_1="$WORK_DIR/listen-1.log"
: >"$LISTEN_LOG_1"
RELAY_CONFIG_DIR="$CFG_B" "$RELAY" listen >"$LISTEN_LOG_1" 2>&1 &
LISTEN_PID=$!

wait_for_log "$LISTEN_LOG_1" '^caught up at ' "$LISTEN_PID" || fail "user B initial listen caught up"
pass "user B listen caught up"

out="$(run_cli_as "$CFG_A" "" send "$CHAT_ID" hello-1 2>&1)" || fail "send hello-1"
expect_regex "user A sent hello-1 (#1)" '^sent[[:space:]]+#1[[:space:]]+' "$out"

wait_for_log "$LISTEN_LOG_1" "^event[[:space:]]+[0-9]+[[:space:]]+message\\.new[[:space:]]+${CHAT_ID}[[:space:]]+#1$" "$LISTEN_PID" \
  || fail "user B live event #1"
pass "user B received live event #1"

# Step f: A sends hello-2 -> #2 arrives live; stop B (SIGINT) and restart listen -> caught up, no duplicates.
out="$(run_cli_as "$CFG_A" "" send "$CHAT_ID" hello-2 2>&1)" || fail "send hello-2"
expect_regex "user A sent hello-2 (#2)" '^sent[[:space:]]+#2[[:space:]]+' "$out"

wait_for_log "$LISTEN_LOG_1" "^event[[:space:]]+[0-9]+[[:space:]]+message\\.new[[:space:]]+${CHAT_ID}[[:space:]]+#2$" "$LISTEN_PID" \
  || fail "user B live event #2"
pass "user B received live event #2"

kill -INT "$LISTEN_PID"
wait "$LISTEN_PID" || fail "user B listen exit on SIGINT"
LISTEN_PID=""
pass "user B listen stopped cleanly on SIGINT"

LISTEN_LOG_2="$WORK_DIR/listen-2.log"
: >"$LISTEN_LOG_2"
RELAY_CONFIG_DIR="$CFG_B" "$RELAY" listen >"$LISTEN_LOG_2" 2>&1 &
LISTEN_PID=$!

wait_for_log "$LISTEN_LOG_2" '^caught up at ' "$LISTEN_PID" || fail "user B resumed listen caught up"
kill -INT "$LISTEN_PID"
wait "$LISTEN_PID" || fail "user B resumed listen exit on SIGINT"
LISTEN_PID=""

if grep -Eq '^event[[:space:]]' "$LISTEN_LOG_2"; then
  fail "user B resumed listen replayed duplicate events"
fi
pass "user B listen resumed from saved cursor with caught up and no duplicates"

# Step g: B replies (#3) and verifies history shows #1..#3 oldest->newest with me/them correct.
out="$(run_cli_as "$CFG_B" "" send "$CHAT_ID" hello-3 2>&1)" || fail "send hello-3"
expect_regex "user B sent hello-3 (#3)" '^sent[[:space:]]+#3[[:space:]]+' "$out"

history_out="$(run_cli_as "$CFG_B" "" history "$CHAT_ID" 2>&1)" || fail "history for user B"
python3 -I - "$history_out" <<'PY' || fail "history order/me/them verification"
import sys

lines = [line for line in sys.argv[1].splitlines() if line.strip()]
expected = [
    ("#1", "them", "hello-1"),
    ("#2", "them", "hello-2"),
    ("#3", "me", "hello-3"),
]
if len(lines) != len(expected):
    raise SystemExit(f"expected {len(expected)} lines, got {len(lines)}")
for line, (seq, sender, body) in zip(lines, expected):
    parts = line.split("\t")
    if len(parts) != 4 or parts[0] != seq or parts[2] != sender or parts[3] != body:
        raise SystemExit(f"unexpected history line: {line!r}")
PY
pass "user B history shows #1..#3 oldest->newest with me/them"

# Step h: non-member user C send fails with friendly "not in that chat" error.
expect_fail_contains "non-member send rejected" "not in that chat" run_cli_as "$CFG_C" "" send "$CHAT_ID" x

printf 'ALL PASS\n'
