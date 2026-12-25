# Development Workflow and Conventions

**Scope:** Governs branching, commits, pull requests, definition of done, dependency management, toolchain pinning, code style, documentation, AI agent guardrails, and release versioning across the Relay monorepo. Applies to all contributors and AI agents from `G0` onward.

## 1. Branching and Merge Strategy

### WF-001 — Trunk-based development on main with short-lived branches
- **Level:** MUST
- **Rule:** All repository work MUST use trunk-based development on `main` via short-lived branches prefixed with `feat/`, `fix/`, `chore/`, `docs/`, or `spike/`.
- **Why:** Keeps integration continuous and avoids long-lived merge conflicts across Rust and Flutter code.
- **Source:** GOV
- **Enforced by:** review:Does the branch use feat/, fix/, chore/, docs/, or spike/ and target main?
- **Gate:** G0

### WF-002 — No direct pushes to main
- **Level:** MUST NOT
- **Rule:** Contributors, AI agents, and automation MUST NOT push commits directly to `main`; every change to `main` MUST arrive through a reviewed pull request.
- **Why:** Ensures no unreviewed commit bypasses CI checks or governance verification.
- **Source:** GOV
- **Enforced by:** ci:branch-protection; review:Was this change integrated via an approved pull request rather than a direct push?
- **Gate:** G0

### WF-003 — Squash merge pull requests into main
- **Level:** MUST
- **Rule:** Pull requests targeting `main` MUST be integrated using squash merge so each merged change produces one linear commit on `main`.
- **Why:** Keeps `main` history linear, bisectable, and aligned with Conventional Commit summaries.
- **Source:** GOV
- **Enforced by:** ci:branch-protection; review:Is repository branch protection configured for squash merge on main?
- **Gate:** G0

### WF-004 — Throwaway spike branches are never merged
- **Level:** MUST NOT
- **Rule:** Branches prefixed with `spike/` MUST NOT be merged into `main`; validated findings MUST be extracted into written spike notes and clean implementation PRs on standard branches.
- **Why:** Prevents exploratory shortcuts from entering production crates without tests, error handling, or boundaries.
- **Source:** doc 04 §5; doc 01 §4; GOV
- **Enforced by:** review:Is this spike/ branch kept unmerged with findings captured in written spike notes?
- **Gate:** G1

## 2. Commits and Pull Requests

### WF-005 — Conventional Commits with component scope
- **Level:** MUST
- **Rule:** Commit subjects and squash-merge PR titles MUST follow Conventional Commits (`<type>(<scope>): <summary>` using `feat`, `fix`, `chore`, `docs`, `refactor`, `test`, or `ci`), where `<scope>` names the affected crate, server module, Flutter feature, or governance area.
- **Why:** Enables component-scoped history search, changelog generation, and clear ownership review.
- **Source:** GOV
- **Enforced by:** ci:commit-lint; review:Does the commit/PR title match type(scope): summary with a valid component scope?
- **Gate:** G0

### WF-006 — Cite governing rule IDs in commits and pull requests
- **Level:** MUST
- **Rule:** Commit message bodies and pull request descriptions MUST cite the governing rule IDs (such as `DEC-001`, `SEC-001`, `ARC-001`, or relevant rule prefixes) satisfied or touched by the change.
- **Why:** Creates an explicit audit trail linking every code and config change to governance rules.
- **Source:** GOV
- **Enforced by:** review:Do the commit message and PR description cite the relevant governing rule IDs?
- **Gate:** G0

### WF-007 — Populate the repository pull request template and checklist
- **Level:** MUST
- **Rule:** Every pull request MUST complete `.github/pull_request_template.md`, including its checklist covering rules touched, tests added, docs or ADRs updated, absence of secrets, and zero `prj-docs/` drift.
- **Why:** Standardizes pre-merge verification across human contributors and AI agents.
- **Source:** GOV
- **Enforced by:** review:Is the PR template populated with every checklist item verified?
- **Gate:** G0

### WF-008 — One cohesive concern per pull request
- **Level:** MUST
- **Rule:** Each pull request MUST address a single cohesive concern (one bug fix, one vertical feature slice, one refactor, or one governance/doc update) rather than bundling unrelated changes.
- **Why:** Keeps code review thorough and makes reverts safe and localized.
- **Source:** GOV
- **Enforced by:** review:Does this pull request modify only one cohesive concern?
- **Gate:** G0

### WF-009 — Keep pull request diffs small
- **Level:** SHOULD
- **Rule:** Pull requests SHOULD keep handwritten diffs at or below 400 changed lines (excluding generated bridge bindings, `.sqlx/` query metadata, golden fixtures, and lockfiles); larger PRs require a written split justification in the PR description.
- **Why:** Small diffs improve defect detection during review and reduce merge friction.
- **Source:** GOV
- **Enforced by:** review:Is the handwritten diff at or below ~400 lines or justified in the PR description?
- **Gate:** G0

### WF-010 — Apply required labels for compatibility, migration, and security PRs
- **Level:** MUST
- **Rule:** Pull requests MUST carry the `compat` label when modifying `crates/relay-protocol/` or `docs/protocol/` golden fixtures, `migration` when adding or editing PostgreSQL or SQLite migrations, and `security` when modifying auth, `relay-crypto`, secrets handling, or security configs.
- **Why:** Ensures high-risk compatibility, schema, and security changes receive specialist scrutiny.
- **Source:** doc 04 §4; GOV
- **Enforced by:** ci:pr-label-check; review:Are compat, migration, and security labels applied whenever matching paths change?
- **Gate:** G0

### WF-011 — All CI checks green before merge
- **Level:** MUST
- **Rule:** A pull request MUST NOT be merged until all required CI checks (`rust-ci.yml`, `mobile-ci.yml`, `governance.yml`, and dependency audits) pass with zero unresolved violations of `MUST` or `MUST NOT` rules.
- **Why:** Prevents broken builds, failing tests, or rule regressions from landing on `main`.
- **Source:** doc 01 §3; doc 03 §10; GOV
- **Enforced by:** ci:branch-protection; ci:governance.yml; review:Are all required CI checks green before merging?
- **Gate:** G0

### WF-012 — Written technical reason for SHOULD deviations
- **Level:** MUST
- **Rule:** Any deviation from a `SHOULD` or `SHOULD NOT` governance rule MUST include the rule ID and a written technical justification in the pull request description (see `01_decision_governance.md`, DEC rules).
- **Why:** Preserves accountability when pragmatic trade-offs depart from recommended defaults.
- **Source:** GOV
- **Enforced by:** review:Does every SHOULD/SHOULD NOT deviation state its rule ID and written technical rationale in the PR?
- **Gate:** G0

## 3. Definition of Done per Change

### WF-013 — Automated tests at the appropriate boundary
- **Level:** MUST
- **Rule:** Every behavior change MUST include automated tests at the level matching its boundary (unit, container-backed integration, protocol golden fixture, or Flutter widget test per `10_testing_quality.md`, TST rules) before merge.
- **Why:** Verifies new behavior deterministically and prevents silent regressions across releases.
- **Source:** doc 01 §6; doc 04 §4; GOV
- **Enforced by:** ci:cargo-test; ci:flutter-test; review:Does the change add or update tests at the right level per TST rules?
- **Gate:** G0

### WF-014 — Synchronize documentation and ADRs with code changes
- **Level:** MUST
- **Rule:** Changes that alter public APIs, wire frames, schemas, operational procedures, or architecture MUST update the corresponding documentation (`docs/api/`, `docs/protocol/`, `docs/runbooks/`, or an `Accepted` ADR per `DEC-001`) before merge.
- **Why:** Prevents documentation rot and keeps contracts reliable for client, server, and operator teams.
- **Source:** doc 04 §4; GOV
- **Enforced by:** review:Are API, protocol, runbook, or ADR documents updated to match the change?
- **Gate:** G0

### WF-015 — Add redacted observability to new execution paths
- **Level:** MUST
- **Rule:** New backend endpoints, outbox/sync workers, push paths, and client engine commands MUST emit structured `tracing` diagnostics and metrics, using server-local instrumentation for server metrics per ADR-028 while excluding message bodies, tokens, and keys per `SEC-001`. In client crates the duty to emit applies once `relay-observability` exists (ADR-068).
- **Why:** Makes latency, errors, and queue saturation diagnosable in production without leaking secrets.
- **Source:** doc 03 §9; doc 03 §6; ADR-028; ADR-068; GOV
- **Enforced by:** review:Do new execution paths emit structured tracing and metrics while respecting SEC-001 redaction?
- **Gate:** G2

### WF-016 — Zero new compiler, analyzer, or governance warnings
- **Level:** MUST
- **Rule:** Every merged PR MUST produce zero new Rust compiler or Clippy warnings, zero new Flutter analyzer issues, and zero `check_rules_format.py` or architecture script errors.
- **Why:** Keeps build output clean so real defects are never buried in warning noise.
- **Source:** doc 03 §10; GOV
- **Enforced by:** lint:clippy; lint:flutter-analyze; ci:check_rules_format.py
- **Gate:** G0

## 4. Dependencies and Supply Chain

### WF-017 — Workspace-level Rust dependency declarations
- **Level:** MUST
- **Rule:** Shared Rust dependencies MUST declare their version and default feature set in the root `Cargo.toml` `[workspace.dependencies]` table and be referenced by crates via `workspace = true`. Redis MUST use version requirement `=1.8.5`, `default-features = false`, `features = ["tokio-comp"]`, with only `relay-server` using it and the existing `deny.toml` direct-parent wrapper retained; commit the application lockfile.
- **Why:** Prevents version fragmentation and duplicate compilation across workspace crates.
- **Source:** doc 03 §2; doc 04 §1; ADR-055
- **Enforced by:** ci:cargo-deny; review:Are shared Rust dependencies declared in root Cargo.toml [workspace.dependencies]?
- **Gate:** G0

ADR-055 enables no Redis TLS feature; decide and enable TLS before deployment. The client dependency is selected, not yet added.

### WF-018 — Concrete feature need and vetting for new dependencies
- **Level:** MUST
- **Rule:** Adding a Rust crate or Flutter package MUST serve an active concrete feature and document a PR review of license compatibility, active maintenance, known advisories, and Android/iOS platform support (plus package size for mobile deps; see `08_ui_design_and_decisions.md`, UID rules).
- **Why:** Avoids supply-chain bloat, unmaintained crates, and unexpected mobile cross-compilation failures.
- **Source:** doc 03 §2; doc 03 §6; GOV; ADR-055
- **Enforced by:** ci:cargo-deny; review:Does the PR document feature need, license, maintenance, advisories, and mobile support for each new dependency?
- **Gate:** G0

Before the first Redis PR merges, ADR-055 requires binary size impact, ordered message handling while commands are pending, cancellation/shutdown evidence, passing `cargo deny check` and `cargo audit`, and the full dependency review including Android/iOS support and current advisories. These properties remain unproven; review the resolved dependency graph and licences in that PR. Redis 7.4 uses RSALv2 or SSPLv1, neither open source; retain ADR-055's image-licence constraints in the review.

### WF-019 — Framework-class dependencies require an Accepted ADR
- **Level:** MUST
- **Rule:** Adding or replacing a framework-class dependency (UI state management, routing, async runtime, HTTP/WebSocket framework, SQL/database layer, cryptography, or wire serialization) MUST reference an `Accepted` ADR per `DEC-001` and `01_decision_governance.md` (DEC rules).
- **Why:** Prevents unvetted paradigm shifts or competing frameworks inside the monorepo.
- **Source:** doc 03 §2; doc 01 §3; GOV
- **Enforced by:** ci:cargo-deny; review:Does any new framework-class dependency map to an Accepted ADR?
- **Gate:** G0

### WF-020 — Continuous license, source, and vulnerability audits
- **Level:** MUST
- **Rule:** `cargo deny check` (enforcing `deny.toml` licenses, banned crates, and allowed sources) and `cargo audit` MUST run on PRs touching dependencies and on a scheduled CI workflow (`.github/workflows/audit.yml`), blocking merge or release on unaddressed failures. Redis implementation MUST add ADR-055's crate-scoped `xxhash-rust` exception for `BSL-1.0` without widening the global licence allow list.
- **Why:** Detects newly disclosed vulnerabilities and forbidden licenses before binaries ship.
- **Source:** doc 03 §6; doc 03 §10; doc 04 §1; ADR-055
- **Enforced by:** ci:cargo-deny; ci:cargo-audit; ci:audit.yml
- **Gate:** G0

### WF-021 — Enforce crate dependency matrix and exclusive I/O owners
- **Level:** MUST NOT
- **Rule:** Dependency edits MUST NOT violate the internal crate matrix (`02_architecture.md`, ARC rules) or add `axum`, `sqlx`, `redis`, `reqwest`, `rusqlite`, `tokio-tungstenite`, or `flutter_rust_bridge` outside their sole owning crates.
- **Why:** Preserves hexagonal isolation and prevents server or FFI dependencies from leaking into client or domain crates.
- **Source:** doc 04 §2; doc 04 §3
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

## 5. Toolchain, Lockfiles, and Generated Artifacts

### WF-022 — Pinned Rust toolchain in rust-toolchain.toml
- **Level:** MUST
- **Rule:** The repository root MUST maintain a `rust-toolchain.toml` pinning an explicit Rust toolchain version and required mobile cross-compilation targets, and both local contributors and CI MUST build against that pinned toolchain.
- **Why:** Guarantees reproducible builds and uniform Clippy and `rustfmt` behavior across environments.
- **Source:** doc 03 §6; doc 04 §1; GOV
- **Enforced by:** ci:rust-ci.yml; review:Does rust-toolchain.toml pin an explicit version rather than a floating channel?
- **Gate:** G0

### WF-023 — Commit Cargo.lock and pubspec.lock and build locked
- **Level:** MUST
- **Rule:** Root `Cargo.lock` and `apps/mobile/pubspec.lock` MUST be committed to version control, updated alongside manifest edits, and verified with locked dependency resolution in CI (`--locked`).
- **Why:** Ensures every CI run and release build resolves identical transitive dependency versions.
- **Source:** doc 03 §2; doc 03 §6; doc 04 §1; GOV
- **Enforced by:** ci:rust-ci.yml; ci:mobile-ci.yml
- **Gate:** G0

### WF-024 — Pinned Flutter SDK version in CI
- **Level:** MUST
- **Rule:** `.github/workflows/mobile-ci.yml` MUST pin an explicit Flutter SDK version matching the Dart/Flutter target configured in `apps/mobile/analysis_options.yaml` rather than tracking a floating channel.
- **Why:** Prevents unexpected upstream SDK upgrades from breaking analyzer rules or mobile builds mid-sprint.
- **Source:** doc 04 §1; GOV
- **Enforced by:** ci:mobile-ci.yml; review:Does mobile-ci.yml pin an explicit Flutter SDK version?
- **Gate:** G1

### WF-025 — SQLx offline query metadata committed and checked
- **Level:** MUST
- **Rule:** Any change to PostgreSQL queries in `server/relay-server/` MUST regenerate `server/relay-server/.sqlx/` offline query metadata and pass the CI SQLx offline check (`cargo sqlx prepare --check`).
- **Why:** Keeps compile-time SQL verification green in CI without requiring live database access during build steps.
- **Source:** doc 03 §2; doc 03 §10; doc 04 §1
- **Enforced by:** ci:sqlx-prepare-check; ci:rust-ci.yml
- **Gate:** G2

### WF-026 — Bridge codegen outputs regenerated and drift-checked in CI
- **Level:** MUST
- **Rule:** Changes to `crates/relay-bridge/src/api.rs` MUST regenerate `crates/relay-bridge/src/frb_generated.rs` and `apps/mobile/lib/bridge/generated/` via `flutter_rust_bridge` codegen, never manually, and pass the CI codegen drift check.
- **Why:** Prevents FFI ABI mismatches between Rust and Dart bindings.
- **Source:** doc 03 §10; doc 04 §4
- **Enforced by:** ci:mobile-ci.yml; review:Were generated bridge outputs updated only via codegen with zero hand edits?
- **Gate:** G5

## 6. Code Style and Documentation

### WF-027 — Rust formatting and Clippy warning denial
- **Level:** MUST
- **Rule:** All Rust crates MUST pass `cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings` (enforcing denied `unwrap_used`, `expect_used`, and `panic` in non-test code) before merge.
- **Why:** Enforces uniform formatting and blocks panicking code paths automatically.
- **Source:** doc 03 §10; doc 01 §3; GOV
- **Enforced by:** ci:rust-ci.yml; lint:rustfmt; lint:clippy
- **Gate:** G0

### WF-028 — Dart formatting and Flutter analyzer clean
- **Level:** MUST
- **Rule:** All handwritten Dart files under `apps/mobile/` MUST pass `dart format --output=none --set-exit-if-changed` and `flutter analyze` cleanly (excluding `lib/bridge/generated/**` and `**/*.g.dart`) before merge.
- **Why:** Maintains consistent Dart formatting and enforces the strict analyzer rules in `analysis_options.yaml`.
- **Source:** doc 03 §10; GOV
- **Enforced by:** ci:mobile-ci.yml; lint:flutter-analyze
- **Gate:** G6

### WF-029 — No TODO or FIXME without an issue or ADR reference
- **Level:** MUST NOT
- **Rule:** Handwritten source, configuration, and governance files MUST NOT contain `TODO` or `FIXME` comments without an explicit tracking reference (such as `TODO(#123):` or `TODO(ADR-NNN):`).
- **Why:** Prevents untracked technical debt and unfinished workarounds from accumulating in `main`.
- **Source:** GOV
- **Enforced by:** ci:todo-check; review:Does every TODO or FIXME comment reference a tracked issue or ADR?
- **Gate:** G0

### WF-030 — Document Rust public APIs and concurrency invariants
- **Level:** MUST
- **Rule:** Public Rust crate and module APIs (`lib.rs`, module `mod.rs` facades, and `crates/relay-bridge/src/api.rs`) and all non-obvious concurrency invariants (lock ordering, `CancellationToken` ownership, task shutdown, and channel bounds) MUST carry doc comments explaining their contract.
- **Why:** Makes async ownership and thread-safety assumptions verifiable during code review and maintenance.
- **Source:** doc 04 §4
- **Enforced by:** lint:missing-docs; review:Are Rust public APIs and lock/cancellation/task-ownership invariants documented?
- **Gate:** G0

### WF-031 — Maintain ADRs in docs/adr and runbooks in docs/runbooks
- **Level:** MUST
- **Rule:** Accepted architectural decisions MUST be stored as individual files in `docs/adr/`, operational procedures (key rotation, backup restore drills, deployment/rollback, incident triage) MUST be maintained in `docs/runbooks/`, and `prj-docs/` MUST remain unmodified as the initial specification.
- **Why:** Keeps living architectural and operational records cleanly separated from the read-only project baseline.
- **Source:** doc 04 §1; doc 04 §4; doc 03 §6
- **Enforced by:** ci:prj-docs-readonly; review:Are decisions in docs/adr/, operational guides in docs/runbooks/, and prj-docs/ untouched?
- **Gate:** G0

## 7. AI Agent Guardrails

### WF-032 — AI agents follow AGENTS.md and run governance checks
- **Level:** MUST
- **Rule:** AI coding agents MUST read `docs/governance/00_README.md` and relevant rule files before editing, follow `AGENTS.md`, cite governing rule IDs in commits and PRs, and run all governance checks in `docs/governance/enforcement/README.md` before reporting work ready.
- **Why:** Prevents automated changes from violating repo boundaries or reporting unverified deliverables.
- **Source:** GOV
- **Enforced by:** review:Did the AI agent cite governing rule IDs and verify governance checks before reporting done?
- **Gate:** G0

### WF-033 — AI agents never accept ADRs, grant waivers, or edit protected files
- **Level:** MUST NOT
- **Rule:** AI agents MUST NOT set any ADR status to `Accepted`, add or alter entries in `docs/governance/waivers.md`, modify `prj-docs/`, or manually edit generated bridge files (`apps/mobile/lib/bridge/generated/`, `crates/relay-bridge/src/frb_generated.rs`).
- **Why:** Preserves human owner authority over binding decisions and protects generated and baseline artifacts.
- **Source:** GOV
- **Enforced by:** ci:prj-docs-readonly; review:Were ADR acceptance, waivers.md, prj-docs/, and generated bridge outputs untouched by AI edits?
- **Gate:** G0

### WF-034 — AI agents never weaken tests, touch secrets, or invent architecture
- **Level:** MUST NOT
- **Rule:** AI agents MUST NOT skip, weaken, or delete assertions to make tests pass, MUST NOT read, log, or embed secrets/tokens/keys/message bodies (`SEC-001`), and MUST draft a `Proposed` ADR (`DEC-001`) instead of inventing technology, endpoints, or defaults omitted by `prj-docs/` and `docs/adr/`.
- **Why:** Keeps test suites honest, credentials safe, and undocumented choices subject to owner approval.
- **Source:** doc 01 §3; doc 03 §6; GOV
- **Enforced by:** review:Are test assertions unweakened, secrets absent, and undocumented design choices proposed as ADRs?
- **Gate:** G0

## 8. Versioning and Releases

### WF-035 — SemVer for mobile app and server releases
- **Level:** MUST
- **Rule:** Mobile app releases (`apps/mobile/pubspec.yaml`) and server releases (`server/relay-server/Cargo.toml`) MUST use Semantic Versioning (`MAJOR.MINOR.PATCH`).
- **Why:** Provides unambiguous release compatibility signals and rollback targets across server deployments and app stores.
- **Source:** GOV
- **Enforced by:** review:Do mobile and server release manifests and tags follow SemVer?
- **Gate:** G7

### WF-036 — Wire protocol version evolves independently of app and server SemVer
- **Level:** MUST
- **Rule:** The wire protocol `version` integer MUST evolve independently of mobile and server SemVer releases per `05_protocol.md` (PRO rules), bumping only on breaking wire changes while maintaining `docs/protocol/` golden fixtures for all supported versions.
- **Why:** Allows rolling server deploys and independent client/server release cadences without forcing protocol bumps on additive changes.
- **Source:** doc 03 §3; doc 04 §3
- **Enforced by:** test:protocol-golden-fixtures; review:Does protocol version bump only on breaking wire changes independently of app/server SemVer?
- **Gate:** G2

## New decisions introduced by this file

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
