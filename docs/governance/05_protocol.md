# Protocol rules

**Scope:** Governs the Relay WebSocket wire protocol in `crates/relay-protocol/` and `docs/protocol/`, including single-source wire definitions, envelope structure, JSON encoding, versioning and compatibility, golden fixtures, frame/event/error/close catalogs, limits, heartbeats, backpressure, authentication, and the sync protocol sequence. Backend persistence and transaction rules live in [04_backend.md](04_backend.md) (BE rules); client storage and engine lifecycle rules live in [06_client_engine.md](06_client_engine.md) (CE rules); security policies live in [09_security_privacy.md](09_security_privacy.md) (SEC rules).

## Single source and crate ownership

### PRO-001 — Define wire contracts once in relay-protocol
- **Level:** MUST
- **Rule:** Envelope structs, frame type discriminants, `event_type` discriminants, error codes, WebSocket close codes, and protocol limit constants MUST be defined once in `crates/relay-protocol/` as shared Rust types and constants.
- **Why:** Guarantees client and server share identical wire serialization, codes, and limits without drift.
- **Source:** GOV
- **Enforced by:** ci:check_architecture.py; review:Are all wire structs, frame/error/close enums, and protocol limits defined only in relay-protocol?
- **Gate:** G0

### PRO-002 — Import wire contracts without redefinition
- **Level:** MUST NOT
- **Rule:** `relay-server`, `relay-core`, `relay-sync`, and `relay-network` MUST import wire types, codes, and limits from `relay-protocol` and MUST NOT redefine duplicate wire structs, frame/error/close enums, or limit constants.
- **Why:** Eliminates silent divergence between server validation and client framing.
- **Source:** GOV
- **Enforced by:** review:Do server and client crates import wire types and constants directly from relay-protocol without local duplicates?
- **Gate:** G0

### PRO-003 — Separate wire types from persistence models
- **Level:** MUST NOT
- **Rule:** `relay-protocol` wire types MUST NOT derive `sqlx` or `rusqlite` persistence traits or mirror PostgreSQL/SQLite row structures; database models MUST remain separate in `relay-server` and `relay-storage`.
- **Why:** Allows wire schemas and database schemas to evolve independently across releases.
- **Source:** doc 04 §4 item 6; doc 02 §7
- **Enforced by:** ci:check_architecture.py; ci:cargo-deny
- **Gate:** G0

### PRO-004 — Assert golden frame fixtures in client and server tests
- **Level:** MUST
- **Rule:** Golden JSON frame fixtures covering every MVP frame type and error payload MUST live in `docs/protocol/` and be asserted for round-trip serialization and deserialization by tests in both client (`relay-protocol`/`relay-sync`) and `relay-server` crates.
- **Why:** Catches unintended wire-format regressions on either side of the socket before merge.
- **Source:** doc 03 §3; doc 04 §3; doc 04 §4 item 11
- **Enforced by:** test:protocol-golden-fixtures; ci:cargo-test
- **Gate:** G2

### PRO-005 — Label golden fixture changes as compatibility events
- **Level:** MUST
- **Rule:** Any pull request that edits or removes an existing fixture in `docs/protocol/` MUST carry the `compat` PR label and document backward-compatibility impact for deployed clients.
- **Why:** Forces explicit compatibility review whenever an established wire example changes.
- **Source:** doc 04 §4 item 11; GOV
- **Enforced by:** ci:pr-label-compat; review:Does any diff under docs/protocol/ carry the compat label and explain client compatibility impact?
- **Gate:** G2

## Encoding and envelope structure

### PRO-006 — Use versioned JSON WebSocket text frames for MVP
- **Level:** MUST
- **Rule:** MVP application protocol traffic MUST use versioned UTF-8 JSON WebSocket text frames; binary wire encodings MUST NOT be added unless profiling demonstrates JSON is a bottleneck and an Accepted ADR authorizes the encoding (see `DEC-001`).
- **Why:** Prioritizes inspectability and debuggability in MVP while keeping binary optimization evidence-driven.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-golden-fixtures; review:Are all wire frames JSON text frames with no unapproved binary protocol?
- **Gate:** G2

### PRO-007 — Enforce the four-field envelope and event omission of request_id
- **Level:** MUST
- **Rule:** Client request and server response envelopes MUST contain top-level `version` (integer), `type` (string), `request_id` (UUID string), and `payload` (object); server-pushed `event` envelopes MUST contain `version`, `type` (`"event"`), and `payload`, and MUST NOT include `request_id`.
- **Why:** Establishes one uniform framing contract across request/response commands and unsolicited event pushes.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-golden-fixtures; test:envelope-validation
- **Gate:** G2

### PRO-008 — Echo request_id on responses and request-triggered errors
- **Level:** MUST
- **Rule:** Server response frames (such as `message.accepted`) and request-triggered `error` frames MUST echo the `request_id` of the originating client frame verbatim.
- **Why:** Lets clients correlate asynchronous responses and failures with in-flight requests reliably.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-roundtrip; test:ws-send-ack
- **Gate:** G2

### PRO-009 — Separate routing metadata from message content payload
- **Level:** MUST
- **Rule:** Protocol envelopes and dispatch logic MUST keep routing metadata (`version`, `type`, `request_id`, and pointer metadata such as `conversation_id`, `message_id`, `sequence_number`, `event_seq`) separate from message `body`/`content_type` so message payloads can become opaque ciphertext under E2EE without changing routing.
- **Why:** Preserves E2EE readiness so the server routes and orders frames without inspecting message text.
- **Source:** ADR-013; doc 03 §3
- **Enforced by:** review:Can message body become opaque ciphertext without altering envelope routing or event dispatch fields?
- **Gate:** G2

### PRO-010 — Use UUIDv7 wire IDs and server-assigned UTC timestamps
- **Level:** MUST
- **Rule:** Wire identifiers (`request_id`, `client_message_id`, `message_id`, `conversation_id`) MUST be UUIDv7 strings, and authoritative display timestamps on server frames (such as `created_at`) MUST be server-assigned RFC 3339 UTC timestamps rather than client clock values.
- **Why:** Ensures time-sortable globally unique identifiers and prevents client clock skew from corrupting ordering or display.
- **Source:** doc 03 §4; doc 02 §3.1
- **Enforced by:** test:protocol-golden-fixtures; test:server-timestamps
- **Gate:** G2

## Frame types, versioning, and compatibility

### PRO-011 — Restrict MVP traffic to the documented frame type catalog
- **Level:** MUST
- **Rule:** Protocol frames MUST use only the MVP frame types `auth.refresh`, `sync.hello`, `sync.caught_up`, `sync.reset_required`, `sync.ack`, `message.send`, `message.accepted`, `conversation.read`, `event`, `presence.update`, `error`, plus WebSocket-level `ping`/`pong`; adding a new frame type MUST update the `docs/protocol/` spec and golden fixtures in the same PR.
- **Why:** Prevents undocumented ad-hoc frame types from bypassing client/server compatibility checks.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-golden-fixtures; review:Do any added frame types include updated docs/protocol/ spec and golden fixtures in the same PR?
- **Gate:** G2

### PRO-012 — Restrict sync event_type values and carry pointers only
- **Level:** MUST
- **Rule:** Server-pushed `event` frames MUST carry `event_seq`, `event_type`, and entity pointer fields (without duplicated message bodies), using only `message.new`, `message.delivered`, `message.read`, `conversation.created`, `message.parked`, or `message.restored` (ADR-022 replaces `message.deleted`) unless a spec and fixture PR extends the catalog.
- **Why:** Keeps the per-user event stream lightweight, E2EE-ready, and deterministic across sync clients.
- **Source:** ADR-015; doc 03 §3; ADR-022
- **Enforced by:** test:protocol-golden-fixtures; test:sync-events
- **Gate:** G3

### PRO-013 — Keep additive wire changes on the same version
- **Level:** MUST NOT
- **Rule:** Additive wire changes (new optional payload fields or new `event_type` values) MUST NOT increment envelope `version`.
- **Why:** Allows backward- and forward-compatible rollouts without splitting clients across protocol versions.
- **Source:** doc 03 §3
- **Enforced by:** review:Does an additive optional field or new event_type keep the existing envelope version unchanged?
- **Gate:** G2

### PRO-014 — Ignore unknown fields and unknown event types
- **Level:** MUST NOT
- **Rule:** Wire types in `relay-protocol` MUST NOT use `#[serde(deny_unknown_fields)]`; clients and servers MUST ignore unknown JSON fields on incoming frames and unknown `event_type` values on `event` frames.
- **Why:** Guarantees rolling deployments and newer servers do not break older clients on additive changes.
- **Source:** doc 03 §3; GOV
- **Enforced by:** ci:grep-no-deny-unknown-fields; test:protocol-forward-compat
- **Gate:** G2

### PRO-015 — Bump version on breaking changes and support N and N-1
- **Level:** MUST
- **Rule:** Breaking wire changes (removing or renaming required fields, or changing field types or semantics) MUST increment envelope `version`, and `relay-server` MUST support both the current version (`N`) and previous version (`N-1`) over a documented deprecation window.
- **Why:** Prevents rolling updates or staggered mobile app upgrades from stranding active users.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-version-negotiation; gate-review:G7
- **Gate:** G2

### PRO-016 — Reject unsupported protocol versions with error then close 4003
- **Level:** MUST
- **Rule:** Clients MUST send their protocol `version` in `sync.hello`; when `version` is unsupported, `relay-server` MUST send an `error` frame with `code: "unsupported_version"` and then close the WebSocket with close code `4003`.
- **Why:** Gives the client an explicit diagnostic reason before stopping reconnect attempts and prompting an app update.
- **Source:** doc 03 §3
- **Enforced by:** test:ws-unsupported-version
- **Gate:** G2

## Error codes and WebSocket close codes

| Code | Retryable | Meaning |
|---|---|---|
| `invalid_frame` | No | Malformed or oversize frame |
| `unsupported_version` | No | Protocol version not supported |
| `unauthorized` | No | Missing/expired credentials |
| `forbidden` | No | Not a member of the conversation |
| `idempotency_conflict` | No | Same key, different payload |
| `rate_limited` | Yes | Slow down; `retry_after_ms` set |
| `unavailable` | Yes | Dependency down or draining |
| `internal` | Yes (bounded) | Unexpected server error |

| Close code | Meaning | Client action |
|---|---|---|
| `4001` | Token expired/unauthorized | Refresh token and reconnect; stop after three qualifying post-refresh failures (ADR-042) |
| `4002` | Session revoked | Sign out locally |
| `4003` | Protocol violation/unsupported version | Do not retry; prompt app update |
| `4008` | Slow consumer | Reconnect and sync |
| `4009` | Rate limited | Back off |
| `4010` | Server draining | Reconnect with jitter |
| `4012` | Replaced by a newer connection of this device | Stop automatic reconnect; retain credentials (ADR-040) |

ADR-052 applies to every server closure, including idle and peer-initiated closes: the applicable documented code is attempted when the sink remains usable, with best-effort delivery under the single 2-second deadline and transport-drop fallback required by `04_backend.md` (BE rules). Code meanings and client actions on receipt remain unchanged; this does not assign an idle-close code.

### PRO-017 — Conform error frames to the standard schema and code catalog
- **Level:** MUST
- **Rule:** Every `error` frame MUST carry `code` from the Error Codes table above, `message`, `retryable` matching that table's retryable flag, and `retry_after_ms` whenever `code` is `rate_limited`.
- **Why:** Ensures clients handle every server error deterministically without string-matching error messages.
- **Source:** doc 03 §3
- **Enforced by:** test:protocol-golden-fixtures; test:ws-error-codes
- **Gate:** G2

### PRO-018 — Honor error retryable flags, retry_after_ms, and bounded internal retries
- **Level:** MUST
- **Rule:** Clients MUST NOT automatically retry requests that fail with non-retryable codes (`invalid_frame`, `unsupported_version`, `unauthorized`, `forbidden`, `idempotency_conflict`), MUST wait at least `retry_after_ms` before retrying `rate_limited`, and MUST bound retries on `internal` errors per connection; a message that exhausts the bound stays in `pending_sends` and is resent after the next sync, never marked failed (ADR-010).
- **Why:** Prevents infinite client retry loops on permanent errors or server faults.
- **Source:** doc 03 §3; ADR-006
- **Enforced by:** test:sync-error-retry-policy
- **Gate:** G5

### PRO-019 — Close WebSockets only with documented private-range close codes
- **Level:** MUST
- **Rule:** Server-initiated protocol or session WebSocket closures MUST use only the private-range close codes (`4001`, `4002`, `4003`, `4008`, `4009`, `4010`, `4012`) matching their exact meanings in the Close Codes table above.
- **Why:** Maps every server disconnect cause to an unambiguous client recovery path.
- **Source:** doc 03 §3; ADR-040
- **Enforced by:** test:ws-close-codes
- **Gate:** G2

### PRO-020 — Execute the mandated client action for every close code
- **Level:** MUST
- **Rule:** Upon receiving a documented close code, the client MUST perform the table's action: `4001` refreshes the access token and reconnects, stopping automatic attempts after three qualifying post-refresh failures as specified in ADR-042; `4002` triggers local sign-out; `4003` stops retrying and prompts an app update; `4008` reconnects and syncs; `4009` applies backoff; `4010` reconnects with jitter; `4012` stops automatic reconnect without clearing credentials.
- **Why:** Prevents reconnect storms, stale revoked sessions, and futile retries on incompatible clients.
- **Source:** doc 03 §3; ADR-017; ADR-040; ADR-042
- **Enforced by:** test:network-close-code-actions
- **Gate:** G5

## Limits and pre-parse validation

| Item | Limit |
|---|---|
| Max frame size | 64 KiB |
| Max message body | 8 KiB |
| Sync page size | 500 events |
| Per-connection outbound buffer | 256 frames |
| Active devices per user | 5 |
| Frames per connection | 50/s sustained, burst 100 |

### PRO-021 — Reject frames over 64 KiB before JSON parsing
- **Level:** MUST
- **Rule:** `relay-server` MUST enforce the `64 KiB` (`65,536` bytes) maximum WebSocket frame size at the transport read layer before invoking JSON deserialization, returning `invalid_frame` or closing with `4003`.
- **Why:** Bounds per-connection memory allocation and protects JSON parsers from oversized payloads.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:ws-oversize-frame
- **Gate:** G2

### PRO-022 — Validate 8 KiB message body limit and types before persistence
- **Level:** MUST
- **Rule:** `relay-server` and `relay-protocol` MUST reject `message.send` payloads whose `body` exceeds `8 KiB` (`8,192` bytes) or whose field types fail validation with non-retryable `invalid_frame` before starting a database transaction.
- **Why:** Prevents oversized messages and malformed types from consuming database locks or transaction capacity.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:protocol-limits; test:ws-invalid-payload
- **Gate:** G2

### PRO-023 — Enforce 500-event sync page size and 5-device limit
- **Level:** MUST
- **Rule:** Sync catch-up pages MUST default to and not exceed `500` events per batch, and active registered devices per user MUST be capped at `5` (enforced at device registration per `09_security_privacy.md`, SEC rules).
- **Why:** Bounds catch-up batch latency and limits multi-device fan-out amplification.
- **Source:** doc 03 §3; doc 03 §6
- **Enforced by:** test:sync-pagination; test:device-limit
- **Gate:** G3

### PRO-024 — Bound outbound connection queues to 256 frames and close slow consumers with 4008
- **Level:** MUST
- **Rule:** Each WebSocket connection MUST buffer at most `256` outbound frames; when the queue overflows, `relay-server` MUST close the connection with close code `4008` so the client reconnects and syncs from its cursor.
- **Why:** Isolates slow clients so they cannot exhaust server memory, relying on durable `user_events` catch-up instead.
- **Source:** doc 03 §3; doc 02 §6
- **Enforced by:** test:ws-slow-consumer-4008
- **Gate:** G2

### PRO-025 — Respond to frame rate limits and close with 4009
- **Level:** MUST
- **Rule:** When inbound frames on a connection exceed the limits in `09_security_privacy.md` (SEC rules), `relay-server` MUST reply with `error` code `rate_limited` (`retry_after_ms` set), and MUST close the connection with `4009` on the second rejected frame on that connection before a refill admits a frame; an admitted frame resets the rejection streak, and per-user send throttling alone does not increment it.
- **Why:** Sheds abusive or buggy client loops before they degrade shared gateway throughput.
- **Source:** doc 03 §3; doc 03 §6; ADR-048
- **Enforced by:** test:ws-frame-rate-limit
- **Gate:** G4

## Heartbeats, timeouts, and reconnect

### PRO-026 — Send server WebSocket pings every 20 seconds
- **Level:** MUST
- **Rule:** `relay-server` MUST send a WebSocket-level `ping` frame every `20 seconds` on each open connection.
- **Why:** Keeps NAT/load-balancer mappings alive and drives timely liveness checks and presence TTL refreshes.
- **Source:** doc 03 §3; ADR-008
- **Enforced by:** test:ws-heartbeat-ping
- **Gate:** G2

### PRO-027 — Treat 45 seconds without any frame as a dead connection on clients
- **Level:** MUST
- **Rule:** `relay-network` MUST treat a connection as dead and initiate reconnect if `45 seconds` pass without receiving any WebSocket frame (`ping`, `pong`, or text frame).
- **Why:** Detects half-open mobile networks faster than OS TCP timeouts without false positives over two 20 s ping intervals.
- **Source:** doc 03 §3
- **Enforced by:** test:network-dead-connection-timeout
- **Gate:** G5

### PRO-028 — Close idle server connections after 60 seconds
- **Level:** MUST
- **Rule:** `relay-server` MUST close a WebSocket connection after `60 seconds` without receiving any inbound frame or `pong` from the client.
- **Why:** Reclaims leaked server connection slots and aligns with the 60-second Redis presence TTL.
- **Source:** doc 03 §3; ADR-008
- **Enforced by:** test:ws-idle-timeout
- **Gate:** G2

### PRO-029 — Use jittered exponential backoff (1 s base, factor 2, 60 s cap) with 30 s healthy reset
- **Level:** MUST
- **Rule:** Client reconnect delays MUST apply exponential backoff with base `1 s`, factor `2`, maximum cap `60 s`, and full jitter, resetting the backoff state only after `30 seconds` of healthy connection.
- **Why:** Prevents synchronized reconnect storms after server restarts or network outages.
- **Source:** doc 03 §3; doc 02 §6
- **Enforced by:** test:network-reconnect-backoff
- **Gate:** G5

### PRO-030 — Reconnect immediately once on background resume
- **Level:** MUST
- **Rule:** When the app resumes from background, `relay-network` MUST attempt one immediate reconnect without backoff delay, and fall back to the jittered exponential backoff schedule if that attempt fails.
- **Why:** Restores live delivery immediately on foregrounding while preserving storm protection if the network is still down.
- **Source:** doc 03 §3; ADR-018
- **Enforced by:** test:network-resume-reconnect
- **Gate:** G5

## WebSocket authentication and session control

### PRO-031 — Authenticate WebSocket upgrades via Bearer header or 30 s ticket
- **Level:** MUST
- **Rule:** Mobile clients MUST present `Authorization: Bearer <access token>` on the WebSocket HTTP upgrade request and MUST NOT pass tokens in URL query strings; browser or WebView clients MUST obtain a single-use `30-second` WebSocket ticket over HTTPS and present it on upgrade.
- **Why:** Prevents bearer tokens from leaking into HTTP access logs, proxies, and browser history.
- **Source:** ADR-017; doc 03 §6
- **Enforced by:** test:ws-upgrade-auth
- **Gate:** G2

### PRO-032 — Refresh access tokens in-band via auth.refresh within a 30 s grace window
- **Level:** MUST
- **Rule:** Clients MUST send an in-band `auth.refresh` frame before their `15-minute` access token expires; `relay-server` MUST allow a `30-second` grace period after expiry and close unrefreshed connections with `4001`. The grace MUST NOT extend work or delivery after ADR-054's pre-expiry current check fails or times out.
- **Why:** Avoids tearing down and re-handshaking healthy connections every 15 minutes.
- **Source:** ADR-017; doc 03 §6; ADR-054
- **Enforced by:** test:ws-auth-refresh
- **Gate:** G2

### PRO-033 — Close revoked device or session connections with 4002
- **Level:** MUST
- **Rule:** On device or session revocation notification, `relay-server` MUST immediately stop work on matching live WebSocket connections and initiate closure, attempting `4002` when the sink remains usable; delivery is best effort and forced transport drop satisfies closure within ADR-052's single 2-second deadline from the earliest close trigger or closing-set entry (normal scheduling latency excluded). Revoked credentials MUST be rejected on subsequent authentication or refresh, retaining the at-most-15-minute fallback when Redis is unavailable with ADR-054's PostgreSQL current check starting 3 seconds before expiry, a 1-second total timeout including pool acquisition, and work and delivery stopped on failure or timeout.
- **Why:** Stops compromised or removed devices from receiving new events or sending messages.
- **Source:** ADR-017; doc 02 §3.4; ADR-052; ADR-054
- **Enforced by:** test:ws-session-revocation-4002
- **Gate:** G2

## Sync, ordering, and delivery protocol sequence

### PRO-034 — Open every session with sync.hello carrying cursor and version
- **Level:** MUST
- **Rule:** Immediately after WebSocket connection and authentication (step 1 of `doc 02 §3.2`), the client MUST send `sync.hello` containing its local `event_cursor` and supported protocol `version` (step 2) before relying on live events.
- **Why:** Establishes the client's exact catch-up point and negotiates wire compatibility on every session.
- **Source:** doc 02 §3.2; doc 03 §3
- **Enforced by:** test:sync-handshake
- **Gate:** G3

### PRO-035 — Stream events in pages up to 500, emit sync.caught_up, then push live events
- **Level:** MUST
- **Rule:** Upon valid `sync.hello`, `relay-server` MUST stream events with `event_seq > event_cursor` in pages of up to `500`, send `sync.caught_up` when backlog replay finishes, and then continue pushing live events in strictly increasing `event_seq` order (step 3 of `doc 02 §3.2`). This requirement is subject to the unrepresentable-row reset and invariant-failure handling specified by ADR-056.
- **Why:** Delivers missed history and live updates over one ordered stream without missing the handoff boundary.
- **Source:** doc 02 §3.2; doc 03 §3; ADR-056
- **Enforced by:** test:sync-catchup-stream
- **Gate:** G3

### PRO-036 — Apply event batches atomically and acknowledge with batched sync.ack
- **Level:** MUST
- **Rule:** The client MUST apply each event batch and advance `local_event_cursor` in one atomic local transaction before sending batched `sync.ack` frames (step 4 of `doc 02 §3.2`), and event application MUST remain idempotent across crash replay.
- **Why:** Guarantees a crash between applying events and sending `sync.ack` replays safely without losing or duplicating state.
- **Source:** doc 02 §3.2; doc 03 §5
- **Enforced by:** test:sync-atomic-apply-and-ack
- **Gate:** G5

### PRO-037 — Discard non-contiguous event_seq and resync from local cursor
- **Level:** MUST
- **Rule:** If a received `event` frame has `event_seq` not equal to `local_event_cursor + 1`, the client MUST discard it and immediately request a resync from `local_event_cursor` via `sync.hello` (step 5 of `doc 02 §3.2`).
- **Why:** Prevents silent gaps or out-of-order state corruption if a frame is dropped or reordered.
- **Source:** doc 02 §3.2; doc 02 §6
- **Enforced by:** test:sync-gap-resync
- **Gate:** G5

### PRO-038 — Handle sync.reset_required with snapshot and pre-snapshot event head
- **Level:** MUST
- **Rule:** When `event_cursor` predates the server's 30-day retention floor, `relay-server` MUST respond with `sync.reset_required`; an unrepresentable row MUST trigger the ADR-056 reset when its head invariant holds, or an error requiring repair when it does not; the client MUST fetch a snapshot (conversation list and latest N messages per conversation), record the `event_seq` head captured before the snapshot began, and resume `sync.hello` from that head, except when ADR-056's two-attempt snapshot limit without intervening durable event progress is exhausted, on which the client MUST start no snapshot, advance no cursor, preserve state, and stop automatic sync until explicit retry or lifecycle resume.
- **Why:** Recovers long-offline clients safely without losing events committed while the snapshot is fetched.
- **Source:** doc 02 §3.2; ADR-015; doc 03 §5; ADR-056
- **Enforced by:** test:sync-reset-required
- **Gate:** G3

### PRO-039 — Resend pending messages after sync.caught_up and deduplicate echoes
- **Level:** MUST
- **Rule:** After `sync.caught_up`, the client MUST resend unacknowledged pending messages in local creation order using the preserved `client_message_id` (step 7 of `doc 02 §3.2`), and sending devices MUST deduplicate their own echoed `message.new` events by `message_id` and `client_message_id`.
- **Why:** Avoids duplicate sends on reconnect and reconciles messages already committed before an ack was lost.
- **Source:** doc 02 §3.2; doc 02 §3.4; ADR-006
- **Enforced by:** test:sync-pending-replay-dedup
- **Gate:** G5

### PRO-040 — Advance monotonic conversation.read cursors and derive delivery from sync.ack
- **Level:** MUST
- **Rule:** `conversation.read` frames MUST carry a monotonic per-user, per-conversation `last_read_sequence`, and `relay-server` MUST emit the user-level `message.delivered` event once when the first recipient device's `sync.ack` cursor covers the message.
- **Why:** Keeps read and delivery state compact, monotonic, and consistent across a user's devices.
- **Source:** doc 02 §3.3; ADR-016
- **Enforced by:** test:receipts-protocol
- **Gate:** G3

## New decisions introduced by this file

- **PRO-001:** Requires `crates/relay-protocol/` to be the single Rust source of truth for envelope types, frame/event/error/close enums, and limit constants.
- **PRO-002:** Prohibits server and client crates from duplicating or redefining wire types, codes, or protocol limits locally.
- **PRO-005:** Requires the `compat` PR label and explicit compatibility notes on any change to golden fixtures in `docs/protocol/`.
- **PRO-014:** Prohibits `#[serde(deny_unknown_fields)]` on `relay-protocol` wire types so unknown fields are ignored for forward compatibility.
