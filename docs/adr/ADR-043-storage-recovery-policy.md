# ADR-043: Bounded retained recovery generations and a typed blocked diagnostic

- **Status:** Proposed
- **Date:** 2026-12-22
- **Deciders:** project owner

## Context

Accepted [ADR-010](ADR-010-offline-first-mobile-data.md) and CE-025 make pending-send preservation mandatory. At `2c116c6`, `crates/relay-storage/src/recovery.rs:47` opens a healthy rebuilt database normally; `:59` refuses a subsequent rebuild if the retained original still has pending rows or cannot be scanned. The refusal preserves bytes, but returns the original Corrupt/Migration error. `:77` deletes originals after complete salvage. Existing `crates/relay-storage/tests/recovery.rs` tests pin refusal and byte preservation.

`crates/relay-bridge/src/api/chat.rs:107` exposes successful recovery via ChatOpenOutcome; `:280` can fail during configuration before `:312` can query that outcome. `crates/relay-core/src/error.rs:54` supplies storage error codes through `crates/relay-bridge/src/api/mod.rs:23`'s existing code/message envelope. `apps/mobile/lib/core/errors/relay_failure.dart:49` folds every storage-prefixed code into generic storage, as Accepted ADR-032 §5 specifies. A successful-open notice cannot explain failure to open.

[Plan owner decision 8](../plans/next-steps-2026-12-22.md) recommends never auto-deleting originals, at most three retained generations, and pending-send salvage deduplicated by client_message_id. The cap must not authorize eviction of unsalvaged data.

## Decision

Recommend retaining **at most 3 damaged generations**, excluding the live database and transient rebuild staging. Never auto-delete a retained original, even after a healthy reopen or apparent full salvage. If retaining the next damaged live database would exceed the cap, fail closed before moving/overwriting any original; keep all files and pending work intact. The cap is a stop condition, not a retention eviction policy. User-directed destructive cleanup/export needs a separate approved procedure; this proposal supplies none.

Under exclusive store access, salvage decodable pending rows across all retained generations and the current damaged database into a fresh encrypted database, deduplicating by `client_message_id`. Identical immutable send data may merge; recommend keeping the newest readable attempt/status metadata without automatically requeueing a terminal failed send. If the same ID has conflicting conversation/body/creation data, or a generation cannot be scanned completely, block recovery and preserve bytes rather than choose an arbitrary payload or claim completeness. Individually undecodable rows retain their originals and a sanitized incomplete-salvage count; they are never declared safely discarded. Commit the rebuilt pending set before making it live, reset the sync cursor for full server resync, and keep interrupted swaps recoverable. A newer schema or wrong/unreadable key must not trigger destructive rebuild.

Recommend a typed internal recovery-blocked reason mapped to proposed `storage_recovery_blocked` in the **existing** BridgeError code field on failed `chat_configure`. No new bridge function, DTO field or successful OpenOutcome variant is needed. This new code is explicitly proposed here, not an existing approved contract: owner acceptance must authorize a narrow extension of ADR-032 §5, leaving other storage codes generic. Map it explicitly before the storage-prefix fallback in `core/errors/relay_failure.dart`, and localize guidance in `core/errors/relay_error_text.dart`: local data could not be recovered, unsent data is retained, and Retry is available. Do not advise deletion/reinstall. Never display the raw error message, paths, SQL, keys or pending bodies. Wire the repository's configuration failure into the existing UI error path with account/generation ownership and accessible retry; a failed open cannot be presented as a successful recovered notice.

After acceptance, implementation reaches storage recovery/error types and tests, core mapping, handwritten bridge error mapping/tests, mobile failure/text/configuration consumers and widget tests. Generated outputs remain governed by the protected codegen workflow. Test a second/third recovery, fourth-generation refusal, duplicate/conflicting IDs, failed metadata, undecodable rows, unreadable retained sets, interrupted swaps, newer schema, typed error delivery before openOutcome, localized retry and stale-account results. Preserve every existing byte-retention assertion.

## Consequences

- **Positive:** Multiple recoveries can preserve queued work while bounding retained generation count; the UI can explain blocked recovery without a new bridge shape.
- **Negative:** Fail-closed behavior still blocks opening when the cap or data ambiguity is reached. Disk usage is not bounded in bytes by a generation count, and never deleting originals requires a later owner-approved cleanup policy.

## Alternatives considered

- **1 retained generation:** Smallest current policy, but repeated corruption remains blocked sooner.
- **5 generations or unbounded retention:** More salvage opportunities but more encrypted data/disk growth; alternatives to the recommended 3.
- **Delete oldest or automatically delete fully salvaged originals:** Frees space but contradicts the recommended never-auto-delete policy and risks losing data when completeness is misjudged.
- **Generic existing storage error only:** Requires no new code contract, but cannot explain the blocked condition; appropriate only until owner acceptance.
- **New bridge recovery-status endpoint/DTO:** More contract/codegen surface and still needs to handle failed configuration; the existing error envelope suffices.

## Revisit when

The generation cap blocks real users, salvage conflicts occur, an explicit safe export/cleanup policy is designed, or encryption/key/schema ownership changes.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-010`, `DEC-011`)
- `docs/governance/06_client_engine.md` (`CE-025`, `CE-042`)
- `docs/governance/08_ui_design_and_decisions.md` (`UID-041`)
- `docs/governance/09_security_privacy.md` (`SEC-001`)
- `docs/governance/13_workflow.md` (`WF-026`, `WF-033`, `WF-034`)
