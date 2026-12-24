# ADR-059: Durable handover of push jobs

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

A message, its user events and outbox jobs commit together. Push publication currently does not send a notification. Provider calls must not hold outbox locks, and publication must not be confused with delivery. ADR-007 requires publication before marking a job; ADR-011 treats push as a hint. This decision refines ADR-007 for `push`; ADR-007 remains Accepted.

## Decision

The outbox hands push jobs over to durable per-device attempts. For a `push` row this handover counts as publication. Wake rows retain their existing batches and are claimed separately with `topic = 'wake'`. A push worker claims one eligible `push` row using `FOR UPDATE SKIP LOCKED LIMIT 1`, expands it, marks it published and commits. An error rolls back that job alone; a new short transaction records the failure, increments attempts, applies backoff and marks it dead at the limit, only if still unpublished, not dead and at the claimed attempts count. Unreadable payloads are failures too. No provider request occurs in the handover transaction. A committed published row is never expanded again.

Add this sentence to BE-017 after its rule: **Publishers MAY claim topics separately; `wake` claims retain the existing batch limit, and each `push` claim MUST use `LIMIT 1` in its own transaction, in place of `LIMIT 100`. All claims MUST retain the eligibility, ordering and `FOR UPDATE SKIP LOCKED` requirements above.**

Add this sentence to BE-018 after its first sentence: **For `push` rows, successful publication MUST mean committing the durable per-device handover, or a documented no-attempt outcome, in the same transaction that sets `published_at`; provider acceptance and delivery MUST NOT be inferred from that timestamp.**

A settled job without attempts counts the applicable `not_configured`, `before_start`, `not_a_message`, `event_missing` or `no_device` outcome. These metrics are recorded after commit and are not an exactly-once ledger.

`push_attempts` and `push_delivery_control` belong to infrastructure/outbox in ARC-022; `devices.push_generation` belongs to devices. Both ownership rule edits accompany the first implementation pull request. `push_attempts` stores the user, device and registration generation, conversation and event/message numbers, state, reason, retry and fenced claim information, expiry and timestamps. It has **no foreign keys**: it is delivery bookkeeping, like identifiers in `user_events`; avoiding foreign-key locks prevents lock-order inversions with device invalidation. Expansion reads devices without locks and writes attempts in device ID order. Document handover and decision transactions in the existing lock-order table.

At most one `waiting` message attempt exists per device and conversation. Only a higher message number merges into it, replacing message number, event number, registration generation and expiry together; `next_attempt` becomes the later of the two times. An older message cannot lower the row. Claiming freezes the row as `sending` and increments its fencing number; a newer message gets a separate waiting row. An expired claim can be reclaimed; only its current unexpired claim can settle. If a retry encounters newer waiting work, the old row becomes `replaced`; after a 429 or 503 the newer row inherits the later retry time. A unique violation when returning to `waiting` is handled the same way, without raising it. Reclaiming an expired claim yields to newer waiting work and reruns the decision.

Immediately before every request, one short transaction locks one attempt, reads the account, device, registration, sessions and read marker plainly in one decision statement, and claims it. The deciding moment is that statement’s snapshot; `attempts` increases at the claim, which lasts 60 seconds. The account must not be deleted, the device must not be revoked, and an unexpired, unrevoked device session must belong to a family with no revoked session (the existing `is_active` rule). A decision database error delays that attempt 10 seconds while others proceed; retryable provider failures (429, 500, 503 or no answer) use exponential backoff capped at 15 minutes; how other provider errors are handled is decided separately: starting at 10 seconds with a 0.5–1.0 random factor, or 60 seconds with a 1.0–1.5 factor for 429; a valid 429 or 503 `Retry-After` is an additional earliest time. A changed or removed address, inactive device, already-read message or expiry skips the attempt. No invalidation transaction cancels attempts. A read or sign-out committed after the decision snapshot cannot stop that request. Connected or sync-acknowledged devices remain eligible. Expiry is event creation plus 24 hours; `now >= expires_at` is expired.

The first switch-on stores start time S from the database clock; events created at or after S are eligible. Events created before S but committed afterwards are skipped. While switched off, waiting attempts remain unsent; the age metric counts only due waiting attempts and is zero while off, so it does not trigger the age alarm. Switching on again preserves S and reruns the decision, including expiry. When never configured or switched off, new push jobs settle as `not_configured` without attempts.

Add attempts to the retention table in `11_operations.md`: delete final attempts in bounded portions seven days after finalization; retain waiting and sending work. The first implementation uses a fake `PushSender` in tests, has no Google implementation and is not configured in production. Registration, provider payloads and alert features require their own decisions.

## Consequences

- **Positive:** Handover and settlement cannot split on crash; a faulty push does not block other jobs or wakes, and provider latency is outside database transactions.
- **Negative:** Attempts require a worker, fencing, retention and monitoring. A provider can accept a repeated request after a worker crash; acceptance is not delivery.

## Alternatives considered

- Calling a provider inside the outbox transaction holds locks across network latency.
- A broker adds infrastructure unnecessary for this handover.

## Revisit when

Revisit if another notification kind, provider delivery or group fan-out requires a different ordering or handover model.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-003`, `DEC-004`, `DEC-012`)
- `docs/governance/02_architecture.md` (`ARC-022`), `docs/governance/03_solid.md` (`SOL-009`)
- `docs/governance/04_backend.md` (`BE-005`, `BE-011`, `BE-017`–`BE-019`, `BE-022`), `docs/governance/11_operations.md` (`OPS`)
- ADR-007, ADR-011
