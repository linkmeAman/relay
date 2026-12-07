#!/usr/bin/env bash
# Local Gate G0 verification script (TST-034, TST-035, TST-041, WF-027, REL-008).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT_DIR"

E="docs/governance/enforcement/scripts"

python3 -m unittest discover -s "$E" -p 'test_*.py'
python3 "$E/check_rules_format.py" docs/governance

if [[ -f Cargo.toml ]]; then
  cargo fmt --all --check
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cargo metadata --quiet --format-version 1 | python3 "$E/check_architecture.py"
  if [[ -f deny.toml ]] && command -v cargo-deny >/dev/null 2>&1; then
    if [[ "${CARGO_NET_OFFLINE:-false}" == "true" ]]; then
      cargo deny --offline check bans licenses sources  # advisories need network; CI audit.yml covers them
    else
      cargo deny check
    fi
  fi
fi

echo "GATE OK"
