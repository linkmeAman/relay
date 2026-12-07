#!/usr/bin/env bash
# Local development runner for relay-server (BE-047).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

# Default bind address is for LOCAL DEV ONLY (BE-047 requires explicit env in non-dev environments).
export RELAY_BIND_ADDR="${RELAY_BIND_ADDR:-127.0.0.1:8080}"

echo "Required env: RELAY_BIND_ADDR=${RELAY_BIND_ADDR}"
exec cargo run -p relay-server
