# ADR-032: Chat List Summary Fields, Local Unread Counts, and Conversation Lookup

- **Status:** Accepted (owner, 2026-12-09); Superseded by [ADR-043](ADR-043-storage-recovery-policy.md) (only the clause in §5 that all `storage_*` codes map to `storage`: `storage_recovery_blocked` gets its own text once it is built; the rest stays in force); Superseded by [ADR-061](ADR-061-drafts-in-the-local-database.md) (only Decision 2, first bullet: which text the chat list shows; the rest stays in force); partially superseded by [ADR-075](ADR-075-cards-from-readable-text-messages.md) (first point of Decision 2, for messages shown as cards)
- **Date:** 2026-12-09
- **Deciders:** project owner

## Context

The bridge's `ChatSummary` is `{id, peer_user_id, peer_handle, last_sequence, last_activity}`. A modern chat list needs a last-message preview, an indicator for who sent it and whether it is pending or failed, and an unread count. Delivered and read receipts (ADR-016) are not implemented on the server: `sync.ack` is dropped and `conversation.read` is ignored. Server-synced unread state therefore cannot exist yet.

Two more gaps:

- The app can't fetch one conversation by id, so the conversation header shows "@Chats".
- `PendingMessage.created_at` is a 39-digit epoch-nanosecond string, not RFC3339, so the app shows the wrong time for pending messages.

## Decision

All changes are **client-engine only**. There are no server or protocol changes.

1. **Local storage** (`crates/relay-storage`):
   - A forward-only migration `0002_read_state.sql` adds `conversations.last_read_sequence INTEGER NOT NULL DEFAULT 0`.
   - A historical-schema fixture test proves that `0001` → `0002` loses no `pending_sends` rows (REL-029).
   - **Initial value on upgrade:** the migration sets `last_read_sequence = last_sequence` for existing rows, so an upgrade doesn't flood users with old unread counts.
   - **Snapshot reset keeps read cursors.** `Store::reset_snapshot` (which today runs `DELETE FROM conversations` and re-inserts) must, inside the same transaction:
     - read the existing `(id, last_read_sequence)` pairs;
     - re-insert the conversations;
     - restore each cursor, clamped to the new `last_sequence`. A conversation new to the snapshot starts at its `last_sequence`, so a reset never invents an unread flood.
     - Test: reset plus replay keeps the read state.
2. **`ChatSummary` gains:**
   - `last_message_preview: Option<String>`: the body of the newest item in the conversation, which is the newest pending send if one exists, otherwise the newest confirmed message.
     - Whitespace is collapsed and the text truncated to **80 Unicode scalars** with `…`.
     - `None` if the conversation has no messages or the newest is parked.
   - `last_message_kind: String`, one of `none | self | peer | parked`.
   - `last_message_state: String`, one of `none | pending | failed | sent`. It is `sent` for confirmed messages, and also for peer messages.
   - `unread_count: u32`: the number of confirmed messages from the peer with `sequence_number > last_read_sequence`, capped at 999.
   - `last_read_sequence: u64`: the raw cursor. The app captures it when a chat opens, to anchor the "New messages" divider at the first peer message with a sequence above it.
3. **New bridge functions** (`crates/relay-bridge/src/api/chat.rs`; regenerate the Dart bindings):
   - `chat_conversation(conversation_id) -> Option<ChatSummary>`: local lookup.
   - `chat_mark_read(conversation_id, up_to_sequence: u64)`:
     - Sets `last_read_sequence = max(current, min(up_to_sequence, last_sequence))`. It never moves backwards.
     - Emits a `conversations` change.
     - It is **local only** and sends nothing to the server.
   - `chat_discard(conversation_id, client_message_id)`:
     - Deletes a pending send **only if its status is `failed`**. Otherwise it returns `invalid_input` and changes nothing; it can never touch queued or confirmed messages.
     - Emits a pending change for that conversation.
     - It is local only. It satisfies UID-020's "Delete" for failed sends.
   - **Scoped pending changes:** `ChatChange::PendingChanged` carries the conversation id (`ChatChangeEvent{kind: "pending", conversation_id: Some(id)}`). Dart must also still treat a `pending` event with no id as "refresh everything", for safety.
   - **A pending change also invalidates the conversation list,** because the previews show pending and failed sends.
4. **`PendingMessage.created_at` becomes RFC3339 UTC with milliseconds.** Ordering uses a separate internal monotonic key, so existing ordering guarantees (CE rules) are unchanged.
5. **Error codes reach Dart.** The bridge already passes `chat_not_configured` and `storage_*` codes. The Dart `RelayErrorCode` gains `chatNotConfigured` and `storage`, where all `storage_*` codes map to `storage` with the "Your local data couldn't be opened" text.
6. **UI contract:**
   - The app calls `chat_mark_read(id, newestVisibleSequence)` when a conversation screen is visible and the newest message is on screen. It calls again when new messages arrive while the screen is visible.
   - Unread counts are **per device** until ADR-016 receipts land. The app makes no claim that they sync across devices.

## Consequences

- **Positive:**
  - A familiar chat list with no protocol change.
  - The upgrade is safe.
  - It fixes two visible bugs (the "@Chats" header and pending timestamps).
- **Negative:**
  - Unread counts differ between a user's devices until ADR-016.
  - The summary query does more work. It needs an index on `messages(conversation_id, sequence_number)`, which already exists through the UNIQUE constraint, and on `pending_sends(conversation_id, created_at)` (add it in the same migration).

## Alternatives considered

- **Implement ADR-016 receipts now:** the right long-term path, but it needs server persistence, new events, and changes to the protocol, engine and bridge. That is too large for v2.
- **Compute the preview in Dart with `chat_messages(id, None, 1)` per conversation:** N bridge calls per list refresh, and it breaks UIA-028 (no extra server-state cache).

## Revisit when

- ADR-016 receipts are implemented. Then `last_read_sequence` is seeded from and synced with `conversation_members.last_read_sequence`, and `chat_mark_read` also sends `conversation.read`.

## Related rules

- `docs/adr/ADR-010`, `ADR-015`, `ADR-016`, `ADR-018`, `ADR-027`
- `docs/governance/06_client_engine.md` (`CE`), `docs/governance/07_ui_structure.md` (`UIA-027`, `UIA-028`)
- `docs/governance/12_release_gates.md` (`REL-029`)
