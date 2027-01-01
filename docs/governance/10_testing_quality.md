# Testing and Quality Rules

**Scope:** Governs test layout, determinism, production-path fidelity, test categories (unit, integration, concurrency, protocol golden fixtures, client, property-based, end-to-end, load, failure injection, security), first vertical slice criteria, doc 02 §6 failure-mode traceability, SLO measurement, coverage policy, and CI quality gates across Rust crates, `relay-server`, and `apps/mobile`. Complements `02_architecture.md` (ARC rules), `04_backend.md` (BE rules), `05_protocol.md` (PRO rules), `06_client_engine.md` (CE rules), `07_ui_structure.md` (UIA rules), `09_security_privacy.md` (SEC rules), and `12_release_gates.md` (REL rules).

## 1. Test Layout and Determinism

### TST-001 — Rust unit and integration test placement
- **Level:** MUST
- **Rule:** Rust unit tests MUST live in-module (`#[cfg(test)] mod tests`) alongside source files, and integration, concurrency, and failure-injection tests MUST live in crate or `server/relay-server/tests/` directories.
- **Why:** Keeps fast unit tests close to invariants while isolating container-backed and multi-module suites in `tests/`.
- **Source:** doc 04 §1; doc 04 §4; GOV
- **Enforced by:** review:Are unit tests placed in-module and integration tests placed under tests/?
- **Gate:** G0

### TST-002 — Dart test directory mirrors lib layout
- **Level:** MUST
- **Rule:** Flutter tests under `apps/mobile/test/` MUST mirror the directory structure of `apps/mobile/lib/` and execute via `flutter test`.
- **Why:** Keeps feature, core, and service test suites easy to locate and aligned with architectural layers.
- **Source:** doc 04 §1; GOV
- **Enforced by:** ci:mobile-ci; review:Does apps/mobile/test/ mirror apps/mobile/lib/?
- **Gate:** G6

### TST-003 — Injected Clock and IdGenerator for deterministic tests
- **Level:** MUST
- **Rule:** Domain, sync, and server application services MUST obtain timestamps and generated IDs through injected `Clock` and `IdGenerator` traits so unit and state-machine tests run deterministically.
- **Why:** Eliminates timing races and non-deterministic UUIDs from core logic verification.
- **Source:** doc 02 §3; GOV
- **Enforced by:** review:Do time- and ID-dependent services accept Clock and IdGenerator traits?
- **Gate:** G2

### TST-004 — Virtual time instead of sleep-based waits
- **Level:** MUST NOT
- **Rule:** Automated tests MUST NOT use wall-clock `sleep` calls to wait for heartbeats, backoff, safety polls, or shutdown timers; async Rust tests MUST use `tokio::time::pause` and explicit synchronization primitives.
- **Why:** Prevents slow, non-deterministic test suites that flake under CI CPU contention.
- **Source:** doc 01 §4; GOV
- **Enforced by:** review:Do async tests use tokio::time::pause and channels instead of sleep?; lint:clippy
- **Gate:** G1

### TST-005 — No real third-party network calls in tests
- **Level:** MUST NOT
- **Rule:** Unit, integration, and automated E2E tests MUST NOT make network calls to real third-party services such as APNs, FCM, or external endpoints; external integrations MUST be faked locally behind adapter traits.
- **Why:** Keeps test execution offline-capable, deterministic, and isolated from external credentials or quotas.
- **Source:** doc 04 §1; GOV
- **Enforced by:** ci:rust-ci; review:Are APNs, FCM, and external services faked in all automated tests?
- **Gate:** G2

### TST-006 — Production-path fidelity in test fixtures
- **Level:** MUST NOT
- **Rule:** Test fixtures MUST NOT substitute behavior that hides production code paths (such as altered pool settings, disabled constraints, or bypassed middleware) without an inline comment explaining why AND a second test exercising the unmodified production path.
- **Why:** Prevents bugs from slipping past green tests that exercise a simplified substitute instead of real production wiring.
- **Source:** GOV
- **Enforced by:** review:Do any test fixtures alter production configuration without an inline reason and a production-path companion test?
- **Gate:** G2

### TST-007 — Flaky test quarantine capped at seven days
- **Level:** MUST
- **Rule:** Any flaky test quarantined from blocking merges MUST link to an open tracking issue and MUST be fixed or removed within 7 days.
- **Why:** Prevents broken tests from silently rotting behind permanent ignore attributes.
- **Source:** GOV
- **Enforced by:** review:Does any ignored or quarantined test cite an open issue younger than 7 days?
- **Gate:** G0

## 2. Core Test Categories and Vertical Slice

### TST-008 — Unit tests for domain, validation, and idempotency
- **Level:** MUST
- **Rule:** `relay-domain`, `relay-protocol`, `relay-sync`, and server modules MUST include in-module unit tests covering entity invariants, input validation, and idempotency conflict logic, executed in `rust-ci.yml` on every PR.
- **Why:** Catches pure logic and boundary regressions in milliseconds before container-backed suites run.
- **Source:** doc 01 §6
- **Enforced by:** ci:cargo-test; test:unit
- **Gate:** G2

### TST-009 — Server integration tests use real PostgreSQL and Redis via testcontainers
- **Level:** MUST
- **Rule:** Integration tests in `server/relay-server/tests/` covering PostgreSQL transactions, outbox publication, authentication, and Redis behavior MUST run against real PostgreSQL and Redis via `testcontainers` in CI; database mocks MUST NOT be used in integration tests. Redis integration tests and local Compose MUST use ADR-055's image `docker.io/library/redis:7.4-alpine@sha256:7f7d30b7fdd09467bac58198a1f166dd69789d348d4fe859cccb20e0cf287fbe`.
- **Why:** Verifies SQL queries, unique constraints, locking (`FOR UPDATE SKIP LOCKED`), and Redis behavior against real engines.
- **Source:** doc 01 §6; doc 03 §10; doc 04 §4; ADR-055
- **Enforced by:** ci:cargo-test; test:server-integration; review:Do server integration tests use testcontainers with zero DB mocks and share ADR-055's Redis image digest with Compose?
- **Gate:** G2

Redis integration tests and the Compose digest pin are outstanding; existing PostgreSQL tests do not prove Redis behavior.

### TST-010 — Concurrency test for 100 parallel conversation sends
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST run a concurrency test against real PostgreSQL that executes 100 parallel sends to one conversation and asserts unique, gapless, strictly increasing `conversation_seq` values (`1..=100`).
- **Why:** Proves counter-row sequence allocation remains linearizable and gapless under contention.
- **Source:** doc 01 §4; doc 01 §5; doc 01 §6; ADR-014
- **Enforced by:** ci:cargo-test; test:concurrency-100-sends
- **Gate:** G3

### TST-011 — Parallel duplicate-send and parallel outbox-publisher tests
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST include concurrency tests proving that parallel duplicate sends with the same `client_message_id` store one message and that parallel outbox publishers (`FOR UPDATE SKIP LOCKED`) publish every outbox row without loss.
- **Why:** Verifies idempotency uniqueness and multi-worker outbox claiming under simultaneous execution.
- **Source:** doc 01 §6; doc 01 §4; ADR-007
- **Enforced by:** ci:cargo-test; test:concurrency-duplicates-and-outbox
- **Gate:** G3

### TST-012 — Protocol golden frame fixtures on client and server
- **Level:** MUST
- **Rule:** Protocol golden fixtures covering valid frames, invalid frames, and version compatibility MUST be committed in `docs/protocol/` and verified by automated tests in both `crates/relay-protocol` and `server/relay-server/tests/` in CI.
- **Why:** Guarantees wire compatibility across server and client releases and treats fixture edits as explicit compatibility events.
- **Source:** doc 01 §6; doc 04 §1; doc 04 §3; doc 04 §4
- **Enforced by:** ci:cargo-test; test:protocol-golden
- **Gate:** G5

### TST-013 — Client engine sync, retry, and reconciliation tests
- **Level:** MUST
- **Rule:** `crates/relay-core` and `crates/relay-sync` tests MUST exercise the offline `pending_sends` queue, jittered backoff retry, reconciliation, duplicate and out-of-order `event_seq` rejection/resync, gap detection, and `sync.reset_required` handling.
- **Why:** Confirms client reliability and convergence rules independently of mobile UI code.
- **Source:** doc 01 §4; doc 01 §6; doc 02 §3.2; doc 03 §8
- **Enforced by:** ci:cargo-test; test:client-sync
- **Gate:** G5

### TST-014 — Client SQLCipher migrations tested from every historical schema
- **Level:** MUST
- **Rule:** `crates/relay-storage` tests MUST apply forward-only migrations starting from every committed historical client SQLite schema fixture and MUST assert that zero `pending_sends` rows are lost.
- **Why:** Ensures upgrades across any installed app version never corrupt local storage or drop unsent user messages.
- **Source:** doc 01 §6; doc 03 §8; ADR-010
- **Enforced by:** ci:cargo-test; test:client-migrations
- **Gate:** G5

### TST-015 — Property-based sync state machine tests with proptest
- **Level:** MUST
- **Rule:** `crates/relay-sync` MUST run `proptest` property-based tests proving that arbitrary sequences of frame drops, duplicate deliveries, and reordered events converge client state to the authoritative server state.
- **Why:** Discovers edge-case state transitions in the sans-I/O sync machine that hand-written examples miss.
- **Source:** doc 01 §6; doc 04 §3
- **Enforced by:** ci:cargo-test; test:sync-proptest
- **Gate:** G5

### TST-016 — First vertical slice acceptance test suite
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST automate all doc 01 §5 vertical-slice criteria: repeated idempotency key returning original `message.accepted`, conflicting payload returning `idempotency_conflict`, 100 concurrent gapless sends, post-commit crash durability, Redis-down safety-poll repair, ordered offline catch-up, and explicit cursor acknowledgement.
- **Why:** Validates end-to-end reliability semantics on the server before building the full client engine or UI.
- **Source:** doc 01 §5
- **Enforced by:** ci:cargo-test; test:vertical-slice; gate-review:G3
- **Gate:** G3

### TST-017 — End-to-end multi-device and offline-reconnect tests
- **Level:** MUST
- **Rule:** An automated E2E suite (`relay-server` + `relay-core` in CI, supplemented by two physical Android/iOS devices at G6) MUST verify two users on multiple devices through registration, messaging, delivery/read receipts, offline send/receive, reconnect recovery, device revocation, and account deletion.
- **Why:** Validates the full MVP user journey across transport, storage, push, and lifecycle boundaries.
- **Source:** doc 01 §4; doc 01 §6; doc 01 §10
- **Enforced by:** test:e2e-multi-device; gate-review:G6
- **Gate:** G6

## 3. Security, Failure Injection, and Traceability

### TST-018 — Authorization tests per server operation
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST test server-side membership and session authorization on every HTTP and WebSocket operation (including send, sync catch-up, read markers, and device revocation) for non-members, revoked devices, and deleted users.
- **Why:** Guarantees unauthorized callers cannot read or mutate conversation state even if client UI hides controls.
- **Source:** doc 01 §6; doc 03 §6; doc 02 §7
- **Enforced by:** ci:cargo-test; test:authz-matrix
- **Gate:** G2

### TST-019 — Refresh-token reuse detection and live revocation tests
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST verify that presenting a rotated refresh token revokes the entire session family unless ADR-081 allows the retry, that a replaced successor authorizes nothing, and that revoking a device closes its live WebSocket connections and rejects subsequent requests. Redis tests MUST cover cross-instance revocation, ADR-054's connection/command timeouts, jittered reconnect, recovery pacing/batch/query/subscription/epoch limits and pre-expiry fail-closed check including pool stalls, together with ADR-052's blocked-sink closure deadline.
- **Why:** Prevents silent replay of stolen refresh tokens or lingering access on revoked devices.
- **Source:** doc 01 §4; doc 01 §6; doc 03 §6; ADR-017; ADR-052; ADR-054; ADR-055; ADR-081
- **Enforced by:** ci:cargo-test; test:token-reuse-and-revocation
- **Gate:** G4

### TST-020 — Rate limit and payload limit enforcement tests
- **Level:** MUST
- **Rule:** `server/relay-server/tests/` MUST verify configured limits: login (10 attempts per 15 min per `(handle, IP)`), registration (5/h per IP), `message.send` (burst 20, refill 5/s per user), WebSocket connects (20/min per IP, max 5 active devices/user), frames (50/s sustained), and rejection above 8 KiB body or 64 KiB frame.
- **Why:** Protects server resources and enforces protocol bounds before parsing or persisting oversized inputs.
- **Source:** doc 01 §6; doc 03 §3; doc 03 §6
- **Enforced by:** ci:cargo-test; test:rate-and-payload-limits
- **Gate:** G4

### TST-021 — Log and trace redaction tests
- **Level:** MUST
- **Rule:** `crates/relay-observability` and `server/relay-server/tests/` MUST run automated tests asserting that logs, traces, and metrics never contain message bodies, access/refresh tokens, push tokens, or encryption keys (see SEC-001).
- **Why:** Verifies the redaction layer prevents credential and plaintext leaks across client and server telemetry.
- **Source:** doc 03 §6; doc 02 §7; doc 04 §3
- **Enforced by:** ci:cargo-test; test:redaction
- **Gate:** G4

### TST-022 — Automated failure injection with Toxiproxy and fault hooks
- **Level:** MUST
- **Rule:** A failure-injection suite using `Toxiproxy` and fault/kill hooks in `server/relay-server/tests/` MUST test PostgreSQL outage, Redis outage, process kills at each commit boundary (before commit, after commit before ack, outbox crash, client mid-apply crash), network partitions/latency, slow-consumer `4008` closes, rolling-deploy `4010` drains, and duplicate retries.
- **Why:** Exercises real recovery paths under crash and network-fault conditions before tester deployment.
- **Source:** doc 01 §6; doc 02 §6; doc 03 §9
- **Enforced by:** test:failure-injection; gate-review:G7
- **Gate:** G7

### TST-023 — Zero acknowledged messages lost across failure scenarios
- **Level:** MUST
- **Rule:** Every failure-injection and soak test scenario MUST assert zero acknowledged messages (`message.accepted`) lost across crashes, outages, partitions, and reconnects.
- **Why:** Enforces the core durability promise of the transactional outbox and per-user event log.
- **Source:** doc 01 §7; doc 02 §6
- **Enforced by:** test:failure-injection; test:soak; gate-review:G7
- **Gate:** G7

### TST-024 — Failure-mode traceability mapping table
- **Level:** MUST
- **Rule:** Every row of the doc 02 §6 failure table (all 13 failure modes) MUST map to at least one named automated test by G7, with the mapping table maintained in `docs/governance/` or the test suite README.
- **Why:** Guarantees no documented failure mode lacks automated verification before release.
- **Source:** doc 02 §6; GOV
- **Enforced by:** gate-review:G7; review:Do all 13 rows of doc 02 §6 map to named passing automated tests?
- **Gate:** G7

### TST-025 — Bridge spike and runtime lifecycle tests
- **Level:** MUST
- **Rule:** `crates/relay-core` and `crates/relay-bridge` tests MUST verify idempotent engine initialization across hot restart, `pause()`/`resume()` lifecycle transitions, deterministic `JoinSet` shutdown without leaked tasks, and zero panics crossing the FFI boundary.
- **Why:** Validates ADR-018 lifecycle safety from the Week 3 spike onward.
- **Source:** doc 01 §4; doc 03 §8; ADR-018
- **Enforced by:** ci:cargo-test; test:runtime-lifecycle; gate-review:G1
- **Gate:** G1

### TST-026 — Flutter widget, navigation, and accessibility tests
- **Level:** MUST
- **Rule:** `apps/mobile/test/` MUST include widget and Riverpod provider tests verifying message status states (`pending`, `sent`, `delivered`, `read`, `failed`), close-code UX (`4002` sign-out, `4003` update required, > 2 s connecting banner), auth route redirects, semantics labels, and 200% text scaling without overflow.
- **Why:** Verifies critical UX, error-state, and WCAG 2.2 AA accessibility invariants in CI without manual clicking.
- **Source:** doc 03 §3; ADR-016; ADR-021; GOV
- **Enforced by:** ci:mobile-ci; test:flutter-widget
- **Gate:** G6

## 4. Load, Soak, and SLO Validation

### TST-027 — Repeatable k6 load test with 1,000-connection baseline
- **Level:** MUST
- **Rule:** `scripts/load-test/` MUST contain repeatable `k6` scripts simulating concurrent WebSocket connections, message throughput, and slow consumers, and MUST establish a written 1,000-concurrent-connection baseline at G4.
- **Why:** Establishes empirical server capacity and slow-consumer behavior early in hardening.
- **Source:** doc 01 §4; doc 01 §6; doc 01 §7; doc 03 §9
- **Enforced by:** test:k6-load-baseline; gate-review:G4
- **Gate:** G4

### TST-028 — Benchmark environment and telemetry recording
- **Level:** MUST
- **Rule:** Every `k6` load, soak, or `Criterion` benchmark report MUST record the test environment (host specs, DB/Redis topology, dataset, workload) alongside `p50`/`p95`/`p99` accept latency, fan-out latency, catch-up duration, memory per connection, CPU, DB pool saturation, outbox lag, queue depth, and reconnect rate.
- **Why:** Prevents ungrounded performance claims and enables apples-to-apples regression tracking.
- **Source:** doc 01 §7; doc 03 §9
- **Enforced by:** gate-review:G4; gate-review:G7; review:Are benchmark results paired with full environment metadata and required metrics?
- **Gate:** G4

### TST-029 — Server message accept p95 latency target
- **Level:** SHOULD
- **Rule:** Under the documented 1,000-connection benchmark workload, server-side `p95` message accept latency (excluding network) SHOULD measure under 100 ms.
- **Why:** Validates the doc 01 §7 server transaction latency hypothesis under realistic concurrency.
- **Source:** doc 01 §7; GOV
- **Enforced by:** test:k6-load-baseline; gate-review:G4
- **Gate:** G4

### TST-030 — Online delivery p95 latency target
- **Level:** SHOULD
- **Rule:** On a single server instance in the documented benchmark environment, `p95` accepted-to-delivered latency to an online recipient SHOULD measure under 300 ms.
- **Why:** Validates outbox wakeup and gateway push latency against the interactive chat target.
- **Source:** doc 01 §7; GOV
- **Enforced by:** test:k6-load-baseline; gate-review:G4
- **Gate:** G4

### TST-031 — Reconnect catch-up p95 latency target
- **Level:** SHOULD
- **Rule:** In the documented benchmark environment, `p95` reconnect catch-up of 1,000 missed events SHOULD measure under 2 seconds.
- **Why:** Validates cursor-sync batching and client reconciliation speed after offline gaps.
- **Source:** doc 01 §7; GOV
- **Enforced by:** test:k6-load-baseline; gate-review:G7
- **Gate:** G7

### TST-032 — Profiling before scaling past 1,000 connections
- **Level:** SHOULD NOT
- **Rule:** Load targets SHOULD NOT expand to 10,000+ concurrent connections until profiling (e.g., `cargo flamegraph`, `tokio-console`) and capacity results from the 1,000-connection baseline are recorded.
- **Why:** Ensures bottleneck measurements guide optimization before scaling load targets.
- **Source:** doc 01 §7; doc 03 §9
- **Enforced by:** review:Were 1,000-connection profiling and capacity measurements recorded before expanding targets?
- **Gate:** G4

### TST-033 — Pre-release soak test execution
- **Level:** MUST
- **Rule:** Before tester release, a multi-hour automated soak test MUST run under sustained traffic, slow consumers, and reconnect churn while verifying bounded memory growth, zero dead-letter leaks, and zero acknowledged messages lost.
- **Why:** Catches resource leaks, connection state drift, and pool exhaustion that short load runs miss.
- **Source:** doc 01 §4; doc 01 §7
- **Enforced by:** test:soak; gate-review:G7
- **Gate:** G7

## 5. CI Quality Gates and Coverage Policy

### TST-034 — Rust formatting, strict clippy, and test checks in CI
- **Level:** MUST
- **Rule:** `.github/workflows/rust-ci.yml` MUST run `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (denying `unwrap_used`, `expect_used`, and `panic` in non-test code), and `cargo test` on every PR.
- **Why:** Enforces consistent formatting, panic-free production Rust, and passing test suites automatically.
- **Source:** doc 01 §4; doc 03 §10; doc 04 §1
- **Enforced by:** ci:rust-ci
- **Gate:** G0

### TST-035 — Supply chain policy and vulnerability audit in CI
- **Level:** MUST
- **Rule:** CI (`.github/workflows/rust-ci.yml` and `.github/workflows/audit.yml`) MUST run `cargo deny` (licenses, banned crates, sources) and `cargo audit` on Cargo changes and on schedule.
- **Why:** Blocks forbidden dependencies, license violations, and known security advisories early.
- **Source:** doc 01 §4; doc 01 §8; doc 03 §6; doc 03 §10; doc 04 §1
- **Enforced by:** ci:cargo-deny; ci:cargo-audit
- **Gate:** G0

### TST-036 — SQLx offline query verification in CI
- **Level:** MUST
- **Rule:** `.github/workflows/rust-ci.yml` MUST verify all `sqlx` compile-time queries against committed metadata in `server/relay-server/.sqlx/` (`SQLX_OFFLINE=true`) and fail on stale or unverified queries.
- **Why:** Keeps query type-checking deterministic in CI without requiring a live migration DB during compilation.
- **Source:** doc 03 §10; doc 04 §1
- **Enforced by:** ci:sqlx-offline-check
- **Gate:** G2

### TST-037 — Server migration verification on fresh and N-1 schemas
- **Level:** MUST
- **Rule:** CI MUST apply `server/relay-server/migrations/` both to a fresh empty PostgreSQL database and on top of the previous release schema (`N-1`).
- **Why:** Verifies rolling-deploy N-1 schema compatibility and clean fresh-database bootstrapping.
- **Source:** doc 02 §6; doc 03 §10; doc 04 §4
- **Enforced by:** ci:postgres-migration-check
- **Gate:** G2

### TST-038 — Mobile static analysis and Flutter test gate in CI
- **Level:** MUST
- **Rule:** `.github/workflows/mobile-ci.yml` MUST run `flutter analyze` (enforcing `apps/mobile/analysis_options.yaml`) and `flutter test` on every PR touching `apps/mobile/` or `crates/relay-bridge/`.
- **Why:** Catches Dart lint violations, type issues, and widget/provider regressions before merge.
- **Source:** doc 03 §10; doc 04 §1
- **Enforced by:** ci:mobile-ci
- **Gate:** G6

### TST-039 — Rust cross-compilation for Android and iOS in CI
- **Level:** MUST
- **Rule:** CI MUST cross-compile the shared Rust client engine crates (including SQLCipher) for Android and iOS targets without errors.
- **Why:** Proves mobile native toolchain and SQLCipher linking stay healthy across every change.
- **Source:** doc 01 §4; doc 03 §10
- **Enforced by:** ci:mobile-cross-compile
- **Gate:** G1

### TST-040 — Bridge codegen drift verification in CI
- **Level:** MUST
- **Rule:** `.github/workflows/mobile-ci.yml` MUST regenerate `flutter_rust_bridge` bindings and fail the build if `crates/relay-bridge/src/frb_generated.rs` or `apps/mobile/lib/bridge/generated/` differs from committed files.
- **Why:** Prevents handwritten edits or out-of-sync FFI bindings between Rust and Dart.
- **Source:** doc 03 §10; doc 04 §3; doc 04 §4
- **Enforced by:** ci:bridge-codegen-drift
- **Gate:** G5

### TST-041 — Governance check scripts run in CI
- **Level:** MUST
- **Rule:** `.github/workflows/governance.yml` MUST execute `check_rules_format.py`, `check_architecture.py`, and `check_dart_architecture.py` (once `apps/mobile/` exists) on every PR and block merge on violations (see REL-001).
- **Why:** Enforces rulebook integrity and Rust/Dart architectural boundaries continuously in CI.
- **Source:** doc 04 §2; GOV
- **Enforced by:** ci:governance-workflow
- **Gate:** G0

### TST-042 — No global code-coverage percentage gate
- **Level:** MUST NOT
- **Rule:** CI MUST NOT enforce a repository-wide minimum code-coverage percentage gate.
- **Why:** Global coverage thresholds encourage low-value tests written purely to satisfy percentages rather than invariants.
- **Source:** GOV
- **Enforced by:** review:Does CI avoid enforcing a repo-wide coverage percentage threshold?
- **Gate:** G0

### TST-043 — High line coverage target for domain and sync crates
- **Level:** SHOULD
- **Rule:** `relay-domain` and `relay-sync` SHOULD maintain at least 80% line coverage on CI runs.
- **Why:** Concentrates coverage discipline on pure business rules and the critical sync state machine.
- **Source:** GOV
- **Enforced by:** ci:coverage-report; review:Do relay-domain and relay-sync maintain >= 80% line coverage?
- **Gate:** G5

### TST-044 — Never weaken or skip assertions to pass
- **Level:** MUST NOT
- **Rule:** PRs MUST NOT delete, skip, ignore, or relax existing test assertions merely to make a failing check pass; modifying an existing assertion MUST state a cited justification (ADR, specification update, or defect fix) in the PR.
- **Why:** Preserves test integrity so regressions are fixed in implementation rather than hidden in tests.
- **Source:** GOV
- **Enforced by:** review:Does every modified or removed assertion cite a valid spec, ADR, or defect justification?
- **Gate:** G0

## New decisions introduced by this file

- **TST-001:** Formalizes placement of Rust unit tests in-module (`#[cfg(test)]`) and integration/concurrency/fault tests under `tests/`.
- **TST-002:** Requires `apps/mobile/test/` to mirror `apps/mobile/lib/` directory structure.
- **TST-003:** Standardizes injected `Clock` and `IdGenerator` traits across server and client services for deterministic tests.
- **TST-004:** Prohibits wall-clock `sleep` waits in automated tests in favor of `tokio::time::pause` and explicit synchronization.
- **TST-005:** Prohibits automated tests from making real network calls to APNs, FCM, or external services.
- **TST-006:** Requires test fixtures to preserve production code paths unless accompanied by an inline reason and a second test on the unmodified path.
- **TST-007:** Caps flaky-test quarantine at 7 days with a mandatory tracking issue.
- **TST-024:** Requires a traceability mapping table connecting all 13 rows of doc 02 §6 to named automated tests by G7.
- **TST-026:** Specifies required Flutter widget/provider test coverage for message states, close codes, auth redirects, semantics, and 200% text scaling.
- **TST-029:** Treats the doc 01 §7 < 100 ms `p95` accept latency target as a `SHOULD` hypothesis to validate rather than a hard failure gate.
- **TST-030:** Treats the doc 01 §7 < 300 ms `p95` online delivery target as a `SHOULD` hypothesis to validate.
- **TST-031:** Treats the doc 01 §7 < 2 s `p95` 1,000-event reconnect catch-up target as a `SHOULD` hypothesis to validate.
- **TST-041:** Requires `.github/workflows/governance.yml` to execute all governance check scripts on every PR.
- **TST-042:** Rejects a repository-wide global coverage percentage gate to avoid coverage gaming.
- **TST-043:** Establishes a `SHOULD` >= 80% line coverage target specifically for `relay-domain` and `relay-sync`.
- **TST-044:** Prohibits deleting, skipping, or weakening assertions to pass CI without a cited justification in the PR.
