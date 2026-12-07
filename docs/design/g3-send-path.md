# G3 durable send-path design note

Lane I · task I3 (IDEA) · branch g2/i3 · base dev/g2 @ 1cf0d32 · document only (<= 200 lines).
Source of truth: g2/CONTEXT.md; ADR-005/006/007/014/015/016/022 (Accepted); prj-docs/02 sections 3 and 6; prj-docs/03 sections 4-5;
docs/governance/04_backend.md (BE rules); docs/governance/02_architecture.md (ARC rules);
docs/governance/12_release_gates.md (REL-018..REL-021, REL-034); prj-docs/01_project_plan.md sections 5-6.
No Accepted ADR is contradicted; open questions are marked at section 12.

## 1. Scope

Design the G3 durable send path: one atomic PostgreSQL transaction per send, idempotent retries,
per-conversation sequence allocation, per-user event log with cursor sync, transactional outbox,
receipts, parked/restore flows, and sync paging. Module ownership and port signatures follow ARC-019..ARC-025.
Transport (src/transport/) calls module facades only (ARC-021); composition lives in bootstrap.rs only (ARC-025).
Module layout per ARC-019: mod.rs, service.rs, ports.rs, model.rs, error.rs.

## 2. Module ownership (ARC-022 table ownership)

| Module | Owns | Ports |
| messaging | messages, conversation_counters | next_sequence, insert_message, find_by_idempotency_key |
| conversations | conversations, conversation_members | members list; record_read (receipts exception, ARC-023) |
| sync | user_events, user_event_counters | next_event_seq, insert_event, page_events |
| receipts | — (writes conversation_members.last_read_sequence only) | record_read |
| infrastructure/outbox | outbox_events | insert_rows, claim_batch, mark_published/dead |

## 3. Unit-of-work port signatures (ARC-024)

One sqlx transaction handle `Tx` is threaded through every owning-module port so authorization, sequence
allocation, message insert, per-member events, and outbox rows commit or roll back together (ADR-005, BE-005).
Cross-module writes use owner ports with the same transaction handle, never raw SQL into another module's tables
(ARC-024); the receipts update of conversation_members.last_read_sequence is the sole exception (ARC-023, BE-024).

```rust
// messaging/ports.rs
fn find_by_idempotency_key(tx, sender_id, client_message_id) -> Result<Option<Message>>;
fn next_sequence(tx, conversation_id) -> Result<i64>;   // UPDATE conversation_counters ... RETURNING
fn insert_message(tx, msg) -> Result<Message>;
fn members(tx, conversation_id) -> Result<Vec<UserId>>;     // conversations port
// sync/ports.rs
fn next_event_seq(tx, user_id) -> Result<i64>;             // UPDATE user_event_counters ... RETURNING
fn insert_event(tx, event) -> Result<()>;
// infrastructure/outbox/ports.rs
fn insert_rows(tx, rows) -> Result<()>;
```

## 4. Exact SQL per step (send transaction)

Fast path, no lock (BE-002, ADR-014):

```sql
SELECT id, conversation_id, sequence_number, body, content_type
FROM messages WHERE sender_id = $1 AND client_message_id = $2;
```

If found: identical payload returns the original `message.accepted` with no new effects (BE-003, ADR-006);
different payload returns `idempotency_conflict` and stores nothing (BE-004).

Lock transaction (prj-docs/03_technology_stack.md:279-310):

```sql
BEGIN;
-- 1. authorize: sender is a member of the conversation (conversations port)
-- 2. allocate the conversation sequence; row lock held until commit
UPDATE conversation_counters
   SET last_sequence = last_sequence + 1
 WHERE conversation_id = $conv
 RETURNING last_sequence;                        -- :seq
-- 3. insert the message; unique violation => a concurrent duplicate won:
--    ROLLBACK, re-select the winner, return original or idempotency_conflict
INSERT INTO messages (id, conversation_id, sequence_number, sender_id, sender_device_id,
                      client_message_id, content_type, body) VALUES (...);
-- 4. for each member, ordered by user_id (deadlock avoidance)
UPDATE user_event_counters
   SET last_event_seq = last_event_seq + 1
 WHERE user_id = $u RETURNING last_event_seq;   -- :ev
INSERT INTO user_events (user_id, event_seq, event_type, conversation_id, message_id, sequence_number)
VALUES ($u, :ev, 'message.new', ...);
INSERT INTO outbox_events (topic, user_id, payload)
VALUES ('wake', $u, jsonb_build_object('event_head', :ev)),
       ('push', $u, ...);                        -- push rows only for non-sender members (BE-011)
COMMIT;
```
## 5. Lock order

Conversation counter first, then member event counters sorted by `user_id`; row locks held until commit or rollback
(ADR-014, prj-docs/03_technology_stack.md:312, BE-006). This prevents deadlocks across conversations sharing users.

## 6. Idempotency fast path and race handling

- Key is `(sender_id, client_message_id)`, enforced with `UNIQUE (sender_id, client_message_id)` on messages and
  retained as long as the message exists (ADR-006, BE-001, prj-docs/03_technology_stack.md:249, 331).
- Existing keys are resolved before any counter lock is taken (BE-002).
- Identical retry returns the original acceptance and inserts no new message, event, or outbox row (BE-003).
- Conflicting retry (same key, different payload) returns `idempotency_conflict` and stores nothing (BE-004).
- Concurrent same-key race: the loser's `INSERT` hits the unique violation, rolls back, re-selects the winning
  message, compares payloads, and returns the original acceptance or `idempotency_conflict` (BE-010).

## 7. Outbox rows

`outbox_events(id bigserial PK, topic 'wake'|'push', user_id, payload jsonb, attempts, next_attempt,
published_at, dead)` plus the `outbox_pending` partial index (prj-docs/03_technology_stack.md:263-275).
Rows are inserted in the send transaction; payloads are small pointers (user id, event head), never message bodies
(ADR-007, BE-022, ARC-035). `wake` is inserted for every member including the sender; `push` only for non-senders
(BE-011). Publishers claim batches with

```sql
SELECT id, topic, user_id, payload
FROM outbox_events
WHERE published_at IS NULL AND NOT dead AND next_attempt <= now()
ORDER BY id LIMIT 100 FOR UPDATE SKIP LOCKED;
```

(BE-017). `published_at` is set only after successful publication (BE-018); a failed publication increments
`attempts` and defers `next_attempt` by backoff (BE-019); a row past the retry limit goes `dead = true` with an
alert (BE-020); published rows are deleted after the 7-day retention (BE-021, ADR-007).

## 8. Parked / restore flows (ADR-022)

Deleting a message sets `parked_at` (+ `parked_by`); the body stays server-side encrypted and is never auto-purged;
clients render the "Message deleted" placeholder (ADR-022, superseding ADR-019's deletion rows only). Sender-only
restore clears `parked_at`/`parked_by` and is audited (SEC-049); additive events `message.parked` / `message.restored`
(PRO-013) replace `message.deleted` (ADR-022). With the G3 messaging migration, `messages` uses `parked_at`/`parked_by`
rather than `deleted_at` semantics (prj-docs/03_technology_stack.md:247-248; ADR-022).

## 9. Sync paging: hello / caught_up / reset

The client sends `sync.hello` with its `event_cursor` and protocol version (prj-docs/02_architecture_and_decisions.md:85-86).
The server streams the user's `user_events` where `event_seq > cursor` in increasing order, in pages of at most 500,
then `sync.caught_up`, then live events (BE-014, ADR-015, prj-docs/03_technology_stack.md:128). A non-contiguous
`event_seq` is rejected and the client resyncs from its cursor; applying events is idempotent (prj-docs/02 section 3.2).
A cursor older than the 30-day retention floor returns `sync.reset_required`; the snapshot captures the user's event
head before collection and catch-up resumes from that head (BE-015, ADR-015).

## 10. Test plan (maps to REL-018..REL-021 and doc 02 section 6)

| Rule | Test |
| REL-018 (docs/governance/12_release_gates.md:165) | Same key + payload => one stored row and the original acceptance; same key + different payload => `idempotency_conflict` (prj-docs/01_project_plan.md §5, ADR-006). |
| REL-019 (:173) | 100 parallel sends to one conversation => unique, gapless, strictly increasing sequence numbers `1..=100` (ADR-014). |
| REL-020 (:181) | Kill the server after commit loses zero delivery events via `FOR UPDATE SKIP LOCKED` outbox publishing; lost Redis wake-ups repaired by the gateway safety poll or reconnect sync (ADR-007/008). |
| REL-021 (:189) | Ordered catch-up over `user_events`, `sync.reset_required` on expired cursors, and explicit delivery/read cursor updates (ADR-015/016). |

The 13 failure rows of doc 02 section 6 (prj-docs/02_architecture_and_decisions.md:310-325, cited by REL-034 at
docs/governance/12_release_gates.md:303) are each mapped to a named failure-injection test: crash after commit before
ack; crash before commit; outbox publisher crash; Redis down; PostgreSQL down; slow consumer (close 4008); duplicate or
reordered events; client crash mid-apply; push lost or delayed; rolling deploy (close 4010 drain); reconnect storm;
client clock skew; local DB newer than the app. Zero acknowledged messages lost in every scenario
(prj-docs/01_project_plan.md:212); integration tests use real PostgreSQL, not mocks (prj-docs/01_project_plan.md:194).

## 11. Micro-task DAG for G3 (<= 12 tasks, disjoint files, Needs)

C1 is the identity migration (schema + migrations) that provides the base tables. Tasks 5, 6 and 10 extend
`modules/messaging/service.rs`, created by earlier tasks; no two tasks create the same new file.

| # | Id | Files created / extended | Needs |
| 1 | G3-messaging module skeleton + counters | modules/messaging/{mod,model,error,ports}.rs | C1 |
| 2 | G3-conversations module + membership | modules/conversations/{mod,model,error,ports}.rs | C1 |
| 3 | G3-sync module + event log | modules/sync/{mod,model,error,ports}.rs | C1 |
| 4 | G3-outbox adapter + claim SQL | infrastructure/outbox/{mod,model,error,ports}.rs | C1 |
| 5 | G3-send unit-of-work service | modules/messaging/service.rs | 1, 2, 3, 4 |
| 6 | G3-idempotency fast path + race handling | modules/messaging/service.rs (extend) | 5 |
| 7 | G3-outbox publisher (claim/publish/backoff/dead-letter/cleanup) | infrastructure/outbox/service.rs | 4 |
| 8 | G3-receipts delivery/read cursors | modules/receipts/{mod,model,error,ports,service}.rs | 2, 3 |
| 9 | G3-sync paging hello/caught_up/reset | modules/sync/service.rs | 3 |
| 10 | G3-parked/restore flows (ADR-022) | modules/messaging/service.rs (extend) + migration | 5, 8 |
| 11 | G3-failure-injection matrix (doc 02 section 6, 13 rows) | server/tests/failure_injection.rs | 5, 7, 9 |
| 12 | G3-gate tests REL-018..REL-021 | server/tests/g3_gate.rs | 6, 11 |

## 12. Open design questions (do not contradict Accepted ADRs)

- Whether `user_events` drops `message.deleted` entirely in favor of `message.parked` / `message.restored`
  (ADR-015 section 3 lists `message.deleted`; ADR-022 supersedes it) — confirm with the owner.
- Canonical direct-conversation pair key (prj-docs/03_technology_stack.md:234-235) — not decided here.
- Outbox retry limit `N`, backoff formula, and dead-letter alert channel — tune before G3.
- `sync.reset_required` snapshot contents beyond "conversation list plus latest N messages per conversation"
  (prj-docs/02_architecture_and_decisions.md section 3.2).