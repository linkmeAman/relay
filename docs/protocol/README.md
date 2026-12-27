# Protocol fixtures

The JSON fixtures are golden examples of version 1 wire frames from
`prj-docs/03_technology_stack.md` §3. Protocol tests deserialize and
serialize them to detect compatibility changes.

Changing or removing an existing fixture is a compatibility event: the PR
must carry the `compat` label and document its impact on deployed clients
(PRO-005).

## Push registration contract (ADR-041)

`PUT /v1/devices/current/push-address` takes `provider`, `type`, and `address` from the authenticated device. The supported values are `fcm` and `token`; the address is 1–4096 UTF-8 bytes. Three explicit nulls clear it. Missing fields, unknown fields and mixed nulls are invalid. The body limit is 8 KiB and success is `204` with no body. The sign-in response includes `push_enabled`; its absence means `false` for compatibility with older servers.

## Memes availability (ADR-065, ADR-069)

`GET /v1/matching/status` requires a bearer token and returns `{ "available": true }` only when the switch is on and the account is listed. Otherwise it returns `{ "available": false }`, without a reason. When the switch is on and the caller has an open membership (including when `available` is `false` for an unlisted or delisted account), the response also includes `"membership_id": "<uuid>"`; otherwise `membership_id` is omitted. While that membership has an open introduction, the response also includes `"introduction_id": "<uuid>"`, so that somebody who was taken off the list can still report it; it says nothing else about the introduction. A storage failure on status returns an error (`500 internal`), not an absent ID. Unknown fields are ignored. Status is limited to 60 requests per minute per account. The gate covers `/v1/matching` and every path beneath `/v1/matching/`, including unimplemented paths. Other than `GET /v1/matching/status`, they require authentication and return `403 matching_unavailable` when the switch is off or the account is unlisted. `DELETE /v1/matching/membership/{id}` and `POST /v1/matching/introductions/{id}/report` are taste-data routes: they require the global switch to be on (`RELAY_MATCHING`), not list membership. `POST /v1/matching/membership` is not a taste-data route even when `adult` is `false`.

Example (`GET /v1/matching/status`):
```json
{ "available": true, "membership_id": "019b0000-0000-7000-8000-000000000101", "introduction_id": "019b0000-0000-7000-8000-000000000301" }
```

## Memes membership, cards and answers (ADR-064, ADR-065, ADR-069)

`GET /v1/matching/pictures/{hash}` requires a bearer token and a 64-character lowercase hexadecimal hash. A successful response contains the picture bytes, `Content-Type: image/webp` or `image/jpeg`, and `Cache-Control: private, max-age=31536000, immutable`. An invalid hash returns `400`; an unavailable picture returns `404` without cache headers. The limit is 300 requests per minute per account.

Example: `GET /v1/matching/pictures/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa` returns `200` with `Content-Type: image/webp` and the picture bytes.

All routes under `/v1/matching/membership*` require a bearer token (user and device come only from the token) and enforce a 32 KB request body limit. Unknown wire enum values and malformed inputs return `400 invalid_request` without repeating user input. Per-account rolling limits: reads (`GET membership`, `GET cards`, `GET answers`) 120/min; changes (`PUT profile`, `PUT paused`, `PUT introductions`, `DELETE membership`) 30/min; answers (`PUT answers`) 60/min; joining (`POST membership`) 10/hr.

- `GET /v1/matching/membership` (`200`): returns the caller's open `membership` (if any), `newest` period ID (`null` if none), `refused` adult flag, and `answered` count (likes and passes in the open membership).
  ```json
  {
    "membership": {
      "id": "019b0000-0000-7000-8000-000000000101",
      "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "open", "humour_tags": ["dry"] },
      "introductions": true,
      "paused": false,
      "consent_version": "1",
      "generation": 0
    },
    "newest": "019b0000-0000-7000-8000-000000000101",
    "refused": false,
    "answered": 12
  }
  ```

- `POST /v1/matching/membership` (`200`, or `400 invalid_request` for bad profile/consent): explicit fields `after`, `adult`, `consent_version`, `introductions`, `profile` (no defaults; `profile: null` allowed only when `adult` is `false`). Returns `outcome`: `joined`, `refused`, or `stale`.
  Request:
  ```json
  {
    "after": null,
    "adult": true,
    "consent_version": "1",
    "introductions": true,
    "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "open", "humour_tags": ["dry"] }
  }
  ```
  Response:
  ```json
  {
    "outcome": "joined",
    "membership": {
      "id": "019b0000-0000-7000-8000-000000000101",
      "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "open", "humour_tags": ["dry"] },
      "introductions": true,
      "paused": false,
      "consent_version": "1",
      "generation": 0
    },
    "newest": null
  }
  ```

- `PUT /v1/matching/membership/{id}/profile` (`200` `Membership`, `409 stale` on outdated generation with differing value, `404 not_found` for foreign/closed ID):
  Request:
  ```json
  { "generation": 0, "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "friendship", "humour_tags": ["dry", "puns"] } }
  ```
  Response:
  ```json
  { "id": "019b0000-0000-7000-8000-000000000101", "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "friendship", "humour_tags": ["dry", "puns"] }, "introductions": true, "paused": false, "consent_version": "1", "generation": 1 }
  ```

- `PUT /v1/matching/membership/{id}/paused` (`200` `Membership`, `409 stale`, `404 not_found`):
  Request:
  ```json
  { "generation": 1, "paused": true }
  ```
  Response:
  ```json
  { "id": "019b0000-0000-7000-8000-000000000101", "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "friendship", "humour_tags": ["dry", "puns"] }, "introductions": true, "paused": true, "consent_version": "1", "generation": 2 }
  ```

- `PUT /v1/matching/membership/{id}/introductions` (`200` `Membership`, `409 stale`, `404 not_found`):
  Request:
  ```json
  { "generation": 2, "introductions": false }
  ```
  Response:
  ```json
  { "id": "019b0000-0000-7000-8000-000000000101", "profile": { "nickname": "alex", "city": "berlin", "language": "en", "intent": "friendship", "humour_tags": ["dry", "puns"] }, "introductions": false, "paused": true, "consent_version": "1", "generation": 3 }
  ```

- `DELETE /v1/matching/membership/{id}` (`204` including repeats, `404 not_found` for foreign ID; taste-data route allowed without list membership): empty response body (`204 No Content`).

- `GET /v1/matching/membership/{id}/cards?after={position}&limit={1..=50}` (`200`, `404 not_found` for foreign/closed ID, `400 invalid_request`): defaults `after=0`, `limit=50`.
  ```json
  {
    "cards": [{ "id": "019b0000-0000-7000-8000-000000000201", "position": 1, "description": "cat at desk", "picture": "0000000000000000000000000000000000000000000000000000000000000001" }],
    "next_after": null
  }
  ```

- `GET /v1/matching/membership/{id}/answers?after={card}&limit={1..=50}` (`200`, `404 not_found`, `400 invalid_request`): defaults `after` omitted, `limit=50`.
  ```json
  {
    "answers": [{ "card_id": "019b0000-0000-7000-8000-000000000201", "answer": "like", "tone": "so_me" }],
    "next_after": null
  }
  ```

- `PUT /v1/matching/membership/{id}/answers` (`200`, `404 not_found`, `401 unauthorized` if device revoked, `400 invalid_request`): at most 50 answers, each card once, `revision >= 1`.
  Request:
  ```json
  { "answers": [{ "card_id": "019b0000-0000-7000-8000-000000000201", "answer": "like", "tone": "so_me", "revision": 1 }] }
  ```
  Response:
  ```json
  { "results": [{ "card_id": "019b0000-0000-7000-8000-000000000201", "status": "saved" }] }
  ```

## Introductions (ADR-065, ADR-069)

These routes require a bearer token and enforce a 32 KB request body limit. Unknown wire enum values and malformed inputs return `400 invalid_request` without repeating user input. An introduction that is foreign or unknown is always the same `404 not_found`; so is the reply to a closed one. A closed introduction can still be reported until the clean-up removes it. Per-account rolling limits: `GET introduction` 60/min, `PUT reply` 30/min, `POST report` 30/min.

- `GET /v1/matching/introduction` (`200`, `404 not_found` without an open membership): exactly one of `introduction` and `reason` is set. `reason` is `switched_off`, `not_enough_answers` or `waiting`. `shared` holds up to three memes both people liked, `reply` is the caller's own answer (`interested`, `not_now` or `null`), and `conversation_id` appears once both were interested. Nothing tells the caller about the other person's answer before that.
  ```json
  {
    "introduction": {
      "id": "019b0000-0000-7000-8000-000000000301",
      "nickname": "sam",
      "shared": [{ "id": "019b0000-0000-7000-8000-000000000201", "position": 1, "description": "cat at desk", "picture": "0000000000000000000000000000000000000000000000000000000000000001" }],
      "closes_at": "2026-12-31T18:00:00Z",
      "reply": null
    },
    "reason": null
  }
  ```
  Without an introduction:
  ```json
  { "introduction": null, "reason": "waiting" }
  ```

- `PUT /v1/matching/introductions/{id}/reply` (`200`, `404 not_found`, `400 invalid_request`): the answer can be changed until there is a match or the introduction closes. `matched: false` never says why. After a match the same chat is returned whatever is sent; it is an ordinary direct conversation in both people's lists.
  Request:
  ```json
  { "reply": "interested" }
  ```
  Response:
  ```json
  { "matched": true, "conversation_id": "019b0000-0000-7000-8000-000000000401" }
  ```

- `POST /v1/matching/introductions/{id}/report` (`204` including repeats, `404 not_found`, `400 invalid_request`; taste-data route allowed without list membership): `reason` is `spam`, `harassment`, `underage`, `sexual`, `threat` or `other`. When blocking is available (`RELAY_CONTACT_STOPS`), it also blocks the other person. The first report counts; a repeat changes nothing. Empty response body (`204 No Content`).
  Request:
  ```json
  { "reason": "harassment" }
  ```

## `sync.hello` whole-author deletion capability (ADR-062)

The optional `whole_author_parked` field is `true` when this app build clears
all stored messages of a deleted author. A missing or null field means no, as
does `false`. "Deleting the own account" below says when the server requires it.

## Safety polling (`ADR-057`, `BE-027`)

Each connection starts a 15-second timer, phased by device ID. A poll position
exists only after that connection queues `sync.caught_up`; it starts at that
hello's head and advances as events are queued. A new valid hello or a reset
clears it. Without a position, a tick reads nothing and sends nothing; a
successful hello restores it. Poll catch-up sends events without another
`sync.caught_up` and does not refresh the inbound idle deadline.

With a position, a comparison starts within 15 seconds under prompt scheduling
when idle, or after an in-flight read and at most one waiting frame. Missed
ticks during a read collapse into one comparison. A storage error retains the
last queued position for the next tick. Query, page turns and socket writes can
take longer; this is not a 15-second delivery guarantee. Existing reset and
invariant-error handling applies. No wire format changes.

## `sync.reset_required` pre-snapshot head (`ADR-029`, `PRO-013`–`PRO-015`, `PRO-038`)

- **Capture timing:** The server captures the authenticated caller's committed
  per-user event head `H` (`user_event_counters.last_event_seq`, or `0` when
  no counter row exists) at the moment of the reset decision and carries that
  exact `H` into `sync.reset_required` (`payload.head = Some(H)`) without
  re-reading the counter while encoding the frame. Because `H` is captured
  before any snapshot HTTP request begins, events committed concurrently
  before, during, or after snapshot reads are replayed when the client resumes
  `sync.hello` from `H`.
- **Missing-head handling:** `payload.head` is `Option<EventSeq>` (additive on
  protocol version `1`). An absent `head` field or JSON `null` decodes to
  `None` (never `0`), whereas an explicit `0` decodes to `Some(EventSeq(0))`
  for an empty event log. When `head` is `None`, an upgraded client must not
  substitute `0`, its previous cursor, a snapshot maximum, or a post-snapshot
  head; it must keep local synced state, cursor, and `pending_sends` intact,
  suspend snapshot completion, and surface that recovery requires a server
  upgrade.
- **Rollout matrix (version `1` N/N-1 wire compatibility):**

| Pair of releases | Wire compatibility | Reset behavior |
|---|---|---|
| Previous client, upgraded server | Yes (`PRO-014` ignores unknown `head` field) | Previous client behavior remains; extension cannot add missing client logic. |
| Upgraded client, previous server | Yes (empty payload defaults to `head: None`) | No safe head available; keep local synced state, cursor, and `pending_sends` intact and suspend snapshot completion until server upgrade. |
| Upgraded client, upgraded server | Yes (`head: Some(H)`) | Client retains `H`, fetches snapshot, atomically replaces synced state while preserving `pending_sends`, stores `H`, and resumes `sync.hello` from `H`. |

Deploy head-emitting servers before enabling client snapshot recovery.

### Reset past an event that cannot be sent (`ADR-056`, `BE-014`, `PRO-038`)

- **Cause:** a page of the event log holds an event with an unknown stored type
  or without a conversation. The server sends no event of that page and no
  `sync.caught_up`. It answers `sync.reset_required`, to a `sync.hello` with its
  `request_id` and during live delivery without one, and then sends no events
  until the next `sync.hello`.
- **Head:** the server reads the counter again after it found the event, in the
  same transaction, and carries exactly that value `H`. `H` is never lower than
  the event, so a client that resumes from `H` does not meet it again.
- **Broken counter:** if the counter is lower than the event, no head is safe.
  The server answers the `internal` error instead. Clients retry it with
  backoff, but only a repair of the data ends it; the server log has the user,
  the event sequence and the reason `counter_behind_event`.
- **Client limit (`ADR-056` item 5):** at most two snapshot attempts, failed
  ones included, without a contiguous event that raises the saved cursor in
  between. Every client in this repository has this limit: on the third reset
  the phone stops with `ConnectionFailed` and `relay listen` exits, retaining
  session and cursor. Retry, lifecycle resume, or a new CLI run starts fresh.
- **Rollout:** no message changes. Deploy this server only when every client in
  use, phone and CLI, has the limit; a client without it can repeat snapshots
  without end. Also, before this server is deployed, no CLI built from tag
  `v0.1.1` may be in use, because it ignores `H` and can repeat the reset, and
  this count must be 0:

  ```sql
  SELECT count(*) FROM user_events WHERE conversation_id IS NULL
     OR event_type NOT IN ('message.new','message.delivered','message.read','message.parked','conversation.created','contact.changed');
  ```

  This type list applies to servers with the parked-event reader. Older servers reset on a stored `message.parked`; servers before the contact-state release also reset on `contact.changed`. Do not write either event while a server unable to read it can serve. Once a stop can exist or a `contact.changed` event is stored, do not roll back to a server before the contact-state release (ADR-063, Rollout). Once a `message.parked` event is stored, roll back only to a server that reads it (ADR-062).

## `unsupported_version` error from a newer server (`PRO-016`, `TST-012`)

`fixtures/ws/error_unsupported_version.json` is intentionally envelope
version `2`, not a version-1 golden: it is the frame a future server sends
an older client before closing with `4003`. The current client decoder
rejects every other version mismatch, but must recognise this one frame —
identified only by `type: "error"` and `payload.code` exactly
`"unsupported_version"`, read as that minimal shape and nothing more — and
keep reading so the following close `4003` maps to
`WsError::UnsupportedVersion` (update required, no retry). A mismatched
frame of any other type or code is still rejected as `Decode`.

## Close code `4012`: replaced by a newer connection of this device (`ADR-040`, `PRO-015`, `PRO-019`, `PRO-020`, `CE-043`)

Close codes travel in the WebSocket close frame, not in a JSON envelope, so
they have no golden fixture. `relay_protocol::CloseCode` is the single table;
its tests pin every number (`ws_close_codes_match_protocol_table`).

- **Meaning:** `4012` (`CloseCode::ConnectionReplaced`) closes a connection that
  a newer connection of the same user and device replaced. It is not a
  revocation: `4002` stays the only sign-out close.
- **Client action:** `relay-network` decodes it to `WsError::Replaced`. The core
  driver stops in `SyncState::Replaced` (bridge state `replaced`) with no
  refresh and no automatic reconnect, and keeps the credentials, cursor and
  pending sends. Ordinary chat reads and sends never restart it; an explicit
  reconnect (`chat_reconnect`) or a lifecycle resume (`PRO-030`) does. The CLI
  prints `replaced`, exits with status 3 and keeps the saved session.
- **Server behavior & rollout:** `relay-server` closes a replaced
  connection with `4012` (or `4002` if a revocation reaches it before the
  close-commit lock decision, `ADR-040`) and finishes every WebSocket closure
  within 2 seconds (`ADR-052`). Under the `ADR-040` rollout gate, `4012` is
  emitted in production only after every phone and CLI in use is upgraded to
  handle `4012` (do not assume those upgrades have happened yet), or a verified
  version-aware rollout is in place. See the [rollout runbook](../runbooks/connection-replacement-rollout.md).
  With a verified rollout, this is additive on envelope version `1` (`PRO-013`):
  no frame, field or existing close code changes meaning.

## Close code `4001`: bounded recovery (`ADR-042`, `PRO-020`, `CE-043`)

`4001` (or an upgrade `401`) still refreshes the access token and reconnects.
The first rejection only asks for a refresh. Each later rejected connection
attempt that used a token from a completed HTTPS refresh (the client's own, or
an in-band or external rotation) counts once; at three the core driver stops in
`SyncState::ConnectionFailed` (bridge state `connection_failed`) and keeps the
credentials, cursor and pending sends. Transport errors neither count nor reset.
Only `sync.caught_up`, a lifecycle resume or an explicit retry (`chat_reconnect`)
resets the count; an upgrade, a refresh, a send or a retry timer never does.
A rejected refresh and `4002` still sign out, and `4003` still asks for an
update. The CLI `listen` applies the same rule to socket rejections (trying an
already-rotated token before refreshing, and retrying transient refresh failures
with bounded reconnect backoff without counting or resetting), gives HTTP-read
`401`s (`history` and `snapshot`) their own consecutive bound of three reset by
`sync.caught_up`, and prints `connection failed` and exits with status 4 on
either bound; a new invocation is the explicit retry. No wire format changes.

## Receipt actor, summary cursors, and server receipt writers (`ADR-053`, `PRO-013`, `PRO-014`, `PRO-040`)

- **`Event.actor_id`** is an optional field on WebSocket `event` frames
  (envelope version `1`). On receipt events (`message.delivered`,
  `message.read`) it names the acting user; on a whole-author `message.parked`
  event it names the deleted author. The fixtures
  `fixtures/ws/event_message_delivered.json` and
  `fixtures/ws/event_message_read.json` show the schema. The server populates
  this field when writing `message.delivered` and `message.read` events.
- **`ConversationSummary` receipt cursors** are optional HTTP response fields:
  `last_read_sequence` (the caller's read cursor), `peer_delivered_sequence` and
  `peer_read_sequence` (the peer's cursors in a direct conversation), shown in
  `fixtures/http/conversation_list_response_with_cursors.json`. The server
  projects them on `POST /v1/conversations/direct` and `GET /v1/conversations`
  from `conversation_members` (reporting `0` when unconfirmed). An absent cursor
  means the server did not report it: the client engine then keeps the value it
  confirmed before, or `0` if there is none.
- **Receipt frame handling (`sync.ack`, `conversation.read`):**
  - Success sends **no** reply frame (`PRO-011`). An advancing `conversation.read`
    is confirmed to every conversation member (including the caller's own
    devices) via the `message.read` event; an equal or lower read produces no
    event and confirms through the summary cursor.
  - Malformed payload, missing `request_id`, non-object payload, above-head ack
    cursor (`InvalidCursor`), or above-head read sequence
    (`InvalidReadSequence`) replies with `invalid_frame` (echoing `request_id`
    when present).
  - Unknown conversation or non-member on `conversation.read` replies with
    identical `forbidden` (`SEC-014`).
  - Stale ack cursor (`ResetRequired { head }`) stops live event streaming
    until the next `sync.hello` and replies with `sync.reset_required` carrying
    that exact `head`.
  - Revoked device or deleted user closes the WebSocket with `4002` (`PRO-033`,
    `SEC-011`, `SEC-037`). A missing or unowned device (broken invariant) logs
    an error and closes the WebSocket with `4001` (`PRO-019` catalog meaning:
    unauthorized).
  - Storage failure replies with retryable `internal` and keeps the socket open.
- **`conversation.read`** has no success reply. The client engine keeps a read
  position as unconfirmed, and sends it again after every catch-up, until an own
  `message.read` event or a summary reports it, or the server rejects it for good.
  A position the server already has creates no event, so after sending one the
  engine requests one conversation-list
  page, at most once per connection and conversation. A server that ignores the
  frame leaves the position unconfirmed on the client.
- **Receipt repair:** older builds move past receipt events without storing them.
  When the engine finds that such a build moved its event cursor, it reads the
  whole conversation list and takes over the reported cursors. The repair is done
  when the server reported all three cursors for every conversation and the list
  contained every stored conversation. Until then the engine tries again once on
  every new connection and once after a refresh of the access token on a live
  connection. A refresh during a repair brings no further attempt. A stored
  conversation missing from the list therefore costs one full list load each time.
- **Own reads from other devices:** a reported `last_read_sequence` above the
  local read position raises that position too, and never lowers it.
- **N/N-1 compatibility:** all four fields are additive. Older clients ignore
  them (`PRO-014`), newer clients read a missing or `null` field as `None`, and
  `None` is omitted on serialization, so existing wire bytes stay identical. See
  [receipt-writers-rollout.md](../runbooks/receipt-writers-rollout.md) for
  deployment prerequisites.

## Whole-author parked events (ADR-062)

`fixtures/ws/event_message_parked.json` shows a whole-author notice: a
`message.parked` event with a conversation ID, the deleted author's `actor_id`,
and the conversation's last `sequence_number` at cleanup, but no `message_id`.
The sequence marks the boundary for applying the notice and prevents an older
history response from restoring text; `event_seq` is the separate sync cursor.
An event with a `message_id` keeps its single-message meaning.

Deploy readers to every serving server before enabling a writer. Before the first
event, stop older clients from syncing and require them to update: they can
advance their cursor without clearing saved text. Once an event is stored, do
not roll back to a server that cannot read it.

## Deleting the own account (ADR-062, ADR-070)

`POST /v1/me/deletion` with a bearer token and `{ "password": "…" }` deletes the account of the caller. The password is the current one, entered again. The request names no account.

| Status | Body | Meaning for the app |
|---|---|---|
| `200` | `{ "status": "deleted" }` | The account is deleted. Remove the local data and sign out. Cleaning up on the server goes on. |
| `202` | `{ "status": "in_progress" }` | The server could not confirm the outcome. Say so, and don't send the request again by itself. |
| `401` | `invalid_credentials` | The password was wrong; nothing was deleted. |
| `401` | `unauthorized` | The sign-in is not valid any more. This is no proof that the account is deleted. |
| `403` | `deletion_unavailable` | This server does not offer deletion; nothing was deleted. |
| `404` | none | The server is older than this route; the same as `deletion_unavailable`. |
| `429` | `rate_limited` | Too many tries, with `Retry-After`. |

A lost answer is ambiguous in the same way as `202`. Answers carry `Cache-Control: no-store`. The app never saves or logs the password (`SEC-001`).

While a server offers deletion, it closes the connection of an app whose `sync.hello` does not carry `whole_author_parked: true`, with the `unsupported_version` error and `4003` ("update required"), before it sends any event. From the first deletion on, this stays so even if deletion is switched off.

## Contact state and changes (ADR-063)

`PUT /v1/contacts/{user_id}/block` creates a block when enabled; `DELETE /v1/contacts/{user_id}/block` removes only the caller’s block. Both require authentication and an empty body and return an empty `204` after commit, including repeats. Self and malformed IDs return `400 invalid_request`. PUT returns `404 not_found` when disabled or when the target is unknown, deleted, or unverified. DELETE returns `204` for any other ID, even when no block exists. Together these routes admit 30 requests per caller per rolling minute; excess requests receive `429 rate_limited` with `Retry-After`.

`GET /v1/contacts/blocked` returns `{ "people": [{ "user_id", "handle", "name_hidden" }], "next_cursor" }` (omitting `next_cursor` on the last page) for the caller's own blocks newest first then user ID ascending, excluding deleted users, with `limit` 1–100 (default 50) and opaque `cursor` (`400 invalid_request` on invalid parameters), regardless of `RELAY_CONTACT_STOPS`. `name_hidden` is true when the two people have no direct conversation; in that case `handle` is an empty string. An absent `name_hidden` means false for compatibility.

`GET /v1/conversations/{id}` returns `{ "conversation": <summary> }` to a member; unknown conversations and non-members both receive `404 not_found`. Authentication and malformed IDs follow the history route.

A direct conversation summary includes `peer.deleted: true` when the peer is deleted; the field is omitted otherwise. A missing field means the peer is not known to be deleted, and a client keeps a deletion mark once seen. A deleted peer's `handle` is a placeholder derived from its UUID and must not be shown. See `fixtures/http/conversation_deleted_peer_response.json`.

A capable server includes `contact_state` in each direct conversation summary. `blocked_by_me` and `ended_by_me` describe only the caller's stops; `can_block` says whether new blocks are available. When the object is absent, the server is older: show no controls and never overwrite stored state.

The owner-only `contact.changed` event points to the conversation and carries no reason; the other person receives nothing. An app fetches the summary after receiving it. Older apps ignore the event.

Servers before this release reset on a stored `contact.changed`. Do not write this event while such a server can serve. Once a stop can exist or such an event is stored, do not roll back to a server before this release (ADR-063, Rollout).

Refused `message.send` requests (unknown conversation, non-member, stopped contact, or deleted user) receive an identical non-retryable `forbidden` error with text `"Message not sent"`. `conversation.read` keeps `"not a member of conversation"`.

### Reporting from a chat (ADR-072)

`POST /v1/conversations/{id}/report` requires a bearer token and accepts `{"reason":"spam"}`; the other reasons are `harassment`, `underage`, `sexual`, `threat`, and `other`. It returns `200 {"blocked":true}` when the caller's block exists, or `false` when no caller block exists (including for a deleted or unverified peer). It stores no messages. Repeats leave one unhandled report and restore the block if needed. Unknown, foreign, and non-direct chats return the same `404`; unknown reasons return `400`. The endpoint returns `404` when `RELAY_CONTACT_STOPS` is off. Limits are 10 per hour and 30 per day per account, including repeats and requests rejected after authentication with `400` or `404`; requests refused with `429` do not count against the day window. Limits are per process and return `429`. Update every serving process and the matching round command before enabling the switch.

A direct summary's `contact_state.can_report` is true while the switch is on, including for blocked or deleted peers. It is omitted when false; older clients ignore it and missing means false to newer clients.
