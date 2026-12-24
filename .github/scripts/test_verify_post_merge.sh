#!/usr/bin/env bash
# Unit tests for post-merge verify decision logic extracted from .github/workflows/post-merge.yml (WF-011).
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
workflow_file="$repo_root/.github/workflows/post-merge.yml"

tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT

fn_file="$tmpdir/evaluate_post_merge.sh"
awk '
  /# BEGIN verify-decision-logic/ { capture = 1; next }
  /# END verify-decision-logic/ { capture = 0; exit }
  capture { sub(/^          /, ""); print }
' "$workflow_file" > "$fn_file"

if ! grep -q '^evaluate_post_merge()' "$fn_file"; then
  echo "FAIL: could not extract evaluate_post_merge from $workflow_file" >&2
  exit 1
fi

# shellcheck source=/dev/null
source "$fn_file"

write_all_green_checks() {
  local out="$1"
  cat > "$out" <<'EOF'
{
  "check_runs": [
    {"id": 1, "name": "Format, Clippy, and Test", "status": "completed", "conclusion": "success"},
    {"id": 2, "name": "PostgreSQL Migrations and SQLx Offline Check", "status": "completed", "conclusion": "success"},
    {"id": 3, "name": "Governance rules format and checker tests", "status": "completed", "conclusion": "success"},
    {"id": 4, "name": "Rust crate architecture and cargo-deny", "status": "completed", "conclusion": "success"},
    {"id": 5, "name": "Dart layer and import architecture", "status": "completed", "conclusion": "skipped"},
    {"id": 6, "name": "Governance conformance report", "status": "completed", "conclusion": "neutral"},
    {"id": 7, "name": "Flutter (Linux)", "status": "completed", "conclusion": "success"},
    {"id": 8, "name": "Rust mobile cross-compile", "status": "completed", "conclusion": "success"},
    {"id": 9, "name": "Rust mobile cross-compile (macOS)", "status": "completed", "conclusion": "success"},
    {"id": 10, "name": "Bridge codegen drift", "status": "completed", "conclusion": "success"}
  ]
}
EOF
}

assert_case() {
  local name="$1"
  local expected_full="$2"
  local expected_pr="$3"
  local expected_substr="$4"
  shift 4

  local actual_full actual_pr actual_reason
  {
    IFS= read -r actual_full
    IFS= read -r actual_pr
    IFS= read -r actual_reason
  } < <(evaluate_post_merge "$@")

  if [ "$actual_full" != "$expected_full" ]; then
    echo "FAIL [$name]: expected full=$expected_full, got full=$actual_full (reason=$actual_reason)" >&2
    exit 1
  fi
  if [ "$actual_pr" != "$expected_pr" ]; then
    echo "FAIL [$name]: expected pr=$expected_pr, got pr=$actual_pr (reason=$actual_reason)" >&2
    exit 1
  fi
  if [[ "$actual_reason" != *"$expected_substr"* ]]; then
    echo "FAIL [$name]: expected reason to contain '$expected_substr', got '$actual_reason'" >&2
    exit 1
  fi
  echo "PASS [$name]: full=$actual_full pr=${actual_pr:-none} ($actual_reason)"
}

sha="1111111222222233333334444444555555566666"
tree_a="aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
tree_b="bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"

# Shared fixtures
pulls_empty="$tmpdir/pulls_empty.json"
printf '[]\n' > "$pulls_empty"

pulls_merged="$tmpdir/pulls_merged.json"
cat > "$pulls_merged" <<'EOF'
[
  {"number": 41, "merged_at": null, "base": {"ref": "main"}, "head": {"sha": "0000000"}},
  {"number": 42, "merged_at": "2026-12-10T01:00:00Z", "base": {"ref": "main"}, "head": {"sha": "abcdef1234567890"}}
]
EOF

checks_green="$tmpdir/checks_green.json"
write_all_green_checks "$checks_green"

checks_pending="$tmpdir/checks_pending.json"
jq '.check_runs |= map(if .name == "Rust mobile cross-compile" then .status = "in_progress" | .conclusion = null else . end)' "$checks_green" > "$checks_pending"

checks_failed="$tmpdir/checks_failed.json"
jq '.check_runs |= map(if .name == "Format, Clippy, and Test" then .conclusion = "failure" else . end)' "$checks_green" > "$checks_failed"

checks_non_mobile="$tmpdir/checks_non_mobile.json"
jq '.check_runs |= map(select(.name | test("^(Flutter|Rust mobile|Bridge codegen)") | not))' "$checks_green" > "$checks_non_mobile"

checks_rerun="$tmpdir/checks_rerun.json"
jq '.check_runs += [{"id": 99, "name": "Format, Clippy, and Test", "status": "completed", "conclusion": "success"}]' "$checks_failed" > "$checks_rerun"

files_docs="$tmpdir/files_docs.json"
printf '[{"filename": "docs/ci.md"}]\n' > "$files_docs"

files_mobile="$tmpdir/files_mobile.json"
printf '[{"filename": "apps/mobile/lib/main.dart"}]\n' > "$files_mobile"

files_storage="$tmpdir/files_storage.json"
printf '[{"filename": "crates/relay-storage/src/lib.rs"}]\n' > "$files_storage"

files_cargo_lock="$tmpdir/files_cargo_lock.json"
printf '[{"filename": "Cargo.lock"}]\n' > "$files_cargo_lock"

files_server="$tmpdir/files_server.json"
printf '[{"filename": "server/relay-server/src/lib.rs"}]\n' > "$files_server"

# 1. No PR
assert_case "no_pr" "true" "" "no merged PR" \
  "false" "$sha" "$pulls_empty" "$tree_a" "$tree_a" "$checks_green" "$files_docs"

# 2. Tree mismatch
assert_case "tree_mismatch" "true" "42" "differs from main commit tree" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_b" "$checks_green" "$files_docs"

# 3. Pending check
assert_case "pending_check" "true" "42" "pending check run: Rust mobile cross-compile" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_pending" "$files_mobile"

# 4. Failed check
assert_case "failed_check" "true" "42" "unsuccessful check run: Format, Clippy, and Test" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_failed" "$files_mobile"

# 5. All green (full=false)
assert_case "all_green" "false" "42" "verified by PR #42 — tree identical, all required checks green" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_green" "$files_mobile"

# 6. force_full
assert_case "force_full" "true" "42" "force_full input was set to true" \
  "true" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_green" "$files_mobile"

# Extra 7. Docs-only PR skips mobile-ci legitimately
assert_case "docs_pr_no_mobile" "false" "42" "verified by PR #42 — tree identical, all required checks green" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_non_mobile" "$files_docs"

# Extra 8. Mobile PR missing mobile-ci check runs triggers full=true
assert_case "mobile_pr_missing_checks" "true" "42" "missing required check run: Flutter (Linux)" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_non_mobile" "$files_mobile"

# Extra 9. Rerun of failed job with higher check_run id passes
assert_case "rerun_passes" "false" "42" "verified by PR #42 — tree identical, all required checks green" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_rerun" "$files_mobile"

# Extra 10-14. GitHub API lookup failures fall back to full CI without failing verify
empty_file="$tmpdir/empty.json"
: > "$empty_file"
missing_file="$tmpdir/does_not_exist.json"

assert_case "api_failure_pulls_empty" "true" "" "GitHub API lookup failed (pulls); running full CI" \
  "false" "$sha" "$empty_file" "$tree_a" "$tree_a" "$checks_green" "$files_docs"

assert_case "api_failure_trees_empty" "true" "42" "GitHub API lookup failed (commit trees); running full CI" \
  "false" "$sha" "$pulls_merged" "" "$tree_a" "$checks_green" "$files_docs"

assert_case "api_failure_check_runs_missing" "true" "42" "GitHub API lookup failed (check-runs); running full CI" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$missing_file" "$files_docs"

assert_case "api_failure_pr_files_empty" "true" "42" "GitHub API lookup failed (PR files); running full CI" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_green" "$empty_file"

assert_case "api_failure_explicit_error" "true" "42" "GitHub API lookup failed (check-runs); running full CI" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_green" "$files_docs" "check-runs"

# Extra 15-17. Mobile dependency path filter cases
assert_case "storage_pr_missing_mobile_checks" "true" "42" "missing required check run: Flutter (Linux)" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_non_mobile" "$files_storage"

assert_case "cargo_lock_pr_missing_mobile_checks" "true" "42" "missing required check run: Flutter (Linux)" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_non_mobile" "$files_cargo_lock"

assert_case "server_pr_no_mobile" "false" "42" "verified by PR #42 — tree identical, all required checks green" \
  "false" "$sha" "$pulls_merged" "$tree_a" "$tree_a" "$checks_non_mobile" "$files_server"

echo "ALL 17 verify decision logic tests passed"
