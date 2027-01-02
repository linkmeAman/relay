# Relay governance enforcement

This directory holds the mechanical enforcement scripts, mirrored repository configuration files, and PR review template for the [Relay governance rulebook](../00_README.md). Checker scripts stay in place under `docs/governance/enforcement/scripts/`; mirrored config files are copied to their target paths at the gate when the corresponding repository skeleton or app directory is created.

## Enforcement assets and installation targets

| Enforcement file | Install target path | Gate when installed | Rule files enforced |
|---|---|---|---|
| `docs/governance/enforcement/deny.toml` | `deny.toml` (repo root) | `G0` | `01_decision_governance.md` (`DEC`), `02_architecture.md` (`ARC`), `06_client_engine.md` (`CE`), `09_security_privacy.md` (`SEC`), `10_testing_quality.md` (`TST`) |
| `docs/governance/enforcement/.github/workflows/governance.yml` | `.github/workflows/governance.yml` | `G0` | `00_README.md`, `02_architecture.md` (`ARC`), `04_backend.md` (`BE`), `05_protocol.md` (`PRO`), `06_client_engine.md` (`CE`), `07_ui_structure.md` (`UIA`), `08_ui_design_and_decisions.md` (`UID`), `10_testing_quality.md` (`TST`), `12_release_gates.md` (`REL`), `13_workflow.md` (`WF`) |
| `.github/workflows/mobile-ci.yml` | `.github/workflows/mobile-ci.yml` | When `apps/mobile/` exists (`G1` spike / Week 12) | `10_testing_quality.md` (`TST-038`, `TST-039`), `13_workflow.md` (`WF-023`, `WF-024`, `WF-028`) |
| `docs/governance/enforcement/.github/pull_request_template.md` | `.github/pull_request_template.md` | `G0` | All rule files (`01`–`13`: `DEC`, `ARC`, `SOL`, `BE`, `PRO`, `CE`, `UIA`, `UID`, `SEC`, `TST`, `OPS`, `REL`, `WF`) |
| `docs/governance/enforcement/apps/mobile/analysis_options.yaml` | `apps/mobile/analysis_options.yaml` | When Flutter app is created (`G1` spike / Week 12) | `07_ui_structure.md` (`UIA`), `08_ui_design_and_decisions.md` (`UID`), `10_testing_quality.md` (`TST`), `13_workflow.md` (`WF`) |
| `docs/governance/enforcement/scripts/check_rules_format.py` (+ `test_check_rules_format.py`) | Stays in place | Active at `G0` (stays in place) | `00_README.md`, `waivers.md`, and all numbered rule files (`01`–`13`) |
| `docs/governance/enforcement/scripts/check_protected_paths.py` (+ `test_check_protected_paths.py`) | Stays in place | Active at `G0` (stays in place) | `01_decision_governance.md` (`DEC`), `02_architecture.md` (`ARC`), `06_client_engine.md` (`CE`), `13_workflow.md` (`WF`) |
| `docs/governance/enforcement/scripts/check_commit_messages.py` (+ `test_check_commit_messages.py`) | Stays in place | Active at `G0` (stays in place) | `13_workflow.md` (`WF`), `AGENTS.md` hard rule 3 |
| `docs/governance/enforcement/scripts/check_todos.py` (+ `test_check_todos.py`) | Stays in place | Active at `G0` (stays in place) | `13_workflow.md` (`WF-029`) |
| `docs/governance/enforcement/scripts/check_screenshots.py` (+ `test_check_screenshots.py`) | Stays in place | Active (stays in place) | `07_ui_structure.md` (`UIA-040`), `08_ui_design_and_decisions.md` (`UID-040`) |
| `docs/governance/enforcement/scripts/check_secrets.py` (+ `test_check_secrets.py`) | Stays in place | Active at `G0` (stays in place) | `09_security_privacy.md` (`SEC-032`) |
| `docs/governance/enforcement/scripts/check_pr_labels.py` (+ `test_check_pr_labels.py`) | Stays in place; run by `.github/workflows/pr-labels.yml` (job `pr-label-check`) | Active at `G0` (stays in place) | `13_workflow.md` (`WF-010`), `05_protocol.md` (`PRO-005`) |
| `docs/governance/enforcement/scripts/check_protocol_fixtures.py` (+ `test_check_protocol_fixtures.py`) | Stays in place | Active at `G2` (stays in place) | `05_protocol.md` (`PRO`), `10_testing_quality.md` (`TST`) |
| `docs/governance/enforcement/scripts/check_sqlx_offline.py` (+ `test_check_sqlx_offline.py`) | Stays in place | Active at `G2` (stays in place) | `04_backend.md` (`BE`), `10_testing_quality.md` (`TST`), `12_release_gates.md` (`REL`), `13_workflow.md` (`WF`) |
| `docs/governance/enforcement/scripts/check_architecture.py` (+ `test_check_architecture.py`, `fixtures/`) | Stays in place | Active when `Cargo.toml` exists (`G0`, stays in place) | `02_architecture.md` (`ARC`), `06_client_engine.md` (`CE`), `10_testing_quality.md` (`TST`) |
| `docs/governance/enforcement/scripts/check_dart_architecture.py` (+ `test_check_dart_architecture.py`) | Stays in place | Active when `apps/mobile/lib` exists (`G1` spike / Week 12, stays in place) | `07_ui_structure.md` (`UIA`), `08_ui_design_and_decisions.md` (`UID`), `10_testing_quality.md` (`TST`) |
| `docs/governance/enforcement/scripts/conformance_report.py` (+ `test_conformance_report.py`) | Stays in place | Active at `G0` (stays in place) | Generates `docs/governance/CONFORMANCE.md` across `01`–`13` |

## How to run each check locally

Run commands from the repository root.

Branch protection gate manifest (`WF-002`, `WF-003`, `WF-011`): `python3 docs/governance/enforcement/scripts/check_branch_protection.py`; see [branch-protection.md](branch-protection.md) for live JSON checks and owner setup.

### Always runnable (before Rust or Flutter code exists)

1. **Governance checker self-tests:**
   ```sh
   python3 -m unittest discover -s docs/governance/enforcement/scripts -p 'test_*.py'
   ```
2. **Rulebook format and waiver register check:**
   ```sh
   python3 docs/governance/enforcement/scripts/check_rules_format.py docs/governance
   ```
3. **Protected paths check** (`prj-docs/` always blocked; generated bridge outputs blocked unless `crates/relay-bridge/src/api/` also changed):
   ```sh
   python3 docs/governance/enforcement/scripts/check_protected_paths.py origin/main
   ```
4. **Commit message / PR title check** (Conventional Commits `type(scope): summary` and rule/ADR ID in parentheses; no surrounding backticks; merge commits exempt in range mode; CI runs `--subject` against the squash-merge PR title):
   ```sh
   python3 docs/governance/enforcement/scripts/check_commit_messages.py --subject "feat(scope): summary (WF-005)"
   python3 docs/governance/enforcement/scripts/check_commit_messages.py origin/main..HEAD
   ```
5. **TODO/FIXME tracking check** (flags whole-word `TODO`/`FIXME` in git-tracked files unless followed by `(#<digits>)` or `(ADR-<digits>)`; skips `prj-docs/`, generated bridge files, lockfiles, binaries, governance rule prose, and checker fixtures):
   ```sh
   python3 docs/governance/enforcement/scripts/check_todos.py
   python3 docs/governance/enforcement/scripts/check_screenshots.py
   ```
6. **Secret scanning check** (scans git-tracked files for committed `.env` files other than `.env.example`, private-key blocks, PASETO keys/tokens, AWS/GitHub/Slack tokens, and non-placeholder secret literals in config files; skips only the `config-secret` heuristic under `docs/protocol/fixtures/` while keeping all high-confidence patterns active there; skips `prj-docs/`, generated bridge files, lockfiles, binaries, and checker self/fixtures):
   ```sh
   python3 docs/governance/enforcement/scripts/check_secrets.py
   ```
7. **Governance conformance report regeneration** (committed at `docs/governance/CONFORMANCE.md`):
   ```sh
   python3 docs/governance/enforcement/scripts/conformance_report.py
   ```
8. **PR label check** (`WF-010`: `compat` for `crates/relay-protocol/` or `docs/protocol/fixtures/`, `migration` for PostgreSQL/SQLite migrations, `security` for auth/`relay-crypto`/secrets/security configs; `PRO-005`: editing, renaming, or removing an existing `docs/protocol/fixtures/` file also needs a `Compatibility: <impact>` line or `## Compatibility` section in the PR body; path table in the script docstring; labels via `--label`/`PR_LABELS` JSON, body via `--body-file`/`PR_BODY`):
   ```sh
   python3 docs/governance/enforcement/scripts/check_pr_labels.py --base-ref origin/main --label compat --body-file pr-body.md
   ```

### Once the Rust workspace (`Cargo.toml`) exists (`G0`+)

9. **Rust crate dependency-direction check:**
   ```sh
   cargo metadata --format-version 1 | python3 docs/governance/enforcement/scripts/check_architecture.py
   ```
10. **Rust dependency policy check** (requires `deny.toml` at repo root and `cargo-deny` installed):
   ```sh
   cargo deny check
   ```
11. **Protocol golden fixtures check** (valid JSON, test references under `crates/`, and `include_str!` path existence):
    ```sh
    python3 docs/governance/enforcement/scripts/check_protocol_fixtures.py
    ```
12. **SQLx offline metadata heuristic check** (run-free heuristic: `sqlx::query*!` macro count <= `.sqlx/query-*.json` count, and every `.sqlx` table reference exists in `server/relay-server/migrations/*.sql`):
    ```sh
    python3 docs/governance/enforcement/scripts/check_sqlx_offline.py
    ```
    **Authoritative SQLx offline and migration verification** (requires a running PostgreSQL instance and `DATABASE_URL` exported; run automatically in `.github/workflows/rust-ci.yml` job `postgres-migrations` for `REL-017`, `TST-036`, `TST-037`, `BE-035`, `WF-025`):
    ```sh
    # Fresh database migration + SQLx offline verification
    cargo sqlx migrate run --source server/relay-server/migrations
    cargo sqlx prepare --workspace --check -- --all-targets

    # N-1 schema upgrade check on a second database (compute <N-1> from server/relay-server/migrations/*.sql)
    cargo sqlx migrate run --source server/relay-server/migrations --target-version <N-1>
    cargo sqlx migrate run --source server/relay-server/migrations
    cargo sqlx prepare --workspace --check -- --all-targets
    ```

13. **`deny_unknown_fields` guard** (`PRO-014`: protocol wire types must ignore unknown JSON fields; CI step `grep-no-deny-unknown-fields`):
    ```sh
    ! grep -rn deny_unknown_fields crates/relay-protocol
    ```

### Once the Flutter app (`apps/mobile/lib`) exists (`G1` spike / Week 12+)

14. **Dart layer, import, banned-package, and token check:**
    ```sh
    python3 docs/governance/enforcement/scripts/check_dart_architecture.py apps/mobile/lib
    ```
15. **Flutter analyzer and lints** (requires `apps/mobile/analysis_options.yaml` installed and `flutter pub get` run):
    ```sh
    (cd apps/mobile && flutter analyze)
    ```
16. **Gallery of app pictures check** (`docs/screenshots/README.md` lists every whole-screen golden; `--write` regenerates it after a change of the design):
   ```sh
   python3 docs/governance/enforcement/scripts/check_screenshots.py
   ```

## Installing mirrored configs

Do not move the scripts out of `docs/governance/enforcement/scripts/`; `.github/workflows/governance.yml` invokes them at those paths directly.

At gate `G0` (workspace skeleton):

```sh
cp docs/governance/enforcement/deny.toml deny.toml
mkdir -p .github/workflows
cp docs/governance/enforcement/.github/pull_request_template.md .github/pull_request_template.md
cp docs/governance/enforcement/.github/workflows/governance.yml .github/workflows/governance.yml
```

When creating `apps/mobile/` (`G1` spike / Week 12):

```sh
cp docs/governance/enforcement/apps/mobile/analysis_options.yaml apps/mobile/analysis_options.yaml
```
