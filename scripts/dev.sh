#!/usr/bin/env bash
# Local development runner for relay-server (BE-047, OPS-024, OPS-026).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

if [[ -f "$ROOT_DIR/.env" ]]; then
  set -a
  # shellcheck source=/dev/null
  source "$ROOT_DIR/.env"
  set +a
fi

if command -v podman >/dev/null 2>&1 && podman compose version >/dev/null 2>&1; then
  COMPOSE_CMD=(podman compose)
elif command -v docker >/dev/null 2>&1 && docker compose version >/dev/null 2>&1; then
  COMPOSE_CMD=(docker compose)
else
  echo "Error: neither 'podman compose' nor 'docker compose' is available." >&2
  exit 1
fi

"${COMPOSE_CMD[@]}" -f "$ROOT_DIR/infrastructure/docker/compose.yml" up -d --wait postgres mailpit

# Default bind address is for LOCAL DEV ONLY (BE-047 requires explicit env in non-dev environments).
export RELAY_BIND_ADDR="${RELAY_BIND_ADDR:-127.0.0.1:8080}"

mkdir -p .scratch
if [[ ! -f "$RELAY_TOKEN_KEYS_FILE" ]]; then
  cargo run -p relay-server -- keygen "$RELAY_TOKEN_KEYS_FILE"
fi
cargo run -p relay-server -- migrate

echo "Starting relay-server on RELAY_BIND_ADDR=${RELAY_BIND_ADDR}"
exec cargo run -p relay-server
