# Relay governance rulebook

## Purpose

This rulebook turns the Relay project plan, architecture decisions, technology stack and repository structure into testable requirements for contributors and reviewers. It covers decisions, architecture, SOLID, backend, protocol, client engine, UI structure and design, security, testing, operations, release gates and workflow; each rule names its source and enforcement evidence. The source overviews remain in [doc 01](../../prj-docs/01_project_plan.md), [doc 02](../../prj-docs/02_architecture_and_decisions.md), [doc 03](../../prj-docs/03_technology_stack.md) and [doc 04](../../prj-docs/04_repository_structure.md); this index defines no rule IDs.

## Status

**Proposed.** The rulebook takes effect when the project owner accepts it at gate G0 (see 12_release_gates.md, REL rules). Until then, edits are authoring, not rule changes, and DEC rules on changing MUST rules do not apply to them.

## How to read a rule

Each rule file has an H1 title, a short **Scope** paragraph, H2 section groups and H3 rule blocks, followed by `## New decisions introduced by this file`.
The following is an example of the ARC rules in [02_architecture.md](02_architecture.md), not a rule defined by this index:

```markdown
### ARC-001 — Domain crate has no I/O dependencies
- **Level:** MUST NOT
- **Rule:** `relay-domain` MUST NOT depend on tokio, axum, sqlx, redis, rusqlite, reqwest, flutter_rust_bridge, or tauri.
- **Why:** Keeps domain rules testable without I/O and reusable by every client.
- **Source:** doc 04 §2; ADR-004
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0
```

IDs use `<PREFIX>-<NNN>`, with three digits starting at 001, sequential and unique within the file; an em dash separates the ID and title.
The **Rule** is one or two concrete, checkable sentences using its uppercase level keyword. **Why** explains the constraint.
**Source** cites `doc 0N §x`, `ADR-0NN`, or `GOV` for a new governance decision; sources cannot be empty.
Every `GOV` rule appears in the final new-decisions section with a one-line reason; files without such decisions end that section with `- None.`.
**Enforced by** uses one or more `ci:`, `lint:`, `test:`, `review:`, `gate-review:` or `runtime:` entries separated by semicolons; review entries name a question the reviewer answers.
**Gate** is exactly G0–G8: the first gate at which the rule must hold, and it continues to hold thereafter.
Rule files contain 20–60 rules and at most 450 lines; this index and the waiver register contain no rule blocks.
Cross-references use a file name and prefix; specific IDs from another file are limited to the shared anchors ARC-001, SEC-001, REL-001 and DEC-001.

## Levels

| Level | Effect |
|---|---|
| MUST | Required; noncompliance blocks merge or release. |
| MUST NOT | Prohibited; noncompliance blocks merge or release. |
| SHOULD | A deviation requires a written reason in the PR. |
| SHOULD NOT | A deviation requires a written reason in the PR. |

## Gates

The gate schedule maps to [doc 01 §4](../../prj-docs/01_project_plan.md#4-roadmap); the named gates and open-question blockers are governance decisions.

| Gate | When | Meaning |
|---|---|---|
| G0 | end of Week 0 | ADR-013..021 accepted, workspace skeleton, CI green incl. governance checks |
| G1 | end of Week 3 | bridge/push/build spikes done, notes written, ADR-018 confirmed |
| G2 | end of Week 5 | backend foundation (HTTP/WS, schema, auth, WS auth, connection lifecycle) |
| G3 | end of Week 7 | reliability core (idempotency, sequencing, event log, outbox, receipts, reconnect) |
| G4 | end of Week 8 | server hardening + first 1,000-connection baseline |
| G5 | end of Week 11 | shared Rust client engine |
| G6 | end of Week 14 | mobile MVP on two physical devices |
| G7 | end of Week 16 | **pre-deployment / tester release**: restore drill, soak, failure injection, security review, repeatable deploy |
| G8 | before any public (non-tester) release | ADR-013 E2EE re-evaluated, open questions 1–3 resolved, store privacy disclosures |

The owner resolves the questions in [doc 01 §11](../../prj-docs/01_project_plan.md#11-open-questions-owner-decisions-needed); these blockers do not choose answers:

| Open question | Blocks |
|---|---|
| Q5 — weekly hours available | G0 |
| Q1 — registration identity | G2 |
| Q4 — hosting environment and budget | G4 |
| Q2 — deleted-user message history | G7, with ADR-019 accepted |
| Q3 — privacy-first positioning | G8 |

## Precedence and change process

Accepted ADRs in `docs/adr/` take precedence over governance rules, which take precedence over docs 01–04 overview text.
A rule contradicting an Accepted ADR is a bug in the rule. The overviews remain unchanged; accepted decisions are recorded in `docs/adr/` ([doc 04 §4, item 12](../../prj-docs/04_repository_structure.md#4-structure-rules)).
Changing or removing a MUST/MUST NOT rule requires a new or superseding ADR. SHOULD/SHOULD NOT rules change by PR with a written reason.
AI agents may draft ADRs and rules; only the project owner sets an ADR to Accepted. Proposed ADRs cannot be built on ([doc 01 §3, principle 7](../../prj-docs/01_project_plan.md#3-delivery-principles)).
New ADR numbering continues from ADR-022; use the [ADR template](../adr/ADR-000-template.md). See [01_decision_governance.md](01_decision_governance.md), DEC rules, for the decision process.

## Waivers

Record waivers in [waivers.md](waivers.md) using `Rule ID | Reason | Owner | Granted | Expires at gate | Status`.
Waivers are never allowed for SEC MUST rules or for data-loss rules covering idempotency, outbox, the send transaction or pending-send preservation.
An expired waiver blocks the next gate. AI agents must never add waivers.

## File index

Paths below are relative to `docs/governance/` unless otherwise indicated. Rule counts reflect the integrated rulebook.

| File | Prefix | What it governs |
|---|---|---|
| [00_README.md](00_README.md) | none | Rule format, levels, gates, precedence, waivers and navigation. |
| [waivers.md](waivers.md) | none | Waiver register and expiry evidence. |
| [01_decision_governance.md](01_decision_governance.md) | DEC | 33 rules. ADR lifecycle, acceptance and decision changes. |
| [02_architecture.md](02_architecture.md) | ARC | 42 rules. Dependency direction, crate boundaries and modular monolith structure. |
| [03_solid.md](03_solid.md) | SOL | 33 rules. Checkable SOLID design constraints. |
| [04_backend.md](04_backend.md) | BE | 49 rules. Backend modules, persistence and server behavior. |
| [05_protocol.md](05_protocol.md) | PRO | 40 rules. Wire contracts, compatibility and protocol behavior. |
| [06_client_engine.md](06_client_engine.md) | CE | 48 rules. Rust client storage, sync, networking and lifecycle. |
| [07_ui_structure.md](07_ui_structure.md) | UIA | 43 rules. Flutter layers, imports, state management and routing. |
| [08_ui_design_and_decisions.md](08_ui_design_and_decisions.md) | UID | 44 rules. Design system, interaction states and accessibility. |
| [09_security_privacy.md](09_security_privacy.md) | SEC | 48 rules. Authentication, authorization, secrets and privacy. |
| [10_testing_quality.md](10_testing_quality.md) | TST | 44 rules. Test evidence and quality requirements. |
| [11_operations.md](11_operations.md) | OPS | 41 rules. Observability, backup, recovery and operational readiness. |
| [12_release_gates.md](12_release_gates.md) | REL | 48 rules. Gate evidence and deployment/release approval. |
| [13_workflow.md](13_workflow.md) | WF | 36 rules. Contributor workflow and change review. |
| [docs/adr/ADR-000-template.md](../adr/ADR-000-template.md) | none | Template for recording an architecture decision. |
| [docs/adr/ADR-021-flutter-state-and-routing.md](../adr/ADR-021-flutter-state-and-routing.md) | none | Accepted Flutter state and routing decision. |
| [check_rules_format.py](enforcement/scripts/check_rules_format.py), [test_check_rules_format.py](enforcement/scripts/test_check_rules_format.py) | none | Rule format checker and its self-tests. |
| [check_architecture.py](enforcement/scripts/check_architecture.py), [test_check_architecture.py](enforcement/scripts/test_check_architecture.py) | none | Rust dependency boundary checker and its self-tests. |
| [check_dart_architecture.py](enforcement/scripts/check_dart_architecture.py), [test_check_dart_architecture.py](enforcement/scripts/test_check_dart_architecture.py) | none | Dart import boundary checker and its self-tests. |
| [enforcement/.github/pull_request_template.md](enforcement/.github/pull_request_template.md) | none | Review questions and change evidence. |
| [enforcement/.github/workflows/governance.yml](enforcement/.github/workflows/governance.yml) | none | Governance CI workflow. |
| [enforcement/README.md](enforcement/README.md) | none | Enforcement installation and usage. |
| [enforcement/apps/mobile/analysis_options.yaml](enforcement/apps/mobile/analysis_options.yaml) | none | Flutter/Dart analyzer and lint configuration. |
| [enforcement/deny.toml](enforcement/deny.toml) | none | Rust dependency policy configuration. |
| [AGENTS.md](../../AGENTS.md), [CLAUDE.md](../../CLAUDE.md) (repo root) | none | Agent instructions for applying the rulebook. |

## Enforcement map

See [enforcement/README.md](enforcement/README.md) for installation and usage of the mirrored configurations. This map identifies mechanical checks; each rule's **Enforced by** field names its required evidence.

| CI check or review asset | Rules/evidence covered |
|---|---|
| [check_rules_format.py](enforcement/scripts/check_rules_format.py) | Rule IDs, fields, sources, GOV decision listings and waiver references. |
| [check_architecture.py](enforcement/scripts/check_architecture.py) | ARC rules for Rust crate dependency boundaries and exclusive dependency owners. |
| [check_dart_architecture.py](enforcement/scripts/check_dart_architecture.py) | UIA rules for Dart layer and feature import boundaries. |
| [deny.toml](enforcement/deny.toml) via cargo-deny | Rust dependency bans and dependency policy for ARC/SEC/DEC rules. |
| [analysis_options.yaml](enforcement/apps/mobile/analysis_options.yaml) via Flutter analyze | Flutter/Dart lint rules referenced by UIA/UID/WF rules. |
| [PR template](enforcement/.github/pull_request_template.md) | Named review questions, ADR links, deviations, waivers and test evidence; reviewers assess these. |
| [governance.yml](enforcement/.github/workflows/governance.yml) | CI wiring for the governance checks. |

CI checks mechanical constraints; tests, named review questions, gate reviews and runtime mechanisms supply the other evidence required by individual rules.

## For AI agents

Read this index and the rule files relevant to the change before editing. Cite the applicable rule IDs in PRs and provide the required checks and evidence.
Agents may draft ADRs, but must never accept ADRs or add waivers; those decisions remain with the project owner.
