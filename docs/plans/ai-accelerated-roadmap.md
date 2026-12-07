# AI-accelerated roadmap proposal

This is a planning proposal, not gate approval or an architectural decision. It retains every G0–G8 criterion and all [REL-001–048](../governance/12_release_gates.md); the rule text remains authoritative for details and evidence. Estimates are elapsed working days from the start of each phase, including the stated buffer, assuming several independent agent lanes, timely owner access and reviews, working CI, and available devices and credentials. They are forecasts, not commitments; integrate and review shared interfaces before dependent work. The first complete backend vertical slice precedes broad UI work; spike risks early and measure before optimizing ([project plan](../../prj-docs/01_project_plan.md#3-delivery-principles), lines 58–69 and 165–189).

At every gate, agents assemble `docs/gates/Gx.md` with evidence for each item and check all accepted ADR revisit triggers; the owner signs and dates it. Failed or missing evidence blocks promotion, and cuts cannot remove MUST requirements (REL-002–005, [release gates](../governance/12_release_gates.md#gate-review-procedure), lines 29–55; DEC-016, [decision governance](../governance/01_decision_governance.md)). For G7, account for every applicable MUST/MUST NOT and only permitted, unexpired owner-granted waivers (REL-001, -042). Agents cannot accept ADRs or grant waivers.

## G0 — foundation

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G0 | ADR files, workspace skeleton and integration CI including fmt, clippy, tests, deny, audit and governance (REL-006–009). | Separate `docs/adr/`, domain/workspace, protocol, server and CI lanes; integrate in dependency order. | Confirm decisions and sign off; record the capacity/schedule evidence required by the applicable rulebook. | 3, including 1 buffer |

G0 is the starting dependency for this proposal, not an assertion that it has passed. The owner chose AI-accelerated delivery without fixed weekly hours (program brief, §3), while the current REL-009 and DEC-021 still require actual hours and scaled dates. Reconcile these through the authorized governance process before G0 sign-off; this estimate does not waive either rule. Likewise the owner chose parked deletion and ADR-022 supersedes ADR-019; current REL-006, -041 and -048 still describe ADR-019/purge requirements. Apply the accepted decision and reconcile the affected rules before relying on gate evidence; no agent changes an ADR status or waives a rule.

## G1 — risk spikes

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G1 | Throwaway bridge, push and SQLCipher cross-build spikes with written evidence; confirm runtime ownership (REL-010–013). | Independent spike branches for bridge/lifecycle, push/test server and Android/iOS CI build; extract notes into `docs/spikes/`, never merge spike branches. | Supply physical Android and iOS device or simulator, test FCM/APNs credentials and accounts; run/assist device checks; confirm or supersede ADR-018 and sign off. | 5, including 1 buffer |

Depends on G0. Bridge must cover async calls, bounded streams, hot-restart idempotence, pause/resume and no FFI panic; push registers both token types and delivers to a real device; CI builds SQLCipher for both platforms ([REL-010–013](../governance/12_release_gates.md#gate-g1), lines 97–123). Failed spikes require re-planning; finish and document them before production `relay-core` or `relay-bridge` (DEC-018–020).

## G2 — backend foundation

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G2 | Identity decision; schema/migrations, authentication and rotation, HTTP/WS lifecycle, two-client exchange and SQLx offline CI (REL-014–017). | Server persistence/migrations, auth/session, transport/WS and integration/CI in disjoint modules; agree interfaces first and serialize shared migration edits. | Decide registration identity in an accepted ADR before dependent auth/schema work; review evidence and sign off. | 7, including 1 buffer |

Depends on G0; G1 may run alongside independent backend preparation, but gate promotion follows the sequence. Real PostgreSQL must test token-family reuse and fresh/N-1 migration paths; clients exercise bearer upgrade and in-band refresh ([REL-014–017](../governance/12_release_gates.md#gate-g2), lines 131–157).

## G3 — reliability vertical slice

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G3 | Complete transactional send, idempotency, sequence, events/outbox, cursor sync, receipts and reconnect (REL-018–021). | One owner of the send transaction/schema; separate outbox publisher, gateway/sync, and integration/failure-test lanes using agreed contracts. | Review durable-send and recovery evidence; sign off. | 8, including 2 buffer |

Depends on G2. Prove duplicate/conflict behavior, 100 gapless concurrent sends, crash and Redis-down repair, ordered catch-up/reset and delivery/read cursors before broad UI ([REL-018–021](../governance/12_release_gates.md#gate-g3), lines 165–191; [vertical slice](../../prj-docs/01_project_plan.md#5-first-vertical-slice), lines 165–189).

## G4 — server hardening and baseline

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G4 | Limits, live revocation, health/metrics and redacted logs; 1,000-connection measured baseline (REL-022–026). | Disjoint server security/revocation and observability modules; separate load-test/evidence lane after instrumentation. | Choose and document target hosting and budget before baseline; arrange environment, review measurements and sign off. | 5, including 1 buffer |

Depends on G3 and the hosting decision. Capture latency percentiles, resource and queue measures, host specs, topology and workload; optimize only after measurement ([REL-022–026](../governance/12_release_gates.md#gate-g4), lines 199–233).

## G5 — shared client engine

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G5 | Golden protocol and codegen drift, offline queue/sync harness and lossless SQLCipher migrations (REL-027–029). | Separate `relay-storage` migrations, `relay-sync` reconciliation, `relay-core` orchestration and bridge/codegen CI lanes after contracts are agreed. | Review migration, convergence and bridge evidence; sign off. | 7, including 1 buffer |

Depends on G1 spike/ADR completion and the G3 reliability contract; gate promotion follows G4. Verify pending sends survive every historical migration and duplicate/reorder/gap/reset cases converge ([REL-027–029](../governance/12_release_gates.md#gate-g5), lines 241–259).

## G6 — mobile MVP

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G6 | Mobile UI, push/lifecycle, accessible widget coverage and full two-device flow including revocation/deletion (REL-030–032). | Separate Flutter auth/device, conversations/chat, push/lifecycle and mobile CI/widget-test files; agree shared state/bridge contracts first. | Provide two physical Android/iOS devices and test accounts; perform or witness full offline, push, revocation and deletion checks; sign off. | 7, including 1 buffer |

Depends on G5 and the owner’s deletion decision, reconciled through governance; use actual devices for gate evidence, including both message and account lifecycle ([REL-030–032](../governance/12_release_gates.md#gate-g6), lines 267–285).

## G7 — tester release readiness

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G7 | Soak, all 13 failure modes, redacted crash reports, dashboards/alerts, deploy/rollback, restore, security, five runbooks, retention/deletion, waivers, SLOs and complete MVP evidence (REL-001, -033–044). | Independent test/failure mapping, operations/deploy and security/evidence lanes; coordinate shared environment and schedule restore/soak so they do not invalidate each other. | Provision target environment and access; participate in restore/rollback and security review, resolve product/legal deletion questions, review evidence and sign off before tester deployment. | 8, including 2 buffer |

Depends on G6. Record zero acknowledged-message loss, measured restore RPO/RTO, target-environment SLOs and end-to-end MVP results; all applicable MUSTs and waiver restrictions remain binding ([REL-033–044](../governance/12_release_gates.md#gate-g7), lines 295–385).

## G8 — public release

| Gate | Work items | Lane split | Owner actions | Est. days |
|---|---|---|---|---|
| G8 | Revisit E2EE and privacy positioning, store disclosures, production push verification and legal retention review (REL-045–048). | Separate privacy/disclosure evidence, release-build push verification and ADR/legal preparation; do not implement undecided E2EE. | Decide Q3 and accept any ADR, manage store accounts and production credentials, obtain legal confirmation and approve disclosures; sign off before public release. | 5, including 1 buffer; external legal/store delays excluded |

Depends on G7 and required decisions/legal review. Production credentials stay outside source control and binaries; verify content-free delivery on release builds ([REL-045–048](../governance/12_release_gates.md#gate-g8), lines 393–419). Legal review must address the accepted parked-deletion policy and any reconciled governance requirements.

## Calendar, learning and scope

Sequential gate estimates total **55 working days**, including **11 buffer days**; G1/G2 preparation may overlap, but no overlap is assumed in that total. External account approval, legal review, failed spikes and owner availability can extend it; reforecast at each gate. Original planning assumes 15–20 focused hours/week and roughly 20% buffer ([project plan](../../prj-docs/01_project_plan.md#4-roadmap), lines 73–76); these agent-assisted estimates are a proposal and do not resolve the present G0 rule conflict.

The owner can choose to (1) skip the standalone Rust foundations block, (2) keep it in parallel with spikes/backend, or (3) shorten it to ownership, async cancellation and a small echo exercise. These are choices, not a decision; preserve correctness and the learning objective ([project plan](../../prj-docs/01_project_plan.md#1-vision), lines 16–20, 84–92; DEC-030). Any scope cut follows DEC-031–033 and REL-005, including owner approval and a return gate where required; no mandatory security, durability, ordering or recovery item is cut. Phase 2 waits for the required MVP evidence and accepted decisions (DEC-026–027).

## First 10 micro-tasks after G0

Dependencies refer to earlier numbered tasks; each can be assigned to one owner of its files. Device/account access is an external prerequisite, not a substitute for gate evidence.

1. **Bridge spike:** async call, bounded stream, lifecycle and FFI checks on required targets; save notes. **Needs:** G0, owner device access.
2. **Push spike:** register FCM/APNs and prove delivery; save notes. **Needs:** G0, owner credentials and device.
3. **Build spike:** Android/iOS SQLCipher cross-build in CI; save notes. **Needs:** G0, platform toolchains.
4. **Confirm runtime:** summarize bridge evidence for owner to confirm/supersede ADR-018 and close G1. **Needs:** 1, 2, 3 and owner decision.
5. **Identity decision:** draft registration alternatives for owner acceptance. **Needs:** G0.
6. **Schema foundation:** add initial server migrations and fresh/N-1 plus SQLx offline checks. **Needs:** 5.
7. **Auth sessions:** implement registration/session and refresh rotation with real-Postgres reuse tests. **Needs:** 5, 6.
8. **Authenticated transport:** add WS upgrade/refresh and bounded connection lifecycle tests. **Needs:** 7.
9. **Two-client foundation:** integration-test authenticated clients exchanging a message; assemble G2 evidence and obtain sign-off. **Needs:** 4, 6, 7, 8.
10. **Durable send slice:** implement transaction and tests for idempotency, sequence, events/outbox, delivery and reconnect recovery; split dependent work only after agreeing transaction contracts. **Needs:** 9; complete all G3 acceptance tests before broad UI.
