## Summary

<!-- Briefly describe what this PR changes and why. -->

## Governing rules

<!-- List the rule IDs (e.g. DEC-001, ARC-001, SEC-001) and any Accepted ADRs governing this change. -->
- Rule IDs:
- Accepted ADR(s) (if applicable):

## Change type

- [ ] feat
- [ ] fix
- [ ] refactor
- [ ] docs
- [ ] chore
- [ ] spike

## Checklist

- [ ] **Tests at the right level:** Added or updated unit, integration, widget, or golden tests matching the layer changed (no sleep-based tests).
- [ ] **No weakened assertions:** Existing test assertions were not deleted, skipped, or relaxed (or a cited ADR, spec update, or defect fix is explained below).
- [ ] **Docs and ADRs updated:** Relevant docs and ADRs are updated; `prj-docs/` is untouched; no code or schema builds on a `Proposed` ADR (`DEC-001`).
- [ ] **Rule IDs cited:** Applicable governing rule IDs are referenced in commit messages and this PR description (and any `SHOULD`/`SHOULD NOT` deviation has a written technical reason below).
- [ ] **No sensitive data logged (`SEC-001`):** Logs, traces, and metrics do not contain message bodies, auth/refresh tokens, push tokens, or cryptographic keys.
- [ ] **Migrations N-1 compatible (if any):** Server/client schema migrations remain compatible with the previous release (`N-1`), use two-release expand/contract for destructive changes, and do not edit applied migrations.
- [ ] **Protocol fixtures / `compat` label:** If protocol golden fixtures (`docs/protocol/`) or wire contracts changed, the `compat` label is applied, the Compatibility section below is filled in (`PRO-005`), and client/server compatibility tests pass. `migration` and `security` labels are applied when migrations or auth/crypto/secrets/security configs change (`WF-010`).
- [ ] **Generated code untouched:** Generated `flutter_rust_bridge` outputs (`apps/mobile/lib/bridge/generated/`, `crates/relay-bridge/src/frb_generated.rs`) were not hand-edited (regenerated cleanly if bridge API changed).
- [ ] **New dependency justified (if any):** Every added Rust crate or Dart package has a written justification below covering license, maintenance activity, platform support (Android/iOS/server), and mobile binary size impact.
- [ ] **UI screenshots and a11y check (if UI changed):** Screenshots attached and accessibility verified (WCAG 2.2 AA contrast 4.5:1 / 3:1, 200% text scale, semantics labels on icons/status, >= 48x48 dp tap targets).

## Deviations, dependencies, or waivers

<!-- Explain any SHOULD/SHOULD NOT deviation, assertion change reason, new dependency justification, or active waiver from docs/governance/waivers.md (waivers are never allowed for SEC MUST or data-loss rules). -->

## Compatibility

<!-- Required with the `compat` label when this PR edits, renames, or removes an existing fixture in docs/protocol/ (PRO-005, checked by CI job pr-label-check): fill in the impact on deployed clients (N-1 wire compatibility, rollout order). Otherwise leave it blank. -->
- Compatibility:

## Gate impact

<!-- State the target gate (G0-G8), any gate evidence provided, and whether any open questions or blockers are affected. -->
- Target gate:
- Gate evidence / notes:
