# Continuous Integration and Post-Merge Verification

Relay runs full CI checks on pull requests so `main` stays green without duplicating heavy builds on every merge (`WF-002`, `WF-011`).

## Pull request workflows

Every pull request targeting `main` runs the required workflows (`WF-011`) with per-PR concurrency cancellation so pushing a new commit cancels superseded runs:

1. **Rust CI** (`.github/workflows/rust-ci.yml`)
   - **Format, Clippy, and Test**: `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, and `cargo test --workspace --locked` with `SQLX_OFFLINE=true` (`WF-022`, `WF-023`, `WF-027`, `TST-034`, `TST-036`).
   - **PostgreSQL Migrations and SQLx Offline Check**: applies `server/relay-server/migrations` to a fresh database and upgrades from `N-1` to latest, verifying `cargo sqlx prepare --workspace --check -- --all-targets` (`WF-025`, `TST-037`).
2. **Mobile CI** (`.github/workflows/mobile-ci.yml`) — triggers on every PR (and on pushes to `dev/**` touching mobile paths):
   - **Flutter (Linux)**: `flutter pub get --enforce-lockfile`, `dart format`, `flutter analyze`, `flutter test` (including Linux golden baselines), Android `:app:testDebugUnitTest` after `flutter build apk --debug --config-only` prepares Gradle with Temurin 17, and `check_dart_architecture.py` (`WF-023`, `WF-024`, `WF-028`, `TST-038`).
   - **Rust mobile cross-compile**: Android NDK build of `relay-bridge` for `arm64-v8a`, `armeabi-v7a`, and `x86_64` (`TST-039`).
   - **Rust mobile cross-compile (macOS)**: iOS build of `relay-bridge` for `aarch64-apple-ios` and `aarch64-apple-ios-sim` (`TST-039`).
   - **Bridge codegen drift**: regenerates `flutter_rust_bridge` bindings and fails if committed generated outputs differ (`WF-026`, `TST-040`).

   On pull requests, an initial `changes` job checks `git diff` against the PR base so heavy mobile build/test jobs only run when `apps/mobile/**`, `crates/relay-bridge/**`, `crates/relay-core/**`, `crates/relay-storage/**`, `crates/relay-sync/**`, `crates/relay-network/**`, `crates/relay-protocol/**`, `crates/relay-domain/**`, `Cargo.toml`, `Cargo.lock`, or `.github/workflows/mobile-ci.yml` changed. When none of those paths changed, those jobs are skipped and the required **Flutter (Linux)** gate job still runs and reports success (`no mobile changes; skipped`), so branch protection never stalls on non-mobile PRs (`WF-011`). Pushes to `dev/**` and `workflow_call` runs from `post-merge.yml` always set `mobile=true` and run all mobile jobs.

   A macOS job may queue while runners are busy. If it is cancelled or fails, inspect the run before rerunning it.
3. **Governance** (`.github/workflows/governance.yml`)
   - **Governance rules format and checker tests**: unit tests, rulebook format, SQLx offline heuristic, protected paths (`prj-docs/` and generated bridge outputs), protocol golden fixtures, the update announcement (format and earlier offers on every run; on a pull request that changes the offer, also against the published release, ADR-074), `check_todos.py` tracking-reference check, completeness of the gallery of app pictures, secret scanning, `deny_unknown_fields` guard, and PR title Conventional Commit + rule ID checks (`WF-005`, `WF-006`, `WF-029`, `WF-031`, `WF-033`, `TST-041`, `SEC-032`).
   - **Rust crate architecture and cargo-deny**: `check_architecture.py` and `cargo deny check` (`WF-020`, `WF-021`).
   - **Dart layer and import architecture**: `check_dart_architecture.py` (`TST-041`).
   - **Governance conformance report**: generates and uploads `docs/governance/CONFORMANCE.md`; report-generation failures fail the job.

## What runs on `main`

`rust-ci.yml`, `mobile-ci.yml`, and `governance.yml` no longer trigger directly on `push` to `main`. Instead, `.github/workflows/post-merge.yml` runs a fast `verify` job on every push to `main` (or manual `workflow_dispatch`):

1. Looks up the merged PR targeting `main` whose commit is `github.sha`.
2. Compares the tree SHA of `github.sha` on `main` with the tree SHA of that PR's `head.sha`.
3. Queries `check-runs` on the PR's `head.sha` (and PR changed files to see whether `mobile-ci.yml` applies).
4. If the trees match and every required check run completed with conclusion `success`, `skipped`, or `neutral` (and none are pending), `verify` outputs `full=false` and writes a step summary (`verified by PR #N — tree identical, all required checks green`). The reusable CI jobs are skipped, completing post-merge verification in seconds.

### Keep PR branches up to date before merging

Use GitHub's **Update branch** button (or rebase/merge `main` into the PR branch) before merging whenever `main` has advanced (`WF-003`, `WF-011`). When the PR's `head.sha` already includes the latest `main`, a squash merge produces an identical git tree SHA on `main`, keeping post-merge on the fast path instead of triggering a second full CI run.

## When a full post-merge CI run happens

`verify` sets `full=true` and invokes `rust-ci.yml`, `mobile-ci.yml` (without path filtering, so all mobile jobs run), and `governance.yml` via `workflow_call` whenever any of the following holds:

- **Direct push / no merged PR**: no merged PR targeting `main` is associated with the commit (`WF-002`).
- **Tree mismatch**: `main` moved forward after the PR's checks ran, so the merged tree on `main` was never tested as a whole.
- **Incomplete or failing PR checks**: any required check run from `rust-ci.yml`, `governance.yml`, or applicable `mobile-ci.yml` jobs is missing, still pending (`status != "completed"`), or has a conclusion other than `success`, `skipped`, or `neutral` (`WF-011`).
- **Manual override**: `post-merge.yml` is triggered manually via `workflow_dispatch` with `force_full=true`.

In `governance.yml`, PR-only steps that inspect `github.event.pull_request.*` (such as the PR title check and PR-base protected-path check) are guarded by `if: github.event_name == 'pull_request'` and skipped under `workflow_call`.

## Auto-revert and handling a revert PR

If `full=true` and any of the three post-merge workflows (`rust`, `mobile`, `governance`) finishes with `failure`, the `revert-on-failure` job runs automatically:

1. Checks out full history, configures git as `github-actions[bot]`, and branches `fix/revert-<short-sha>` from `origin/main` (never pushing to `main` and never force-pushing, per `WF-002`).
2. Reverts the failing commit (`git revert --no-edit <sha>`, or `-m 1` if it is a merge commit; squash merges per `WF-003` are single-parent commits).
3. Pushes `fix/revert-<short-sha>` and opens a PR targeting `main` titled `fix(ci): revert <short-sha> after failed post-merge CI (WF-002, WF-011)` linking to the failed run, the original PR (if any), and the failing workflows.
4. Is idempotent: if `fix/revert-<short-sha>` or its PR already exists, it posts a status comment on the existing PR instead of failing or creating duplicates.

If the repository settings do not allow GitHub Actions to create pull requests, open the revert pull request by hand.

**Important GitHub Actions limitation:** Pull requests created with `GITHUB_TOKEN` do not trigger `pull_request` workflows (GitHub prevents recursive token-triggered CI runs, and Relay stores no personal access tokens per `WF-034`). Do not merge a revert PR without CI validation: a revert removes only the failing commit from the current `main` tip, and later commits on `main` may depend on it. Before merging a revert PR, the repository owner must (`WF-002`, `WF-011`):
- Review the revert PR diff and check for dependent changes on `main`.
- Run CI on the revert PR. Re-run the checks, or push an empty commit to the revert branch, which triggers `pull_request`:
  ```sh
  git fetch origin && git switch fix/revert-<short-sha>
  git commit --allow-empty -m "chore(ci): trigger PR checks (WF-011)"
  git push origin fix/revert-<short-sha>
  ```
- Merge the revert PR only after all required CI checks are green.

## Android release cache warm-up

The Android Release workflow also runs a read-only warm-up on pushes to `main` in the original repository, never on pull requests or forks. It builds each ABI with the locked release profile, then assembles an unsigned-for-distribution APK to warm Flutter, pub and Gradle caches. This is separate from post-merge verification because its fast path and mobile CI's debug builds do not produce release-profile caches. The shared local cache action defines identical keys and paths for producer and consumer; release jobs only restore, while main warm-up saves. Flutter and Java built-in caches are disabled in release jobs. Cache hits depend on trusted main-produced content and can be evicted or miss after dependency or toolchain changes.

## Release and scheduled workflows

- **Release builds** (`.github/workflows/release-android.yml`): triggered on version tags (`vMAJOR.MINOR.PATCH`) or a main-only dry run, validate `main` ancestry and `apps/mobile/pubspec.yaml` SemVer (`WF-035`), build release Rust libraries, and run their own `flutter analyze` and `flutter test` (including Linux goldens) before signing, checking and publishing the universal APK and one APK per processor type (ADR-074). The build number must be higher than that of every other release tag. The signing job uses the environment `release`. See [release.md](release.md).
- **Update announcement** (`.github/workflows/update-pages.yml`): publishes only `updates/android.json` with GitHub Pages when that file or the workflow changes on `main` (ADR-074). While Pages is switched off it ends green with a warning if nothing is offered, and fails if an update is offered. With Pages on, every error fails the run. See [release.md](release.md#offer-the-update).
- **Scheduled security audit** (`.github/workflows/audit.yml`): runs weekly (`cargo deny` and `cargo audit`) to detect new advisories and license issues (`WF-020`, `TST-035`).

## Concurrency

- **Pull requests:** runs are grouped per PR number, and a new push cancels the outdated run.
- **`main` and reusable calls:** runs are grouped per run or per commit. They are never cancelled or replaced, so every merge is verified even when several land in quick succession.
