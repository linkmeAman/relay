# ADR-053: Receipt Event Actor and Cursor Representation

- **Status:** Accepted
- **Date:** 2026-12-23
- **Deciders:** project owner, 2026-12-23 (owner rule: accept when Claude, codex and codex2 agree; they agreed after a recorded multi-round review)

## Context

`prj-docs` §3.3, `ADR-015`, `ADR-016`, `ADR-027`, `ADR-032`, `BE-023`–`BE-025`, and `PRO-040` define cursor-based delivery/read semantics, monotonic per-user `last_read_sequence`, local unread state, and `conversation.read`. Three representation gaps remain in the current code:
1. `relay_protocol::Event` (`crates/relay-protocol/src/lib.rs:118-131`) and `user_events` (`server/relay-server/migrations/0002_chat.sql:46-54`) carry no `actor_id`, so a user's other devices cannot distinguish their own `message.read` event from the peer's.
2. `ConversationSummary` (`crates/relay-protocol/src/http.rs:367-379`) exposes no receipt cursors (`ADR-027` §Revisit deferred them), preventing HTTP snapshots and CLI `history` from reading `last_read_sequence` and peer receipt positions.
3. `conversation_members` (`0002_chat.sql:19-25`) stores `last_read_sequence` but no delivery cursor, `user_event_counters` (`0002_chat.sql:41-44`) records no pruned-floor boundary, and SQLite `conversations` (`0002_read_state.sql`) lacks peer receipt and synced-read cursors.

## Decision

1. **Optional `actor_id` on `Event` and `user_events`:** Add `#[serde(default, skip_serializing_if = "Option::is_none")] pub actor_id: Option<UserId>` to `relay_protocol::Event` (envelope version `1`, `PRO-013`/`PRO-014`) and nullable `actor_id uuid` (without a foreign key; receipt writers derive the actor from the authenticated user and validate conversation membership, and `ADR-022` retains user tombstones, so valid historical actor IDs remain resolvable) to `user_events`. Receipt events (`message.delivered`, `message.read`) set `actor_id` to the acting user; non-receipt and legacy rows keep `None`.
2. **Optional receipt cursors on `ConversationSummary`:** Add `last_read_sequence`, `peer_delivered_sequence`, and `peer_read_sequence` (all `Option<SequenceNumber>`, `#[serde(default, skip_serializing_if = "Option::is_none")]`) to `relay_protocol::http::ConversationSummary` (`PRO-013`), representing the caller's `last_read_sequence` and the peer's delivery/read cursors in `direct` conversations. An absent cursor means the server did not report it; clients retain any previously confirmed cursor, or use `0` if none exists. Clients reuse `ADR-032`'s `last_read_sequence` without a second unread state.
3. **Server and client receipt cursor storage:** Add `conversation_members.last_delivered_sequence bigint NOT NULL DEFAULT 0` (written via `conversations` port, preserving `ARC-023`), `user_event_counters.pruned_before_seq bigint NOT NULL DEFAULT 0` (owned by `sync`; the greatest `event_seq` pruned from a contiguous prefix, inclusive; `0` means none), and client SQLite `conversations.{peer_delivered_sequence, peer_read_sequence, synced_read_sequence}` (`INTEGER NOT NULL DEFAULT 0`, with `synced_read_sequence` initialized to `0` or the server's `last_read_sequence`, never the local read cursor; a stored `0` means nothing is confirmed yet).

## Consequences

- **Positive:** Keeps wire additions optional on version `1` (`PRO-013`/`PRO-014`), separates client local-read intent from server-confirmed read state, and gives server delivery/pruning and snapshot recovery explicit durable cursors.
- **Negative:** Adds nullable/defaulted columns to PostgreSQL and SQLite tables and optional fields to `Event` and `ConversationSummary`.
- **Rollout limits:** Every server must be able to read receipt events before any server writes them. Once receipt rows exist, rollback is limited to the readers-only release, because older servers reject these event types and fail affected sync reads.
- **Older versions:** Older clients ignore the added fields, and an idle older client may confirm delivery late. Older servers ignore `conversation.read`, so clients keep unconfirmed read intent. An older client binary refuses the upgraded SQLite schema (`CE-024`).

## Alternatives considered

- **Separate HTTP `/receipts` endpoint:** Adds extra round trips on snapshot reset and CLI `history` and duplicates `ConversationSummary` lookups.
- **Infer `message.read` actor from local `messages`:** Fails when the referenced message is older than the client's 50-message reset snapshot.
- **Foreign key on `user_events.actor_id`:** Creates a lock-order inversion with `confirm_password_reset` (`users` -> `devices`) when `sync.ack` locks `devices` before inserting `user_events`.

## Revisit when

Group conversations (`kind != 'direct'`), conversation blocking/leaving, or a read-receipt privacy setting are added, or users are hard-erased.

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-011`), `02_architecture.md` (`ARC-022`–`ARC-024`), `04_backend.md` (`BE-006`, `BE-012`–`BE-025`, `BE-042`), `05_protocol.md` (`PRO-012`–`PRO-014`, `PRO-040`), `06_client_engine.md` (`CE-028`–`CE-033`, `CE-038`).
