# ADR-063: One Block and Independent Contact Stops

- **Status:** Accepted (by the project owner, 2026-12-25)
- **Date:** 2026-12-25
- **Deciders:** project owner
- **Affects:** ADR-015 (add `contact.changed` to its event list and the event specification) and ADR-059 (check before each provider request and add a skip reason).

## Context

A block and an ended introduction stop contact; unblocking must not undo an end. Enforcement preserves messages and receipts for older clients.

## Decision

**One block.** One block covers all one-to-one Relay chats, matched or ordinary, including without Memes. Store `contact_stops(from_user, to_user, reason, frozen_delivered_sequence, frozen_read_sequence, created_at)`, keyed by `(from_user, to_user, reason)`, with distinct users, a reverse lookup index and reason `block` or `ended`. Any row stops sends, new chats, packs and introductions in both directions. Ending adds `ended`; unblocking removes only the caller's `block`. Reciprocal and multiple reasons remain independent. Account deletion removes stops in both directions by immutable user ID; deleting taste data alone does not.

**Ordering.** A send looks up its idempotency key before locking and answers if found. On a miss, take the pair lock and look again before checking stops and deletion, allocating a sequence or inserting. Identical accepted retries return their acceptance; different payloads conflict. A refusal stores nothing, creates no push, and uses non-retryable socket error `forbidden`, or HTTP 403 on existing-chat routes, with neutral wording. Pair locks do not serialize the same sender key across chats: a stopped chat may return `forbidden` instead of conflict. Both are final; no message is lost. Without a stop, the existing unique key and conflict recovery decide.

**Locks.** For matching data or stop writes, first take ADR-065's shared eligibility barrier. Sends, stops, new chats and matches take at most one transaction-scoped pair lock derived from sorted user IDs; collisions only serialize. Without a chat, stops, new chats and matches meet at the pair lock alone; sends meet stops there too. Then take user rows in UUID order (`FOR SHARE` for sends, stopping deletion without serializing a person's sends; `FOR NO KEY UPDATE` for stops, new chats and matches), chat counter, member rows and user event counters in UUID order. A pair-lock transaction takes no device or session row locks of its own, except the message insert's foreign-key `KEY SHARE` on the sender's device. This is safe because password reset and verification hold the user row first, already locked by the send, while refresh, which may hold the device first, then waits only for sessions, never for the send's locks. Stops, including repeats, lock pair, counter and creator's member row before snapshotting. Only that member row is the receipt meeting point. Auth keeps its order: users, devices, sessions. Receipts take no pair lock: `sync.ack` locks devices, advancing member rows in conversation order, then event counters; `conversation.read` locks its member row then event counters, without locking the chat counter. Both read stops after the member lock, before moving positions and emitting receipts. For `sync.ack`, check stops in the subsequent recompute statement, never in the earlier candidate search. The first code change adds the new rows to the receipts service's lock table (BE-006) and database tests with barriers for stop against `sync.ack` and `conversation.read` in both orders, plus cycle tests.

**History.** Existing chats and accepted messages remain accessible. Opening by name and name lookup are unchanged. Creating a chat while stopped returns the unknown-name 404. Refused sends are not counted as delivered. ADR-059 checks stops immediately before every provider request, including retries and reclaimed attempts; `blocked` is a stored skip reason. Requests started after their decision snapshot cannot be recalled.

**Receipts.** A stop freezes only its creator's marks for the other person; the other person's receipts keep flowing to the creator. Each creator's first stop snapshots their true delivered and read positions under the chat counter and their member row; further stops by that creator copy them. If both create stops, each freezes its own creator's marks under that creator's row. Positions remain frozen until that creator's last stop is gone; without a chat there are no positions. While frozen, true positions advance but no receipt event is written for the other person, then or later for that time. Their summaries include both frozen positions, including zero, reading stops and positions in one consistent snapshot. Earlier committed events remain replayable. Read changes still reach the creator's other devices; delivery positions are not sent to own devices. The creator's unread count, summary and reset use the true read position. Lifting the last stop sends nothing; the other person sees the true position in the next summary or receipt that moves it. This intended jump respects the other creator's stops independently.

**Devices.** Confirm only online and after commit. An owner-only `contact.changed` event carries the conversation pointer; the other person receives no stop event or reason. The client atomically advances its cursor and durably marks the summary for fetching. Clear the mark on application; retry failures without blocking other events. Snapshots and resets also carry the state. A capable server always includes the caller's state object in the summary, with `blocked by me` and `ended by me` booleans both false when there is no stop; it never includes the other person's stops. Without the object, show no controls. Removing `block` while `ended` remains does not show the chat as open. Repeated requests change nothing; emit events only on change. Extend the event specification and fixtures before writing the event (PRO-012). A chatless end is server-enforced and surfaced through matching refresh, not a chatless event.

**Rollout.** Every serving instance must enforce stops, read the event and fill the summary field; then deploy clients; only then enable stop writes and show controls. Older apps remain server-enforced. Once a stop can exist, do not operate a mixed deployment. Roll back only to a release that enforces stops, reads `contact.changed` and fills the summary state; otherwise keep sending off until such a release runs.

**Evidence.** Test acknowledgements over two chats against stops, reads and password resets in both orders; send against refresh and password reset; send and receipt races in both orders; concurrent accepted retries and same-key sends across two chats with and without a stop; retries after unblock; reciprocal and combined stops; sequence continuity; frozen zeros, event replay and consistent snapshots; consecutive changes and lost fetches; offline devices and resets; push retries and reclaimed attempts; old apps, rollout, rollback, deletion, lock collisions and deadlocks.

## Not decided here

**Before implementation:** settle neutral wording, receipt-freeze confirmation, whether reporting an introduction blocks before a chat exists, and message withdrawal during a stop. For both people decide waiting-message retention, failure and retry after unblocking, and draft retention and presentation; decide blocker confirmation, offline and uncertain-confirmation experience, and blocked-list presentation. Decide whether a refused send's response, including its body, is identical to the non-member response. Presence, typing and groups need decisions before shipping. Memes stays off in released builds until its open decisions are resolved and G7/G8 allow it. Attachments are outside these decisions.

## Consequences

- **Positive:** Independent stops cannot restore contact; old clients cannot bypass the server.
- **Negative:** Refusals use neutral wording; blocks cannot be completely unnoticeable. In-flight pushes cannot be recalled.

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
