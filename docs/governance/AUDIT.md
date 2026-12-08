# Rulebook consistency audit

## Rule counts

| File | MUST | MUST NOT | SHOULD | SHOULD NOT | Total |
|---|---:|---:|---:|---:|---:|
| [01_decision_governance.md](01_decision_governance.md) | 24 | 9 | 0 | 0 | 33 |
| [02_architecture.md](02_architecture.md) | 34 | 9 | 0 | 0 | 43 |
| [03_solid.md](03_solid.md) | 19 | 11 | 3 | 0 | 33 |
| [04_backend.md](04_backend.md) | 43 | 6 | 0 | 0 | 49 |
| [05_protocol.md](05_protocol.md) | 36 | 4 | 0 | 0 | 40 |
| [06_client_engine.md](06_client_engine.md) | 42 | 6 | 0 | 0 | 48 |
| [07_ui_structure.md](07_ui_structure.md) | 25 | 18 | 0 | 0 | 43 |
| [08_ui_design_and_decisions.md](08_ui_design_and_decisions.md) | 35 | 7 | 2 | 0 | 44 |
| [09_security_privacy.md](09_security_privacy.md) | 38 | 10 | 1 | 0 | 49 |
| [10_testing_quality.md](10_testing_quality.md) | 34 | 5 | 4 | 1 | 44 |
| [11_operations.md](11_operations.md) | 41 | 0 | 0 | 0 | 41 |
| [12_release_gates.md](12_release_gates.md) | 47 | 1 | 0 | 0 | 48 |
| [13_workflow.md](13_workflow.md) | 29 | 6 | 1 | 0 | 36 |

## GOV decisions

Aggregated from each rule file’s final decision list for owner review.

### 01_decision_governance.md

- **DEC-002:** Fixes the four allowed ADR lifecycle statuses (`Proposed`, `Accepted`, `Superseded`, `Deprecated`) and valid transitions.
- **DEC-003:** Restricts ADR `Accepted` transitions to the project owner while limiting AI agents and contributors to `Proposed` drafts.
- **DEC-009:** Requires a new or superseding `Accepted` ADR to change or remove any `MUST`/`MUST NOT` rule or deviate from `prj-docs/`.
- **DEC-010:** Standardizes ADR filenames as `docs/adr/ADR-NNN-kebab-title.md` with sequential numbering continuing from `ADR-022`.
- **DEC-011:** Mandates `docs/adr/ADR-000-template.md`, one decision per ADR, and the seven required ADR sections.
- **DEC-012:** Makes `Accepted` ADR `Decision` text immutable, requiring superseding ADRs for changes.
- **DEC-013:** Establishes the precedence order: `Accepted` ADRs > `docs/governance/` rules > `prj-docs/` overview prose.
- **DEC-014:** Allows `SHOULD`/`SHOULD NOT` rule changes or deviations with a written technical reason in the PR description.
- **DEC-015:** Prohibits waivers for security `MUST`/`MUST NOT` rules and data-loss rules, and blocks gates on expired waivers.
- **DEC-016:** Requires reviewing every `Accepted` ADR's `Revisit when` trigger at every gate (`G0`–`G8`).
- **DEC-021:** Binds Open Question 5 (weekly hours) specifically as a Gate `G0` blocker.
- **DEC-022:** Binds Open Question 1 (registration identity) specifically as a Gate `G2` blocker.
- **DEC-023:** Binds Open Question 4 (hosting and budget) specifically as a Gate `G4` blocker.
- **DEC-024:** Records Open Question 2 as resolved at `G0` by `ADR-022` (parked deletion) and binds Gate `G7` verification of `ADR-019` retained schedules and `ADR-022` behavior (with `G8` GDPR/erasure review).
- **DEC-025:** Binds `ADR-013` confirmation and Open Question 3 E2EE re-evaluation specifically as a Gate `G8` blocker.
- **DEC-032:** Explicitly prohibits phase cut lists from dropping correctness, durability, security, or backup/restore invariants.
- **DEC-033:** Requires recording every phase scope cut in the `docs/adr/` decision log with owner approval and return gate.

### 02_architecture.md

- ARC-002: Domain remains platform-neutral.
- ARC-003: Keeps dependencies within the settled crate boundary.
- ARC-004: Keeps dependencies within the settled crate boundary.
- ARC-005: Keeps dependencies within the settled crate boundary.
- ARC-006: Keeps dependencies within the settled crate boundary.
- ARC-007: Keeps dependencies within the settled crate boundary.
- ARC-008: Keeps dependencies within the settled crate boundary.
- ARC-009: Keeps dependencies within the settled crate boundary.
- ARC-010: Keeps dependencies within the settled crate boundary.
- ARC-011: Keeps dependencies within the settled crate boundary.
- ARC-013: Keeps server technology at its boundary.
- ARC-014: Keeps client technology in its owning adapter.
- ARC-015: Tests cannot disguise an internal cycle.
- ARC-016: Avoids unnecessary crates and records architectural changes.
- ARC-019: Makes module responsibilities visible.
- ARC-020: Prevents coupling to module internals.
- ARC-021: Keeps transport and adapters outside module use cases.
- ARC-022: Gives every table a single owner.
- ARC-023: Limits the cross-module exception.
- ARC-024: Preserves ownership and the atomic send transaction.
- ARC-025: Keeps wiring explicit and testable.
- ARC-028: Keeps the state machine deterministic and adapters replaceable.
- ARC-029: Avoids duplicated authoritative UI state across the bridge.
- ARC-031: Keeps shared behavior in the Rust engine.
- ARC-032: Keeps UI, bridge and platform responsibilities distinct.
- ARC-036: Allows recovery when ephemeral Redis state is unavailable.
- ARC-039: Reduces accidental coupling.
- ARC-040: Makes boundaries discoverable.
- ARC-041: Makes types and files easier to locate.

### 03_solid.md

- SOL-001 — One reason to change per module or crate makes ownership reviewable.
- SOL-002 — One use case per service method preserves atomic send orchestration.
- SOL-003 — Restricting handlers to transport work centralizes business authorization.
- SOL-004 — Rendering-only widgets keep side effects in application actions.
- SOL-005 — Notifier and repository roles assign UI state and mapping explicitly.
- SOL-006 — The 400-line handwritten-file guideline flags mixed responsibilities.
- SOL-007 — The 60-line function guideline prompts use-case review.
- SOL-008 — Trait-based WakeBus substitution leaves calling use cases unchanged.
- SOL-009 — PushSender separates provider implementations from server callers.
- SOL-010 — A RetentionJob trait list separates jobs from their scheduler.
- SOL-012 — Growing public enums use non_exhaustive for downstream compatibility.
- SOL-013 — Dart adapter substitution changes wiring rather than feature callers.
- SOL-014 — Every Rust port implementation proves the same documented contract.
- SOL-015 — Fakes pass shared contracts so tests preserve adapter guarantees.
- SOL-016 — Implementations cannot impose stronger caller preconditions.
- SOL-017 — Implementations cannot weaken documented guarantees or errors.
- SOL-018 — Shared Dart contracts make repository and platform overrides substitutable.
- SOL-019 — Reader and writer roles constrain repository capabilities.
- SOL-020 — The five-method trait guideline keeps roles narrow.
- SOL-022 — Feature repositories expose only their callers' operations.
- SOL-023 — Application services depend on ports rather than concrete adapters.
- SOL-024 — Server bootstrap.rs is the sole service-wiring root.
- SOL-025 — EngineRuntime::start is the sole engine-wiring root.
- SOL-026 — main.dart ProviderScope overrides select Flutter implementations.
- SOL-027 — Injected Clock and IdGenerator ports make time and identity deterministic.
- SOL-028 — Explicit ownership replaces mutable globals and singleton services, except metrics.
- SOL-029 — Riverpod is Dart's DI mechanism; service locators are excluded.
- SOL-030 — Rejecting god services protects module and feature ownership.
- SOL-032 — Struct-mirroring traits need multiple implementations or a test-double need.
- SOL-033 — Role names replace the I-prefixed interface convention.

### 04_backend.md

- **BE-030:** Selects `spawn_blocking` for hashing and large serialization from ADR-003's allowed offloading options, following the final reviewer decision.
- **BE-031:** Requires `JoinSet` ownership and `CancellationToken` cancellation for every server task so shutdown observes completion and failure.
- **BE-032:** Extends bounded connection queues to every server channel so saturation cannot exhaust memory or silently lose durable work.
- **BE-034:** Ties graceful drain to tracked-task completion so connection closure cannot leave detached work.
- **BE-035:** Requires compile-time checked SQLx queries, making the offline-metadata CI requirement apply to every PostgreSQL query.
- **BE-037:** Prohibits all OFFSET history pagination, making the documented cursor approach mandatory even for small pages.
- **BE-039:** Applies the shared contract's table ownership, transaction-handle ports and receipts exception through the ARC rules without restating its ownership matrix.
- **BE-041:** Requires forward-only immutable applied migrations to keep upgrade history reproducible.
- **BE-042:** Requires N-1 compatibility and two-release expand/contract so rolling deployment remains safe.
- **BE-044:** Fixes `thiserror`/`anyhow` boundaries so module errors remain typed.
- **BE-045:** Denies the three panic-related Clippy lints in non-test code so errors remain recoverable.
- **BE-047:** Rejects missing or invalid required secrets without defaults so startup cannot hide unsafe configuration.

### 05_protocol.md

- **PRO-001:** Requires `crates/relay-protocol/` to be the single Rust source of truth for envelope types, frame/event/error/close enums, and limit constants.
- **PRO-002:** Prohibits server and client crates from duplicating or redefining wire types, codes, or protocol limits locally.
- **PRO-005:** Requires the `compat` PR label and explicit compatibility notes on any change to golden fixtures in `docs/protocol/`.
- **PRO-014:** Prohibits `#[serde(deny_unknown_fields)]` on `relay-protocol` wire types so unknown fields are ignored for forward compatibility.

### 06_client_engine.md

- **CE-003:** Requires `#![forbid(unsafe_code)]` in `relay-core`, `relay-sync`, `relay-storage`, and `relay-network`, denies clippy `unwrap_used`/`expect_used`/`panic` in non-test client code, and requires `thiserror` instead of `anyhow` in libraries so panics cannot cross FFI.
- **CE-013:** Sets a concrete default 5-second bounded timeout for `EngineRuntime::shutdown()` when awaiting `JoinSet` task teardown before aborting stragglers.
- **CE-015:** Requires `relay-bridge` to expose a single flat bridge-safe error enum with stable error codes and sanitized messages across FFI.
- **CE-016:** Sets the concrete bound for `relay-bridge` notification streams at capacity <= 64 (or `watch`-based dirty coalescing) to prevent unbounded UI queues.
- **CE-028:** Formalizes `relay-sync` as a strict sans-I/O state machine driven exclusively through persistence and transport traits implemented by `relay-core`.
- **CE-037:** Fixes the exact set of non-retryable error codes (`forbidden`, `idempotency_conflict`, `invalid_frame`) that transition `pending_sends` to terminal `failed`, keeping all other errors queued for retry.

### 07_ui_structure.md

- UIA-001: Keeps bootstrap separate from application UI.
- UIA-002: Keeps features discoverable and independently structured.
- UIA-003: Screens consume application state rather than repositories.
- UIA-004: Generated bindings stay behind repositories.
- UIA-005: Platform adapters are injected below presentation.
- UIA-006: State remains independent of widgets.
- UIA-007: Repositories remain independent of widgets.
- UIA-008: Dependencies point away from presentation.
- UIA-009: Repositories do not depend on screens.
- UIA-010: Avoids cross-feature coupling.
- UIA-011: Shared code cannot depend on a feature.
- UIA-012: Shared code cannot depend on app composition.
- UIA-013: Platform adapters remain reusable.
- UIA-014: Platform adapters do not depend on composition.
- UIA-015: Concentrates bridge access at the boundary.
- UIA-017: One engine owns domain behavior.
- UIA-018: Presentation consumes feature models rather than bridge types.
- UIA-019: State transitions remain observable and predictable.
- UIA-020: Keeps state and repository construction in their owning layers.
- UIA-021: State transitions can be tested without widget dependencies.
- UIA-022: Subscriptions track state during rendering.
- UIA-023: Limits unnecessary list rebuilds.
- UIA-024: Avoids retaining screen state without justification.
- UIA-025: Keeps composition and test substitution explicit.
- UIA-026: Dependencies remain explicit and replaceable.
- UIA-027: SQLite remains the source of UI state.
- UIA-028: Prevents competing UI state copies.
- UIA-029: History ordering uses the conversation sequence.
- UIA-030: Centralizes route composition.
- UIA-031: Keeps navigation and deep links consistent.
- UIA-032: Makes screen ownership explicit.
- UIA-033: Keeps navigation aligned with authentication state.
- UIA-034: Gives push navigation a stable route.
- UIA-035: Keeps navigation within the router contract.
- UIA-036: Platform behavior can be substituted at the boundary.
- UIA-037: One observer controls engine lifecycle transitions.
- UIA-038: State transitions are tested independently of FFI.
- UIA-039: Covers the screen states users encounter.
- UIA-040: Detects unintended shared visual changes.
- UIA-041: Exercises complete flows at the app boundary.
- UIA-042: Makes tests easy to locate beside their ownership boundary.
- UIA-043: Checks provider conventions during analysis.

### 08_ui_design_and_decisions.md

- `UID-001`: Adopts Material 3 (`useMaterial3: true`) as the unified Flutter theme baseline.
- `UID-002`: Standardizes design token modules (`color`, `spacing`, `typography`, `radius`) under `core/ui/tokens/`.
- `UID-003`: Requires both light and dark themes to ship at G6 rather than deferring dark mode.
- `UID-004`: Locks UI spacing to the 4/8/12/16/24/32 dp scale.
- `UID-005`: Requires shared design-system widgets in `core/ui/components/` to use the `Relay*` naming prefix.
- `UID-006`: Bans raw colors, `TextStyle(`, and numeric `EdgeInsets` literals outside `core/ui/`.
- `UID-007`: Sets WCAG 2.2 AA contrast minimums (4.5:1 text, 3:1 large text/UI) as the release baseline.
- `UID-008`: Sets 48×48 dp as the minimum touch target for interactive controls.
- `UID-009`: Requires localized `Semantics` labels on icon-only buttons and message status icons.
- `UID-010`: Requires explicit logical focus and screen-reader traversal ordering where layout differs from tree order.
- `UID-011`: Requires all screens and components to survive 200% text scaling without overflow or clipping.
- `UID-012`: Requires animations to honor `MediaQuery.disableAnimations` and `accessibleNavigation`.
- `UID-013`: Prohibits conveying connection, message, or validation status by color alone.
- `UID-014`: Mandates ARB files under `core/l10n/` via `gen-l10n` with zero user-visible string literals in widgets.
- `UID-015`: Standardizes display of server timestamps in the device's local locale and time zone via `intl`.
- `UID-016`: Requires ICU pluralization in ARB files for all count-based copy.
- `UID-017`: Requires every async screen to implement `loading`, `empty`, `error` (retry only if retryable), and `data` states.
- `UID-018`: Sets the > 2 s threshold before showing the `"Connecting…"` banner.
- `UID-019`: Defines the exact icons for `pending`, `sent`, `delivered`, and `read` message states.
- `UID-020`: Restricts the `failed` message UI state (with Retry/Delete) to non-retryable send errors.
- `UID-021`: Defines the `"This device was signed out"` local sign-out UX for close code `4002`.
- `UID-022`: Defines the blocking `"Update required"` screen UX for close code `4003`.
- `UID-023`: Defines silent reconnect UX for transient close codes `4001`, `4008`, `4009`, and `4010`.
- `UID-024`: Requires push notification taps to trigger sync and navigate directly to the target conversation.
- `UID-025`: Requires an explicit confirmation step before revoking a device in `features/devices/`.
- `UID-026`: Requires explicit confirmation and parked-deletion/restore policy disclosure in deletion flows.
- `UID-027`: Mandates `ListView.builder` (`reverse: true`) for chat message timelines.
- `UID-028`: Recommends `const` constructors across widget trees for rebuild efficiency.
- `UID-029`: Prohibits I/O, bridge calls, secure-storage access, and heavy work inside `Widget.build()`.
- `UID-030`: Mandates `ref.watch(provider.select(...))` for narrow rebuilds on lists and high-frequency state.
- `UID-031`: Establishes a 60 fps frame target (p95 ≤ 16.6 ms) on documented test devices at G6.
- `UID-034`: Assigns widget-local ephemeral state strictly to `StatefulWidget`.
- `UID-035`: Assigns cross-widget screen state to `.autoDispose` providers and bans global mutable UI state.
- `UID-036`: Codifies widget reuse and the ≥ 2-feature promotion threshold into `core/ui/components/Relay*`.
- `UID-037`: Requires PR justification (license, maintenance, Android/iOS support, size) for any pub dependency beyond the baseline list.
- `UID-038`: Bans duplicate state-management or routing packages and all Dart HTTP/WebSocket clients.
- `UID-039`: Defines the mandatory 6-part completeness checklist for every new screen.
- `UID-040`: Requires design deviations to update `core/ui/` and golden tests rather than using local feature overrides.
- `UID-041`: Requires all user-facing errors to map from bridge error codes through `core/errors/` with no raw engine strings shown.

### 09_security_privacy.md

- SEC-001: Sensitive data must not escape through telemetry.
- SEC-024: Avoids deployment lockout from unsafe certificate rotation.
- SEC-027: Protects persistent session credentials.
- SEC-028: Avoids persisting short-lived credentials.
- SEC-038: Resolves Open Question 2 via ADR-022 (parked messages attributed to "Deleted user") with G8 GDPR/erasure review.
- SEC-042: Makes builds reproducible.
- SEC-044: Identifies outdated or vulnerable Dart dependencies.
- SEC-045: Raises the cost of inspecting release binaries while retaining debug symbols.
- SEC-046: Avoids leaking personal data through device logs.
- SEC-047: Makes the required security review auditable.
- SEC-048: Security requirements cannot be waived.

### 10_testing_quality.md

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

### 11_operations.md

- OPS-015: Dependency-free liveness avoids unnecessary restarts.
- OPS-016: PostgreSQL-only readiness preserves service during Redis degradation.
- OPS-018: Readiness changes before connections close during draining.
- OPS-023: Migration ordering prepares the schema for new code.
- OPS-024: Environment configuration makes deployments configurable and startup validation explicit.
- OPS-025: Validated targets prevent ambiguous deployments.
- OPS-034: Required runbook sections make recovery actionable.
- OPS-035: Required runbook sections make backlog response actionable.
- OPS-036: Required runbook sections make outage response actionable.
- OPS-037: Required runbook sections make storm response actionable.
- OPS-038: Required runbook sections make key rotation actionable.

### 12_release_gates.md

- **REL-001:** Establishes Gate `G7` as the hard pre-deployment gate requiring verified evidence (or active permitted waivers) for every `MUST`/`MUST NOT` rule with `Gate` <= `G7`.
- **REL-002:** Standardizes `docs/gates/Gx.md` as the version-controlled gate evidence report path for `G0` through `G8`.
- **REL-003:** Restricts final gate clearance sign-off for `G0` through `G8` exclusively to the project owner.
- **REL-004:** Codifies that any failed check, missing artifact, or unresolved ADR revisit trigger blocks gate sign-off and progression.
- **REL-005:** Prohibits using doc 01 §4 phase cut lists to defer or waive any `MUST` or `MUST NOT` governance rule.
- **REL-008:** Requires `check_rules_format.py` and `check_architecture.py` governance checks to pass in CI alongside Rust checks for Gate `G0`.
- **REL-009:** Binds resolution of Open Question 5 (weekly engineering hours and scaled dates) to Gate `G0` exit.
- **REL-014:** Binds resolution of Open Question 1 (registration identity) in an `Accepted` ADR to Gate `G2` exit.
- **REL-022:** Binds resolution of Open Question 4 (target hosting environment and budget) to Gate `G4` exit.
- **REL-039:** Requires formal sign-off against the `09_security_privacy.md` (`SEC` rules) checklist before Gate `G7` passes.
- **REL-042:** Requires zero expired or prohibited waivers in `docs/governance/waivers.md` before Gate `G7` passes.
- **REL-043:** Requires measuring and documenting the `doc 01 §7` SLO baseline as a `MUST` deliverable at Gate `G7` while treating target thresholds as hypotheses.
- **REL-045:** Binds re-evaluation of `ADR-013` and Open Question 3 (privacy-first E2EE decision) to Gate `G8` before public release.
- **REL-046:** Requires reviewed Apple App Store and Google Play privacy disclosures before Gate `G8` passes.
- **REL-048:** Requires written legal and GDPR/erasure confirmation of `ADR-019` retained schedules and `ADR-022` parked deletion before Gate `G8` passes.

### 13_workflow.md

- **WF-001:** Standardizes trunk-based development on `main` with `feat/`, `fix/`, `chore/`, `docs/`, and `spike/` branches.
- **WF-002:** Prohibits direct pushes to `main`, requiring reviewed PRs for all changes.
- **WF-003:** Mandates squash merge into `main` for linear commit history.
- **WF-004:** Prohibits merging `spike/` branches, requiring written notes and clean re-implementation PRs.
- **WF-005:** Mandates Conventional Commits (`type(scope): summary`) scoped to the affected crate, module, feature, or governance area.
- **WF-006:** Requires citing governing rule IDs in commit bodies and PR descriptions.
- **WF-007:** Mandates completing `.github/pull_request_template.md` and its verification checklist on every PR.
- **WF-008:** Enforces one cohesive concern per PR.
- **WF-009:** Sets `<= 400` handwritten changed lines as the `SHOULD` PR size threshold.
- **WF-010:** Requires `compat`, `migration`, and `security` PR labels for protocol, schema, and auth/crypto/secrets changes.
- **WF-011:** Blocks PR merges until all required CI checks are green with zero `MUST`/`MUST NOT` violations.
- **WF-012:** Requires explicit rule IDs and written technical rationale in the PR for any `SHOULD`/`SHOULD NOT` deviation.
- **WF-013:** Requires boundary-matched automated tests on every behavior change as part of Definition of Done.
- **WF-014:** Requires same-PR documentation or ADR updates for API, protocol, schema, runbook, or architecture changes.
- **WF-015:** Requires redacted structured `tracing` diagnostics and metrics on new execution paths.
- **WF-016:** Requires zero new compiler, Clippy, Flutter analyzer, or governance check warnings on merge.
- **WF-018:** Requires documenting concrete feature need, license, maintenance, advisories, mobile support, and Flutter package size for new dependencies.
- **WF-019:** Requires an `Accepted` ADR for adding or replacing any framework-class dependency.
- **WF-022:** Requires pinning an explicit Rust toolchain version and mobile targets in `rust-toolchain.toml`.
- **WF-023:** Requires committing both `Cargo.lock` and `apps/mobile/pubspec.lock` and verifying locked builds in CI.
- **WF-024:** Requires pinning an explicit Flutter SDK version in `.github/workflows/mobile-ci.yml`.
- **WF-027:** Mandates `cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings` on all Rust crates.
- **WF-028:** Mandates `dart format --output=none --set-exit-if-changed` and clean `flutter analyze` on handwritten Dart code.
- **WF-029:** Prohibits `TODO` or `FIXME` comments without an explicit issue or ADR reference.
- **WF-032:** Codifies AI agent compliance with `AGENTS.md`, rule citations, and governance check execution before reporting done.
- **WF-033:** Prohibits AI agents from accepting ADRs, modifying `waivers.md`, editing `prj-docs/`, or manually editing generated bridge files.
- **WF-034:** Prohibits AI agents from weakening tests, accessing/logging secrets, or inventing undocumented architecture instead of drafting a `Proposed` ADR.
- **WF-035:** Establishes Semantic Versioning (`MAJOR.MINOR.PATCH`) for mobile app and server releases.

## Open judgment items

Resolved by the captain (2026-12-07):
- DEC-009 does not apply while the rulebook is Proposed (see 00_README.md "Status"); audit edits are authoring.
- PRO-018 vs CE-037: bounded `internal` retries are per connection; the message stays in `pending_sends` and is resent after the next sync, never marked failed (ADR-010). PRO-018 updated.
- SEC-023 vs CE-048: TLS is required in every deployed environment; local development and test harnesses are exempt. SEC-023 updated.
- ARC-015 vs the Rust checker: check_architecture.py checks internal dev-dependencies (test_internal_dev_dependency_still_checked); no conflict remains.

Resolved by the owner (2026-12-07):
- OPS retention schedule and DEC-024 (Open Question 2): resolved by the project owner via `Accepted` `ADR-022` (parked deletion — sent messages remain parked behind `"Message deleted"` with `"Deleted user"` attribution and are never auto-purged; credentials, sessions, devices, and push tokens removed; GDPR/erasure review required before `G8`).

Owner decision still required:
- None (audit judgment items resolved; Q1, Q4, and Q3 remain scheduled for G2, G4, and G8 respectively).

## Performance target scan

No other MUST rule requires meeting a doc 01 §7 latency or throughput number. REL-043 requires recording measured results against hypotheses; TST-029 through TST-031 are SHOULD. UID-032 requires measurement and recording of mobile resource metrics.

## Change log

- 2026-12-08 (`ADR-025`): Added `ARC-043` (`relay-cli` boundary, `MUST`, `G2`) and `relay-cli` matrix row; updated `ARC-013`, `ARC-014`, `ARC-017`, `CE-002`, `deny.toml` (both copies), `check_architecture.py` (+ self-tests), and `02_architecture.md` rule count (`34` `MUST`, `9` `MUST NOT`, `43` total).

- 2026-12-08 (`ADR-026`, task A3): Recorded owner-approved Android SQLCipher crypto provider (Apple: `bundled-sqlcipher`/CommonCrypto; Android: `bundled-sqlcipher-vendored-openssl`, OpenSSL compiled from source and statically linked, SQLCipher-only in `relay-storage`; network TLS remains rustls-only per SEC-023/CE-048). Updated `deny.toml` + `docs/governance/enforcement/deny.toml` (openssl/openssl-sys wrappers limited to `openssl-sys`/`libsqlite3-sys` with ADR-026 reason), `SEC-026`, `CE-019`, and `ARC-014` to cite ADR-026. No code/spike changes; `sqlcipher-src` license allow-list remains a G5 item.
