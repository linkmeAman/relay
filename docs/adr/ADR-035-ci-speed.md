# ADR-035: Third-Party CI Acceleration Tools (`cargo-nextest`, Prebuilt Tool Installers, and `sccache`)

- **Status:** Proposed
- **Date:** 2026-12-10
- **Deciders:** project owner

## Context

Pull-request CI for Relay runs three workflows (`.github/workflows/rust-ci.yml`, `.github/workflows/mobile-ci.yml`, `.github/workflows/governance.yml`). Without adding new third-party CI tools, parallelizing jobs, sharding integration and Flutter suites, and adding `actions/cache@v4` / `Swatinem/rust-cache@v2` (already present in `rust-ci.yml`) eliminates redundant serial steps and repeated `cargo install` / `pub` / cross-target rebuilds on warm caches.

Three bottlenecks remain that require new third-party tooling or actions not yet vetted for the repository (`DEC-001`, `WF-018`):

1. **Sequential test-binary execution in `cargo test`:** `server/relay-server/tests/` contains 25 separate integration test binaries, each starting PostgreSQL containers via `testcontainers`. `cargo test` compiles and executes integration test binaries one after another rather than scheduling individual test cases across a global worker pool, leaving CPU cores idle between binaries (e.g., while waiting on the final slow test in a binary such as `auth_codes_pg`).
2. **Cold-cache `cargo install` compilation:** On cache misses or version bumps, `rust-ci.yml` compiles `sqlx-cli` (`0.9.1`) and `mobile-ci.yml` compiles `cargo-ndk` (`4.1.2`) and `flutter_rust_bridge_codegen` (`2.13.0`) from source, adding ~2–6 minutes per binary.
3. **Isolated `target/` caches across parallel Rust jobs:** `Swatinem/rust-cache@v2` keys caches per job/matrix shard. When `Cargo.lock` changes or a cold build runs across parallel jobs (`fmt-clippy`, `client-tests`, `server-unit-tests`, `server-integration-tests`, `postgres-migrations`, `rust-mobile-cross`), each runner compiles shared dependencies (`tokio`, `sqlx`, `reqwest`, `rusqlite`, `sqlcipher-src`) independently.

## Decision

Evaluate and adopt the following new CI tools only after owner review and acceptance of this ADR:

1. **`cargo-nextest` (`nextest-rs/cargo-nextest`)** for Rust workspace test execution in `rust-ci.yml`:
   - Replace `cargo test` invocations in `client-tests`, `server-unit-tests`, and `server-integration-tests` with `cargo nextest run --locked` (retaining `cargo test --doc --locked` because `nextest` does not run doctests).
   - Optionally use `cargo-nextest`'s built-in `--partition count:i/N` instead of custom shell test-file modulo sharding.
   - Expected gain: runs tests from all 25 `relay-server` integration binaries concurrently in one global test queue (process-per-test isolation), reducing server integration wall time by an estimated 30–50% on multi-core runners and providing per-test timing reports and slow-test summaries.
2. **Prebuilt CI tool installation (`taiki-e/install-action@v2`)** for `sqlx-cli`, `cargo-ndk`, `flutter_rust_bridge_codegen`, and `cargo-nextest`:
   - Downloads signed/checksummed release binaries in ~3–8 seconds even on a cold `actions/cache@v4` miss, eliminating 2–6 minute source compilations when tool versions bump or caches evict.
3. **Shared compiler cache (`mozilla-actions/sccache-action` + `sccache` backed by GitHub Actions cache)**:
   - Deduplicates Rust crate compilation across parallel jobs (`fmt-clippy`, `client-tests`, `server-unit-tests`, `server-integration-tests`, `postgres-migrations`) on `Cargo.lock` updates and cold `target/` caches, reducing per-PR cold/dependency-bump compilation cost by an estimated 40–60%.

*(Note: `Swatinem/rust-cache@v2` was already adopted in `.github/workflows/rust-ci.yml` prior to this ADR and is reused alongside GitHub-owned `actions/cache@v4` and `subosito/flutter-action@v2`.)*

## Consequences

*(Maps from `doc 02 §4` Trade-offs.)*

- **Positive:**
  - Faster Rust test execution (`cargo-nextest`) with cleaner per-test failure output and timing visibility.
  - Sub-10s CI binary setup even on cold caches (`taiki-e/install-action`).
  - Cross-job crate compilation reuse (`sccache`) when `Cargo.lock` changes.
- **Negative:**
  - Introduces new third-party GitHub Actions / binaries (`nextest-rs`, `taiki-e/install-action`, `mozilla-actions/sccache-action`) requiring supply-chain pinning (commit SHAs or vetted tags) and maintenance review (`WF-018`).
  - `cargo-nextest` runs every test in its own OS process and does not run doctests, so `cargo test --doc` must remain a separate step (`TST-034`).
  - `sccache` competes for GitHub Actions' 10 GiB per-repository cache budget if combined with per-job `Swatinem/rust-cache@v2` `target/` caches.

## Alternatives considered

- **Keep standard `cargo test` + `actions/cache@v4` + `Swatinem/rust-cache@v2` + job sharding only:** Implemented now without new third-party dependencies. Captures most warm-cache speedups immediately, at the cost of per-binary sequential queuing in `relay-server` integration tests and source builds on `actions/cache` misses.
- **Self-hosted larger CI runners (e.g., 8–16 vCPU runners):** Increases parallelism without workflow tool changes, but introduces runner hosting cost, ops maintenance, and security surface (out of MVP scope).

## Revisit when

- The project owner reviews PR CI timings after parallelization and caching land and wants further reductions on `server-integration-tests` or cold-cache builds.
- A new Rust test suite exceeds GitHub-hosted runner timeout or `Cargo.lock` churn causes frequent `Swatinem/rust-cache@v2` misses.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-010`, `DEC-011`)
- `docs/governance/10_testing_quality.md` (`TST-009`, `TST-034`, `TST-038`, `TST-039`, `TST-040`)
- `docs/governance/13_workflow.md` (`WF-011`, `WF-018`, `WF-022`, `WF-023`, `WF-024`, `WF-025`, `WF-026`)
