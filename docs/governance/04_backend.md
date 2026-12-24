# Backend rules

**Scope:** Server-side send transactions, event sync, outbox publication, receipts, ephemeral state, runtime, PostgreSQL access, migrations, errors, configuration and retention jobs in `server/relay-server/`. Module boundaries defer to `02_architecture.md` (ARC rules), wire contracts to `05_protocol.md` (PRO rules), security to `09_security_privacy.md` (SEC rules), and retention policy to `11_operations.md` (OPS rules). Enforcement questions below are review obligations; named tests must supply evidence by each rule's gate.

## Send path

### BE-001 — Persist the sender-scoped idempotency key
- **Level:** MUST
- **Rule:** Messages MUST enforce `UNIQUE (sender_id, client_message_id)` and retain that key as long as the message exists.
- **Why:** Retries from any sender device share one durable deduplication boundary.
- **Source:** ADR-006 (prj-docs/02_architecture_and_decisions.md:142); doc 03 §4 (prj-docs/03_technology_stack.md:331)
- **Enforced by:** review:Does a schema constraint reject duplicate sender/key pairs and preserve keys for existing messages?
- **Gate:** G3

### BE-002 — Resolve existing keys before taking locks
- **Level:** MUST
- **Rule:** The send path MUST first look up `messages` by authenticated `sender_id` and `client_message_id` without locking the conversation counter, comparing the payload if found.
- **Why:** Ordinary retries avoid counter contention and sequence allocation.
- **Source:** ADR-014 (prj-docs/02_architecture_and_decisions.md:227); doc 03 §4 (prj-docs/03_technology_stack.md:282)
- **Enforced by:** review:Does the existing-key fast path compare payloads before acquiring counter locks?
- **Gate:** G3

### BE-003 — Identical retries return the original acceptance
- **Level:** MUST
- **Rule:** A repeated sender/key pair with the same payload MUST return the original `message.accepted` without inserting another message, event or outbox row.
- **Why:** A lost acknowledgement cannot duplicate persisted effects.
- **Source:** ADR-006 (prj-docs/02_architecture_and_decisions.md:146); doc 01 §5 (prj-docs/01_project_plan.md:182)
- **Enforced by:** review:Does retrying after a lost acceptance return the same message and leave message/event/outbox counts unchanged?
- **Gate:** G3

### BE-004 — Conflicting retries store nothing
- **Level:** MUST
- **Rule:** A repeated sender/key pair with a different payload MUST return non-retryable `idempotency_conflict` and store no new effects.
- **Why:** Reusing a key cannot silently replace accepted content.
- **Source:** ADR-006 (prj-docs/02_architecture_and_decisions.md:148); doc 03 §3 (prj-docs/03_technology_stack.md:150)
- **Enforced by:** review:Does a different payload under an existing key return idempotency_conflict without modifying persisted state?
- **Gate:** G3

### BE-005 — Execute one atomic send transaction
- **Level:** MUST
- **Rule:** Each new send MUST execute one PostgreSQL transaction in this order: authorize conversation membership, update the conversation counter, insert the message, then update each member's event counter and insert `user_events` and outbox rows. The member loop MUST include the sender so other sender devices receive the event.
- **Why:** Authorization, durable storage and notification intent succeed or roll back together.
- **Source:** ADR-005 (prj-docs/02_architecture_and_decisions.md:138); doc 03 §4 (prj-docs/03_technology_stack.md:279); doc 02 §3.4 (prj-docs/02_architecture_and_decisions.md:104)
- **Enforced by:** review:Do transaction failure-injection checks leave no partial message/counter/event/outbox effects and include sender-device sync?
- **Gate:** G3

### BE-006 — Lock counters in one fixed order
- **Level:** MUST
- **Rule:** Send transactions MUST lock the conversation counter first, then member event counters sorted by `user_id`, holding row locks until commit or rollback.
- **Why:** Shared members across conversations cannot introduce inverted counter lock ordering.
- **Source:** ADR-014 (prj-docs/02_architecture_and_decisions.md:228); doc 03 §4 (prj-docs/03_technology_stack.md:288)
- **Enforced by:** review:Do concurrent sends across conversations sharing users acquire counters in the specified order?
- **Gate:** G3

### BE-007 — Allocate message order with the counter update
- **Level:** MUST
- **Rule:** `sequence_number` MUST come from `UPDATE conversation_counters SET last_sequence = last_sequence + 1 WHERE conversation_id = $1 RETURNING last_sequence` inside the send transaction, with `UNIQUE (conversation_id, sequence_number)` enforced.
- **Why:** Rollbacks undo counter increments and committed sends remain uniquely ordered.
- **Source:** ADR-014 (prj-docs/02_architecture_and_decisions.md:224); doc 03 §4 (prj-docs/03_technology_stack.md:332)
- **Enforced by:** review:Do 100 concurrent sends yield unique gapless sequences and does rollback undo the increment?
- **Gate:** G3

### BE-008 — Reject unsafe message sequence allocators
- **Level:** MUST NOT
- **Rule:** Message ordering MUST NOT use `MAX()+1`, PostgreSQL sequences or client timestamps in place of the per-conversation counter.
- **Why:** These alternatives race, leave sequence gaps or trust skewed clocks.
- **Source:** ADR-014 (prj-docs/02_architecture_and_decisions.md:225); doc 02 §3.1 (prj-docs/02_architecture_and_decisions.md:71)
- **Enforced by:** review:Does every message-order allocation use the conversation counter rather than MAX()+1, a database sequence or client time?
- **Gate:** G3

### BE-009 — Acknowledge only durable acceptance
- **Level:** MUST
- **Rule:** The server MUST emit `message.accepted` only after PostgreSQL durably commits the message, per-member events and outbox rows.
- **Why:** Acceptance remains true after a server crash.
- **Source:** doc 01 §3 principle 4 (prj-docs/01_project_plan.md:63); doc 03 §5 (prj-docs/03_technology_stack.md:340)
- **Enforced by:** review:Do crash-before-commit and crash-after-commit-before-ack checks prove acceptance cannot precede durable commit?
- **Gate:** G3

### BE-010 — Recover a concurrent duplicate after rollback
- **Level:** MUST
- **Rule:** A unique violation on the sender/key constraint from a concurrent duplicate MUST roll back the losing transaction before re-selecting the winning message. The server MUST apply the same payload comparison, returning the original acceptance for an identical payload or `idempotency_conflict` for a different payload.
- **Why:** Duplicate races cannot leave counter increments or bypass conflict detection.
- **Source:** ADR-014 (prj-docs/02_architecture_and_decisions.md:227); ADR-006 (prj-docs/02_architecture_and_decisions.md:146); doc 03 §4 (prj-docs/03_technology_stack.md:294)
- **Enforced by:** review:Do concurrent same-key sends with identical and different payloads roll back the loser and preserve the correct acceptance/conflict result?
- **Gate:** G3

### BE-011 — Push only to non-sender members
- **Level:** MUST
- **Rule:** The send transaction MUST insert `wake` outbox rows for every member, including the sender, and `push` outbox rows only for members other than the sender.
- **Why:** Other sender devices synchronize without notifying the sender of their own send.
- **Source:** doc 03 §4 (prj-docs/03_technology_stack.md:300)
- **Enforced by:** review:Does a send create wake rows for all members and no push row for the sender?
- **Gate:** G3

## Event log and sync

### BE-012 — Allocate one durable event sequence per user
- **Level:** MUST
- **Rule:** `user_events.event_seq` MUST be allocated by incrementing that user's `user_event_counters` row inside the same transaction as the event-producing change, enforcing uniqueness of `(user_id, event_seq)`. A global `BIGSERIAL` MUST NOT serve as the sync cursor.
- **Why:** An earlier allocated but later committed global ID could otherwise disappear behind a cursor.
- **Source:** ADR-015 (prj-docs/02_architecture_and_decisions.md:233); doc 03 §4 (prj-docs/03_technology_stack.md:301)
- **Enforced by:** review:Do concurrent commits preserve per-user event visibility without a global sequence cursor?
- **Gate:** G3

### BE-013 — Events contain references rather than message bodies
- **Level:** MUST NOT
- **Rule:** `user_events` MUST NOT duplicate message bodies; message events MUST carry pointers such as `message_id`, `conversation_id` and `sequence_number`.
- **Why:** Authoritative message data and deletion behavior stay in one store.
- **Source:** ADR-015 (prj-docs/02_architecture_and_decisions.md:237); doc 03 §4 (prj-docs/03_technology_stack.md:252)
- **Enforced by:** review:Do event schemas and emitted records contain pointers without message bodies?
- **Gate:** G3

### BE-014 — Page catch-up by the user's event cursor
- **Level:** MUST
- **Rule:** Sync MUST stream the authenticated user's events with `event_seq > cursor` in increasing event order in pages of at most 500 events, send `sync.caught_up` when caught up, then continue live delivery, except when catch-up or live delivery encounters an unknown persisted `event_type` or a row missing its required `conversation_id`. The server MUST detect either before emitting the affected page and re-read the authenticated user's committed `user_event_counters.last_event_seq` as `H` in that page transaction. If `H < offending_seq`, it MUST return an error requiring repair; otherwise it MUST clear the connection's last-sent position and wake subscription and return `sync.reset_required` carrying exactly `H`, without skipping the row, fabricating `Unknown`, or emitting affected-page events or a `caught_up` frame for that reset decision. Streaming resumes only after a new hello.
- **Why:** One bounded cursor covers changes across all conversations.
- **Source:** doc 02 §3.2 (prj-docs/02_architecture_and_decisions.md:86); doc 03 §3 (prj-docs/03_technology_stack.md:128); ADR-056
- **Enforced by:** review:Does catch-up across more than 500 events preserve cursor order, page bounds and the caught_up/live transition, and handle unrepresentable rows via ADR-056 reset without skipping or fabricating events?
- **Gate:** G3

### BE-015 — Reset cursors beyond the retained floor
- **Level:** MUST
- **Rule:** Sync MUST return `sync.reset_required` for a cursor older than the retained event floor under the 30-day event retention policy, rather than silently skipping missing events. Reset snapshots MUST capture the user's event head before snapshot collection so catch-up can resume from that head.
- **Why:** Expired cursors and concurrent snapshot changes cannot silently lose history.
- **Source:** ADR-015 (prj-docs/02_architecture_and_decisions.md:238); doc 02 §3.2 (prj-docs/02_architecture_and_decisions.md:89)
- **Enforced by:** review:Do expired-cursor and concurrent-snapshot checks prove reset_required and recovery from the pre-snapshot event head?
- **Gate:** G3

### BE-016 — Check membership on every conversation operation
- **Level:** MUST
- **Rule:** The server MUST validate conversation membership for every conversation operation, including sync materialization and read markers, with authorization tests for non-members, revoked devices and deleted users.
- **Why:** Possessing a cursor or message reference does not authorize access to conversation content.
- **Source:** doc 03 §6 (prj-docs/03_technology_stack.md:359)
- **Enforced by:** review:Do sync and read-marker authorization tests reject non-members, revoked devices and deleted users?
- **Gate:** G3

## Outbox

### BE-017 — Claim eligible rows in locked batches
- **Level:** MUST
- **Rule:** Publishers MUST claim outbox rows inside a transaction with `published_at IS NULL AND NOT dead AND next_attempt <= now()`, `ORDER BY id LIMIT 100 FOR UPDATE SKIP LOCKED`. Publishers MAY claim topics separately; `wake` claims retain the existing batch limit, and each `push` claim MUST use `LIMIT 1` in its own transaction, in place of `LIMIT 100`. All claims MUST retain the eligibility, ordering and `FOR UPDATE SKIP LOCKED` requirements above.
- **Why:** Parallel workers skip each other's claims and avoid retrying ineligible rows.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:155); doc 03 §4 (prj-docs/03_technology_stack.md:314)
- **Enforced by:** review:Do parallel publishers claim at most 100 eligible rows each while skipping locked, published, dead and future-attempt rows?
- **Gate:** G3

### BE-018 — Mark publication only after success
- **Level:** MUST
- **Rule:** A publisher MUST set `published_at` only after successful publication and commit the claim transaction; unpublished rows MUST remain recoverable after a worker crash. For `push` rows, successful publication MUST mean committing the durable per-device handover, or a documented no-attempt outcome, in the same transaction that sets `published_at`; provider acceptance and delivery MUST NOT be inferred from that timestamp. Consumers MUST tolerate duplicate or reordered wake-ups by reading the event log by cursor.
- **Why:** A crash between publication and marking can repeat a hint without losing durable data.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:155); doc 02 §6 (prj-docs/02_architecture_and_decisions.md:314); doc 03 §4 (prj-docs/03_technology_stack.md:324)
- **Enforced by:** review:Do publisher crash/restart checks recover unpublished rows and tolerate duplicate or reordered hints?
- **Gate:** G3

### BE-019 — Retry failed publication with backoff
- **Level:** MUST
- **Rule:** Failed outbox publication MUST increment `attempts` and move `next_attempt` to `now() + backoff`, rather than immediately spinning on the same row.
- **Why:** Dependency outages cannot become a tight retry loop.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:160); doc 03 §4 (prj-docs/03_technology_stack.md:325)
- **Enforced by:** review:Does a failed publication increment attempts and defer eligibility by the configured backoff?
- **Gate:** G3

### BE-020 — Dead-letter exhausted rows and alert
- **Level:** MUST
- **Rule:** A row exceeding the publisher's configured retry limit MUST enter dead-letter state (`dead = true`) and raise an alert, with outbox lag, attempts and dead-letter count exposed as metrics.
- **Why:** Exhausted notification work remains visible instead of disappearing silently.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:160); doc 03 §9 (prj-docs/03_technology_stack.md:417)
- **Enforced by:** review:Does exhausting the configured retry limit set dead, stop claims and produce metrics plus an alert?
- **Gate:** G3

### BE-021 — Clean up published rows under the retention policy
- **Level:** MUST
- **Rule:** Outbox cleanup MUST delete published rows after the 7-day retention period defined in `11_operations.md` (OPS rules), without treating unpublished rows as published retention candidates.
- **Why:** Notification intent survives outages while completed work has bounded storage.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:161); ADR-019 (prj-docs/02_architecture_and_decisions.md:278)
- **Enforced by:** review:Do retention-boundary checks preserve recent published rows and unpublished rows while cleaning eligible published rows?
- **Gate:** G3

### BE-022 — Outbox payloads are notification pointers
- **Level:** MUST NOT
- **Rule:** Outbox `wake` and `push` payloads MUST NOT carry message bodies; they MUST use small pointers such as user ID and event head.
- **Why:** Notification infrastructure neither duplicates authoritative content nor exposes it in push payloads.
- **Source:** ADR-007 (prj-docs/02_architecture_and_decisions.md:158); doc 03 §4 (prj-docs/03_technology_stack.md:306); doc 03 §6 (prj-docs/03_technology_stack.md:378)
- **Enforced by:** review:Do serialized wake and push payloads contain only notification pointers and no message content?
- **Gate:** G3

## Receipts

### BE-023 — Delivery is acknowledged per device and surfaced per user
- **Level:** MUST
- **Rule:** Delivery MUST be tracked by each device's acknowledged event cursor covering the message, with the user-level delivered signal emitted once on the first recipient-device acknowledgement.
- **Why:** Socket writes and push delivery do not prove recipient-device persistence.
- **Source:** ADR-016 (prj-docs/02_architecture_and_decisions.md:243); doc 02 §3.3 (prj-docs/02_architecture_and_decisions.md:97)
- **Enforced by:** review:Do multiple recipient-device acknowledgements produce one user-level delivered signal and none before an acknowledgement?
- **Gate:** G3

### BE-024 — Read cursors only advance
- **Level:** MUST
- **Rule:** Read state MUST be a per-user, per-conversation `last_read_sequence` cursor updated with `GREATEST(last_read_sequence, $n)`, rather than per-message receipt rows.
- **Why:** Delayed read markers cannot move another device's read state backward.
- **Source:** ADR-016 (prj-docs/02_architecture_and_decisions.md:243); doc 03 §4 (prj-docs/03_technology_stack.md:336)
- **Enforced by:** review:Do duplicate, reordered and concurrent read markers preserve the greatest cursor?
- **Gate:** G3

### BE-025 — Propagate read markers across a user's devices
- **Level:** MUST
- **Rule:** A read marker from one device MUST propagate to the user's other devices through the user event log.
- **Why:** Read state belongs to the user rather than one connection.
- **Source:** doc 02 §3.4 (prj-docs/02_architecture_and_decisions.md:106); ADR-015 (prj-docs/02_architecture_and_decisions.md:236)
- **Enforced by:** review:Does reading on one device advance the same conversation's read state on a second device after sync?
- **Gate:** G3

## WakeBus and presence

### BE-026 — WakeBus carries hints over durable sync
- **Level:** MUST
- **Rule:** Gateways MUST deliver by reading PostgreSQL `user_events` after the device cursor and treat WakeBus notifications as hints. WakeBus MUST start in-process, use Redis pub/sub when a second backend instance is needed, and add NATS JetStream only for justified durable stream consumers or replay requirements.
- **Why:** Lost or duplicate bus signals cannot change durable delivery correctness.
- **Source:** doc 02 §2 (prj-docs/02_architecture_and_decisions.md:48); ADR-009 (prj-docs/02_architecture_and_decisions.md:175)
- **Enforced by:** review:Does dropping or duplicating WakeBus hints preserve delivery through cursor sync and is any bus upgrade justified by the stated trigger?
- **Gate:** G3

### BE-027 — Poll every connected device for missed wake-ups
- **Level:** MUST
- **Rule:** Each gateway MUST run a safety poll every 15 seconds per connected device, skipping any comparison while no poll position exists, delaying and collapsing missed ticks during an active hello or page read, and otherwise running a head comparison and catch-up from the durable log when behind.
- **Why:** Redis loss and missed hints affect latency without losing messages.
- **Source:** doc 02 §2 (prj-docs/02_architecture_and_decisions.md:62); ADR-009 (prj-docs/02_architecture_and_decisions.md:177); ADR-057
- **Enforced by:** review:Does a dropped-hint or Redis-outage check prove that every connected device with a poll position catches up through the 15-second safety poll, and that a device without one recovers through its next `sync.hello`?
- **Gate:** G3

### BE-028 — Scope Redis subscriptions to locally connected users
- **Level:** MUST
- **Rule:** A Redis-backed gateway MUST subscribe to `user:{id}` when that user's first local device connects and unsubscribe when their last local device disconnects, using the same channel for control signals such as session revocation.
- **Why:** Per-user subscriptions avoid an external connection registry.
- **Source:** doc 02 §2 (prj-docs/02_architecture_and_decisions.md:59); ADR-009 (prj-docs/02_architecture_and_decisions.md:175)
- **Enforced by:** review:Do first-connect, additional-device and last-disconnect checks preserve one per-user subscription per gateway?
- **Gate:** G3

### BE-029 — Presence is expiring device state
- **Level:** MUST
- **Rule:** Redis presence MUST use `presence:{user_id}:{device_id}` with a heartbeat-refreshed TTL of 60 seconds, considering a user online if any device key exists. Presence MUST never be persisted and changes MUST be sent only to counterparts who are currently connected.
- **Why:** Presence can be reconstructed and cannot become an authoritative history.
- **Source:** ADR-049; doc 02 §4
- **Enforced by:** review:Do multi-device, expiry and restart checks enforce the 60-second TTL, no persistent presence and connected-counterpart-only updates?
- **Gate:** G3

## Async runtime and connection lifecycle

### BE-030 — Move blocking CPU work off async workers
- **Level:** MUST
- **Rule:** Argon2 password hashing and large serialization MUST run through `spawn_blocking` rather than on Tokio async worker threads.
- **Why:** CPU-heavy work cannot stall unrelated connections.
- **Source:** ADR-003 (prj-docs/02_architecture_and_decisions.md:128); doc 03 §6 (prj-docs/03_technology_stack.md:352); GOV
- **Enforced by:** review:Are all Argon2 and large-serialization call sites offloaded from async workers?
- **Gate:** G2

### BE-031 — Own and cancel every spawned task
- **Level:** MUST
- **Rule:** Every spawned server task MUST be tracked in a `JoinSet` and participate in `CancellationToken` shutdown, with task completion or failure observed and shutdown awaiting tracked tasks. Redis revocation tasks MUST obey ADR-054's connection, command, reconnect and recovery limits below.
- **Why:** Connection and worker teardown cannot leave detached tasks or hidden failures.
- **Source:** GOV; doc 04 §4 (prj-docs/04_repository_structure.md:216); ADR-054
- **Enforced by:** review:Does every spawn have an owning JoinSet and cancellation path with observed failures and an awaited shutdown, and do Redis revocation tasks meet ADR-054 limits?
- **Gate:** G2

ADR-054 bounds (required; no Redis implementation exists yet):

| Operation | Bound |
|---|---|
| Redis connection | 2-second timeout |
| Subscribe, unsubscribe, publish | 2-second command timeout |
| Reconnect | Exponential backoff starting at 1 second, capped at 30 seconds, full jitter within each cap |
| Recovery scheduling | At least 1 second between batch starts, with event-driven notification |
| Recovery batch | At most 100 sessions; 2 seconds total including pool acquisition |
| Subscription reconciliation | At most 100 subscribes and 100 unsubscribes per round |
| Retained zero-count users | When more than 5,000 wait, discard the Redis connection and start a new epoch |

Fifty batches for 5,000 sessions require at least 49 seconds between first and last starts, plus subscription and query completion time. The separate pre-expiry current check is governed by `09_security_privacy.md` (SEC rules).

### BE-032 — Bound every server channel
- **Level:** MUST NOT
- **Rule:** Server tasks MUST NOT use unbounded channels; each channel MUST declare a capacity and handle saturation without silently losing durable work.
- **Why:** A stalled consumer cannot allocate memory without a bound.
- **Source:** GOV; doc 03 §3 (prj-docs/03_technology_stack.md:172)
- **Enforced by:** review:Does every server channel have a finite capacity and a saturation path that preserves durable work?
- **Gate:** G2

### BE-033 — Disconnect overflowing outbound consumers
- **Level:** MUST
- **Rule:** Each WebSocket connection MUST have a bounded outbound buffer of 256 frames and close with code `4008` on overflow so the client reconnects and syncs.
- **Why:** Slow consumers cannot exhaust gateway memory or rely on silently dropped frames.
- **Source:** doc 03 §3 (prj-docs/03_technology_stack.md:129); doc 02 §6 (prj-docs/02_architecture_and_decisions.md:317)
- **Enforced by:** review:Does exceeding a 256-frame outbound buffer close the connection with 4008 and permit cursor catch-up?
- **Gate:** G2

### BE-034 — Drain connections on shutdown
- **Level:** MUST
- **Rule:** A draining server MUST stop accepting new work, attempt `4010` delivery when the sink remains usable, and await both the tracked WebSocket actor and socket-owner tasks. Every server WebSocket closure MUST use ADR-052's single 2-second deadline from the earliest close trigger or closing-set entry (normal scheduling latency excluded), stop inbound work and outbound scheduling immediately, interrupt pending writes, discard unsent queued items, and drop the socket/remove registry and closing-set ownership within that deadline without waiting for a peer response or restarting the deadline; forced transport drop satisfies closure when best-effort frame delivery cannot finish.
- **Why:** Bounds stalled-socket retention and drain while preserving best-effort reconnect guidance.
- **Source:** doc 02 §6 (prj-docs/02_architecture_and_decisions.md:321); doc 03 §3 (prj-docs/03_technology_stack.md:164); ADR-052; GOV
- **Enforced by:** review:Does shutdown reject new work, attempt 4010 when writable, enforce the shared 2-second closure deadline through socket-owner cleanup, and await both owned tasks?
- **Gate:** G2

## Data access and module boundaries

### BE-035 — Check SQLx queries and commit offline metadata
- **Level:** MUST
- **Rule:** PostgreSQL queries MUST use SQLx compile-time checked queries, with matching offline query metadata committed in `server/relay-server/.sqlx/` and verified by the SQLx offline query check in CI.
- **Why:** Query/schema drift fails before deployment even when CI uses offline compilation.
- **Source:** doc 03 §2 (prj-docs/03_technology_stack.md:47); doc 03 §10 (prj-docs/03_technology_stack.md:435); doc 04 §1 (prj-docs/04_repository_structure.md:86); GOV
- **Enforced by:** review:Are queries compile-time checked and matching server .sqlx metadata committed?; ci:sqlx-offline-query-check
- **Gate:** G2

### BE-036 — Bind SQL parameters
- **Level:** MUST
- **Rule:** SQL MUST be parameterized; request values MUST be bound as query parameters rather than interpolated into SQL text.
- **Why:** Untrusted payloads cannot alter a query's structure.
- **Source:** doc 03 §6 (prj-docs/03_technology_stack.md:381)
- **Enforced by:** review:Does every SQL call bind untrusted values rather than interpolate them?
- **Gate:** G2

### BE-037 — Paginate history by sequence cursor
- **Level:** MUST
- **Rule:** History queries MUST use `WHERE conversation_id = $1 AND sequence_number < $cursor ORDER BY sequence_number DESC LIMIT $n`, with the conversation sequence index; they MUST NOT use `OFFSET` pagination.
- **Why:** History page cost does not grow with the number of preceding rows.
- **Source:** doc 03 §4 (prj-docs/03_technology_stack.md:332); doc 03 §4 (prj-docs/03_technology_stack.md:335); GOV
- **Enforced by:** review:Do history queries use the indexed sequence cursor and contain no OFFSET pagination?
- **Gate:** G3

### BE-038 — Use UUIDv7 entity IDs and authoritative timestamps
- **Level:** MUST
- **Rule:** Server entity IDs MUST be UUIDv7 and timestamps MUST be server-assigned `timestamptz`; the internal outbox work-row ID retains the documented `bigserial` schema.
- **Why:** Server authority avoids trusting client clock skew while preserving the specified outbox schema.
- **Source:** doc 03 §4 (prj-docs/03_technology_stack.md:178); doc 03 §4 (prj-docs/03_technology_stack.md:264)
- **Enforced by:** review:Do entity ID generation and timestamp writes match UUIDv7/server timestamptz while preserving the outbox work-row ID schema?
- **Gate:** G2

### BE-039 — Preserve module ownership through transaction ports
- **Level:** MUST
- **Rule:** Backend changes MUST satisfy table ownership and module facade boundaries in `02_architecture.md` (ARC rules), carrying the same transaction handle through owning-module ports for cross-module send writes. Raw SQL into another module's tables MUST NOT replace those ports; the defined receipts update of `conversation_members.last_read_sequence` is the sole table-ownership exception.
- **Why:** The atomic send does not bypass the modular monolith's ownership boundaries.
- **Source:** ADR-004 (prj-docs/02_architecture_and_decisions.md:134); ADR-005 (prj-docs/02_architecture_and_decisions.md:138); GOV
- **Enforced by:** review:Do cross-module send writes use owner ports with the same transaction and transport calls use module facades under ARC rules?
- **Gate:** G2

## Migrations

### BE-040 — Keep one owner for PostgreSQL migrations
- **Level:** MUST
- **Rule:** PostgreSQL migrations MUST live only in `server/relay-server/migrations/`.
- **Why:** A single schema owner makes migration ordering unambiguous.
- **Source:** doc 04 §1 (prj-docs/04_repository_structure.md:85); doc 04 §4 (prj-docs/04_repository_structure.md:215)
- **Enforced by:** review:Are all PostgreSQL migrations owned exclusively by server/relay-server/migrations/?
- **Gate:** G2

### BE-041 — Append forward migrations without rewriting applied files
- **Level:** MUST NOT
- **Rule:** Migrations MUST NOT edit an applied migration or depend on destructive down-migrations for recovery; schema changes MUST be delivered as new forward-only migrations.
- **Why:** Existing installations and fresh databases must replay the same migration history.
- **Source:** GOV; doc 03 §10 (prj-docs/03_technology_stack.md:438)
- **Enforced by:** review:Does the migration diff append forward changes without modifying applied migrations or requiring destructive reversal?
- **Gate:** G2

### BE-042 — Preserve the previous release during schema changes
- **Level:** MUST
- **Rule:** Migrations MUST remain compatible with the previous release (N-1), and destructive changes MUST use expand/contract across two releases, except for the single ADR-050/051 combined auth/schema cutover. That exception MUST close live auth admission and drain auth/email tasks before installing client C on the owner phone and every used Mac executable, record installed builds/revisions and server revision and confirm exactly those installations, apply the forward migration/start the combined server once and smoke-test both installations before reopening; missing evidence or additional installations postpones reopening, failures require repair forward with auth unavailable (no old-server/global-uniqueness rollback), and fresh/N-1-schema forward migration tests remain required.
- **Why:** Old and new server processes coexist during rolling deployment.
- **Source:** doc 02 §6 (prj-docs/02_architecture_and_decisions.md:321); ADR-050; ADR-051; GOV
- **Enforced by:** review:Can N-1 run on the migrated schema with a two-release expand/contract plan, or does this single cutover meet all ADR-050/051 installation, auth-closure, evidence, migration-test and forward-repair conditions?
- **Gate:** G2

### BE-043 — Exercise both migration starting points in CI
- **Level:** MUST
- **Rule:** CI MUST apply migrations to a fresh PostgreSQL database and to the previous release schema.
- **Why:** Both new installation and upgrade failures are release blockers.
- **Source:** doc 03 §10 (prj-docs/03_technology_stack.md:438)
- **Enforced by:** review:Does CI evidence show migration success from both an empty database and the previous release schema?
- **Gate:** G2

## Errors and configuration

### BE-044 — Keep typed module errors and boundary context separate
- **Level:** MUST
- **Rule:** Libraries and server modules MUST use `thiserror` error enums; `anyhow` MUST be restricted to `main.rs`, `bootstrap.rs` and tests.
- **Why:** Typed failures remain available to use cases and transport mappings.
- **Source:** GOV
- **Enforced by:** review:Do library/module errors use thiserror and all anyhow uses stay in main.rs, bootstrap.rs or tests?
- **Gate:** G2

### BE-045 — Deny unchecked panics in non-test code
- **Level:** MUST NOT
- **Rule:** Non-test server code MUST NOT call `unwrap`, `expect` or `panic!`; Clippy `unwrap_used`, `expect_used` and `panic` MUST be denied.
- **Why:** Invalid state and dependency failures must become handled errors.
- **Source:** GOV
- **Enforced by:** lint:clippy::unwrap_used; lint:clippy::expect_used; lint:clippy::panic; review:Are all three lints denied for non-test server code?
- **Gate:** G2

### BE-046 — Map error frames to the documented catalog
- **Level:** MUST
- **Rule:** Error frames MUST carry `code`, `message` and `retryable` from the doc 03 §3 catalog: `invalid_frame`, `unsupported_version`, `unauthorized`, `forbidden` and `idempotency_conflict` are non-retryable; `rate_limited`, `unavailable` and `internal` are retryable, with bounded retries for `internal`. `rate_limited` MUST also set `retry_after_ms`; see `05_protocol.md` (PRO rules).
- **Why:** Clients can distinguish terminal failures from safe retry paths.
- **Source:** doc 03 §3 (prj-docs/03_technology_stack.md:140)
- **Enforced by:** review:Do frame mapping checks cover every catalog code with its exact retryable flag and rate-limit delay?
- **Gate:** G2

### BE-047 — Validate configuration and require explicit secrets
- **Level:** MUST
- **Rule:** Configuration MUST be validated at startup before accepting traffic; missing or invalid required secrets MUST fail startup rather than receive defaults, and secrets MUST remain outside source control and mobile binaries.
- **Why:** Misconfiguration cannot silently start a server with fallback credentials.
- **Source:** doc 03 §6 (prj-docs/03_technology_stack.md:380); GOV
- **Enforced by:** review:Do missing/invalid secret checks fail before serving traffic and are secrets absent from committed configuration and mobile binaries?
- **Gate:** G2

## Retention jobs

### BE-048 — Make cleanup jobs repeatable and bounded
- **Level:** MUST
- **Rule:** Event pruning, outbox cleanup and session cleanup MUST operate in bounded batches, and parked messages MUST NOT be auto-purged; see `11_operations.md` (OPS rules) for retention jobs.
- **Why:** Repeating or interrupting cleanup cannot corrupt state or require one unbounded transaction, and parked messages remain restorable under `ADR-022`.
- **Source:** ADR-019 (prj-docs/02_architecture_and_decisions.md:283); ADR-022; doc 03 §7 (prj-docs/03_technology_stack.md:391)
- **Enforced by:** review:Do interruption/restart and repeat-run checks prove each retention job is idempotent, batched, uses OPS retention values and never auto-purges parked messages?
- **Gate:** G7

### BE-049 — Expose retention progress and failures
- **Level:** MUST
- **Rule:** Each scheduled retention job MUST expose metrics showing progress and failures; see `11_operations.md` (OPS rules) for retention jobs.
- **Why:** Lifecycle enforcement must be verifiable rather than assumed from scheduling.
- **Source:** ADR-019 (prj-docs/02_architecture_and_decisions.md:283); ADR-022; doc 03 §7 (prj-docs/03_technology_stack.md:391)
- **Enforced by:** review:Do successful and failed job runs produce metrics that distinguish progress from stalled or failed cleanup?
- **Gate:** G7

## New decisions introduced by this file

- **BE-030:** Selects `spawn_blocking` for hashing and large serialization from ADR-003's allowed offloading options, following the final reviewer decision.
- **BE-031:** Requires `JoinSet` ownership and `CancellationToken` cancellation for every server task so shutdown observes completion and failure.
- **BE-032:** Extends bounded connection queues to every server channel so saturation cannot exhaust memory or silently lose durable work.
- **BE-034:** Ties graceful drain to tracked-task completion so connection closure cannot leave detached work.
- **BE-035:** Requires compile-time checked SQLx queries, making the offline-metadata CI requirement apply to every PostgreSQL query.
- **BE-037:** Prohibits all OFFSET history pagination, making the documented cursor approach mandatory even for small pages.
- **BE-039:** Applies the shared contract's table ownership, transaction-handle ports and receipts exception through the ARC rules without restating its ownership matrix.
- **BE-041:** Requires forward-only immutable applied migrations to keep upgrade history reproducible.
- **BE-042:** Requires N-1 compatibility and two-release expand/contract except for the bounded single ADR-050/051 auth/schema cutover.
- **BE-044:** Fixes `thiserror`/`anyhow` boundaries so module errors remain typed.
- **BE-045:** Denies the three panic-related Clippy lints in non-test code so errors remain recoverable.
- **BE-047:** Rejects missing or invalid required secrets without defaults so startup cannot hide unsafe configuration.
