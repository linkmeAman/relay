# Governance Conformance Report

> Generated file — do not edit by hand.
> Regenerate: `python3 docs/governance/enforcement/scripts/conformance_report.py`

- **Current gate:** `G2` (rules with `Gate > G2` are reported as deferred and not counted as gaps)
- **Protected-path diff base:** `origin/main`
- **Total rules scanned:** 551

## Summary by file and status

| File | Active (<= G2) | ENFORCED | PARTIAL | MISSING | REVIEW-ONLY | Future (> G2) | Total |
|---|---:|---:|---:|---:|---:|---:|---:|
| `01_decision_governance.md` | 30 | 1 | 0 | 0 | 29 | 3 | 33 |
| `02_architecture.md` | 30 | 15 | 0 | 0 | 15 | 13 | 43 |
| `03_solid.md` | 21 | 0 | 0 | 0 | 21 | 12 | 33 |
| `04_backend.md` | 17 | 1 | 0 | 1 | 15 | 32 | 49 |
| `05_protocol.md` | 25 | 2 | 1 | 19 | 3 | 15 | 40 |
| `06_client_engine.md` | 14 | 4 | 3 | 6 | 1 | 34 | 48 |
| `07_ui_structure.md` | 0 | 0 | 0 | 0 | 0 | 43 | 43 |
| `08_ui_design_and_decisions.md` | 0 | 0 | 0 | 0 | 0 | 44 | 44 |
| `09_security_privacy.md` | 31 | 2 | 0 | 19 | 10 | 18 | 49 |
| `10_testing_quality.md` | 18 | 5 | 4 | 3 | 6 | 26 | 44 |
| `11_operations.md` | 7 | 0 | 0 | 0 | 7 | 34 | 41 |
| `12_release_gates.md` | 16 | 2 | 2 | 3 | 9 | 32 | 48 |
| `13_workflow.md` | 33 | 7 | 5 | 10 | 11 | 3 | 36 |
| **Total** | **242** | **39** | **15** | **61** | **127** | **309** | **551** |

### Gate distribution

| Gate | Scope | Rules |
|---|---|---:|
| `G0` | Active (<= G2) | 112 |
| `G1` | Active (<= G2) | 24 |
| `G2` | Active (<= G2) | 106 |
| `G3` | Deferred (> G2) | 52 |
| `G4` | Deferred (> G2) | 35 |
| `G5` | Deferred (> G2) | 60 |
| `G6` | Deferred (> G2) | 109 |
| `G7` | Deferred (> G2) | 47 |
| `G8` | Deferred (> G2) | 6 |

## Build backlog (Gate <= G2)

### Missing / partial automated checks (MUST / MUST NOT, Gate <= G2)

#### `test:protocol-golden-fixtures` (7 rules)
- **PRO-004** (MUST, G2, PARTIAL) — Assert golden frame fixtures in client and server tests
- **PRO-006** (MUST, G2, MISSING) — Use versioned JSON WebSocket text frames for MVP
- **PRO-007** (MUST, G2, MISSING) — Enforce the four-field envelope and event omission of request_id
- **PRO-010** (MUST, G2, MISSING) — Use UUIDv7 wire IDs and server-assigned UTC timestamps
- **PRO-011** (MUST, G2, MISSING) — Restrict MVP traffic to the documented frame type catalog
- **PRO-017** (MUST, G2, MISSING) — Conform error frames to the standard schema and code catalog
- **WF-036** (MUST, G2, MISSING) — Wire protocol version evolves independently of app and server SemVer

#### `test:runtime-lifecycle` (5 rules)
- **CE-005** (MUST, G1, PARTIAL) — Single Tokio runtime per process behind EngineRuntime
- **CE-010** (MUST, G1, MISSING) — Idempotent start for Flutter hot restart
- **CE-013** (MUST, G1, MISSING) — Shutdown cancels tasks and drains with bounded timeout
- **REL-010** (MUST, G1, MISSING) — Bridge spike proven on Android and iOS with written notes
- **TST-025** (MUST, G1, PARTIAL) — Bridge spike and runtime lifecycle tests

#### `ci:branch-protection` (3 rules)
- **WF-002** (MUST NOT, G0, MISSING) — No direct pushes to main
- **WF-003** (MUST, G0, MISSING) — Squash merge pull requests into main
- **WF-011** (MUST, G0, PARTIAL) — All CI checks green before merge

#### `ci:mobile-ci.yml` (2 rules)
- **WF-023** (MUST, G0, PARTIAL) — Commit Cargo.lock and pubspec.lock and build locked
- **WF-024** (MUST, G1, MISSING) — Pinned Flutter SDK version in CI

#### `ci:mobile-cross-compile` (2 rules)
- **REL-012** (MUST, G1, MISSING) — Android and iOS cross-compilation with SQLCipher green in CI
- **TST-039** (MUST, G1, MISSING) — Rust cross-compilation for Android and iOS in CI

#### `ci:postgres-migration-check` (2 rules)
- **REL-017** (MUST, G2, MISSING) — Server migrations and SQLx offline verification green in CI
- **TST-037** (MUST, G2, MISSING) — Server migration verification on fresh and N-1 schemas

#### `ci:prj-docs-readonly` (2 rules)
- **WF-031** (MUST, G0, MISSING) — Maintain ADRs in docs/adr and runbooks in docs/runbooks
- **WF-033** (MUST NOT, G0, MISSING) — AI agents never accept ADRs, grant waivers, or edit protected files

#### `ci:sqlx-offline-check` (2 rules)
- **REL-017** (MUST, G2, MISSING) — Server migrations and SQLx offline verification green in CI
- **TST-036** (MUST, G2, MISSING) — SQLx offline query verification in CI

#### `test:server-integration` (2 rules)
- **REL-016** (MUST, G2, PARTIAL) — Two authenticated test clients exchange a message
- **TST-009** (MUST, G2, PARTIAL) — Server integration tests use real PostgreSQL and Redis via testcontainers

#### `ci:bridge-codegen-check` (1 rule)
- **CE-017** (MUST NOT, G1, MISSING) — Generated bridge files never edited; CI drift check

#### `ci:commit-lint` (1 rule)
- **WF-005** (MUST, G0, MISSING) — Conventional Commits with component scope

#### `ci:flutter-test` (1 rule)
- **WF-013** (MUST, G0, PARTIAL) — Automated tests at the appropriate boundary

#### `ci:grep-no-deny-unknown-fields` (1 rule)
- **PRO-014** (MUST NOT, G2, MISSING) — Ignore unknown fields and unknown event types

#### `ci:pr-label-check` (1 rule)
- **WF-010** (MUST, G0, MISSING) — Apply required labels for compatibility, migration, and security PRs

#### `ci:pr-label-compat` (1 rule)
- **PRO-005** (MUST, G2, MISSING) — Label golden fixture changes as compatibility events

#### `ci:secret_scanning` (1 rule)
- **SEC-032** (MUST NOT, G0, MISSING) — Secret placement

#### `ci:sqlx-offline-query-check` (1 rule)
- **BE-035** (MUST, G2, MISSING) — Check SQLx queries and commit offline metadata

#### `ci:sqlx-prepare-check` (1 rule)
- **WF-025** (MUST, G2, PARTIAL) — SQLx offline query metadata committed and checked

#### `ci:todo-check` (1 rule)
- **WF-029** (MUST NOT, G0, MISSING) — No TODO or FIXME without an issue or ADR reference

#### `lint:flutter-analyze` (1 rule)
- **WF-016** (MUST, G0, PARTIAL) — Zero new compiler, analyzer, or governance warnings

#### `lint:missing-docs` (1 rule)
- **WF-030** (MUST, G0, MISSING) — Document Rust public APIs and concurrency invariants

#### `test:access_token_claims_and_expiry` (1 rule)
- **SEC-004** (MUST, G2, MISSING) — Access token claims and lifetime

#### `test:authorization_per_operation` (1 rule)
- **SEC-015** (MUST, G2, MISSING) — Authorization negative cases

#### `test:authz-matrix` (1 rule)
- **TST-018** (MUST, G2, PARTIAL) — Authorization tests per server operation

#### `test:bridge-api` (1 rule)
- **CE-015** (MUST, G1, MISSING) — Typed flat bridge-safe error enum

#### `test:bridge-panic-guard` (1 rule)
- **CE-014** (MUST NOT, G1, MISSING) — No Rust panic crosses the FFI boundary

#### `test:bridge-stream-backpressure` (1 rule)
- **CE-016** (MUST, G1, MISSING) — Bounded bridge notification streams with coalescing

#### `test:conversation_membership_per_operation` (1 rule)
- **SEC-014** (MUST, G2, MISSING) — Conversation authorization

#### `test:device_list_and_revoke` (1 rule)
- **SEC-013** (MUST, G2, MISSING) — Device session management

#### `test:envelope-validation` (1 rule)
- **PRO-007** (MUST, G2, MISSING) — Enforce the four-field envelope and event omission of request_id

#### `test:login_uniformity` (1 rule)
- **SEC-003** (MUST, G2, MISSING) — Login response and comparisons

#### `test:opaque_protocol_payload` (1 rule)
- **SEC-036** (MUST, G2, MISSING) — Opaque protocol payload

#### `test:payload_size_and_type_limits` (1 rule)
- **SEC-031** (MUST, G2, MISSING) — Payload validation

#### `test:proptest` (1 rule)
- **CE-028** (MUST, G0, PARTIAL) — Sans-I/O sync state machine with ports

#### `test:protocol-forward-compat` (1 rule)
- **PRO-014** (MUST NOT, G2, MISSING) — Ignore unknown fields and unknown event types

#### `test:protocol-limits` (1 rule)
- **PRO-022** (MUST, G2, MISSING) — Validate 8 KiB message body limit and types before persistence

#### `test:protocol-roundtrip` (1 rule)
- **PRO-008** (MUST, G2, MISSING) — Echo request_id on responses and request-triggered errors

#### `test:protocol-version-negotiation` (1 rule)
- **PRO-015** (MUST, G2, MISSING) — Bump version on breaking changes and support N and N-1

#### `test:refresh_family_reuse` (1 rule)
- **SEC-006** (MUST, G2, MISSING) — Refresh family rotation

#### `test:refresh_token_storage_and_expiry` (1 rule)
- **SEC-005** (MUST, G2, MISSING) — Refresh token protection

#### `test:revocation_during_redis_outage` (1 rule)
- **SEC-012** (MUST, G2, MISSING) — Redis outage revocation

#### `test:server-timestamps` (1 rule)
- **PRO-010** (MUST, G2, MISSING) — Use UUIDv7 wire IDs and server-assigned UTC timestamps

#### `test:server_authorization` (1 rule)
- **SEC-016** (MUST, G2, MISSING) — Client controls are not authorization

#### `test:session_revocation_control` (1 rule)
- **SEC-011** (MUST, G2, MISSING) — Revocation control

#### `test:signing_key_rotation` (1 rule)
- **SEC-007** (MUST, G2, MISSING) — Signing key rotation

#### `test:startup_config_validation` (1 rule)
- **SEC-033** (MUST, G2, MISSING) — Startup configuration

#### `test:storage-encryption` (1 rule)
- **CE-019** (MUST, G1, PARTIAL) — SQLCipher encryption always enabled

#### `test:telemetry_redaction` (1 rule)
- **SEC-001** (MUST NOT, G2, MISSING) — Observability redaction

#### `test:token-reuse-and-revocation` (1 rule)
- **REL-015** (MUST, G2, PARTIAL) — Refresh token rotation with reuse detection tested

#### `test:unit` (1 rule)
- **TST-008** (MUST, G2, PARTIAL) — Unit tests for domain, validation, and idempotency

#### `test:websocket_query_token_rejected` (1 rule)
- **SEC-009** (MUST NOT, G2, MISSING) — No query-string tokens

#### `test:websocket_refresh_grace` (1 rule)
- **SEC-010** (MUST, G2, MISSING) — In-band access refresh

#### `test:websocket_upgrade_auth` (1 rule)
- **SEC-008** (MUST, G2, MISSING) — WebSocket upgrade credentials

#### `test:ws-auth-refresh` (1 rule)
- **PRO-032** (MUST, G2, MISSING) — Refresh access tokens in-band via auth.refresh within a 30 s grace window

#### `test:ws-close-codes` (1 rule)
- **PRO-019** (MUST, G2, MISSING) — Close WebSockets only with documented private-range close codes

#### `test:ws-error-codes` (1 rule)
- **PRO-017** (MUST, G2, MISSING) — Conform error frames to the standard schema and code catalog

#### `test:ws-heartbeat-ping` (1 rule)
- **PRO-026** (MUST, G2, MISSING) — Send server WebSocket pings every 20 seconds

#### `test:ws-idle-timeout` (1 rule)
- **PRO-028** (MUST, G2, MISSING) — Close idle server connections after 60 seconds

#### `test:ws-invalid-payload` (1 rule)
- **PRO-022** (MUST, G2, MISSING) — Validate 8 KiB message body limit and types before persistence

#### `test:ws-oversize-frame` (1 rule)
- **PRO-021** (MUST, G2, MISSING) — Reject frames over 64 KiB before JSON parsing

#### `test:ws-send-ack` (1 rule)
- **PRO-008** (MUST, G2, MISSING) — Echo request_id on responses and request-triggered errors

#### `test:ws-session-revocation-4002` (1 rule)
- **PRO-033** (MUST, G2, MISSING) — Close revoked device or session connections with 4002

#### `test:ws-slow-consumer-4008` (1 rule)
- **PRO-024** (MUST, G2, MISSING) — Bound outbound connection queues to 256 frames and close slow consumers with 4008

#### `test:ws-unsupported-version` (1 rule)
- **PRO-016** (MUST, G2, MISSING) — Reject unsupported protocol versions with error then close 4003

#### `test:ws-upgrade-auth` (1 rule)
- **PRO-031** (MUST, G2, MISSING) — Authenticate WebSocket upgrades via Bearer header or 30 s ticket

### Review-only binding rules (MUST / MUST NOT, Gate <= G2, REVIEW-ONLY)

#### `01_decision_governance.md` (29 rules)
- **DEC-001** (MUST, G0) — Accepted ADR required before implementation (`review:Does every architecture-significant change in this PR map to an Accepted ADR in docs/adr/?; gate-review:G0`)
- **DEC-002** (MUST, G0) — Valid ADR lifecycle states and transitions (`review:Is the ADR status one of Proposed, Accepted, Superseded, or Deprecated with a valid transition?; gate-review:G0`)
- **DEC-003** (MUST, G0) — Owner-only ADR acceptance (`review:Did the project owner explicitly approve changing this ADR status to Accepted?; gate-review:G0`)
- **DEC-004** (MUST NOT, G0) — No implementation on Proposed ADRs (`review:Does any code or schema in this PR depend on a Proposed ADR or unapproved option?; gate-review:G0`)
- **DEC-005** (MUST, G0) — New crate or application requires an ADR (`review:Does any newly added crate or app have an Accepted ADR?; gate-review:G0`)
- **DEC-006** (MUST, G0) — New external service or infrastructure requires an ADR (`review:Does any new external service or broker have an Accepted ADR?; gate-review:G0`)
- **DEC-008** (MUST, G0) — Breaking protocol or schema ownership change requires an ADR (`review:Does any protocol version bump or table ownership transfer have an Accepted ADR?; gate-review:G0`)
- **DEC-009** (MUST, G0) — Deviating from project docs or changing MUST rules requires an ADR (`review:Does any MUST/MUST NOT rule change or prj-docs deviation reference an Accepted ADR?; gate-review:G0`)
- **DEC-010** (MUST, G0) — ADR file path, naming, and sequential numbering (`review:Does the new ADR use docs/adr/ADR-NNN-kebab-title.md with the next sequential ID from ADR-022?; gate-review:G0`)
- **DEC-011** (MUST, G0) — ADR template, single decision, and required sections (`review:Does the ADR follow ADR-000-template.md, decide one topic, and populate all seven required sections?; gate-review:G0`)
- **DEC-012** (MUST NOT, G0) — Accepted ADRs are immutable decision records (`review:Were existing Accepted ADR Decision sections left untouched and changes made via a superseding ADR?; gate-review:G0`)
- **DEC-013** (MUST, G0) — Governance documentation precedence order (`review:Does this rule or change align with Accepted ADRs first, then governance rules, then prj-docs?; gate-review:G0`)
- **DEC-014** (MUST, G0) — Changing or deviating from SHOULD rules (`review:Does any SHOULD/SHOULD NOT rule change or deviation have a written reason in the PR description?; gate-review:G0`)
- **DEC-015** (MUST NOT, G0) — Waiver eligibility and expiration enforcement (`review:Are waivers.md entries non-security, non-data-loss, and unexpired for the current gate?; gate-review:G0`)
- **DEC-016** (MUST, G0) — ADR revisit triggers reviewed at every gate (`gate-review:G0; gate-review:G1; gate-review:G2; gate-review:G3; gate-review:G4; gate-review:G5; gate-review:G6; gate-review:G7; gate-review:G8`)
- **DEC-017** (MUST, G0) — Baseline ADRs accepted for Gate G0 exit (`review:Are ADR-013 through ADR-022 present and Accepted in docs/adr/?; gate-review:G0`)
- **DEC-021** (MUST, G0) — Resolve Open Question 5 (weekly hours) by Gate G0 (`review:Are actual weekly hours and scaled milestone dates recorded by the owner?; gate-review:G0`)
- **DEC-026** (MUST NOT, G0) — Phase 2 items require MVP stability, data, and ADR (`review:Has G7 passed with measured baseline data and an Accepted ADR before Phase 2 work begins?; gate-review:G0`)
- **DEC-027** (MUST NOT, G0) — Explicitly deferred items require MVP data and ADR (`review:Does any work touching explicitly deferred capabilities have MVP usage/perf data and an Accepted ADR?; gate-review:G0`)
- **DEC-028** (MUST NOT, G0) — Single mobile UI framework in MVP (`review:Is Flutter the sole UI framework used in MVP deliverables?; gate-review:G0`)
- **DEC-029** (MUST NOT, G0) — No speculative crates or unapproved abstractions (`review:Does every new crate, module, or config correspond to an active MVP decision?; gate-review:G0`)
- **DEC-030** (MUST NOT, G0) — Learning exercises must not compromise correctness (`review:Do all production code changes preserve durability, ordering, security, and boundary rules?; gate-review:G0`)
- **DEC-032** (MUST NOT, G0) — Correctness, durability, and security items are never cut (`review:Were all correctness, durability, security, and backup/restore requirements kept intact during any scope cut?; gate-review:G0`)
- **DEC-018** (MUST, G1) — Time-boxed Week 3 spikes produce written notes (`review:Are written notes committed for bridge, push, and Android/iOS SQLCipher build spikes?; gate-review:G1`)
- **DEC-019** (MUST, G1) — Confirm or revise ADR-018 from bridge spike (`review:Is ADR-018 confirmed or superseded with the chosen Tokio runtime ownership model?; gate-review:G1`)
- **DEC-020** (MUST, G1) — Failed spike halts progression until re-planned (`review:Did all three Week 3 spikes pass, or was a re-plan ADR accepted?; gate-review:G1`)
- **DEC-031** (MUST, G1) — Phase slip cuts follow documented priority order (`review:Were phase scope reductions taken in the exact doc 01 §4 cut-first order?; gate-review:G1`)
- **DEC-033** (MUST, G1) — Scope cuts recorded in the decision log (`review:Is every deferred or cut phase item recorded in docs/adr/ with owner approval and return gate?; gate-review:G1`)
- **DEC-022** (MUST, G2) — Open Question 1 resolved by ADR-023; verify email-verified registration by Gate G2 (`review:Is Open Question 1 resolved by Accepted ADR-023 and does Gate G2 auth implementation enforce ADR-023?; gate-review:G2`)

#### `02_architecture.md` (15 rules)
- **ARC-012** (MUST, G0) — Inward dependencies (`review:Do dependencies point inward and do adapters implement ports?`)
- **ARC-016** (MUST, G0) — Crate justification (`review:Does the crate have a second consumer or boundary and an Accepted ADR?`)
- **ARC-017** (MUST, G0) — Creation order (`review:Does the creation sequence follow the settled incremental order?`)
- **ARC-018** (MUST NOT, G0) — Deferred crates (`review:Are both deferred crates justified by their triggers?`)
- **ARC-026** (MUST NOT, G0) — Protocol models (`review:Are API types distinct from persistence models?`)
- **ARC-037** (MUST, G0) — Schema owners (`review:Does each schema have exactly its designated migration owner?`)
- **ARC-039** (MUST, G0) — Crate exports (`review:Are public exports intentional and are implementation details crate-private by default?`)
- **ARC-040** (MUST, G0) — Crate and Rust names (`review:Do crate and Rust module names follow the convention?`)
- **ARC-042** (MUST, G0) — Review friction (`review:Does the change document observed friction and review the boundary?`)
- **ARC-019** (MUST, G2) — Module layout (`review:Does each module follow the prescribed layout and responsibilities?`)
- **ARC-020** (MUST, G2) — Public facade (`review:Do callers use only module facades and are exports limited to service and public types?`)
- **ARC-021** (MUST, G2) — Infrastructure and transport (`review:Are adapters and transport placed and connected as specified?`)
- **ARC-022** (MUST, G2) — Table ownership (`review:Does each table write belong to its owner or the stated receipts exception?`)
- **ARC-025** (MUST, G2) — Server composition (`review:Is all server wiring in bootstrap and is metrics the only global singleton?`)
- **ARC-027** (MUST NOT, G2) — Repository and authorization boundaries (`review:Are repositories separate and server authorization absent from clients?`)

#### `03_solid.md` (18 rules)
- **SOL-001** (MUST, G0) — Keep one reason to change per Rust module or crate (`review:Does each changed module or crate have one stated responsibility consistent with doc 04 §3?`)
- **SOL-012** (MUST, G0) — Leave growing public Rust enums extensible (`review:Do growing public enums have non_exhaustive and downstream fallback handling as well as tolerant wire decoding?`)
- **SOL-028** (MUST NOT, G0) — Avoid global mutable state and singletons (`review:Is mutable state owned by injected services or provider scopes, with no singleton except the metrics registry?`)
- **SOL-030** (MUST NOT, G0) — Reject god services (`review:Does each service, notifier and repository stay within one module or feature responsibility?`)
- **SOL-032** (MUST NOT, G0) — Reject a trait for every struct (`review:Does each new struct-mirroring trait have multiple implementations or a test-double need?`)
- **SOL-033** (MUST NOT, G0) — Reject I-prefixed interface names (`review:Do trait and interface names describe roles without an I interface prefix?`)
- **SOL-002** (MUST, G2) — Give each service method one use case (`review:Can each service method be named as one use case, with all send effects committed atomically?`)
- **SOL-003** (MUST NOT, G2) — Keep business rules out of transport handlers (`review:Do handlers only validate transport input, supply authenticated context, call a facade and map results?`)
- **SOL-011** (MUST, G2) — Preserve additive protocol compatibility (`review:Do server and engine compatibility fixtures cover unknown fields, unknown event types and current/previous-version support?`)
- **SOL-014** (MUST, G2) — Run shared contracts for every Rust port implementation (`review:Does the test report show the same port contract suite passing for every implemented adapter?`)
- **SOL-015** (MUST, G2) — Hold test doubles to the same contracts (`review:Are all port fakes included in the shared suite, including documented ordering and failure cases?`)
- **SOL-016** (MUST NOT, G2) — Do not strengthen port preconditions (`review:Does the shared suite exercise valid boundary inputs against every implementation without adapter-only caller requirements?`)
- **SOL-017** (MUST NOT, G2) — Do not weaken port guarantees (`review:Does every documented postcondition and error guarantee have shared contract evidence for every implementation?`)
- **SOL-019** (MUST, G2) — Separate Rust read and write roles (`review:Do read-only use cases accept reader ports, with write operations confined to writer ports?`)
- **SOL-023** (MUST NOT, G2) — Depend on Rust ports in application services (`review:Do application services accept port traits without concrete database, network or push adapter imports?`)
- **SOL-024** (MUST, G2) — Wire server implementations in bootstrap (`review:Is server adapter selection and service injection confined to bootstrap.rs?`)
- **SOL-027** (MUST, G2) — Inject time and identifier generation (`review:Do use cases obtain time and IDs only from injected Clock and IdGenerator ports, with deterministic tests?`)
- **SOL-031** (MUST NOT, G2) — Reject leaky database ports (`review:Are every port's return values and errors free of sqlx and rusqlite types through all wrappers?`)

#### `04_backend.md` (15 rules)
- **BE-030** (MUST, G2) — Move blocking CPU work off async workers (`review:Are all Argon2 and large-serialization call sites offloaded from async workers?`)
- **BE-031** (MUST, G2) — Own and cancel every spawned task (`review:Does every spawn have an owning JoinSet and cancellation path with observed failures and an awaited shutdown?`)
- **BE-032** (MUST NOT, G2) — Bound every server channel (`review:Does every server channel have a finite capacity and a saturation path that preserves durable work?`)
- **BE-033** (MUST, G2) — Disconnect overflowing outbound consumers (`review:Does exceeding a 256-frame outbound buffer close the connection with 4008 and permit cursor catch-up?`)
- **BE-034** (MUST, G2) — Drain connections on shutdown (`review:Does shutdown reject new work, close existing sockets with 4010 and await owned tasks?`)
- **BE-036** (MUST, G2) — Bind SQL parameters (`review:Does every SQL call bind untrusted values rather than interpolate them?`)
- **BE-038** (MUST, G2) — Use UUIDv7 entity IDs and authoritative timestamps (`review:Do entity ID generation and timestamp writes match UUIDv7/server timestamptz while preserving the outbox work-row ID schema?`)
- **BE-039** (MUST, G2) — Preserve module ownership through transaction ports (`review:Do cross-module send writes use owner ports with the same transaction and transport calls use module facades under ARC rules?`)
- **BE-040** (MUST, G2) — Keep one owner for PostgreSQL migrations (`review:Are all PostgreSQL migrations owned exclusively by server/relay-server/migrations/?`)
- **BE-041** (MUST NOT, G2) — Append forward migrations without rewriting applied files (`review:Does the migration diff append forward changes without modifying applied migrations or requiring destructive reversal?`)
- **BE-042** (MUST, G2) — Preserve the previous release during schema changes (`review:Can the previous release run on the migrated schema and does each destructive change show a two-release expand/contract plan?`)
- **BE-043** (MUST, G2) — Exercise both migration starting points in CI (`review:Does CI evidence show migration success from both an empty database and the previous release schema?`)
- **BE-044** (MUST, G2) — Keep typed module errors and boundary context separate (`review:Do library/module errors use thiserror and all anyhow uses stay in main.rs, bootstrap.rs or tests?`)
- **BE-046** (MUST, G2) — Map error frames to the documented catalog (`review:Do frame mapping checks cover every catalog code with its exact retryable flag and rate-limit delay?`)
- **BE-047** (MUST, G2) — Validate configuration and require explicit secrets (`review:Do missing/invalid secret checks fail before serving traffic and are secrets absent from committed configuration and mobile binaries?`)

#### `05_protocol.md` (3 rules)
- **PRO-002** (MUST NOT, G0) — Import wire contracts without redefinition (`review:Do server and client crates import wire types and constants directly from relay-protocol without local duplicates?`)
- **PRO-009** (MUST, G2) — Separate routing metadata from message content payload (`review:Can message body become opaque ciphertext without altering envelope routing or event dispatch fields?`)
- **PRO-013** (MUST NOT, G2) — Keep additive wire changes on the same version (`review:Does an additive optional field or new event_type keep the existing envelope version unchanged?`)

#### `06_client_engine.md` (1 rule)
- **CE-006** (MUST, G1) — Fixed mobile worker thread count (`runtime:tokio-worker-threads; review:Does EngineRuntime configure worker_threads(2) on mobile targets?`)

#### `09_security_privacy.md` (10 rules)
- **SEC-042** (MUST, G0) — Pinned toolchain and lockfiles (`review:Are the toolchain and both lockfiles committed?`)
- **SEC-043** (MUST, G0) — Dependency review (`review:Was each new dependency reviewed?`)
- **SEC-048** (MUST NOT, G0) — No security waivers (`review:Does the waiver register exclude SEC MUST rules?`)
- **SEC-017** (MUST NOT, G2) — Server authorization boundary (`review:Is server authorization code kept out of clients?`)
- **SEC-023** (MUST, G2) — Transport encryption (`review:Do all connections use TLS?`)
- **SEC-025** (MUST, G2) — Server encryption at rest (`review:Are server disks and backups encrypted?`)
- **SEC-030** (MUST, G2) — Parameterized queries (`review:Are SQL queries parameterized?`)
- **SEC-034** (MUST NOT, G2) — No server message-text features (`review:Does any server feature depend on reading message text?`)
- **SEC-035** (MUST, G2) — Ciphertext-ready storage (`review:Does the message schema preserve bytea body and content type?`)
- **SEC-039** (MUST NOT, G2) — No custom cryptography (`review:Are cryptographic libraries and protocols established and audited?`)

#### `10_testing_quality.md` (6 rules)
- **TST-001** (MUST, G0) — Rust unit and integration test placement (`review:Are unit tests placed in-module and integration tests placed under tests/?`)
- **TST-007** (MUST, G0) — Flaky test quarantine capped at seven days (`review:Does any ignored or quarantined test cite an open issue younger than 7 days?`)
- **TST-042** (MUST NOT, G0) — No global code-coverage percentage gate (`review:Does CI avoid enforcing a repo-wide coverage percentage threshold?`)
- **TST-044** (MUST NOT, G0) — Never weaken or skip assertions to pass (`review:Does every modified or removed assertion cite a valid spec, ADR, or defect justification?`)
- **TST-003** (MUST, G2) — Injected Clock and IdGenerator for deterministic tests (`review:Do time- and ID-dependent services accept Clock and IdGenerator traits?`)
- **TST-006** (MUST NOT, G2) — Production-path fidelity in test fixtures (`review:Do any test fixtures alter production configuration without an inline reason and a production-path companion test?`)

#### `11_operations.md` (7 rules)
- **OPS-026** (MUST, G0) — Local infrastructure (`review:Does the evidence show that Docker Compose MUST be used for local infrastructure only?`)
- **OPS-015** (MUST, G2) — Liveness endpoint (`review:Does the evidence show that `/healthz` MUST report liveness without checking dependencies?`)
- **OPS-016** (MUST, G2) — Readiness endpoint (`review:Does the evidence show that `/readyz` MUST check PostgreSQL only, Redis outage MUST report degraded status with a metric and alert without making readiness fail?`)
- **OPS-018** (MUST, G2) — Drain connections (`review:Does the evidence show that On drain the server MUST mark readiness false before stopping acceptance and closing connections with code 4010?`)
- **OPS-023** (MUST, G2) — Migration order (`review:Does the evidence show that Deployments MUST apply server migrations before deploying new code?`)
- **OPS-024** (MUST, G2) — Startup configuration (`review:Does the evidence show that Deployment configuration MUST come from environment variables and be validated at startup?`)
- **OPS-025** (MUST, G2) — Deployment targets (`review:Does the evidence show that Deployment code MUST NOT hard-code hosts, paths, or users, it MUST use validated configuration and fail when a target is ambiguous?`)

#### `12_release_gates.md` (9 rules)
- **REL-002** (MUST, G0) — Gate evidence recorded in gate report (`gate-review:G0; review:Does docs/gates/Gx.md list concrete artifacts for every rule gated at Gx?`)
- **REL-003** (MUST, G0) — Project owner sign-off required to pass a gate (`gate-review:G0; review:Does docs/gates/Gx.md contain explicit project-owner sign-off and date?`)
- **REL-004** (MUST, G0) — Failed or unverified gate items block progression (`gate-review:G0; review:Are all gate items passing with zero unresolved failures or missing artifacts in docs/gates/Gx.md?`)
- **REL-005** (MUST NOT, G0) — Phase cut lists never drop MUST items (`gate-review:G0; review:Do applied phase cut lists preserve 100% of MUST and MUST NOT rules?`)
- **REL-006** (MUST, G0) — Baseline ADRs ADR-013 through ADR-022 accepted (`gate-review:G0; review:Are docs/adr/ADR-013..ADR-022 present with Status Accepted in docs/gates/G0.md?`)
- **REL-009** (MUST, G0) — Open Question 5 weekly hours and schedule recorded (`gate-review:G0; review:Does docs/gates/G0.md record weekly hours and scaled target dates?`)
- **REL-011** (MUST, G1) — Push notification spike delivered to a real device (`gate-review:G1; review:Are written FCM/APNs spike notes and real-device delivery proof recorded in docs/gates/G1.md?`)
- **REL-013** (MUST, G1) — ADR-018 runtime ownership choice recorded as Accepted (`gate-review:G1; review:Is ADR-018 confirmed or superseded as Accepted with the selected runtime ownership model?`)
- **REL-014** (MUST, G2) — Open Question 1 registration identity resolved (`gate-review:G2; review:Is Open Question 1 resolved in an Accepted ADR linked in docs/gates/G2.md?`)

#### `13_workflow.md` (10 rules)
- **WF-001** (MUST, G0) — Trunk-based development on main with short-lived branches (`review:Does the branch use feat/, fix/, chore/, docs/, or spike/ and target main?`)
- **WF-006** (MUST, G0) — Cite governing rule IDs in commits and pull requests (`review:Do the commit message and PR description cite the relevant governing rule IDs?`)
- **WF-007** (MUST, G0) — Populate the repository pull request template and checklist (`review:Is the PR template populated with every checklist item verified?`)
- **WF-008** (MUST, G0) — One cohesive concern per pull request (`review:Does this pull request modify only one cohesive concern?`)
- **WF-012** (MUST, G0) — Written technical reason for SHOULD deviations (`review:Does every SHOULD/SHOULD NOT deviation state its rule ID and written technical rationale in the PR?`)
- **WF-014** (MUST, G0) — Synchronize documentation and ADRs with code changes (`review:Are API, protocol, runbook, or ADR documents updated to match the change?`)
- **WF-032** (MUST, G0) — AI agents follow AGENTS.md and run governance checks (`review:Did the AI agent cite governing rule IDs and verify governance checks before reporting done?`)
- **WF-034** (MUST NOT, G0) — AI agents never weaken tests, touch secrets, or invent architecture (`review:Are test assertions unweakened, secrets absent, and undocumented design choices proposed as ADRs?`)
- **WF-004** (MUST NOT, G1) — Throwaway spike branches are never merged (`review:Is this spike/ branch kept unmerged with findings captured in written spike notes?`)
- **WF-015** (MUST, G2) — Add redacted observability to new execution paths (`review:Do new execution paths emit structured tracing and metrics while respecting SEC-001 redaction?`)

## Code-level violation scan (heuristics)

> Note: These checks use lexical/structural heuristics rather than full Rust compiler AST resolution.

### (a) ARC-022 — PostgreSQL table ownership (`infrastructure/postgres/*.rs`)
- None.

### (b) ARC-019 — Server module layout (`server/relay-server/src/modules/*/`)
- `server/relay-server/src/modules/messaging:1: missing `service.rs` required by ARC-019`

### (c) CE-003 — `unwrap`/`expect`/`panic!` outside `#[cfg(test)]` in client/shared crates
- None.

### (d) SEC-001 — Tracing/log macro arguments mentioning `token|password|body|secret|key`
- None.

### (e) Protected files (`prj-docs/` and generated bridge) changed vs `origin/main`
- `apps/mobile/lib/bridge/generated/api.dart:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
- `apps/mobile/lib/bridge/generated/api/account.dart:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
- `apps/mobile/lib/bridge/generated/api/engine.dart:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
- `apps/mobile/lib/bridge/generated/frb_generated.dart:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
- `apps/mobile/lib/bridge/generated/frb_generated.io.dart:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
- `crates/relay-bridge/src/frb_generated.rs:1: generated bridge file changed vs `origin/main` — verify codegen-only (ARC-038/WF-026)`
