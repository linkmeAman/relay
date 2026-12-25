Belongs to ADR-063; the ADR wins.

# Contact stops v1

This is a building plan for ADR-063, not a new accepted ADR. Route and field names below are proposed contracts for review; protocol documentation and fixtures must land before routes call the writer. ADR-063, ADR-065 and the governance rules govern implementation.

## 1. Product decisions

A refused send uses the app's existing failed state and texts **Not sent** and **Not sent · Tap for options**, with Try again and Delete; copy stays as it is today. The app does not show the server error text. For either person, including messages waiting when contact stops, keep the message in the sender's chat as failed. Never retry it automatically, including after unblocking. First resolve an uncertain earlier send by its idempotency key; an accepted message remains accepted. Keep drafts on both sides, including while the message box is unavailable.

Before blocking, confirm: “You and <name> can't message each other. The chat stays. They are not told.”

“They stop seeing new delivered and read marks from you.”

The blocker sees “You blocked <name>” and **Unblock** in place of the message box. Replace the box only after any running save or send has answered. First save the newest text through the message box, the draft's only reader and writer; if saving fails, keep the box and text visible and say it is not saved. An unknown send result remains resolvable: settle it before replacing the box, or keep it as the stored draft with its id and settle it after unblocking. Unblocking opens the draft through the same owner. Unblock needs no confirmation. If an independent end remains, do not present the chat as open. Settings has **Blocked people**, a server-backed list with unblock. Reporting an introduction also blocks, even without a chat. Taking back one's own message remains allowed during a stop, subject to existing authorization and ADR-022.

Block and unblock require a network connection. Show only server-confirmed state, never an optimistic change. If the answer is lost, read the summary again; until it succeeds, keep the last confirmed state and show that confirmation is pending. Refresh the blocked list for a chatless change. Failure leaves the action available to try again.

Today a non-member's socket send receives non-retryable `forbidden` with “not a member of conversation”. History returns HTTP 404 `not_found`; the list contains only the caller's chats, and there is no single-chat summary route. For sends, use the same non-retryable `forbidden` and neutral “Message not sent” body for both non-members and stopped members. Keep history and the new summary's non-member response as 404. Existing chat history stays available during a stop. Opening an existing chat by name and lookup stay unchanged; creating a new stopped chat returns the unknown-name 404.

## 2. Contract and enforcement

All routes require an active authenticated user. IDs are immutable user UUIDs. No route exposes another person's stops or reasons. Proposed JSON uses existing HTTP error shape `{ "code": ..., "message": ... }`:

| Route | Request and response |
|---|---|
| `PUT /v1/contacts/{user_id}/block` | Empty body; `204` after commit, including repeats. Reject self or malformed ID with `400 invalid_request`; unknown, deleted or unverified target gets `404 not_found`, as in name lookup. |
| `DELETE /v1/contacts/{user_id}/block` | Empty body; `204` after commit, including repeats. Self or malformed ID gets `400 invalid_request`; every other ID gets `204`, even without a block. Removes only the caller's block, never an end or another person's block. |
| `GET /v1/contacts/blocked?limit=50&cursor=...` | `{ "people": [{ "user_id": "…", "handle": "…" }], "next_cursor": "…" }`; omit cursor on the last page. Only the caller's blocks, including chatless ones. Newest first, then user ID; omit deleted people. Read each page in one statement. Stable opaque pagination; default 50, maximum 100, invalid limits or cursor `400 invalid_request`. |
| `GET /v1/conversations/{id}` | `{ "conversation": <summary> }` for a member; unknown and non-member both `404 not_found`. |

All operations use existing authentication and error handling: `401` for unauthenticated, `429` with `Retry-After` for rate limits, and `500 internal` on storage failure. Do not echo input in errors. Apply bounded request sizes; list pages are bounded as above. Today only login, registration and socket upgrade have limits. Add a shared PUT and DELETE limit of 30 changes per person per minute, returning `429` with `Retry-After`; this is a starting value. The introduction-report operation writes the report and caller's block atomically, using the same stop service, including for a chatless introduction; repeat reporting must not duplicate either effect.

The `RELAY_CONTACT_STOPS` switch defaults off and governs new stops; unblock and list always work. Every server that knows stops always includes `contact_state: { "blocked_by_me": false, "ended_by_me": false, "can_block": false }` in direct open, list, single read and reset summaries. The first two booleans reflect the caller’s stops; `can_block` reflects the switch. ADR-063 names the first two; `can_block` is a detail it leaves open: presence keeps its meaning, and the third value only narrows when Block is offered. Offer Block only when the object is present and `can_block` is true. When present, show an active block and Unblock whenever `blocked_by_me` is true, even when `can_block` is false. An absent object means an older server: show no controls and never overwrite stored state. A present object always replaces stored state. Never expose the peer’s state. Read stop rows and both peer receipt positions in one consistent snapshot. A creator's first stop freezes their delivered and read positions, including zero; additional stops by that creator copy them. True positions and the creator's unread count continue advancing. Suppress receipt events to the other person while frozen, without later replay; own read changes still reach own devices. Last-stop removal sends no receipt. The next moving receipt or summary can show the true position. Previously committed events remain replayable.

Version 1 adds an owner-only event: `{"version":1,"type":"event","payload":{"event_seq":1,"event_type":"contact.changed","conversation_id":"<uuid>"}}`. Emit it and a wake only on a committed change with a chat; never send a stop event or reason to the other person. Chatless changes use matching refresh. In one local transaction, advance the event cursor and persist a summary-fetch mark. Retry marked fetches independently of other events; clear a mark only when the corresponding summary is applied, without losing a newer mark. Resets preserve pending sends and restore state using ADR-056's bounded snapshot procedure.

For sends, check the idempotency key before locking and again under the pair lock before stops, deletion, sequence allocation or insertion. Accepted identical retries return acceptance; changed payloads conflict, subject to ADR-063's cross-chat exception. Refusals create no message, sequence, event or push. Once matching exists, stop writes and matching changes take the shared eligibility barrier first; until then there is no barrier to take. Use ADR-063's sorted pair lock and row order; receipts take no pair lock and check stops after the member lock, including in the later ack recompute. Stop, new-chat, matching, account deletion and push paths enforce ADR-063 and ADR-059, including each provider retry and reclaimed attempt.

## 3. Pull requests and rollout

Keep each PR near or under 400 handwritten changed lines; keep tests in the PR that introduces their behavior, and split only when each resulting PR remains safe. New stops remain off until every server enforces stops, understands the event and always fills summaries, and every app can read them. Never run mixed server versions after a stop can exist. Roll back only to a fully enforcing, event-reading, summary-filling release; otherwise keep sending off. Protocol fixtures below mean `docs/protocol/fixtures/`; ownership means the ARC-022 table list.

1. **Foundation:** Ownership: **yes**, add table to conversations under ARC-022. Fixtures: **no**.
   - **1a:** `server/relay-server/migrations/`, `modules/conversations/`, `infrastructure/postgres/`: add `contact_stops`, reverse index, pair lock, and reading and writing functions. Test keys, constraints and lock collisions. No route calls the writer.
   - **1b:** Add the stop writer and lock table rows in `modules/receipts/service.rs`. Take locks in ADR-063 order: pair, user rows, chat counter, creator's member row. Database tests use barriers against `sync.ack` and `conversation.read` in both orders, proving waiting and no deadlock. No route calls the writer before PR 6.
2. **Readers and wire:** `docs/protocol/`, `crates/relay-protocol/`, server sync and conversation adapters/routes. Add event specification and fixtures, event reader, three-boolean summary field on every capable server, and member-checked single-summary route. Test legacy decoding, an old app without the object, switch-off summaries with no stop rows, authorization and consistent snapshots. Writers off. Ownership: **no**. Fixtures: **yes**.
3. **Client reader:** Writers off. Ownership: **no**. Protocol fixtures: **no**.
   - **3a:** `relay-protocol` and `relay-network`: support the single-chat route.
   - **3b:** `relay-storage`: migration, state and fetch mark. Use the next free phone database migration after the chat date, planned `0006`. Add a fixture for the newest released schema at that time (CE-026) and test upgrades from every released schema.
   - **3c:** `relay-sync` and `relay-core`: persist and process fetch marks and state. Test cursor atomicity, consecutive changes, lost fetches, offline devices, resets and absent state never overwriting stored state.
   - **3d:** Bridge and app live source, only after the chat date is merged. Carry `contact_state` through `watchConversation` and `conversationSummaryProvider`. Include it in the `ConversationsChanged` comparison; test that changing only `contact_state`, including only `can_block`, produces exactly one announcement. Generate bridge bindings through the normal process.
4. **Send and chat enforcement:** messaging, conversations, `modules/users`, PostgreSQL adapters, socket transport and the command line client. Use user rows `FOR SHARE` and check deleted accounts. Change the CLI refused-send text to “Not sent.” Test send versus stop and receipt in both orders, send against account deletion, refresh and reset, concurrent accepted retries, duplicate keys across chats, retry after unblock and sequence continuity. Writers off. Ownership: **no**. Fixtures: **no**.
5. **Receipts:** receipts and PostgreSQL adapters. Test the stop's effect on receipts, including frozen zeros, stop versus ack and read in both orders, two-chat and password-reset cycles, independent freezes and replay. Writers off. Ownership: **no**. Fixtures: **no**.
6. **Stop API and lifecycle:** conversations, HTTP routes, `crates/relay-protocol/src/http.rs` and `docs/protocol/http-errors.md`. Add idempotent block/list/unblock, the shared change limit, owner event and wake. This PR does not wait for matching or account deletion. Report integration, deletion cleanup and the eligibility barrier are added by whichever change, matching or account deletion, lands later. Test switch-off unblock reaches a second device and clears its block, reciprocal and combined reasons, chatless blocks and pagination. Gate every new stop with `RELAY_CONTACT_STOPS`, leaving unblock and list available. Ownership: **no**. Fixtures: **yes**, for HTTP contracts.
7. **Screens and activation:** Ownership: **no**. Fixtures: **no**.
   - **7a:** Core and bridge calls. Add `forbidden` to the app error type so it is not unknown, without showing the reason. Refusals use the existing failed state.
   - **7b:** Block in chat info and the menu, with confirmation; test confirmation, unavailable network and lost answers.
   - **7c:** Message box row and drafts, only after the composer work with drafts is merged; test failed sends, saves, unknown results and that unblocking never sends a failed message by itself.
   - **7d:** Blocked people in settings; test the list and unblock.
   - **7e:** Switch on `RELAY_CONTACT_STOPS` last, after every server and app can read; test old apps remain server-enforced and test rollback to a fully enforcing release.

**Condition for push:** the push sender is built separately. It MUST NOT be switched on, once a stop can exist, before it checks stops directly before every provider request and stores the `blocked` skip reason (ADR-059, ADR-063). It carries its own tests for retries and reclaimed attempts.

Presence, typing, groups and attachments are outside this plan. Memes remains off until its separate decisions and release gates are satisfied.
