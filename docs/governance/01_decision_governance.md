# Decision Governance

**Scope:** Governs how architectural and scope decisions are proposed, accepted, recorded, revisited, superseded, and cut across the Relay monorepo (`docs/adr/`, `docs/governance/`, and `prj-docs/`). Applies to all contributors and AI agents from `G0` onward.

## 1. ADR Lifecycle

### DEC-001 — Accepted ADR required before implementation
- **Level:** MUST
- **Rule:** Every architecture-significant change MUST have an `Accepted` ADR in `docs/adr/` before implementation code or dependencies build on it.
- **Why:** Prevents unvetted structural assumptions from hardening into code before trade-offs are evaluated.
- **Source:** doc 01 §3; doc 04 §4
- **Enforced by:** review:Does every architecture-significant change in this PR map to an Accepted ADR in docs/adr/?; gate-review:G0
- **Gate:** G0

### DEC-002 — Valid ADR lifecycle states and transitions
- **Level:** MUST
- **Rule:** Every ADR MUST declare a `Status` of `Proposed`, `Accepted`, `Superseded`, or `Deprecated`, transitioning only from `Proposed` to `Accepted` and from `Accepted` to `Superseded` or `Deprecated`.
- **Why:** Ensures every decision's authority and replacement history is unambiguous.
- **Source:** GOV
- **Enforced by:** review:Is the ADR status one of Proposed, Accepted, Superseded, or Deprecated with a valid transition?; gate-review:G0
- **Gate:** G0

### DEC-003 — Owner-only ADR acceptance
- **Level:** MUST
- **Rule:** AI agents and non-owner contributors MUST submit new ADRs with `Status: Proposed`, and only the project owner MAY set an ADR's status to `Accepted`.
- **Why:** Preserves human ownership over architectural commitments and irreversible trade-offs.
- **Source:** GOV
- **Enforced by:** review:Did the project owner explicitly approve changing this ADR status to Accepted?; gate-review:G0
- **Gate:** G0

### DEC-004 — No implementation on Proposed ADRs
- **Level:** MUST NOT
- **Rule:** Production code, schemas, and dependencies MUST NOT build on an ADR whose status is `Proposed` or on undecided "if included" options in `prj-docs/`.
- **Why:** Prevents speculative or unapproved designs from entering the codebase.
- **Source:** doc 01 §3
- **Enforced by:** review:Does any code or schema in this PR depend on a Proposed ADR or unapproved option?; gate-review:G0
- **Gate:** G0

## 2. Triggers Requiring an ADR

### DEC-005 — New crate or application requires an ADR
- **Level:** MUST
- **Rule:** Creating a new Rust crate under `crates/` or `server/`, or a new application under `apps/`, MUST have an `Accepted` ADR justifying the second consumer or dependency boundary before scaffolding it.
- **Why:** Avoids premature crate proliferation and keeps dependency boundaries intentional.
- **Source:** doc 02 §4; doc 04 §4; ADR-002
- **Enforced by:** review:Does any newly added crate or app have an Accepted ADR?; gate-review:G0
- **Gate:** G0

### DEC-006 — New external service or infrastructure requires an ADR
- **Level:** MUST
- **Rule:** Introducing any external service, message broker, database, or infrastructure component beyond PostgreSQL, Redis, APNs, and FCM MUST have an `Accepted` ADR before adding client dependencies or deployment config.
- **Why:** Keeps MVP operations simple and prevents unvetted infrastructure sprawl.
- **Source:** doc 01 §3; doc 02 §4; ADR-009
- **Enforced by:** review:Does any new external service or broker have an Accepted ADR?; gate-review:G0
- **Gate:** G0

### DEC-007 — New framework-class dependency requires an ADR
- **Level:** MUST
- **Rule:** Adding or replacing a framework-class dependency for UI state management, routing, database access, cryptography, or wire serialization in `Cargo.toml` or `pubspec.yaml` MUST have an `Accepted` ADR before merging.
- **Why:** Prevents silent stack drift and overlapping framework paradigms.
- **Source:** doc 02 §4; doc 03 §2; ADR-012; ADR-021
- **Enforced by:** ci:cargo-deny; review:Does any new state, routing, DB, crypto, or serialization dependency have an Accepted ADR?; gate-review:G0
- **Gate:** G0

### DEC-008 — Breaking protocol or schema ownership change requires an ADR
- **Level:** MUST
- **Rule:** Any change that increments protocol `version`, breaks wire frame compatibility, or transfers PostgreSQL or SQLite table ownership between modules or crates MUST have an `Accepted` ADR before implementation.
- **Why:** Protects rolling-deploy compatibility and strict modular monolith data ownership.
- **Source:** doc 03 §3; doc 04 §4; ADR-004
- **Enforced by:** review:Does any protocol version bump or table ownership transfer have an Accepted ADR?; gate-review:G0
- **Gate:** G0

### DEC-009 — Deviating from project docs or changing MUST rules requires an ADR
- **Level:** MUST
- **Rule:** Modifying or removing any `MUST` or `MUST NOT` rule in `docs/governance/`, or deviating from settled architecture, limits, or boundaries in `prj-docs/`, MUST have a new or superseding `Accepted` ADR.
- **Why:** Ensures core invariants cannot be weakened by ad-hoc PR edits.
- **Source:** GOV
- **Enforced by:** review:Does any MUST/MUST NOT rule change or prj-docs deviation reference an Accepted ADR?; gate-review:G0
- **Gate:** G0

## 3. ADR Format, Location, and Decision Log

### DEC-010 — ADR file path, naming, and sequential numbering
- **Level:** MUST
- **Rule:** Every new ADR MUST be created at `docs/adr/ADR-NNN-kebab-title.md` with sequential three-digit numbering continuing at `ADR-022` and zero gaps or reused numbers.
- **Why:** Keeps `docs/adr/` a complete, chronologically ordered decision log.
- **Source:** doc 04 §1; doc 04 §4; GOV
- **Enforced by:** review:Does the new ADR use docs/adr/ADR-NNN-kebab-title.md with the next sequential ID from ADR-022?; gate-review:G0
- **Gate:** G0

### DEC-011 — ADR template, single decision, and required sections
- **Level:** MUST
- **Rule:** Every new ADR MUST use `docs/adr/ADR-000-template.md`, cover exactly one decision, and include non-empty `Status`, `Date`, `Context`, `Decision`, `Consequences`, `Alternatives`, and `Revisit when` sections.
- **Why:** Guarantees every decision records alternatives considered and explicit revisit triggers.
- **Source:** doc 04 §4; GOV
- **Enforced by:** review:Does the ADR follow ADR-000-template.md, decide one topic, and populate all seven required sections?; gate-review:G0
- **Gate:** G0

### DEC-012 — Accepted ADRs are immutable decision records
- **Level:** MUST NOT
- **Rule:** An `Accepted` ADR's `Decision` text MUST NOT be edited after acceptance; reversing or modifying an accepted decision MUST be recorded in a new ADR that marks the prior ADR `Superseded` with a link to its replacement.
- **Why:** Preserves an auditable history of why the system was built the way it was.
- **Source:** doc 04 §4; GOV
- **Enforced by:** review:Were existing Accepted ADR Decision sections left untouched and changes made via a superseding ADR?; gate-review:G0
- **Gate:** G0

## 4. Precedence, Rule Changes, Waivers, and Revisit Triggers

### DEC-013 — Governance documentation precedence order
- **Level:** MUST
- **Rule:** Conflicts between project documents MUST resolve in strict order: `Accepted` ADRs in `docs/adr/` override `docs/governance/` rules, which override overview prose in `prj-docs/`, and any rule contradicting an `Accepted` ADR MUST be corrected before the next gate review.
- **Why:** Eliminates ambiguity when overview plans lag behind accepted architectural decisions.
- **Source:** GOV
- **Enforced by:** review:Does this rule or change align with Accepted ADRs first, then governance rules, then prj-docs?; gate-review:G0
- **Gate:** G0

### DEC-014 — Changing or deviating from SHOULD rules
- **Level:** MUST
- **Rule:** Modifying, removing, or deviating from a `SHOULD` or `SHOULD NOT` rule MUST include a written technical reason in the pull request description; changes to `MUST` or `MUST NOT` rules follow `DEC-009`.
- **Why:** Allows pragmatic engineering trade-offs on recommendations while leaving an audit trail.
- **Source:** GOV
- **Enforced by:** review:Does any SHOULD/SHOULD NOT rule change or deviation have a written reason in the PR description?; gate-review:G0
- **Gate:** G0

### DEC-015 — Waiver eligibility and expiration enforcement
- **Level:** MUST NOT
- **Rule:** Waivers in `docs/governance/waivers.md` MUST NOT be granted for any `MUST` or `MUST NOT` security rule (`09_security_privacy.md`, SEC rules) or any data-loss rule (idempotency, transactional outbox, send transaction, or pending-send preservation), and any expired waiver MUST block the next gate.
- **Why:** Protects non-negotiable security and message-durability guarantees from temporary exceptions.
- **Source:** GOV
- **Enforced by:** review:Are waivers.md entries non-security, non-data-loss, and unexpired for the current gate?; gate-review:G0
- **Gate:** G0

### DEC-016 — ADR revisit triggers reviewed at every gate
- **Level:** MUST
- **Rule:** Every gate review (`G0` through `G8`) MUST inspect the `Revisit when` section of all `Accepted` ADRs and either confirm no trigger occurred or require a `Proposed` ADR before clearing the gate.
- **Why:** Prevents temporary assumptions (such as single-instance Redis or E2EE deferral) from outliving their validity conditions.
- **Source:** doc 02 §4; GOV
- **Enforced by:** gate-review:G0; gate-review:G1; gate-review:G2; gate-review:G3; gate-review:G4; gate-review:G5; gate-review:G6; gate-review:G7; gate-review:G8
- **Gate:** G0

## 5. Week 0 Baseline and Week 3 Spikes

### DEC-017 — Baseline ADRs accepted for Gate G0 exit
- **Level:** MUST
- **Rule:** `ADR-013` through `ADR-022` (with `ADR-022` superseding `ADR-019`'s deleted-message and account-deletion rows and resolving `Q2`) MUST be present in `docs/adr/` with status `Accepted` by the project owner before Gate `G0` closes, carrying `ADR-013` (`Q3`) re-evaluation and `ADR-022` GDPR/erasure review into `G8`.
- **Why:** Locks the foundational protocol, sync, runtime, retention, parked-deletion, backup, and UI decisions before coding begins.
- **Source:** doc 01 §4; doc 02 §4; ADR-013; ADR-018; ADR-019; ADR-020; ADR-021; ADR-022
- **Enforced by:** review:Are ADR-013 through ADR-022 present and Accepted in docs/adr/?; gate-review:G0
- **Gate:** G0

### DEC-018 — Time-boxed Week 3 spikes produce written notes
- **Level:** MUST
- **Rule:** Before Gate `G1` passes, the bridge, push (APNs and FCM to a real device), and CI Android/iOS cross-compile (including SQLCipher) spikes MUST run in throwaway branches and commit written spike notes before `relay-core` or `relay-bridge` production code starts.
- **Why:** Retires the highest FFI, lifecycle, push, and cross-compilation risks early in the schedule.
- **Source:** doc 01 §4; doc 04 §5
- **Enforced by:** review:Are written notes committed for bridge, push, and Android/iOS SQLCipher build spikes?; gate-review:G1
- **Gate:** G1

### DEC-019 — Confirm or revise ADR-018 from bridge spike
- **Level:** MUST
- **Rule:** The Week 3 bridge spike MUST select the Tokio runtime ownership model (`flutter_rust_bridge`-owned vs. explicit `EngineRuntime`-owned), and `ADR-018` MUST be confirmed or superseded as `Accepted` before Gate `G1` passes.
- **Why:** Establishes a single tested runtime ownership contract before client engine development begins.
- **Source:** doc 01 §4; ADR-018
- **Enforced by:** review:Is ADR-018 confirmed or superseded with the chosen Tokio runtime ownership model?; gate-review:G1
- **Gate:** G1

### DEC-020 — Failed spike halts progression until re-planned
- **Level:** MUST
- **Rule:** If any Week 3 spike fails its exit criteria (idempotent hot-restart init, pause/resume, panic-free FFI, real-device push, or SQLCipher cross-compile), affected implementation work MUST halt and an updated plan or ADR MUST be accepted before passing `G1`.
- **Why:** Prevents building client and UI layers on broken platform or FFI assumptions.
- **Source:** doc 01 §4
- **Enforced by:** review:Did all three Week 3 spikes pass, or was a re-plan ADR accepted?; gate-review:G1
- **Gate:** G1

## 6. Open Questions Register

### DEC-021 — Resolve Open Question 5 (weekly hours) by Gate G0
- **Level:** MUST
- **Rule:** The project owner MUST record actual weekly engineering hours (doc 01 §11, Question 5) and scale the 16-week calendar proportionally before Gate `G0` closes.
- **Why:** Aligns gate target dates with realistic engineering capacity from day one.
- **Source:** doc 01 §4; doc 01 §11; GOV
- **Enforced by:** review:Are actual weekly hours and scaled milestone dates recorded by the owner?; gate-review:G0
- **Gate:** G0

### DEC-022 — Verify the resolved registration identity under ADR-050/051 by Gate G2
- **Level:** MUST
- **Rule:** Open Question 1 (registration identity) is resolved by ADR-023/031 as partially superseded by ADR-050/051; before Gate `G2` closes, backend authentication implementation MUST enforce their registration, verification and reset requirements: handles exclusive only among verified/nondeleted users and claimed at verification, verified/nondeleted-only login with uniform `401 invalid_credentials` for pending/absent handles (no `email_not_verified` outcome), and verification requiring `{email, code, new_password, handle?}` with atomic password replacement, handle claim, verification, proof consumption, invalidation of every other unused verification or reset code and device/session revocation. The retained six-digit code budgets (30-minute verification, 15-minute reset, five wrong attempts and resend limits), independent `G4` email/IP rate-limit tracking, `G7` production SMTP provider selection and `G8` email PII GDPR review MUST remain tracked.
- **Why:** Records the resolved identity decision while requiring the superseding handle-claim and mailbox-holder password rules at G2 and retaining independent G4 rate-limit tracking.
- **Source:** doc 01 §11; ADR-023; ADR-031; ADR-050; ADR-051; GOV
- **Enforced by:** review:Is Open Question 1 resolved by ADR-023/031 as partially superseded by ADR-050/051 and does Gate G2 auth implementation enforce those requirements, including atomic invalidation of every other unused verification or reset code?; gate-review:G2
- **Gate:** G2

### DEC-023 — Resolve Open Question 4 (hosting and budget) by Gate G4
- **Level:** MUST
- **Rule:** The project owner MUST define the target hosting environment and budget (doc 01 §11, Question 4) before running the 1,000-connection baseline and closing Gate `G4`.
- **Why:** Ensures the documented load baseline reflects the actual deployment target.
- **Source:** doc 01 §4; doc 01 §11; GOV
- **Enforced by:** review:Are the target hosting environment and budget documented before the G4 baseline?; gate-review:G4
- **Gate:** G4

### DEC-024 — Open Question 2 resolved by ADR-022; verify retention and parked deletion by Gate G7
- **Level:** MUST
- **Rule:** Open Question 2 (deleted-user history) is resolved by `Accepted` `ADR-022` (parked deletion: credentials, sessions, devices, and push tokens removed, `users` row kept as a tombstone displaying `"Deleted user"`, sent messages parked); before Gate `G7` closes, the project owner MUST verify that `ADR-019` retained schedules (`user_events`, published outbox rows, sessions, backups) and `ADR-022` parked-deletion behavior match implementation, carrying `ADR-022` GDPR/erasure review into `G8`.
- **Why:** Records Open Question 2 as resolved at `G0` while ensuring retention jobs and parked-deletion behavior match the accepted ADRs before tester release.
- **Source:** doc 01 §11; ADR-019; ADR-022; GOV
- **Enforced by:** review:Is Open Question 2 resolved by Accepted ADR-022 and do G7 checks verify ADR-019 retained schedules and ADR-022 parked deletion?; gate-review:G7
- **Gate:** G7

### DEC-025 — Re-evaluate ADR-013 and Open Question 3 (E2EE posture) by Gate G8
- **Level:** MUST
- **Rule:** The project owner MUST confirm `ADR-013` and resolve Open Question 3 (whether privacy-first positioning requires pulling E2EE into scope before general availability) before any public non-tester release at Gate `G8`.
- **Why:** Prevents shipping a non-E2EE public release if product positioning requires end-to-end encryption.
- **Source:** doc 01 §11; ADR-013; GOV
- **Enforced by:** review:Has the owner confirmed or updated ADR-013 for Open Question 3 prior to public launch?; gate-review:G8
- **Gate:** G8

## 7. Scope Control

### DEC-026 — Phase 2 items require MVP stability, data, and ADR
- **Level:** MUST NOT
- **Rule:** Phase 2 features in `doc 01 §2` (typing indicators, attachments, E2EE, desktop evaluation) MUST NOT start before MVP completion (`G7`), measured MVP usage and performance baseline data, and an `Accepted` ADR, and MUST proceed in `doc 01 §2` order unless superseded.
- **Why:** Protects MVP delivery focus and forces empirical justification before expanding scope.
- **Source:** doc 01 §2; doc 01 §10; ADR-013
- **Enforced by:** review:Has G7 passed with measured baseline data and an Accepted ADR before Phase 2 work begins?; gate-review:G0
- **Gate:** G0

### DEC-027 — Explicitly deferred items require MVP data and ADR
- **Level:** MUST NOT
- **Rule:** Explicitly deferred items in `doc 01 §2` (voice/video calling, public communities, bots, advanced moderation, E2EE groups, multi-region active-active, microservices split) MUST NOT be started without recorded MVP usage and performance data and a new `Accepted` ADR.
- **Why:** Prevents premature complexity from derailing the core 1:1 messaging platform.
- **Source:** doc 01 §2; doc 01 §3; ADR-004
- **Enforced by:** review:Does any work touching explicitly deferred capabilities have MVP usage/perf data and an Accepted ADR?; gate-review:G0
- **Gate:** G0

### DEC-028 — Single mobile UI framework in MVP
- **Level:** MUST NOT
- **Rule:** Tauri 2, GPUI, and Slint MUST NOT be integrated alongside Flutter in the MVP release; any future desktop or alternative UI adoption MUST wait for a dedicated evaluation and `Accepted` ADR after MVP stability.
- **Why:** Avoids splitting engineering effort across multiple UI stacks during the initial release.
- **Source:** doc 01 §2; doc 02 §5; ADR-001; ADR-021
- **Enforced by:** review:Is Flutter the sole UI framework used in MVP deliverables?; gate-review:G0
- **Gate:** G0

### DEC-029 — No speculative crates or unapproved abstractions
- **Level:** MUST NOT
- **Rule:** Undecided "if included" options in `prj-docs/` MUST NOT be implemented as code, configuration, or empty placeholder crates and modules before an `Accepted` ADR commits to them.
- **Why:** Keeps the repository small and avoids dead abstractions for unchosen options.
- **Source:** doc 01 §3; doc 04 §4; doc 04 §5
- **Enforced by:** review:Does every new crate, module, or config correspond to an active MVP decision?; gate-review:G0
- **Gate:** G0

### DEC-030 — Learning exercises must not compromise correctness
- **Level:** MUST NOT
- **Rule:** Exploratory Rust or infrastructure learning experiments MUST NOT alter production code paths in ways that weaken durability, ordering, security, or boundary rules.
- **Why:** Honors the project's learning goals without silently degrading reliability.
- **Source:** doc 01 §1; doc 01 §4
- **Enforced by:** review:Do all production code changes preserve durability, ordering, security, and boundary rules?; gate-review:G0
- **Gate:** G0

## 8. Cut Lists

### DEC-031 — Phase slip cuts follow documented priority order
- **Level:** MUST
- **Rule:** When a roadmap phase slips, scope MUST be cut strictly in the `doc 01 §4` order (Weeks 1–2: advanced trait/generic exercises; Weeks 4–5: presence; Weeks 9–11: read receipts while retaining delivered; Weeks 12–14: profile and settings polish).
- **Why:** Ensures schedule compression removes low-risk polish before core messaging capabilities.
- **Source:** doc 01 §4
- **Enforced by:** review:Were phase scope reductions taken in the exact doc 01 §4 cut-first order?; gate-review:G1
- **Gate:** G1

### DEC-032 — Correctness, durability, and security items are never cut
- **Level:** MUST NOT
- **Rule:** Schedule slips or phase cuts MUST NOT remove or defer idempotency, transactional outbox, per-conversation sequence allocation, cursor sync, authentication/authorization, rate limits, TLS/SQLCipher, or backup and restore verification.
- **Why:** Guarantees that a smaller MVP remains safe, durable, and recoverable under failure.
- **Source:** doc 01 §1; doc 01 §4; doc 01 §8; GOV
- **Enforced by:** review:Were all correctness, durability, security, and backup/restore requirements kept intact during any scope cut?; gate-review:G0
- **Gate:** G0

### DEC-033 — Scope cuts recorded in the decision log
- **Level:** MUST
- **Rule:** Every phase scope cut or deferral MUST be recorded as a dated entry in `docs/adr/` (or a superseding ADR when altering an accepted commitment) stating the cut item, owner approval, and target return gate before closing the affected gate.
- **Why:** Prevents silent scope drops from being forgotten across phases.
- **Source:** doc 01 §4; GOV
- **Enforced by:** review:Is every deferred or cut phase item recorded in docs/adr/ with owner approval and return gate?; gate-review:G1
- **Gate:** G1

## New decisions introduced by this file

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
- **DEC-022:** Records Open Question 1 as resolved by `ADR-023/031`, partially superseded by `ADR-050/051` and binds Gate `G2` auth implementation verification (with `G7` SMTP provider selection and `G8` GDPR review).
- **DEC-023:** Binds Open Question 4 (hosting and budget) specifically as a Gate `G4` blocker.
- **DEC-024:** Records Open Question 2 as resolved at `G0` by `ADR-022` (parked deletion) and binds Gate `G7` verification of `ADR-019` retained schedules and `ADR-022` behavior (with `G8` GDPR/erasure review).
- **DEC-025:** Binds `ADR-013` confirmation and Open Question 3 E2EE re-evaluation specifically as a Gate `G8` blocker.
- **DEC-032:** Explicitly prohibits phase cut lists from dropping correctness, durability, security, or backup/restore invariants.
- **DEC-033:** Requires recording every phase scope cut in the `docs/adr/` decision log with owner approval and return gate.
