# Release Gates G0–G8

**Scope:** Defines the stage-gate release checklist (`G0` through `G8`), mandatory evidence artifacts, and gate review procedure for the Relay platform across `docs/adr/`, `crates/`, `server/relay-server/`, `apps/mobile/`, and deployment infrastructure. Complements `01_decision_governance.md` (DEC rules), `09_security_privacy.md` (SEC rules), `10_testing_quality.md` (TST rules), and `11_operations.md` (OPS rules).

## Gates Overview

| Gate | When | Meaning |
|---|---|---|
| `G0` | End of Week 0 | ADR-013..022 accepted, workspace skeleton, CI green incl. governance checks |
| `G1` | End of Week 3 | Bridge/push/build spikes done, notes written, ADR-018 confirmed |
| `G2` | End of Week 5 | Backend foundation (HTTP/WS, schema, auth, WS auth, connection lifecycle) |
| `G3` | End of Week 7 | Reliability core (idempotency, sequencing, event log, outbox, receipts, reconnect) |
| `G4` | End of Week 8 | Server hardening + first 1,000-connection baseline |
| `G5` | End of Week 11 | Shared Rust client engine |
| `G6` | End of Week 14 | Mobile MVP on two physical devices |
| `G7` | End of Week 16 | Pre-deployment / tester release: restore drill, soak, failure injection, security review, repeatable deploy |
| `G8` | Before any public (non-tester) release | ADR-013 E2EE re-evaluated, open questions 1–3 resolved, store privacy disclosures |

## Gate Review Procedure

### REL-001 — G7 pre-deployment gate requires all MUST rules satisfied with evidence
- **Level:** MUST
- **Rule:** Before any tester or production deployment at Gate `G7`, every `MUST` and `MUST NOT` rule across `docs/governance/` with `Gate` <= `G7` MUST be satisfied with recorded evidence or an active, non-expired, permitted waiver in `docs/governance/waivers.md` (see `01_decision_governance.md`, DEC rules).
- **Why:** Prevents deploying Relay to testers or users with unverified invariants or silently bypassed governance controls.
- **Source:** doc 01 §4; doc 01 §10; GOV
- **Enforced by:** gate-review:G7; review:Does docs/gates/G7.md link verified evidence or active permitted waivers for every MUST/MUST NOT rule with Gate <= G7?
- **Gate:** G7

### REL-002 — Gate evidence recorded in gate report
- **Level:** MUST
- **Rule:** Every gate review (`G0` through `G8`) MUST record concrete evidence links (CI run URLs, test reports, ADR paths, spike notes, and drill logs) for every required item in `docs/gates/Gx.md` (for example `docs/gates/G7.md`).
- **Why:** Creates an auditable, version-controlled record showing how each gate criterion was verified.
- **Source:** GOV
- **Enforced by:** gate-review:G0; review:Does docs/gates/Gx.md list concrete artifacts for every rule gated at Gx?
- **Gate:** G0

### REL-003 — Project owner sign-off required to pass a gate
- **Level:** MUST
- **Rule:** Only the project owner MAY mark a gate `G0` through `G8` as passed by recording explicit sign-off and date in `docs/gates/Gx.md`.
- **Why:** Keeps release accountability and risk acceptance with the project owner rather than automated tooling or AI agents.
- **Source:** GOV
- **Enforced by:** gate-review:G0; review:Does docs/gates/Gx.md contain explicit project-owner sign-off and date?
- **Gate:** G0

### REL-004 — Failed or unverified gate items block progression
- **Level:** MUST
- **Rule:** Any failed check, missing evidence artifact, or unresolved ADR revisit trigger (`01_decision_governance.md`, DEC rules) MUST block Gate `Gx` sign-off and halt promotion to the next deployment or release stage until fixed and re-verified.
- **Why:** Ensures gates act as real quality and safety boundaries rather than advisory checklists.
- **Source:** doc 01 §4; GOV
- **Enforced by:** gate-review:G0; review:Are all gate items passing with zero unresolved failures or missing artifacts in docs/gates/Gx.md?
- **Gate:** G0

### REL-005 — Phase cut lists never drop MUST items
- **Level:** MUST NOT
- **Rule:** Applying a doc 01 §4 phase cut list (such as deferring presence, engine read receipts, or profile polish) MUST NOT defer, waive, or omit any `MUST` or `MUST NOT` governance rule.
- **Why:** Allows schedule adjustments on non-critical scope without eroding reliability, security, or durability guarantees.
- **Source:** doc 01 §4; GOV
- **Enforced by:** gate-review:G0; review:Do applied phase cut lists preserve 100% of MUST and MUST NOT rules?
- **Gate:** G0

## Gate G0

### REL-006 — Baseline ADRs ADR-013 through ADR-022 accepted
- **Level:** MUST
- **Rule:** Before Gate `G0` passes, `ADR-013` through `ADR-022` (with `ADR-022` superseding `ADR-019`'s deleted-message and account-deletion rows and resolving Open Question 2) MUST exist in `docs/adr/` with `Status: Accepted` signed by the project owner, carrying `ADR-013` and `ADR-022` revisit commitments to `G8`.
- **Why:** Locks foundational architectural, sync, runtime, retention, parked-deletion, backup, and UI decisions before implementation starts.
- **Source:** doc 01 §4; doc 02 §4; ADR-013; ADR-018; ADR-019; ADR-020; ADR-021; ADR-022
- **Enforced by:** gate-review:G0; review:Are docs/adr/ADR-013..ADR-022 present with Status Accepted in docs/gates/G0.md?
- **Gate:** G0

### REL-007 — Initial workspace skeleton builds cleanly
- **Level:** MUST
- **Rule:** Before Gate `G0` passes, the initial Cargo workspace skeleton (`Cargo.toml`, `deny.toml`, `relay-domain`, `relay-protocol`, and `relay-server` per doc 04 §5) MUST compile cleanly in CI.
- **Why:** Establishes crate boundaries and dependency enforcement before feature code is written.
- **Source:** doc 01 §4; doc 04 §5
- **Enforced by:** gate-review:G0; ci:rust-ci
- **Gate:** G0

### REL-008 — Baseline Rust, supply-chain, and governance CI green
- **Level:** MUST
- **Rule:** Before Gate `G0` passes, CI on the integration branch MUST pass `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo deny`, `cargo audit`, `check_rules_format.py`, and `check_architecture.py`.
- **Why:** Verifies formatting, lints, dependency rules, and governance enforcement operate automatically from day one.
- **Source:** doc 01 §4; doc 03 §10; GOV
- **Enforced by:** gate-review:G0; ci:rust-ci; ci:cargo-deny; ci:cargo-audit; ci:governance-workflow
- **Gate:** G0

### REL-009 — Open Question 5 weekly hours and schedule recorded
- **Level:** MUST
- **Rule:** Before Gate `G0` passes, the project owner MUST record actual weekly engineering hours (doc 01 §11, Question 5) and proportionally scaled milestone dates in `docs/gates/G0.md`.
- **Why:** Anchors all downstream gate dates to real available engineering capacity.
- **Source:** doc 01 §4; doc 01 §11; GOV
- **Enforced by:** gate-review:G0; review:Does docs/gates/G0.md record weekly hours and scaled target dates?
- **Gate:** G0

## Gate G1

### REL-010 — Bridge spike proven on Android and iOS with written notes
- **Level:** MUST
- **Rule:** Before Gate `G1` passes, the bridge spike MUST demonstrate async Rust calls, bounded event streams, idempotent `start(config)` across hot restart, `pause()`/`resume()`, and zero FFI panics on a physical Android device and an iOS device or simulator, with written notes linked in `docs/gates/G1.md`.
- **Why:** Retires FFI, lifecycle, and stream-buffering risks before production `relay-core` and `relay-bridge` work begins.
- **Source:** doc 01 §4; ADR-018
- **Enforced by:** gate-review:G1; test:runtime-lifecycle; review:Are written bridge spike notes and Android/iOS run logs linked in docs/gates/G1.md?
- **Gate:** G1

### REL-011 — Push notification spike delivered to a real device
- **Level:** MUST
- **Rule:** Before Gate `G1` passes, the push spike MUST register both an FCM token and an APNs token with a test server and deliver at least one notification to a real device, with written spike notes linked in `docs/gates/G1.md`.
- **Why:** Validates push certificates, tokens, and delivery pathways early rather than discovering store/credential blockers at Week 14.
- **Source:** doc 01 §4; ADR-011
- **Enforced by:** gate-review:G1; review:Are written FCM/APNs spike notes and real-device delivery proof recorded in docs/gates/G1.md?
- **Gate:** G1

### REL-012 — Android and iOS cross-compilation with SQLCipher green in CI
- **Level:** MUST
- **Rule:** Before Gate `G1` passes, CI MUST cross-compile the Rust client engine crates including SQLCipher for Android and iOS targets without errors, with written build spike notes linked in `docs/gates/G1.md`.
- **Why:** Proves native C/SQLCipher toolchains and cross-target linking work repeatably in CI.
- **Source:** doc 01 §4; doc 03 §10
- **Enforced by:** gate-review:G1; ci:mobile-cross-compile; review:Are CI cross-compile run URLs and build spike notes recorded in docs/gates/G1.md?
- **Gate:** G1

### REL-013 — ADR-018 runtime ownership choice recorded as Accepted
- **Level:** MUST
- **Rule:** Before Gate `G1` passes, `ADR-018` MUST be confirmed or superseded as `Accepted` in `docs/adr/` recording the chosen Tokio runtime ownership model behind `EngineRuntime`.
- **Why:** Establishes a single, unambiguous async runtime contract before building client crates.
- **Source:** doc 01 §4; ADR-018
- **Enforced by:** gate-review:G1; review:Is ADR-018 confirmed or superseded as Accepted with the selected runtime ownership model?
- **Gate:** G1

## Gate G2

### REL-014 — Open Question 1 registration identity resolved
- **Level:** MUST
- **Rule:** With Open Question 1 resolved in Accepted ADRs by ADR-023/031 as partially superseded by ADR-050/051, before Gate `G2` passes the project owner MUST verify authentication against those decisions: verified/nondeleted-only handle exclusivity and login, proof-gated handle-conflict retry, and atomic verification requiring the mailbox holder's explicitly chosen `new_password`, with no activation of a stored provisional password.
- **Why:** Determines auth schema constraints, recovery paths, and abuse-prevention controls.
- **Source:** doc 01 §11; ADR-023; ADR-031; ADR-050; ADR-051; GOV
- **Enforced by:** gate-review:G2; review:Does docs/gates/G2.md link the Accepted ADRs resolving the identity decision and evidence verifying ADR-050/051 authentication requirements?
- **Gate:** G2

### REL-015 — Refresh token rotation with reuse detection tested
- **Level:** MUST
- **Rule:** Before Gate `G2` passes, server integration tests against real PostgreSQL MUST pass refresh-token rotation (30-day hashed opaque tokens) and confirm that replaying a rotated token revokes the entire token family, except for the retry that ADR-081 allows, which MUST be tested too.
- **Why:** Prevents silent replay of stolen refresh credentials across devices.
- **Source:** doc 01 §4; doc 03 §6; ADR-017; ADR-081
- **Enforced by:** gate-review:G2; ci:cargo-test; test:token-reuse-and-revocation
- **Gate:** G2

### REL-016 — Two authenticated test clients exchange a message
- **Level:** MUST
- **Rule:** Before Gate `G2` passes, an automated integration test MUST verify two authenticated test clients connecting over HTTP/WebSocket (`Authorization: Bearer` header upgrade and in-band `auth.refresh`) and exchanging a message through `relay-server`.
- **Why:** Proves end-to-end backend authentication, WebSocket lifecycle, and message routing before adding reliability complexity.
- **Source:** doc 01 §4; doc 03 §4; ADR-017
- **Enforced by:** gate-review:G2; ci:cargo-test; test:server-integration
- **Gate:** G2

### REL-017 — Server migrations and SQLx offline verification green in CI
- **Level:** MUST
- **Rule:** Before Gate `G2` passes, `server/relay-server/migrations/` MUST apply cleanly in CI to both a fresh PostgreSQL database and an `N-1` schema, and `SQLX_OFFLINE=true` verification MUST pass.
- **Why:** Guarantees schema evolution safety and compile-time checked SQL queries.
- **Source:** doc 01 §4; doc 03 §4; doc 03 §10
- **Enforced by:** gate-review:G2; ci:postgres-migration-check; ci:sqlx-offline-check
- **Gate:** G2

## Gate G3

### REL-018 — Idempotency and conflict tests passing
- **Level:** MUST
- **Rule:** Before Gate `G3` passes, automated tests MUST verify doc 01 §5 idempotency criteria: retrying the same `client_message_id` and payload returns the original `message.accepted` with one stored row, while a different payload returns `idempotency_conflict`.
- **Why:** Guarantees at-least-once client retries never create duplicate messages or silent overwrites.
- **Source:** doc 01 §4; doc 01 §5; ADR-006
- **Enforced by:** gate-review:G3; ci:cargo-test; test:vertical-slice
- **Gate:** G3

### REL-019 — 100 concurrent sends gapless sequence test passing
- **Level:** MUST
- **Rule:** Before Gate `G3` passes, a concurrency test against real PostgreSQL MUST execute 100 parallel sends to one conversation and assert unique, gapless, strictly increasing `sequence_number` values (`1..=100`).
- **Why:** Proves counter-row sequence locking holds under heavy contention.
- **Source:** doc 01 §4; doc 01 §5; ADR-014
- **Enforced by:** gate-review:G3; ci:cargo-test; test:concurrency-100-sends
- **Gate:** G3

### REL-020 — Outbox crash durability and Redis-down repair tests passing
- **Level:** MUST
- **Rule:** Before Gate `G3` passes, automated tests MUST verify that killing `relay-server` after commit loses zero delivery events via `FOR UPDATE SKIP LOCKED` outbox publishing and that lost Redis wake-ups are repaired by gateway safety poll or reconnect sync.
- **Why:** Validates durable delivery semantics even across mid-flight process crashes and Redis outages.
- **Source:** doc 01 §4; doc 01 §5; ADR-007; ADR-008
- **Enforced by:** gate-review:G3; ci:cargo-test; test:vertical-slice; test:concurrency-duplicates-and-outbox
- **Gate:** G3

### REL-021 — Event-log catch-up, reset, and receipt tests passing
- **Level:** MUST
- **Rule:** Before Gate `G3` passes, vertical-slice tests MUST pass disconnected-client ordered catch-up over `user_events`, `sync.reset_required` on expired cursors, and explicit delivery/read receipt cursor updates.
- **Why:** Confirms all doc 01 Weeks 6–7 and §5 reliability acceptance criteria pass before server hardening.
- **Source:** doc 01 §4; doc 01 §5; ADR-015; ADR-016
- **Enforced by:** gate-review:G3; ci:cargo-test; test:vertical-slice
- **Gate:** G3

## Gate G4

### REL-022 — Open Question 4 hosting environment and budget resolved
- **Level:** MUST
- **Rule:** Before Gate `G4` passes, the project owner MUST document the target hosting environment and budget (doc 01 §11, Question 4) in `docs/gates/G4.md`.
- **Why:** Ties the 1,000-connection benchmark baseline to the actual deployment target and cost envelope.
- **Source:** doc 01 §4; doc 01 §11; GOV
- **Enforced by:** gate-review:G4; review:Does docs/gates/G4.md specify the target hosting environment and budget?
- **Gate:** G4

### REL-023 — Rate limits and payload limits enforced in tests
- **Level:** MUST
- **Rule:** Before Gate `G4` passes, automated tests MUST verify enforcement of login (`10/15 min`), registration (`5/h`), `message.send` (burst `20`, refill `5/s`), WebSocket connects (`20/min` per IP, max `5` active devices/user), frames (`50/s`), `8 KiB` body limit, and `64 KiB` frame limit.
- **Why:** Protects server stability and memory bounds against abusive or malformed traffic.
- **Source:** doc 01 §4; doc 03 §3; doc 03 §6
- **Enforced by:** gate-review:G4; ci:cargo-test; test:rate-and-payload-limits
- **Gate:** G4

### REL-024 — Device and session revocation kicks live connections
- **Level:** MUST
- **Rule:** Before Gate `G4` passes, automated tests MUST prove that revoking a device or session sets `revoked_at`, publishes on `user:{id}`, immediately stops matching connection work on notification, attempts `4002` delivery when writable, and rejects subsequent requests. Tests MUST verify successful delivery when writable and forced transport drop/ownership cleanup for blocked sockets within ADR-052's single 2-second closure deadline (normal scheduling latency excluded), without requiring peer receipt of `4002`.
- **Why:** Proves immediate server-side loss of access and bounded closure independently of close-frame delivery.
- **Source:** doc 01 §4; doc 03 §6; ADR-017; ADR-052; ADR-054; ADR-055
- **Enforced by:** gate-review:G4; ci:cargo-test; test:token-reuse-and-revocation
- **Gate:** G4

Redis evidence must also cover ADR-054's recovery and pre-expiry fail-closed bounds using ADR-055's pinned image; that implementation and coverage remain outstanding. The existing in-process revocation tests do not satisfy the cross-instance requirement.

### REL-025 — Metrics, redacted logs, and health endpoints verified
- **Level:** MUST
- **Rule:** Before Gate `G4` passes, `relay-server` MUST expose liveness/readiness endpoints (readiness dependent on PostgreSQL only, degraded metric when Redis is down), Prometheus metrics, and structured logs passing `SEC-001` redaction tests.
- **Why:** Ensures production visibility and operational health semantics before load testing.
- **Source:** doc 01 §4; doc 03 §6; doc 03 §9; ADR-008
- **Enforced by:** gate-review:G4; ci:cargo-test; test:redaction; review:Are /healthz, /readyz, and /metrics verified in docs/gates/G4.md?
- **Gate:** G4

### REL-026 — 1,000-connection load baseline documented with environment
- **Level:** MUST
- **Rule:** Before Gate `G4` passes, a repeatable `k6` 1,000-concurrent-connection load test MUST run and record measured `p50`/`p95`/`p99` accept and fan-out latencies, memory per connection, CPU, DB pool saturation, outbox lag, queue depth, and reconnect rate alongside host specs, topology, and workload in `docs/gates/G4.md`.
- **Why:** Establishes an empirical capacity baseline tied to an explicit environment before scaling or mobile integration.
- **Source:** doc 01 §4; doc 01 §7; doc 03 §9
- **Enforced by:** gate-review:G4; test:k6-load-baseline; review:Does docs/gates/G4.md record the 1,000-connection baseline with full environment metadata?
- **Gate:** G4

## Gate G5

### REL-027 — Protocol golden fixtures and bridge codegen drift checks green
- **Level:** MUST
- **Rule:** Before Gate `G5` passes, committed golden fixtures in `docs/protocol/` MUST pass tests in both `crates/relay-protocol` and `server/relay-server/tests/`, and CI MUST verify zero `flutter_rust_bridge` codegen drift.
- **Why:** Locks wire compatibility and prevents handwritten drift in generated FFI bindings.
- **Source:** doc 01 §4; doc 01 §6; doc 03 §10
- **Enforced by:** gate-review:G5; ci:cargo-test; test:protocol-golden; ci:bridge-codegen-drift
- **Gate:** G5

### REL-028 — Client engine harness passes offline, duplicate, reorder, and gap scenarios
- **Level:** MUST
- **Rule:** Before Gate `G5` passes, the shared engine test harness (`crates/relay-core` and `crates/relay-sync`, including `proptest`) MUST pass offline `pending_sends` queuing, `1 s`/`2 s`/`60 s` jittered backoff, duplicate/out-of-order `event_seq` rejection, gap detection, and `sync.reset_required` convergence.
- **Why:** Proves client reliability and state-machine convergence independently of mobile UI code.
- **Source:** doc 01 §4; doc 01 §6; doc 02 §3.2; doc 03 §8
- **Enforced by:** gate-review:G5; ci:cargo-test; test:client-sync; test:sync-proptest
- **Gate:** G5

### REL-029 — Local SQLCipher migrations tested across all historical fixtures
- **Level:** MUST
- **Rule:** Before Gate `G5` passes, `crates/relay-storage` tests MUST apply forward-only migrations from every committed historical client SQLite schema fixture and assert zero `pending_sends` rows are lost.
- **Why:** Ensures client app upgrades never corrupt local caches or drop unsent user messages.
- **Source:** doc 01 §4; doc 01 §6; doc 03 §8; ADR-010
- **Enforced by:** gate-review:G5; ci:cargo-test; test:client-migrations
- **Gate:** G5

## Gate G6

### REL-030 — Mobile CI analysis, architecture check, and widget tests green
- **Level:** MUST
- **Rule:** Before Gate `G6` passes, mobile CI MUST pass `flutter analyze`, `check_dart_architecture.py`, and `flutter test` covering message states, close-code UX (`4002`, `4003`, `> 2 s` connecting banner), semantics labels, and 200% text scaling.
- **Why:** Verifies UI layer boundaries, accessibility, and critical UX state rendering automatically.
- **Source:** doc 03 §3; doc 03 §10; doc 04 §2; ADR-016; ADR-021
- **Enforced by:** gate-review:G6; ci:mobile-ci; ci:governance-workflow; test:flutter-widget
- **Gate:** G6

### REL-031 — Two physical devices pass full messaging, offline, and push flow
- **Level:** MUST
- **Rule:** Before Gate `G6` passes, a documented test run on two physical Android/iOS devices MUST pass registration, conversation creation, persistent messaging, delivery/read states, offline send/receive, reconnect catch-up, and content-free push wake-up.
- **Why:** Proves the complete mobile MVP works end to end over real networks, OS lifecycles, and push infrastructure.
- **Source:** doc 01 §4; doc 01 §10; ADR-011
- **Enforced by:** gate-review:G6; test:e2e-multi-device; review:Does docs/gates/G6.md archive physical-device verification logs for messaging, offline/reconnect, and push?
- **Gate:** G6

### REL-032 — Physical-device revocation and account deletion verified
- **Level:** MUST
- **Rule:** Before Gate `G6` passes, physical-device verification MUST confirm listing devices, revoking an active secondary device (attempting `4002` when the sink remains usable and verifying local sign-out when the client receives it; delivery is best effort under ADR-052), and executing account deletion.
- **Why:** Validates multi-device security controls and account lifecycle flows on real hardware before release hardening.
- **Source:** doc 01 §4; doc 01 §10; doc 03 §3; ADR-017; ADR-052
- **Enforced by:** gate-review:G6; test:e2e-multi-device; review:Does docs/gates/G6.md record device listing, physical-device revocation attempting 4002 when the sink remains usable (best-effort delivery under ADR-052), local sign-out when the client receives it, and account deletion evidence?
- **Gate:** G6

## Gate G7

Gate `G7` is the hard pre-deployment gate; `REL-001` requires every `MUST`/`MUST NOT` rule with `Gate` <= `G7` to have recorded evidence alongside the specific G7 deliverables below.

### REL-033 — Multi-hour soak test passed with zero message loss
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, a multi-hour automated soak test MUST complete under sustained messaging, slow consumers, and reconnect churn while recording bounded memory growth, zero dead-letter leaks, and zero acknowledged messages lost in `docs/gates/G7.md`.
- **Why:** Exposes resource leaks, pool exhaustion, and state drift that short benchmarks miss.
- **Source:** doc 01 §4; doc 01 §7
- **Enforced by:** gate-review:G7; test:soak; review:Is the multi-hour soak report with zero message loss recorded in docs/gates/G7.md?
- **Gate:** G7

### REL-034 — Failure injection passes all 13 doc 02 §6 failure modes
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, automated failure-injection tests MUST pass every one of the 13 failure modes in doc 02 §6 with zero acknowledged messages lost and a complete 13-row test mapping table linked in `docs/gates/G7.md`.
- **Why:** Proves documented crash, outage, partition, and storm recovery behaviors under real fault injection.
- **Source:** doc 01 §4; doc 01 §6; doc 02 §6
- **Enforced by:** gate-review:G7; test:failure-injection; review:Do all 13 rows of doc 02 §6 map to named passing tests in docs/gates/G7.md?
- **Gate:** G7

### REL-035 — Crash reporting active and redacted on mobile and server
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, crash reporting for mobile and server tester builds MUST be active in the target environment and verified not to capture message bodies, tokens, or keys (`SEC-001`).
- **Why:** Enables rapid diagnosis of tester-release crashes without violating privacy invariants.
- **Source:** doc 01 §4; doc 03 §6; doc 02 §7
- **Enforced by:** gate-review:G7; review:Is redacted crash reporting verified active and documented in docs/gates/G7.md?
- **Gate:** G7

### REL-036 — Observability dashboards and alert rules live and tested
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, Prometheus/Grafana dashboards and all doc 03 §9 alerts (outbox lag `> 30 s`, dead-letter `> 0`, DB pool saturation `> 80%`, WAL archive lag, error-rate/p95 latency breaches, reconnect spikes) MUST be live and test-triggered in `docs/gates/G7.md`.
- **Why:** Guarantees operators detect storage, outbox, backup, and latency degradation before users report outages.
- **Source:** doc 01 §4; doc 03 §9
- **Enforced by:** gate-review:G7; review:Are live dashboard links and alert test-fire logs recorded in docs/gates/G7.md?
- **Gate:** G7

### REL-037 — Repeatable CI/CD deployment and rehearsed rollback verified
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, CI/CD MUST execute a reproducible container build, staged deployment with `4010` drain and smoke tests, and a rehearsed rollback to the `N-1` release recorded in `docs/gates/G7.md`. For the single ADR-050/051 cutover, repair forward with authentication unavailable; do not roll back to the old server or restore global handle uniqueness.
- **Why:** Proves deployments and emergency rollbacks succeed predictably without manual host steps or downtime.
- **Source:** doc 01 §4; doc 02 §6; doc 03 §10; ADR-050; ADR-051
- **Enforced by:** gate-review:G7; ci:release-deploy; review:Does docs/gates/G7.md record staged deploy logs, smoke test output, and N-1 rollback rehearsal logs, and, for the single ADR-050/051 cutover, evidence that failures were repaired forward with authentication unavailable and without rollback to the old server or restoration of global handle uniqueness?
- **Gate:** G7

### REL-038 — Backup and restore drill passed within 5 min RPO and 1 h RTO
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, a full off-host backup and WAL point-in-time restore drill MUST execute and record measured `RPO <= 5 minutes` and `RTO <= 1 hour` in `docs/gates/G7.md`.
- **Why:** Verifies encrypted backups and WAL archiving actually recover production state within `ADR-020` targets.
- **Source:** doc 01 §4; doc 01 §8; doc 03 §7; ADR-020
- **Enforced by:** gate-review:G7; review:Does the restore drill log in docs/gates/G7.md measure RPO <= 5 min and RTO <= 1 h?
- **Gate:** G7

### REL-039 — Security review checklist signed off
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, a security review against `09_security_privacy.md` (SEC rules) and doc 03 §6 (auth, authz matrix, rate limits, TLS/SQLCipher, `SEC-001` redaction, supply chain) MUST be completed and signed off in `docs/gates/G7.md`.
- **Why:** Catches security regressions across transport, storage, authorization, and dependencies before tester exposure.
- **Source:** doc 01 §4; doc 03 §6; GOV
- **Enforced by:** gate-review:G7; test:authz-matrix; review:Is the 09_security_privacy.md security review checklist signed off in docs/gates/G7.md?
- **Gate:** G7

### REL-040 — Five operational runbooks complete and reviewed
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, all five doc 01 §8 runbooks (database failover/restore, outbox backlog, Redis outage, mass reconnect storm, and `kid` token signing key rotation; see `11_operations.md`, OPS rules) MUST be written, reviewed, and linked in `docs/gates/G7.md`.
- **Why:** Equips operators with tested step-by-step recovery procedures for every critical MVP incident class.
- **Source:** doc 01 §8; doc 03 §6
- **Enforced by:** gate-review:G7; review:Are all five operational runbooks present and reviewed in docs/gates/G7.md?
- **Gate:** G7

### REL-041 — ADR-022 Accepted and Q2 resolved; retention and parked deletion verified
- **Level:** MUST
- **Rule:** With `ADR-022` `Accepted` at `G0` and Open Question 2 resolved (parked deletion), before Gate `G7` passes, implementation MUST be verified to match `ADR-022` parked-deletion semantics (sender-only restore, `"Message deleted"` and `"Deleted user"` display, credentials/sessions/devices/tokens removed) and `ADR-019`'s retained idempotent scheduled retention jobs (`7`/`30`/`35`-day policies) with zero auto-purge of parked messages.
- **Why:** Ensures production retention jobs and parked-deletion behavior match the owner's `ADR-019`/`ADR-022` decisions before user data accumulates.
- **Source:** doc 01 §11; doc 03 §7; ADR-019; ADR-022
- **Enforced by:** gate-review:G7; review:Is ADR-022 Accepted with Q2 resolved at G0 and are parked-deletion behavior and ADR-019 retained retention job test logs verified in docs/gates/G7.md?
- **Gate:** G7

### REL-042 — Zero expired or prohibited waivers in register
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, `docs/governance/waivers.md` MUST contain zero expired waivers and zero waivers for `09_security_privacy.md` (`SEC` `MUST`/`MUST NOT`) or data-loss rules (`01_decision_governance.md`, DEC rules).
- **Why:** Prevents temporary exceptions from silently persisting into deployment or compromising security and durability.
- **Source:** GOV
- **Enforced by:** gate-review:G7; ci:check_rules_format.py; review:Are all entries in docs/governance/waivers.md active, permitted, and unexpired at G7?
- **Gate:** G7

### REL-043 — Pre-release SLO baseline documented with environment
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, `docs/gates/G7.md` MUST record measured pre-release numbers in the documented target environment against doc 01 §7 hypotheses (`p95` accept `< 100 ms`, `p95` online delivery `< 300 ms`, `p95` 1,000-event catch-up `< 2 s`, `0` lost messages).
- **Why:** Documents real pre-launch performance baselines and validates or recalibrates hypothesis targets with evidence.
- **Source:** doc 01 §4; doc 01 §7; doc 03 §9; GOV
- **Enforced by:** gate-review:G7; test:k6-load-baseline; review:Does docs/gates/G7.md record measured SLO baseline numbers and environment metadata?
- **Gate:** G7

### REL-044 — Definition of MVP complete verified end to end
- **Level:** MUST
- **Rule:** Before Gate `G7` passes, `docs/gates/G7.md` MUST record end-to-end verification of every doc 01 §10 MVP capability: multi-user registration, conversations, multi-device persistent messaging, delivery/read states, notifications, offline use, device revocation, account deletion, and reconnect recovery.
- **Why:** Confirms the full product contract of MVP complete holds together before onboarding testers.
- **Source:** doc 01 §10
- **Enforced by:** gate-review:G7; test:e2e-multi-device; review:Does docs/gates/G7.md confirm every capability of doc 01 §10 Definition of MVP complete?
- **Gate:** G7

## Gate G8

### REL-045 — ADR-013 E2EE posture re-evaluated and Open Question 3 decided
- **Level:** MUST
- **Rule:** Before any public non-tester release at Gate `G8`, the project owner MUST re-evaluate `ADR-013` and resolve Open Question 3 (pulling E2EE forward via audited libraries such as `libsignal` or `OpenMLS` if privacy-first positioning is intended) in an `Accepted` ADR.
- **Why:** Ensures the MVP E2EE deferral is deliberately revisited before public launch commitments.
- **Source:** doc 01 §11; ADR-013; GOV
- **Enforced by:** gate-review:G8; review:Is ADR-013 re-evaluated and Open Question 3 decided in an Accepted ADR linked in docs/gates/G8.md?
- **Gate:** G8

### REL-046 — App store privacy disclosures and data-safety forms prepared
- **Level:** MUST
- **Rule:** Before Gate `G8` passes, Apple App Store privacy nutrition labels and Google Play data-safety disclosures matching actual client/server telemetry, storage, and retention MUST be reviewed and archived in `docs/gates/G8.md`.
- **Why:** Prevents store review rejections and inaccurate user privacy representations at public launch.
- **Source:** doc 01 §9; GOV
- **Enforced by:** gate-review:G8; review:Are store privacy disclosures archived and verified against actual telemetry/retention in docs/gates/G8.md?
- **Gate:** G8

### REL-047 — Production push credentials provisioned and verified
- **Level:** MUST
- **Rule:** Before Gate `G8` passes, production APNs and FCM credentials MUST be provisioned outside source control and mobile binaries and verified via content-free wake-up delivery on release builds in `docs/gates/G8.md`.
- **Why:** Guarantees production push delivery works cleanly without credential leaks or sandbox misconfiguration.
- **Source:** doc 01 §9; doc 03 §6; ADR-011
- **Enforced by:** gate-review:G8; review:Are production APNs/FCM verification logs and secret-hygiene checks recorded in docs/gates/G8.md?
- **Gate:** G8

### REL-048 — Legal confirmation of retention and parked-deletion compliance
- **Level:** MUST
- **Rule:** Before Gate `G8` passes, written legal confirmation (including GDPR/erasure review of `ADR-022` parked message bodies and `users` tombstones, `ADR-019` retained schedules, and public privacy policy alignment) MUST be recorded in `docs/gates/G8.md`.
- **Why:** Closes legal and regulatory retention and erasure obligations before opening Relay to the general public.
- **Source:** ADR-019; ADR-022; GOV
- **Enforced by:** gate-review:G8; review:Is written legal and GDPR/erasure confirmation of ADR-019 retained schedules and ADR-022 parked deletion linked in docs/gates/G8.md?
- **Gate:** G8

## New decisions introduced by this file

- **REL-001:** Establishes Gate `G7` as the hard pre-deployment gate requiring verified evidence (or active permitted waivers) for every `MUST`/`MUST NOT` rule with `Gate` <= `G7`.
- **REL-002:** Standardizes `docs/gates/Gx.md` as the version-controlled gate evidence report path for `G0` through `G8`.
- **REL-003:** Restricts final gate clearance sign-off for `G0` through `G8` exclusively to the project owner.
- **REL-004:** Codifies that any failed check, missing artifact, or unresolved ADR revisit trigger blocks gate sign-off and progression.
- **REL-005:** Prohibits using doc 01 §4 phase cut lists to defer or waive any `MUST` or `MUST NOT` governance rule.
- **REL-008:** Requires `check_rules_format.py` and `check_architecture.py` governance checks to pass in CI alongside Rust checks for Gate `G0`.
- **REL-009:** Binds resolution of Open Question 5 (weekly engineering hours and scaled dates) to Gate `G0` exit.
- **REL-014:** Binds verification of the resolved registration identity under ADR-023/031 as partially superseded by ADR-050/051 to Gate `G2` exit.
- **REL-022:** Binds resolution of Open Question 4 (target hosting environment and budget) to Gate `G4` exit.
- **REL-039:** Requires formal sign-off against the `09_security_privacy.md` (`SEC` rules) checklist before Gate `G7` passes.
- **REL-042:** Requires zero expired or prohibited waivers in `docs/governance/waivers.md` before Gate `G7` passes.
- **REL-043:** Requires measuring and documenting the `doc 01 §7` SLO baseline as a `MUST` deliverable at Gate `G7` while treating target thresholds as hypotheses.
- **REL-045:** Binds re-evaluation of `ADR-013` and Open Question 3 (privacy-first E2EE decision) to Gate `G8` before public release.
- **REL-046:** Requires reviewed Apple App Store and Google Play privacy disclosures before Gate `G8` passes.
- **REL-048:** Requires written legal and GDPR/erasure confirmation of `ADR-019` retained schedules and `ADR-022` parked deletion before Gate `G8` passes.
