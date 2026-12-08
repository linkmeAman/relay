# ADR-027: Increment 1b Chat HTTP Surface

- **Status:** Accepted (by the project owner, 2026-12-08)
- **Date:** 2026-12-08
- **Deciders:** project owner

## Context

`prj-docs/03_technology_stack.md` §3 defines Relay's WebSocket framing contract (`message.send`, `message.accepted`, `sync.hello`, `sync.caught_up`, `sync.reset_required`, `sync.ack`, `conversation.read`, `event`, `error`), and `ADR-015` / `PRO-012` define the per-user sync event types (`conversation.created`, `message.new`, `message.delivered`, `message.read`, `message.parked`, `message.restored`). However, neither `prj-docs/` nor existing `Accepted` ADRs specify the HTTP endpoints required by `relay-cli` (Increment 1b) and later `relay-core` / `apps/mobile` (Increment 2) to:

1. Open or retrieve a 1:1 (`direct`) conversation with a peer by handle (`POST /v1/conversations/direct`),
2. List the authenticated caller's conversations (`GET /v1/conversations`), and
3. Page backward through a conversation's message history (`GET /v1/conversations/{id}/messages`)—both for terminal/UI scrollback and for `sync.reset_required` snapshot recovery (`PRO-038`, `prj-docs/02_architecture_and_decisions.md` §3.2).

Per `AGENTS.md` rule 10 and `DEC-001`–`DEC-004`, endpoints and wire contracts not settled in `prj-docs/` or `Accepted` ADRs must be proposed in a `Proposed` ADR before code or `relay-protocol` changes build on them.

This proposal is constrained by:
- Existing `/v1` HTTP JSON conventions and fixed error catalog (`docs/protocol/http-errors.md`, `crates/relay-protocol/src/http.rs`, `GET /v1/users/by-handle/{handle}`),
- Chat schema `server/relay-server/migrations/0002_chat.sql` (`conversations.direct_key`, `conversation_counters`, `conversation_members`, `messages`, `user_event_counters`, `user_events`, `outbox_events`),
- Durable send path and lock-ordering rules (`docs/design/g3-send-path.md`, `ADR-014`, `ADR-015`, `BE-005`–`BE-016`, `BE-037`, `BE-038`),
- Parked deletion (`ADR-022`, `SEC-049`), E2EE-ready `bytea` storage (`ADR-013`, `SEC-035`, `SEC-036`), and
- Single-source wire definitions and forward compatibility (`PRO-001`–`PRO-004`, `PRO-010`, `PRO-013`, `PRO-014`, `PRO-022`).

## Decision

Adopt the following HTTP surface under `/v1` for 1:1 chat bootstrap, conversation listing, and message history pagination (binding once `Accepted` by the project owner):

### 1. Authentication and error catalog reuse

- Every endpoint below requires `Authorization: Bearer <access token>` validated with the existing PASETO v4.public verifier plus indexed non-revoked session and non-deleted user check (`SEC-004`, `SEC-014`, `SEC-015`). Missing/invalid/expired tokens, revoked sessions/devices, or deleted callers return **`401 unauthorized`**.
- All error responses reuse the existing `{ "code": "<snake_case>", "message": "..." }` body and `HttpErrorCode` catalog (`docs/protocol/http-errors.md`):
  - `400 invalid_request`: malformed JSON, invalid handle syntax, self-conversation attempt, malformed UUID path parameter, or out-of-range/invalid pagination parameters (`limit`, `before`, `cursor`). Fixed messages never echo user input (`SEC-001`).
  - `401 unauthorized`: authentication failure.
  - `404 not_found`: unknown, deleted, or unverified target user (`POST /v1/conversations/direct`), or unknown/non-member conversation (`GET /v1/conversations/{id}/messages`).
  - `500 internal`: unexpected server/storage failure (generic fixed message, cause logged server-side only).
- **No new `HttpErrorCode` variants are added.** Once accepted, `docs/protocol/http-errors.md` extends the endpoint list for these existing codes.

### 2. `POST /v1/conversations/direct` — Open or get a 1:1 conversation

- **Request body:** `{ "handle": "<string>" }`.
  - Parse `handle` using existing handle rules (ASCII lowercased, `^[a-z0-9_]{3,32}$`; `ADR-023`). Invalid syntax returns `400 invalid_request`.
- **Peer validation (no enumeration):**
  - Look up the target user by normalized handle. If the target does not exist, has `deleted_at IS NOT NULL`, or has `email_verified_at IS NULL`, return **`404 not_found`** uniformly (identical behavior to `GET /v1/users/by-handle/{handle}`).
  - If the resolved target `user_id` equals the authenticated caller's `user_id`, return **`400 invalid_request`** (self-conversations are disallowed).
- **Canonical key and idempotent get-or-create:**
  - Compute `direct_key = "{lower_uuid}:{higher_uuid}"` (lowercase hyphenated UUID strings sorted lexicographically; `0002_chat.sql`).
  - If a conversation with `direct_key` already exists, return **`200 OK`** with `{ "conversation": ... }` and emit no `user_events` or `outbox_events` rows.
  - If none exists, execute one PostgreSQL transaction:
    1. Generate a UUIDv7 `conversation_id` in Rust (`BE-038`).
    2. Insert into `conversations (id, kind, direct_key)` with `kind = 'direct'`. If a concurrent request wins on `UNIQUE (direct_key)`, roll back, re-select the winning conversation, and return **`200 OK`** with `{ "conversation": ... }`.
    3. Insert `conversation_counters (conversation_id, last_sequence = 0)` and both `conversation_members` rows (`caller` and `peer`).
    4. For both members ordered strictly by `user_id` (`BE-006`, `ADR-014`), allocate `event_seq` via `INSERT INTO user_event_counters (user_id, last_event_seq) VALUES ($1, 1) ON CONFLICT (user_id) DO UPDATE SET last_event_seq = user_event_counters.last_event_seq + 1 RETURNING last_event_seq` (`BE-012`), insert `user_events` with `event_type = 'conversation.created'` (`conversation_id = $conv`, `message_id = NULL`, `sequence_number = NULL`; `ADR-015`, `PRO-012`), and insert an `outbox_events` row with `topic = 'wake'` and `payload = jsonb_build_object('event_head', :ev)` (`BE-011`, `BE-022`; Increment 1b writes `'wake'` rows only).
    5. Commit and return **`201 Created`** with `{ "conversation": ... }`.
- **Response body (`200` and `201`):**
  ```json
  {
    "conversation": {
      "id": "019b0000-0000-7000-8000-000000000100",
      "kind": "direct",
      "peer": {
        "user_id": "019b0000-0000-7000-8000-000000000010",
        "handle": "bob_1"
      },
      "last_sequence": 0,
      "created_at": "2026-12-08T12:00:00Z"
    }
  }
  ```
  `created_at` is a server-assigned RFC 3339 UTC timestamp (`PRO-010`, `BE-038`).

### 3. `GET /v1/conversations` — List the caller's conversations

- **Query parameters (optional):** `?limit=<1..=100>&cursor=<opaque>` (default `limit = 50`, max `limit = 100`). `limit < 1`, `limit > 100`, non-integer `limit`, or malformed `cursor` returns `400 invalid_request`.
- **Ordering and bounded keyset pagination:**
  - Returns only conversations where the caller is present in `conversation_members` (`BE-016`, `SEC-014`).
  - Ordered by latest activity descending: `COALESCE(latest_message.created_at, conversations.created_at) DESC, conversations.id DESC`, bounded to `limit` items without `OFFSET` (consistent with `BE-037` and `prj-docs/03_technology_stack.md` §4 line 334).
  - Fetches `limit + 1` rows; when an additional row exists, encodes its keyset `(activity_at, conversation_id)` into `next_cursor` so clients can page deterministically across >100 conversations.
- **Response body (`200 OK`):**
  ```json
  {
    "conversations": [
      {
        "id": "019b0000-0000-7000-8000-000000000100",
        "kind": "direct",
        "peer": {
          "user_id": "019b0000-0000-7000-8000-000000000010",
          "handle": "bob_1"
        },
        "last_sequence": 42,
        "created_at": "2026-12-08T12:00:00Z"
      }
    ]
  }
  ```
  (`"next_cursor": "..."` is included only when another page exists; `skip_serializing_if = "Option::is_none"`).

### 4. `GET /v1/conversations/{id}/messages` — Page conversation history

- **Path and query parameters:**
  - `{id}` must be a valid UUID (`ConversationId`); invalid syntax returns `400 invalid_request`.
  - `?before=<seq>&limit=<n>`: `before` is optional (`u64 >= 1`; `before = 0` or non-integer returns `400 invalid_request`). `limit` is optional (default `50`, valid range `1..=100`; out-of-range or non-integer returns `400 invalid_request`).
- **Authorization (`BE-016`, `SEC-014`, `SEC-015`):**
  - Caller must be a member of `{id}` in `conversation_members`. If `{id}` does not exist or the caller is not a member, return **`404 not_found`** uniformly (no conversation existence leak).
- **Cursor pagination (`prj-docs/03` §4 line 335, `BE-037`):**
  - Uses the `UNIQUE (conversation_id, sequence_number)` index with no `OFFSET`:
    - When `before` is omitted: `WHERE conversation_id = $1 ORDER BY sequence_number DESC LIMIT $limit + 1`.
    - When `before` is provided: `WHERE conversation_id = $1 AND sequence_number < $before ORDER BY sequence_number DESC LIMIT $limit + 1`.
  - Messages are returned newest-first (`sequence_number` descending). If `limit + 1` rows are returned, the extra row is truncated and `next_before` is set to `Some(last_returned_message.sequence_number)` so the next request with `?before=<next_before>` fetches strictly older messages; otherwise `next_before` is `null`.
- **Parked messages (`ADR-022`, `SEC-049`):**
  - When `messages.parked_at IS NOT NULL`, `parked` is `true` and **`body` is omitted** from the JSON object (`None` with `skip_serializing_if = "Option::is_none"`). The server never returns parked message bodies; clients render `"Message deleted"`.
  - When `messages.parked_at IS NULL`, `parked` is `false` and `body` is present.
- **Response body (`200 OK`):**
  ```json
  {
    "messages": [
      {
        "id": "019b0000-0000-7000-8000-000000000200",
        "sequence_number": 42,
        "sender_id": "019b0000-0000-7000-8000-000000000010",
        "sender_device_id": "019b0000-0000-7000-8000-000000000020",
        "client_message_id": "019b0000-0000-7000-8000-000000000030",
        "content_type": "text/plain",
        "body": "Hello",
        "created_at": "2026-12-08T12:00:05Z",
        "parked": false
      }
    ],
    "next_before": 41
  }
  ```

### 5. Wire body encoding, size limits, and WS-only sending

- **Body encoding and size limit:** Server persistence stores `messages.body` as `bytea` with `messages.content_type` (`0002_chat.sql`, `ADR-013`, `SEC-035`). On the wire for MVP, `content_type` is `"text/plain"` and `body` is a UTF-8 JSON string (matching `relay_protocol::MessageSend`), encoded to/decoded from UTF-8 bytes at the server persistence boundary. Payload validation enforces `relay_protocol::limits::MAX_BODY_BYTES` = **`8_192` bytes (8 KiB)** (`prj-docs/03` §3 & §6, `PRO-022`, `SEC-031`; WS frames additionally capped at `MAX_FRAME_BYTES` = `65_536` bytes per `PRO-021`).
- **Sending remains WS-only (`message.send`):** No HTTP `POST /v1/conversations/{id}/messages` endpoint is added. Per `prj-docs/03` §3, `docs/design/g3-send-path.md`, `PRO-008`, `PRO-011`, and `PRO-039`, message submission uses `message.send` over `/v1/ws` with `request_id` correlation, `message.accepted` durable commit confirmation, `SEC-020` / `PRO-025` rate limiting, and `sync.caught_up` pending-send replay. Keeping send on WebSocket avoids duplicating the send transaction, idempotency, and retry state machine across two transports and prevents split-brain retry behavior between REST retries and WS `pending_sends` replay.

### 6. Exact `relay_protocol::http` additions (to apply if `Accepted`)

Under `PRO-001`–`PRO-004` and `PRO-014` (no `sqlx`/`rusqlite` derives; no `#[serde(deny_unknown_fields)]`), accepting this ADR authorizes adding the following to `crates/relay-protocol/src/http.rs` (plus golden HTTP fixtures in `docs/protocol/fixtures/http/`):

- **In `relay_protocol::http::paths`:**
  ```rust
  pub const DIRECT_CONVERSATIONS: &str = "/v1/conversations/direct";
  pub const CONVERSATIONS: &str = "/v1/conversations";
  pub const CONVERSATION_PREFIX: &str = "/v1/conversations/";
  pub const CONVERSATION_MESSAGES_SUFFIX: &str = "/messages";

  pub fn conversation_messages_path(id: ConversationId) -> String {
      format!("{CONVERSATION_PREFIX}{id}{CONVERSATION_MESSAGES_SUFFIX}")
  }
  ```
- **In `relay_protocol::http`:**
  ```rust
  #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
  #[serde(rename_all = "snake_case")]
  #[non_exhaustive]
  pub enum ConversationKind {
      Direct,
      #[serde(other)]
      Unknown,
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct DirectConversationRequest {
      pub handle: String,
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct ConversationPeer {
      pub user_id: UserId,
      pub handle: String,
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct ConversationSummary {
      pub id: ConversationId,
      pub kind: ConversationKind,
      pub peer: ConversationPeer,
      pub last_sequence: SequenceNumber,
      pub created_at: String,
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct DirectConversationResponse {
      pub conversation: ConversationSummary,
  }

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct ConversationListResponse {
      pub conversations: Vec<ConversationSummary>,
      #[serde(default, skip_serializing_if = "Option::is_none")]
      pub next_cursor: Option<String>,
  }

  #[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct MessageSummary {
      pub id: MessageId,
      pub sequence_number: SequenceNumber,
      pub sender_id: UserId,
      pub sender_device_id: DeviceId,
      pub client_message_id: ClientMessageId,
      pub content_type: String,
      #[serde(default, skip_serializing_if = "Option::is_none")]
      pub body: Option<String>,
      pub created_at: String,
      pub parked: bool,
  }
  // Manual fmt::Debug on MessageSummary MUST redact `body` (`SEC-001`, matching LoginRequest/RegisterRequest).

  #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
  pub struct ConversationMessagesResponse {
      pub messages: Vec<MessageSummary>,
      #[serde(default)]
      pub next_before: Option<SequenceNumber>,
  }
  ```

*(Note on `conversation.created` WS sync payload: `0002_chat.sql` defines `user_events.message_id` and `user_events.sequence_number` as nullable so `conversation.created` rows leave them `NULL`; when WS `event` emission for `conversation.created` is wired, `relay_protocol::Event` will make `message_id` and `sequence_number` `Option` fields under additive `PRO-013` rules.)*

## Consequences

- **Positive:** Gives `relay-cli` (Increment 1b) and `relay-core` / `apps/mobile` (Increment 2) a complete, single-source HTTP contract for opening 1:1 chats, listing active conversations, and cursor-paging history (including `sync.reset_required` snapshots); reuses `HttpErrorCode` without new error variants; preserves `not_found` anti-enumeration and non-member hiding; enforces `ADR-022` parked-body omission and `SEC-001` `Debug` redaction; keeps message sending on one durable WS path (`message.send`).
- **Negative:** Adds three authenticated HTTP endpoints and corresponding golden fixtures (`PRO-004`) to maintain; `GET /v1/conversations` ordering by latest activity requires an indexed join/subquery or denormalized activity sort key as conversation counts per user grow; returning `body` as UTF-8 JSON strings assumes MVP `"text/plain"` payloads (future binary/ciphertext payloads under `ADR-013` will use base64 or a typed encoding per `content_type`).

## Alternatives considered

- **WebSocket-only conversation open, list, and history frames:** Adding `conversation.open`, `conversation.list`, and `history.fetch` WS frames instead of HTTP endpoints. Rejected because it introduces new MVP frame types outside `prj-docs/03` §3 (`PRO-011`), forces one-shot CLI commands and random-access history scrollback through stateful socket sessions and the 256-frame outbound buffer (`PRO-024`), and diverges from the existing REST pattern (`GET /v1/users/by-handle/{handle}`, `GET /v1/devices`).
- **GraphQL endpoint for conversations and message history:** Rejected because Relay standardizes on typed `axum` REST JSON endpoints + `relay-protocol` (`ADR-003`, `ADR-025`), and GraphQL would introduce unapproved schema/query dependencies (`DEC-007`, `SEC-043`), complicate query cost bounding, and bypass `PRO-001`–`PRO-004` golden fixture guarantees.
- **REST `POST /v1/conversations/{id}/messages` send endpoint (or dual HTTP + WS send):** Rejected because `prj-docs/03` §3 and `docs/design/g3-send-path.md` mandate WS `message.send` / `message.accepted` with `request_id` correlation, `SEC-020` / `PRO-025` rate limits, and `PRO-039` reconnect replay; dual send paths duplicate transaction/idempotency code and risk divergent client retry semantics.

## Revisit when

- Group conversations (`kind != "direct"`) are introduced, requiring multi-member lists rather than a single `peer` summary (`PRO-013` / `PRO-015`).
- Increment 3 (`ADR-022` account deletion tombstone UI) exposes `"Deleted user"` / released-handle state on `ConversationPeer` for existing conversations whose peer deleted their account.
- Increment 4 (`ADR-016` read receipts) adds additive `last_read_sequence` / unread-count fields to `ConversationSummary` (`PRO-013`).
- `ADR-013` E2EE is enabled (`DEC-025`), changing `content_type` and `body` wire encoding to opaque ciphertext without changing routing or cursor pagination (`PRO-009`, `SEC-035`, `SEC-036`).

## Related rules

- `docs/governance/01_decision_governance.md` (`DEC-001`, `DEC-002`, `DEC-003`, `DEC-004`, `DEC-009`, `DEC-010`, `DEC-011`)
- `docs/governance/04_backend.md` (`BE-005`, `BE-006`, `BE-011`, `BE-012`, `BE-015`, `BE-016`, `BE-022`, `BE-036`, `BE-037`, `BE-038`)
- `docs/governance/05_protocol.md` (`PRO-001`, `PRO-002`, `PRO-003`, `PRO-004`, `PRO-008`, `PRO-009`, `PRO-010`, `PRO-011`, `PRO-012`, `PRO-013`, `PRO-014`, `PRO-021`, `PRO-022`, `PRO-024`, `PRO-025`, `PRO-038`, `PRO-039`)
- `docs/governance/09_security_privacy.md` (`SEC-001`, `SEC-004`, `SEC-014`, `SEC-015`, `SEC-016`, `SEC-020`, `SEC-030`, `SEC-031`, `SEC-035`, `SEC-036`, `SEC-049`)
