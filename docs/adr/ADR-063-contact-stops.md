# ADR-063: One Block and Independent Contact Stops

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner

## Context

A block and ending an introduction both stop contact, but removing a block must not undo an end. Server enforcement must work for older clients and preserve accepted messages and receipts.

## Decision

**One block.** This is the one block for every one-to-one Relay chat, matched or ordinary; no second block will be built. It is useful without Memes. Store `contact_stops(from_user, to_user, reason, frozen_delivered_sequence, frozen_read_sequence, created_at)`, keyed by `(from_user, to_user, reason)`, with distinct users, a reverse lookup index and reason `block` or `ended`. Any row in either direction stops sends, creation of new chats, packs and introductions in both directions. Ending adds `ended`; unblocking removes only the caller's `block`. Reciprocal and multiple reasons remain independent. Account deletion removes stops in both directions by immutable user ID; deleting taste data alone does not.

**Ordering.** A send first looks up its idempotency key without a lock and answers immediately if found. Only on a miss does it take the pair lock and look up the key again before checking stops and deletion; an identical accepted retry returns its original acceptance and a different payload remains a conflict. Recheck deletion and stops under the lock before allocating a sequence or inserting. A refusal stores nothing, creates no push, and uses the existing non-retryable socket error code `forbidden`, or HTTP 403 on routes of an existing chat, with neutral wording; a block cannot be made completely unnoticeable.

**Locks.** Where matching data is concerned or a stop is written, take ADR-065’s eligibility barrier in shared mode first. Then take the transaction-scoped pair lock derived from sorted user IDs, user rows in UUID order, the chat counter, member rows, and user event counters in UUID order. Pair lock collisions only serialize; hold only one pair lock per transaction. The first code change adds these paths to the documented global lock order (BE-006) and tests that no cycle exists.

**History.** Existing chats and accepted messages remain accessible. Opening an existing chat by name returns the same chat and answer as without a stop; plain name lookup is unchanged. Only creation of a chat that does not yet exist is refused while a stop stands, with the same 404 as for an unknown name. A refused send is not later counted as delivered. Push work waiting for handoff is rechecked and skipped as `blocked`; already handed-off pushes cannot be recalled.

**Receipts.** A creator's first active stop snapshots their true delivered and read positions under the chat counter and their member row; each further stop by that creator copies those positions. They remain frozen until that creator's last stop is gone. Without a chat there are no positions. While frozen, show the other person those positions in events and summaries, without emitting later receipt events to them. The creator's own devices continue to receive their cursors. The blocker still sees the other person's marks on older messages. Lifting the last stop sends nothing to the other person; the next ordinary receipt or summary shows the true state, so marks may jump; independently respect the other creator's stops.

**Devices.** Confirm only online and after commit. The creator's devices learn the state through an owner-only `contact.changed` event that carries only the conversation pointer, and through a field of the HTTP conversation summary; the other person receives no stop event or reason. Extend the event specification and fixtures before any code writes it (PRO-012). Deploy server readers and clients before writers: older servers reset on unknown events under ADR-056, and events carry a conversation ID. Older apps ignore the event but remain server-enforced. Show controls only on capable servers. An end without a chat is enforced on the server and surfaced to its owner's devices through matching refresh, not a chatless event.

**Evidence.** Test send and receipt races in both orders, concurrent accepted retries, retries after unblock, reciprocal and combined stops, sequence continuity, frozen events and snapshots, offline devices, push handoff, old apps, deletion, lock collisions and deadlocks.

## Not decided here

**Before implementation:** settle exact neutral wording, receipt-freeze confirmation, whether reporting an introduction creates a block before a chat exists, and behavior for withdrawing a message during a stop. Decide the detailed offline and uncertain-confirmation experience, waiting sends, draft and blocked-list presentation, and whether refusal text is identical to non-member errors. Presence, typing and groups need their own decisions before those features ship. Memes stays switched off in every released build until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** Independent stops cannot accidentally restore contact, and old clients cannot bypass the server.
- **Negative:** Refusals use neutral wording; a block cannot be made completely unnoticeable. In-flight pushes cannot be recalled.

## Alternatives considered

- **One boolean per pair:** removing one reason could erase another person's stop.
- **Accept and discard:** contradicts durable acceptance and makes receipts misleading.

## Revisit when

Groups, presence or new notification types require their own stop semantics.

## Related rules

- `docs/governance/04_backend.md` (`BE-002`, `BE-003`, `BE-006`, `BE-009`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-014`)
- `docs/governance/05_protocol.md` (`PRO-012`)
- ADR-015, ADR-053, ADR-056, ADR-059
